#!/usr/bin/env python3
"""Write tests/model/golden.jsonl: what Python model2vec gives for the shrunk table.

The reference is model2vec itself (its tokenizer, truncation, averaging), with its
512-column float table replaced by the model file's int8 * scale values, which are
256 wide. So Python and Blood compute from the same numbers.

Also prints how far the int8 table is from the float table cut to 256.

--exhaustive OUT writes a large, uncommitted file with one text per code point.
"""
import argparse, json, sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.append(str(ROOT / "tools"))
from shrink_model import DEFAULT_OUT, DIM, REPO, REVISION, read_table  # noqa: E402


def hard_cases():
    cases = [
        "", " ", "\t\n\r  \u3000\u00a0\u2028", "\x00\x01\x07\x7f\u0085", "\ufffd\ufffd", "\ue000\uffff\U0010ffff",
        "\u200b\u200d\ufeff", "soft\u00adhyphen zero\u200bwidth", "☃☃☃", "😀", "I ❤️ tea 🍵 and 👨‍👩‍👧‍👦 🇮🇳 👍🏽",
        "வணக்கம் உலகம்", "சமையலறை அலமாரியில் சீரகம் எங்கே?", "Tamil mixed: நாளை meeting at 10am", "क्षत्रिय हिन्दी",
        "Café crème brûlée à la carte", "CAFE\u0301 NAI\u0308VE Ångström ﬁnance ẞ İstanbul ΣΊΣΥΦΟΣ",
        "a\u0301\u0302\u0303 \u0301 o\u0338", "x\U0001d165\u302ey x\u302e\U0001d165y x\U0001d16d\u0301\U0001d165y",
        "한국어 텍스트 각 힣", "日本語のテキスト、中文字符。漢字abc漢", "か\u3099 が ｶﾞ Ｆｕｌｌｗｉｄｔｈ １２３",
        "\uf900\ufa0e \U0002f800 \U00020000 \U00030000", "مَرْحَبًا שָׁלוֹם", "ภาษาไทย ภาษาลาว ພາສາລາວ",
        "a" * 99, "a" * 100, "a" * 101, "é" * 100 + " ok " + "é" * 101, "க" * 101 + " tea",
        "supercalifragilisticexpialidocious antidisestablishmentarianism", "x9q7zk3vbn2m " * 5,
        "https://user@example.com:8080/a/b?q=1&r=%20#frag", "someone@example.org +91-00000-00000",
        "def f(x): return x**2 if x>0 else -x  # ok", "fn main() -> u8 { let a: Vec<u8> = []; 0 }",
        "SELECT * FROM t WHERE a='b' AND c<>1;", "[[Spice storage]] and **bold** `code` ~~gone~~",
        "[SEP] [CLS] [PAD] [MASK] [UNK]", "[sep][SEP]x[CLS]y[UNK]z[", "[SE P] [[MASK]] [PAD][PAD]",
        "[UNK]", "##ing ## # a##b", "3.14159 1,000,000 $5 £6 ₹7 50% 2^10 a_b a-b", "¿¡…—–‘’“”«»‹›·•†‡§¶",
        "DON'T can't O'Neil's", "ALL CAPS SENTENCE ABOUT NOTHING", "\\u0000 %s {0} ${x} <script>alert(1)</script>",
        "☃ " * 511 + "zebra", "☃ " * 512 + "zebra", "hello ☃ " * 300, "a" * 101 + " tea " * 520,
        "the " * 600, "word. " * 400, "அ " * 1700 + "zebra", "b" * 5000,
        " " * 3579 + "zebra", " " * 3580 + "zebra", " " * 3578 + "é zebra", "a " * 500 + "[SEP] " * 40,
        "😀" * 3578 + " zebra", " " * 3600 + "hello",
    ]
    return cases


def memory_texts():
    lines = (ROOT / "tests/samples/memories.jsonl").read_text().splitlines()
    return [f"{m['title']}\n\n{m['body']}" for m in map(json.loads, lines)]


def load(table):
    from model2vec import StaticModel

    model = StaticModel.from_pretrained(snapshot(), force_download=False)
    model.embedding = table(model.embedding)
    return model


def snapshot():
    from huggingface_hub import hf_hub_download

    names = ["model.safetensors", "tokenizer.json", "config.json"]
    return Path([hf_hub_download(REPO, n, revision=REVISION) for n in names][0]).parent


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--model", type=Path, default=DEFAULT_OUT)
    ap.add_argument("--exhaustive", type=Path)
    args = ap.parse_args()

    model = load(lambda _: read_table(args.model))
    ids_of = lambda texts: model._tokenize_flat(texts, model.max_length)

    if args.exhaustive:
        texts = [f"ab{chr(c)}Cd {chr(c)}" for c in range(0x110000) if not 0xD800 <= c < 0xE000]
        ids, at = ids_of(texts)
        with open(args.exhaustive, "w") as f:
            for i, t in enumerate(texts):
                f.write(json.dumps({"t": t, "ids": ids[at[i]:at[i + 1]].tolist(), "v": ""}) + "\n")
        return

    memories = memory_texts()
    texts = memories[:100] + hard_cases()
    ids, at = ids_of(texts)
    with open(HERE / "golden.jsonl", "w") as f:
        for i, text in enumerate(texts):
            mine = ids[at[i]:at[i + 1]].tolist()
            hexed = ""
            if mine:
                v = model.encode(text)
                hexed = np.rint(v * 32767).astype("<i2").tobytes().hex()
            f.write(json.dumps({"t": text, "ids": mine, "v": hexed}, ensure_ascii=False)
                    .replace("\u2028", "\\u2028").replace("\u0085", "\\u0085") + "\n")
    print(f"golden.jsonl: {len(texts)} texts")

    # int8 against float, both cut to 256, over every memory and hard case.
    full = load(lambda e: e[:, :DIM].copy())
    everything = memories + hard_cases()
    a, b = model.encode(everything), full.encode(everything)
    keep = np.linalg.norm(b, axis=1) > 0
    cos = (a[keep] * b[keep]).sum(1) / np.linalg.norm(a[keep], axis=1) / np.linalg.norm(b[keep], axis=1)
    print(f"int8 vs float256 cosine over {keep.sum()} texts: worst {cos.min():.6f}, mean {cos.mean():.6f}")


if __name__ == "__main__":
    main()
