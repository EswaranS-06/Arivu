#!/usr/bin/env python3
"""Import and evaluate exported Notion notes."""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import os
import re
import secrets
import shutil
import sqlite3
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path

REPO_DIR = Path(__file__).resolve().parent.parent
BINARY = REPO_DIR / "target" / "release" / "second-brain"
EXPORT_DIR = Path(os.environ.get("EXPORT_DIR", str(REPO_DIR / "export")))
MODELS_CACHE_SRC = Path(os.environ.get("MODELS_CACHE_DIR", str(REPO_DIR / "data" / "models")))
TMP_ROOT = Path(os.environ.get("TMP_ROOT", "/tmp/arivu_eval"))
GOLDEN_CSV = REPO_DIR / "eval" / "golden_real.csv"
HASH_RE = re.compile(r"\s+[0-9a-f]{32}$", re.IGNORECASE)


def strip_changelog_sections(md: str) -> str:
    out = []
    skip_level = None
    for line in md.splitlines():
        stripped = line.lstrip()
        if stripped.startswith("#"):
            level = len(stripped) - len(stripped.lstrip("#"))
            if 1 <= level <= 6:
                heading = stripped[level:].strip().lower()
                if skip_level is not None and level <= skip_level:
                    skip_level = None
                if skip_level is None and "change log" in heading:
                    skip_level = level
                    continue
        if skip_level is None:
            out.append(line)
    res = "\n".join(out).strip()
    return res if res else md.strip()


def load_index_metadata() -> dict[str, dict]:
    idx_files = sorted(EXPORT_DIR.rglob("Memory Index *.csv"))
    meta: dict[str, dict] = {}
    if not idx_files:
        return meta
    with open(idx_files[0], encoding="utf-8-sig", errors="replace") as f:
        for row in csv.DictReader(f):
            name = (row.get("Name") or "").strip()
            if name:
                meta[name.lower()] = row
    return meta


def clean_tags(row: dict | None) -> list[str]:
    if not row:
        return []
    tags: list[str] = []
    status = (row.get("Status") or "").strip()
    if status:
        tags.append(f"status:{status.lower()}")
    for col in ("Topics", "Keywords"):
        raw = (row.get(col) or "").strip()
        if not raw:
            continue
        for part in raw.split(","):
            p = re.sub(r"\s*\([^)]*\.csv\)", "", part).strip()
            if p and len(tags) < 15:
                tags.append(p[:40])
    return tags


def collect_notes(variant: str) -> list[dict]:
    meta = load_index_metadata()
    mds = sorted(EXPORT_DIR.rglob("*.md"))
    seen_titles: set[str] = set()
    notes = []
    for p in mds:
        rel = str(p.relative_to(EXPORT_DIR))
        raw_title = HASH_RE.sub("", p.stem).strip()
        title = raw_title
        if title.lower() in seen_titles:
            if "Memory Lookup/" in rel:
                title = f"{raw_title} (Lookup)"
            else:
                title = f"{raw_title} (2)"
        seen_titles.add(title.lower())

        md = p.read_text(encoding="utf-8", errors="replace")
        if variant == "B":
            md = strip_changelog_sections(md)

        row = meta.get(raw_title.lower())
        note_type = ((row.get("Type") or "").strip().lower() if row else "") or "note"
        tags = clean_tags(row)
        notes.append({
            "rel": rel,
            "title": title,
            "type": note_type,
            "tags": tags,
            "markdown": md,
        })
    return notes


