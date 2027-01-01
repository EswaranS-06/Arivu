#!/usr/bin/env python3
"""Shrink minishlab/potion-retrieval-32M (MIT) into the one file Arivu reads.

Keeps the first 256 of each row's 512 numbers, as int8 with one f32 scale per row.
The text splitting rules of tokenizer.json are stored as per-character tables, read
from the `tokenizers` library itself, so Blood needs no Unicode rules of its own.

File layout, version 1. Every number is little-endian.

Header, 96 bytes:
   0  magic "ARIVUEMB"
   8  u32 version = 1
  12  u32 dim = 256
  16  u32 n_tokens
  20  u32 unk_id            (dropped from every result)
  24  u32 max_word_chars    (a longer word is unknown)
  28  u32 max_tokens        (ids kept per text)
  32  u32 max_chars         (characters of the text that are read at all)
  36  u32 n_added           (special tokens matched in the raw text)
  40  u32 n_norm            (normalizer ranges)
  44  u32 n_class           (character class ranges)
  48  u32 pool_len          (bytes)
  52  u32 vocab_len         (bytes)
  56  u32 n_slots           (hash table slots, a power of two)
  60  u32 crc32             (zlib CRC-32 of bytes 0..60 followed by bytes 64..end)
  64  32 bytes              sha256 of the source model.safetensors
Then, with no padding:
  added   n_added x {u32 id, u32 pool_off, u32 len}
  norm    n_norm  x {u32 first, u32 last, u32 kind, u32 a, u32 b}   sorted by first
            a code point in no range is unchanged
            kind 0 removed, 1 becomes cp+a (a wraps), 2 becomes " " cp+a " ",
            3 Hangul syllable split into its jamo, 4 becomes pool[a..a+b] (UTF-8)
  class   n_class x {u32 first, u32 last, u32 value}                sorted by first
            value bit 0 space, bit 1 punctuation, bits 8..15 combining class
  pool    pool_len bytes
  offsets (n_tokens+1) x u32 into vocab
  vocab   vocab_len bytes of UTF-8, tokens in id order
  slots   n_slots x u32: token id + 1, or 0. Start at FNV-1a32(token) & (n_slots-1),
          then try the next slot.
  scales  n_tokens x f32
  rows    n_tokens x dim x i8      value = i8 * scale
"""
import argparse, hashlib, json, struct, sys, unicodedata, zlib
from pathlib import Path

import numpy as np

REPO = "minishlab/potion-retrieval-32M"
REVISION = "6fc8051fab2a1e0ee76689cf08c853792ac285e7"
DIM = 256
VERSION = 1
MAGIC = b"ARIVUEMB"
HEADER = 96
SLOTS = 1 << 17
# sha256 of the files at REVISION. A different download is refused.
SOURCE_SHA256 = {
    "model.safetensors": "07609e5bd33aad37900b3fd62f4ec96f6daec88ca4d46b9d8b928bfababf6ea0",
    "tokenizer.json": "7d75cbc54318138807c401b0f0c9721117c628b39de8e8e0edb6cb17e0ee7d18",
    "config.json": "63c00d90824c832c04ec1d02b6a983fb90489bf049f29fbff15ba481b8a432ee",
}
DEFAULT_OUT = Path(__file__).resolve().parent.parent / "state/model/arivu-embed-v1.bin"


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def fnv1a32(data):
    h = 0x811C9DC5
    for b in data:
        h = ((h ^ b) * 0x01000193) & 0xFFFFFFFF
    return h


