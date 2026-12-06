#!/usr/bin/env python3
"""Phase B: Embedding model comparison benchmark on real Notion notes."""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import os
import re
import secrets
import shutil
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path

from run_real_eval import Client, collect_notes

REPO_DIR = Path(__file__).resolve().parent.parent
BINARY = REPO_DIR / "target" / "release" / "second-brain"
GOLDEN_DEV_TEST = REPO_DIR / "eval" / "golden_real.csv"
GOLDEN_TEST2 = REPO_DIR / "eval" / "golden_real_test2.csv"
MAX_RSS_KB = 5_500_000


def get_rss_kb(pid: int) -> int:
    try:
        out = subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)], text=True).strip()
        return int(out) if out else 0
    except Exception:
        return 0


def dir_size_mb(path: Path) -> float:
    if not path.exists():
        return 0.0
    total = 0
    for p in path.rglob("*"):
        if p.is_file():
            total += p.stat().st_size
    return total / (1024 * 1024)


def load_questions(path: Path, split: str) -> list[dict]:
    with open(path, encoding="utf-8") as f:
        lines = [ln for ln in f if ln.strip() and not ln.lstrip().startswith("#")]
    return [r for r in csv.DictReader(lines) if r["split"] == split]


def eval_split(c: Client, qs: list[dict], title_to_id: dict[str, int]) -> dict:
    ans = [q for q in qs if q["type"] != "no-answer"]
    top1 = top3 = 0
    rr_sum = 0.0
    lats = []
    tot_chars = 0
    for q in qs:
        t0 = time.perf_counter()
        ok, txt = c.tool("memory_search", {"query": q["question"], "limit": 3})
        lats.append((time.perf_counter() - t0) * 1000.0)
        tot_chars += len(txt)
        if q["type"] == "no-answer":
            continue
        hits = []
        if txt != "No match." and not txt.startswith("Low match."):
            for line in txt.splitlines():
                parts = [p.strip() for p in line.split(" | ")]
                if len(parts) >= 2 and parts[0].isdigit():
                    hits.append((int(parts[0]), parts[1]))
        exp_titles = [t.strip().lower() for t in q["expected_note_title"].split(";") if t.strip()]
        exp_ids = {title_to_id[t] for t in exp_titles if t in title_to_id}
        rank = None
        for idx, (nid, ntitle) in enumerate(hits[:3], start=1):
            if (nid in exp_ids) or (ntitle.lower() in exp_titles):
                rank = idx
                break
        if rank == 1:
            top1 += 1
        if rank is not None and rank <= 3:
            top3 += 1
            rr_sum += 1.0 / rank
    lats.sort()
    n = max(1, len(ans))
    return {
        "top1": top1,
        "n": len(ans),
        "top3": top3,
        "mrr": rr_sum / n,
        "p50": lats[len(lats) // 2] if lats else 0.0,
        "p95": lats[min(len(lats) - 1, int(len(lats) * 0.95))] if lats else 0.0,
        "tok": (tot_chars / max(1, len(qs))) / 4.0,
    }


def bench_model(model: str):
    tmp_root = Path(os.environ.get("TMP_ROOT", "/tmp/arivu_eval"))
    data_dir = tmp_root / f"bench_{model}"
    if data_dir.exists():
        shutil.rmtree(data_dir)
    data_dir.mkdir(parents=True, exist_ok=True)
    os.chmod(data_dir, 0o700)

    models_cache_src = Path(os.environ.get("MODELS_CACHE_DIR", str(REPO_DIR / "data" / "models")))
    if model == "bge-small" and models_cache_src.exists():
        os.symlink(models_cache_src, data_dir / "models")
        model_disk_mb = dir_size_mb(models_cache_src)
    else:
        models_dir = data_dir / "models"
        models_dir.mkdir(parents=True, exist_ok=True)
        model_disk_mb = 0.0

    token = secrets.token_hex(32)
    tok_path = data_dir / "token.sha256"
    tok_path.write_text(hashlib.sha256(token.encode()).hexdigest())
    os.chmod(tok_path, 0o600)

    env = os.environ.copy()
    env.update({
        "BIND_ADDR": "127.0.0.1:8001",
        "ALLOWED_HOSTS": "127.0.0.1:8001,localhost:8001",
        "DATA_DIR": str(data_dir),
        "VECTOR_STORE": "sqlite",
        "EMBED_MODEL": model,
        "SEARCH_MODE": "hybrid",
        "GATE_TYPE": "g0",
        "CHUNK_TOKENS": "400",
        "CHUNK_CONTEXT": "1",
    })

    load_avg = os.getloadavg()
    t_start = time.perf_counter()
    proc = subprocess.Popen(
        [str(BINARY), "serve"],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=open(data_dir / "server.log", "w"),
    )
    try:
        ready = False
        for _ in range(1200):  # up to 300s for model download + load
            if proc.poll() is not None:
                err = (data_dir / "server.log").read_text(errors="replace")
                print(f"MODEL={model} FAILED_STARTUP: {err.splitlines()[-3:]}")
                return
            rss = get_rss_kb(proc.pid)
            if rss > MAX_RSS_KB:
                print(f"MODEL={model} ABORTED_RAM_STARTUP rss_kb={rss}")
                return
            try:
                urllib.request.urlopen(
                    urllib.request.Request("http://127.0.0.1:8001/mcp", data=b"{}", headers={"Content-Type": "application/json"}),
                    timeout=1,
                )
            except urllib.error.HTTPError as e:
                if e.code == 401:
                    ready = True
                    break
            except Exception:
                pass
            time.sleep(0.25)

        if not ready:
            print(f"MODEL={model} TIMEOUT_STARTUP")
            return
        startup_ms = (time.perf_counter() - t_start) * 1000.0
        if model != "bge-small":
            model_disk_mb = dir_size_mb(data_dir / "models")

        c = Client(token)
        c.call("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "b", "version": "1"}})
        c.call("notifications/initialized", is_notif=True)

        notes = collect_notes("B")
        t_ing = time.perf_counter()
        title_to_id = {}
        peak_rss_ing = get_rss_kb(proc.pid)
        for idx, n in enumerate(notes):
            ok, txt = c.tool("memory_save", {"title": n["title"], "type": n["type"], "tags": n["tags"], "markdown": n["markdown"]})
            if not ok:
                print(f"MODEL={model} SAVE_ERR {n['title']}: {txt}")
                continue
            obj = json.loads(txt)
            title_to_id[n["title"].lower()] = int(obj["id"])
            if idx % 5 == 0:
                rss = get_rss_kb(proc.pid)
                peak_rss_ing = max(peak_rss_ing, rss)
                if rss > MAX_RSS_KB:
                    print(f"MODEL={model} ABORTED_RAM_INGEST rss_kb={rss}")
                    return
        ingest_s = time.perf_counter() - t_ing
        peak_rss_ing = max(peak_rss_ing, get_rss_kb(proc.pid))

        db_mb = sum(
            (data_dir / fn).stat().st_size
            for fn in ("memory.db", "memory.db-wal", "memory.db-shm")
            if (data_dir / fn).exists()
        ) / (1024 * 1024)

        dev_r = eval_split(c, load_questions(GOLDEN_DEV_TEST, "dev"), title_to_id)
        test_r = eval_split(c, load_questions(GOLDEN_DEV_TEST, "test"), title_to_id)
        test2_r = eval_split(c, load_questions(GOLDEN_TEST2, "test2"), title_to_id)
        peak_rss_search = get_rss_kb(proc.pid)

        print(
            f"BENCH model={model} load={load_avg[0]:.2f} startup_ms={startup_ms:.0f} "
            f"ingest_s={ingest_s:.2f} notes_s={len(title_to_id)/ingest_s:.2f} "
            f"db_mb={db_mb:.2f} model_mb={model_disk_mb:.1f} "
            f"rss_ing_mb={peak_rss_ing/1024:.1f} rss_srch_mb={peak_rss_search/1024:.1f} | "
            f"DEV={dev_r['top1']}/{dev_r['n']} ({dev_r['mrr']:.3f}) | "
            f"TEST={test_r['top1']}/{test_r['n']} ({test_r['mrr']:.3f}) | "
            f"TEST2={test2_r['top1']}/{test2_r['n']} top3={test2_r['top3']}/{test2_r['n']} ({test2_r['mrr']:.3f}) "
            f"p50={test2_r['p50']:.1f}ms p95={test2_r['p95']:.1f}ms tok={test2_r['tok']:.1f}"
        )
    finally:
        proc.terminate()
        proc.wait(timeout=5)
        shutil.rmtree(data_dir, ignore_errors=True)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    args = ap.parse_args()
    bench_model(args.model)