class Client:
    def __init__(self, token: str):
        self.token = token
        self.sid = None
        self.req_id = 0

    def call(self, method: str, params=None, is_notif=False):
        hdrs = {
            "Authorization": f"Bearer {self.token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        }
        if self.sid:
            hdrs["Mcp-Session-Id"] = self.sid
        body = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            body["params"] = params
        if not is_notif:
            self.req_id += 1
            body["id"] = self.req_id
        req = urllib.request.Request(
            "http://127.0.0.1:8001/mcp",
            data=json.dumps(body).encode("utf-8"),
            headers=hdrs,
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=60) as resp:
            if resp.headers.get("Mcp-Session-Id"):
                self.sid = resp.headers.get("Mcp-Session-Id")
            raw = resp.read().decode("utf-8", errors="replace")
            if is_notif or not raw.strip():
                return None
            ctype = resp.headers.get("Content-Type", "")
            if "text/event-stream" in ctype:
                last = None
                for line in raw.splitlines():
                    if line.startswith("data:") and line[5:].strip():
                        last = json.loads(line[5:].strip())
                return last
            return json.loads(raw)

    def tool(self, name: str, args: dict) -> tuple[bool, str]:
        resp = self.call("tools/call", {"name": name, "arguments": args})
        if "error" in resp:
            return False, resp["error"].get("message", "error")
        res = resp.get("result", {})
        txt = "\n".join(c.get("text", "") for c in res.get("content", []) if c.get("type") == "text")
        if res.get("isError"):
            return False, txt
        return True, txt


def start_server(data_dir: Path, mode: str, chunk_tokens: int, thresh: float, token: str, gate_type: str = "raw", gate_x: float = 0.02, gate_cos: float = 0.55, gate_cov: float = 0.50, gate_bm25: float = 0.50) -> subprocess.Popen:
    data_dir.mkdir(parents=True, exist_ok=True)
    os.chmod(data_dir, 0o700)
    models_link = data_dir / "models"
    if not models_link.exists() and MODELS_CACHE_SRC.exists():
        os.symlink(MODELS_CACHE_SRC, models_link)
    tok_path = data_dir / "token.sha256"
    tok_path.write_text(hashlib.sha256(token.encode()).hexdigest())
    os.chmod(tok_path, 0o600)

    env = os.environ.copy()
    env.update({
        "BIND_ADDR": "127.0.0.1:8001",
        "ALLOWED_HOSTS": "127.0.0.1:8001,localhost:8001",
        "DATA_DIR": str(data_dir),
        "VECTOR_STORE": "sqlite",
        "SEARCH_MODE": mode,
        "CHUNK_TOKENS": str(chunk_tokens),
        "LOW_MATCH_THRESHOLD": str(thresh),
        "GATE_TYPE": gate_type,
        "GATE_X": str(gate_x),
        "GATE_COS": str(gate_cos),
        "GATE_COV": str(gate_cov),
        "GATE_BM25": str(gate_bm25),
        "CHUNK_CONTEXT": "1",
    })
    proc = subprocess.Popen(
        [str(BINARY), "serve"],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=open(data_dir / "server.log", "w"),
    )
    for _ in range(80):
        if proc.poll() is not None:
            raise RuntimeError(f"Server exited early; see {data_dir / 'server.log'}")
        try:
            urllib.request.urlopen(
                urllib.request.Request("http://127.0.0.1:8001/mcp", data=b"{}", headers={"Content-Type": "application/json"}),
                timeout=1,
            )
        except urllib.error.HTTPError as e:
            if e.code == 401:
                return proc
        except Exception:
            pass
        time.sleep(0.25)
    proc.terminate()
    raise RuntimeError("Server startup timeout")


def read_proc_cfg_env(pid: int) -> dict[str, str]:
    keys = {
        "SEARCH_MODE", "GATE_TYPE", "LOW_MATCH_THRESHOLD", "GATE_X",
        "GATE_COS", "GATE_COV", "GATE_BM25", "EMBED_MODEL",
        "CHUNK_TOKENS", "CHUNK_CONTEXT", "GATE_SOFT",
    }
    out = {}
    try:
        raw = Path(f"/proc/{pid}/environ").read_bytes()
        for item in raw.split(b"\x00"):
            if b"=" in item:
                k, v = item.decode("utf-8", errors="replace").split("=", 1)
                if k in keys:
                    out[k] = v
    except Exception:
        pass
    return out


def read_effective_log_line(log_path: Path) -> str:
    try:
        for line in log_path.read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("effective_config "):
                return line
    except Exception:
        pass
    return "effective_config UNKNOWN"


def run_once(variant: str, mode: str, chunk_tokens: int, thresh: float, split: str, keep_db: bool, show_failures: bool, golden_path: Path, gate_type: str = "raw", gate_x: float = 0.02, gate_cos: float = 0.55, gate_cov: float = 0.50, gate_bm25: float = 0.50):
    data_dir = TMP_ROOT / f"db_{variant}_{mode}_{gate_type}_{chunk_tokens}_{thresh}"
    if data_dir.exists():
        shutil.rmtree(data_dir)
    token = secrets.token_hex(32)
    proc = start_server(data_dir, mode, chunk_tokens, thresh, token, gate_type=gate_type, gate_x=gate_x, gate_cos=gate_cos, gate_cov=gate_cov, gate_bm25=gate_bm25)
    proc_env = read_proc_cfg_env(proc.pid)
    eff_log = read_effective_log_line(data_dir / "server.log")
    try:
        c = Client(token)
        c.call("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "real", "version": "1"}})
        c.call("notifications/initialized", is_notif=True)

        notes = collect_notes(variant)
        t0 = time.perf_counter()
        title_to_id: dict[str, int] = {}
        id_to_title: dict[int, str] = {}
        rejected: list[tuple[str, str]] = []
        total_chunks = 0
        for n in notes:
            ok, txt = c.tool("memory_save", {
                "title": n["title"],
                "type": n["type"],
                "tags": n["tags"],
                "markdown": n["markdown"],
            })
            if ok:
                obj = json.loads(txt)
                nid = int(obj["id"])
                title_to_id[n["title"].lower()] = nid
                id_to_title[nid] = n["title"]
                total_chunks += int(obj["chunks_stored"])
            else:
                rejected.append((n["title"], txt))
        import_s = time.perf_counter() - t0

        db_bytes = sum(
            (data_dir / fn).stat().st_size
            for fn in ("memory.db", "memory.db-wal", "memory.db-shm")
            if (data_dir / fn).exists()
        )

        # Sample 5 chunk titles/headings only
        sample_ctx = []
        conn = sqlite3.connect(data_dir / "memory.db")
        try:
            for row in conn.execute(
                "SELECT n.title, c.section FROM chunks c JOIN notes n ON n.id = c.note_id LIMIT 5"
            ):
                sample_ctx.append(f"{row[0]} > {row[1]}")
        finally:
            conn.close()

        # Load golden set
        questions = []
        with open(golden_path, encoding="utf-8") as f:
            lines = [ln for ln in f if ln.strip() and not ln.lstrip().startswith("#")]
        for row in csv.DictReader(lines):
            if split == "all" or row["split"] == split:
                questions.append(row)

        no_types = ("no-answer", "near_miss", "off_topic")
        ans_qs = [q for q in questions if q["type"] not in no_types]
        no_qs = [q for q in questions if q["type"] in no_types]
        top1_any = top3_any = top3_all = strict_top1 = low_right_id = ans_flagged = no_ok = 0
        rr_sum = 0.0
        search_chars = 0
        answered_chars = 0
        answered_n = 0
        failures = []

        latencies_ms = []
        for q in questions:
            ts0 = time.perf_counter()
            ok, txt = c.tool("memory_search", {"query": q["question"], "limit": 3})
            latencies_ms.append((time.perf_counter() - ts0) * 1000.0)
            search_chars += len(txt)
            is_low = txt == "No match." or txt.startswith("Low match.")
            hits = []
            closest_ids = []
            if is_low:
                m = re.search(r"Closest ids:\s*(.+)$", txt)
                if m:
                    closest_ids = [int(x.strip()) for x in m.group(1).split(",") if x.strip().isdigit()]
            else:
                for line in txt.splitlines():
                    parts = [p.strip() for p in line.split(" | ")]
                    if len(parts) >= 2 and parts[0].isdigit():
                        hits.append((int(parts[0]), parts[1]))

            if q["type"] in no_types:
                if is_low:
                    no_ok += 1
                else:
                    failures.append((q["id"], q["type"], "<no-answer>", [h[1] for h in hits]))
            else:
                raw_exp = q["expected_note_title"].strip()
                exp_titles = [t.strip().lower() for t in raw_exp.split(";") if t.strip()]
                exp_ids = {title_to_id[t] for t in exp_titles if t in title_to_id}
                if is_low:
                    ans_flagged += 1
                    if any(cid in exp_ids for cid in closest_ids):
                        low_right_id += 1
                    failures.append((q["id"], q["type"], raw_exp, [f"LowMatch:{id_to_title.get(i, i)}" for i in closest_ids] or ["NoMatch"]))
                    continue

                # Strict (old) metric
                if hits and (hits[0][0] == title_to_id.get(raw_exp.lower()) or hits[0][1].lower() == raw_exp.lower()):
                    strict_top1 += 1

                # Fixed multi-note metrics
                rank = None
                matched_titles = set()
                for idx, (nid, ntitle) in enumerate(hits[:3], start=1):
                    nt_low = ntitle.lower()
                    is_match = (nid in exp_ids) or (nt_low in exp_titles)
                    if is_match:
                        if rank is None:
                            rank = idx
                        matched_titles.add(nt_low)
                        for t in exp_titles:
                            if title_to_id.get(t) == nid:
                                matched_titles.add(t)

                if rank == 1:
                    top1_any += 1
                if rank is not None and rank <= 3:
                    top3_any += 1
                    rr_sum += 1.0 / rank
                else:
                    failures.append((q["id"], q["type"], raw_exp, [h[1] for h in hits]))

                if exp_titles and all(t in matched_titles for t in exp_titles):
                    top3_all += 1

                if hits:
                    top_id = hits[0][0]
                    sec = q.get("expected_heading", "").strip() or None
                    g_ok, g_txt = c.tool("memory_get", {"id": top_id, **({"section": sec} if sec else {})})
                    if not g_ok and sec:
                        g_ok, g_txt = c.tool("memory_get", {"id": top_id})
                    answered_chars += len(txt) + (len(g_txt) if g_ok else 0)
                    answered_n += 1

        n_ans = len(ans_qs)
        n_no = len(no_qs)
        avg_s_tok = (search_chars / max(1, len(questions))) / 4.0
        avg_a_tok = (answered_chars / max(1, answered_n)) / 4.0
        lat_sorted = sorted(latencies_ms)
        p50 = lat_sorted[len(lat_sorted) // 2] if lat_sorted else 0.0
        p95 = lat_sorted[min(len(lat_sorted) - 1, int(len(lat_sorted) * 0.95))] if lat_sorted else 0.0
        print(
            f"RESULT var={variant} mode={mode} gate={gate_type} chunk={chunk_tokens} thresh={thresh} x={gate_x} split={split} | "
            f"notes={len(title_to_id)} rejected={len(rejected)} chunks={total_chunks} import_s={import_s:.2f} db_mb={db_bytes/1048576:.2f} | "
            f"strict1={strict_top1}/{n_ans} top1_any={top1_any}/{n_ans} ({100*top1_any/max(1,n_ans):.1f}%) "
            f"top3_any={top3_any}/{n_ans} ({100*top3_any/max(1,n_ans):.1f}%) top3_all={top3_all}/{n_ans} "
            f"mrr={rr_sum/max(1,n_ans):.4f} no_ans={no_ok}/{n_no} ans_flagged={ans_flagged}/{n_ans} low_right_id={low_right_id} "
            f"top1_incl_low={top1_any+low_right_id}/{n_ans} tok_search={avg_s_tok:.1f} tok_answered={avg_a_tok:.1f} p50={p50:.1f}ms p95={p95:.1f}ms"
        )
        print(f"  {eff_log} | proc_env={proc_env}")
        if mode != "hybrid_rerank" and p50 > 1000.0:
            print(f"  WARNING: SEARCH_MODE={mode} != hybrid_rerank but p50={p50:.1f}ms > 1000ms")
        if gate_type in ("g0", "raw") and mode != "hybrid_rerank" and no_ok > 0:
            print(f"  WARNING: gate={gate_type} rejected {no_ok}/{n_no} no-answer questions (g0 should not gate!)")
        if rejected:
            print("  REJECTED:", [(t, r) for t, r in rejected])
        if sample_ctx:
            print("  SAMPLE_CTX:", sample_ctx)
        if show_failures and failures:
            for fid, ftype, fexp, fgot in failures:
                print(f"  FAIL {fid} [{ftype}] exp={fexp!r} got={fgot}")
    finally:
        proc.terminate()
        proc.wait(timeout=5)
        if not keep_db:
            shutil.rmtree(data_dir, ignore_errors=True)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--variant", default="A")
    ap.add_argument("--mode", default="hybrid_rerank")
    ap.add_argument("--chunk", type=int, default=400)
    ap.add_argument("--thresh", type=float, default=0.0)
    ap.add_argument("--split", default="dev")
    ap.add_argument("--keep-db", action="store_true")
    ap.add_argument("--show-failures", action="store_true")
    ap.add_argument("--golden", default=str(GOLDEN_CSV))
    ap.add_argument("--gate-type", default="raw")
    ap.add_argument("--gate-x", type=float, default=0.02)
    ap.add_argument("--gate-cos", type=float, default=0.55)
    ap.add_argument("--gate-cov", type=float, default=0.50)
    ap.add_argument("--gate-bm25", type=float, default=0.50)
    args = ap.parse_args()
    run_once(args.variant, args.mode, args.chunk, args.thresh, args.split, args.keep_db, args.show_failures, Path(args.golden), args.gate_type, args.gate_x, args.gate_cos, args.gate_cov, args.gate_bm25)