def hangul(cp):
    s = cp - 0xAC00
    t = s % 28
    return chr(0x1100 + s // 588) + chr(0x1161 + s % 588 // 28) + (chr(0x11A7 + t) if t else "")


def unicode_tables(tk):
    """Per-character behaviour of the normalizer and pre-tokenizer, as ranges."""
    norm, classes, pool = [], [], bytearray()
    for cp in range(0x110000):
        if 0xD800 <= cp < 0xE000:
            continue
        c = chr(cp)
        out = tk.normalizer.normalize_str(c)
        rec = None
        if out != c:
            if out == "":
                rec = (0, 0, 0)
            elif len(out) == 1:
                rec = (1, (ord(out) - cp) & 0xFFFFFFFF, 0)
            elif len(out) == 3 and out[0] == " " == out[2]:
                rec = (2, (ord(out[1]) - cp) & 0xFFFFFFFF, 0)
            elif 0xAC00 <= cp <= 0xD7A3 and out == hangul(cp):
                rec = (3, 0, 0)
            else:
                raw = out.encode()
                rec = (4, len(pool), len(raw))
                pool += raw
        if rec is not None:
            if norm and rec[0] != 4 and norm[-1][1] == cp - 1 and norm[-1][2:] == rec:
                norm[-1] = (norm[-1][0], cp) + rec
            else:
                norm.append((cp, cp) + rec)

        parts = [p for p, _ in tk.pre_tokenizer.pre_tokenize_str("a" + c + "a")]
        value = {("a", "a"): 1, ("a", c, "a"): 2, ("a" + c + "a",): 0}[tuple(parts)]
        value |= unicodedata.combining(c) << 8
        if value:
            if classes and classes[-1][1] == cp - 1 and classes[-1][2] == value:
                classes[-1] = (classes[-1][0], cp, value)
            else:
                classes.append((cp, cp, value))
    return norm, classes, pool


def check_tokenizer(j):
    """The Blood code implements exactly these settings. Refuse anything else."""
    n, m = j["normalizer"], j["model"]
    assert n == {"type": "BertNormalizer", "clean_text": True, "handle_chinese_chars": True,
                 "strip_accents": None, "lowercase": True}, n
    assert j["pre_tokenizer"] == {"type": "BertPreTokenizer"}
    assert m["type"] == "WordPiece" and m["continuing_subword_prefix"] == "##"
    assert j["truncation"] is None and j["padding"] is None
    for t in j["added_tokens"]:
        assert not (t["single_word"] or t["lstrip"] or t["rstrip"] or t["normalized"]), t


def build(out_path):
    from huggingface_hub import hf_hub_download
    from safetensors.numpy import load_file
    from tokenizers import Tokenizer

    paths = {name: hf_hub_download(REPO, name, revision=REVISION) for name in SOURCE_SHA256}
    hashes = {name: sha256(p) for name, p in paths.items()}
    for name, want in SOURCE_SHA256.items():
        if hashes[name] != want:
            sys.exit(f"{name}: sha256 {hashes[name]} is not the pinned {want}")

    tj = json.loads(Path(paths["tokenizer.json"]).read_text())
    check_tokenizer(tj)
    tk = Tokenizer.from_file(paths["tokenizer.json"])
    vocab = tj["model"]["vocab"]
    tokens = sorted(vocab, key=vocab.get)
    assert [vocab[t] for t in tokens] == list(range(len(tokens)))

    table = load_file(paths["model.safetensors"])
    assert set(table) == {"embeddings"}, set(table)
    rows = table["embeddings"][:, :DIM].astype(np.float32)
    assert rows.shape == (len(tokens), DIM)
    scales = (np.abs(rows).max(axis=1) / 127).astype(np.float32)
    safe = np.where(scales == 0, 1, scales)
    q = np.clip(np.rint(rows / safe[:, None]), -127, 127).astype(np.int8)

    # model2vec reads at most max_tokens * (median token length) characters.
    config = json.loads(Path(paths["config.json"]).read_text())
    max_tokens = config.get("max_length", 512)
    median = int(np.median([len(t) for t in tokens]))

    norm, classes, pool = unicode_tables(tk)
    added = []
    for t in tj["added_tokens"]:
        raw = t["content"].encode()
        added.append((t["id"], len(pool), len(raw)))
        pool += raw

    encoded = [t.encode() for t in tokens]
    offsets = np.cumsum([0] + [len(t) for t in encoded]).astype("<u4")
    slots = np.zeros(SLOTS, dtype="<u4")
    for i, t in enumerate(encoded):
        at = fnv1a32(t) & (SLOTS - 1)
        while slots[at]:
            at = (at + 1) & (SLOTS - 1)
        slots[at] = i + 1

    flat = lambda records: b"".join(struct.pack(f"<{len(r)}I", *r) for r in records)
    body = b"".join([
        flat(added), flat(norm), flat(classes), bytes(pool), offsets.tobytes(),
        b"".join(encoded), slots.tobytes(), scales.astype("<f4").tobytes(), q.tobytes(),
    ])
    head = MAGIC + struct.pack(
        "<13I", VERSION, DIM, len(tokens), vocab[tj["model"]["unk_token"]],
        tj["model"]["max_input_chars_per_word"], max_tokens, max_tokens * median,
        len(added), len(norm), len(classes), len(pool), int(offsets[-1]), SLOTS)
    assert len(head) == 60
    tail = bytes.fromhex(hashes["model.safetensors"])
    crc = zlib.crc32(tail + body, zlib.crc32(head))
    data = head + struct.pack("<I", crc) + tail + body

    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp = out_path.with_suffix(".tmp")
    tmp.write_bytes(data)
    tmp.replace(out_path)
    print(f"{out_path}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")
    print(f"source {REPO}@{REVISION}")
    for name, h in hashes.items():
        print(f"  {name} sha256 {h}")
    print(f"{len(tokens)} tokens, {len(norm)} normalizer ranges, {len(classes)} class ranges")


def read_table(path):
    """The int8 table of a built file, as float32 (int8 * scale). For the golden script."""
    data = Path(path).read_bytes()
    assert data[:8] == MAGIC
    _, dim, n = struct.unpack_from("<3I", data, 8)
    rows = np.frombuffer(data, np.int8, n * dim, len(data) - n * dim).reshape(n, dim)
    scales = np.frombuffer(data, "<f4", n, len(data) - n * dim - 4 * n)
    return rows.astype(np.float32) * scales[:, None]


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--out", type=Path, default=DEFAULT_OUT)
    build(ap.parse_args().out)
