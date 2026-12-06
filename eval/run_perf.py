#!/usr/bin/env python3
"""Performance benchmark for second-brain MCP server.

Measures startup time, idle RSS, bulk ingestion of 500 notes (~5,000 chunks),
40 sequential search latencies (p50/p95) & avg tokens/search, 10 parallel
searches & RSS under load, and disk usage of SQLite DB + models.
"""

import hashlib
import http.client
import json
import math
import os
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed


REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
BINARY_PATH = os.path.join(REPO_ROOT, "target", "release", "second-brain")
MODELS_SRC = os.path.join(REPO_ROOT, "data", "models")
BIND_HOST = "127.0.0.1"
BIND_PORT = 8001
BIND_ADDR = f"{BIND_HOST}:{BIND_PORT}"

TOPICS = [
    ("sqlite", "wal", "checkpoint", "btree", "indexing"),
    ("rust", "tokio", "async", "futures", "channels"),
    ("onnx", "embeddings", "reranker", "quantization", "inference"),
    ("vector", "cosine", "similarity", "hybrid", "fusion"),
    ("fts5", "bm25", "tokenization", "ranking", "prefix"),
    ("http", "axum", "middleware", "bearer", "headers"),
    ("memory", "caching", "eviction", "allocator", "throughput"),
    ("testing", "benchmark", "latency", "percentile", "harness"),
]


def get_rss_kb(pid: int) -> int:
    out = subprocess.check_output(
        ["ps", "-o", "rss=", "-p", str(pid)],
        text=True,
    ).strip()
    return int(out) if out else 0


def du_sh(path: str) -> str:
    if not os.path.exists(path):
        return "0"
    out = subprocess.check_output(["du", "-sh", path], text=True).strip()
    return out.split()[0] if out else "0"


def percentile(values: list[float], pct: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    idx = math.ceil((pct / 100.0) * len(ordered)) - 1
    idx = max(0, min(idx, len(ordered) - 1))
    return ordered[idx]


def parse_mcp_response(content_type: str, raw_body: bytes) -> dict:
    text = raw_body.decode("utf-8", errors="replace")
    if "text/event-stream" in content_type:
        last_obj = None
        for line in text.splitlines():
            line = line.strip()
            if line.startswith("data:"):
                payload = line[5:].strip()
                if payload and payload != "[DONE]":
                    last_obj = json.loads(payload)
        if last_obj is None:
            raise RuntimeError(f"Empty SSE response: {text[:200]}")
        return last_obj
    return json.loads(text)


class McpClient:
    def __init__(self, host: str, port: int, token: str) -> None:
        self.host = host
        self.port = port
        self.token = token
        self.session_id: str | None = None
        self._local = threading.local()
        self._req_id = 0
        self._id_lock = threading.Lock()

    def _next_id(self) -> int:
        with self._id_lock:
            self._req_id += 1
            return self._req_id

    def _conn(self) -> http.client.HTTPConnection:
        conn = getattr(self._local, "conn", None)
        if conn is None:
            conn = http.client.HTTPConnection(self.host, self.port, timeout=120)
            self._local.conn = conn
        return conn

    def _post(self, payload: dict, expect_response: bool = True) -> dict | None:
        body = json.dumps(payload).encode("utf-8")
        headers = {
            "Host": f"{self.host}:{self.port}",
            "Authorization": f"Bearer {self.token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        }
        if self.session_id:
            headers["Mcp-Session-Id"] = self.session_id

        for attempt in range(2):
            conn = self._conn()
            try:
                conn.request("POST", "/mcp", body=body, headers=headers)
                resp = conn.getresponse()
                resp_body = resp.read()
                break
            except (http.client.HTTPException, OSError):
                conn.close()
                self._local.conn = None
                if attempt == 1:
                    raise

        if resp.status not in (200, 202, 204):
            raise RuntimeError(
                f"HTTP {resp.status} from /mcp: {resp_body.decode('utf-8', errors='replace')[:300]}"
            )

        sid = resp.getheader("Mcp-Session-Id") or resp.getheader("mcp-session-id")
        if sid and not self.session_id:
            self.session_id = sid

        if not expect_response or not resp_body.strip():
            return None

        ctype = resp.getheader("Content-Type") or ""
        return parse_mcp_response(ctype, resp_body)

    def initialize(self) -> None:
        resp = self._post(
            {
                "jsonrpc": "2.0",
                "id": self._next_id(),
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "run_perf", "version": "1.0"},
                },
            },
            expect_response=True,
        )
        if resp and "error" in resp:
            raise RuntimeError(f"MCP initialize error: {resp['error']}")

        self._post(
            {
                "jsonrpc": "2.0",
                "method": "notifications/initialized",
            },
            expect_response=False,
        )

    def call_tool(self, name: str, arguments: dict) -> str:
        resp = self._post(
            {
                "jsonrpc": "2.0",
                "id": self._next_id(),
                "method": "tools/call",
                "params": {
                    "name": name,
                    "arguments": arguments,
                },
            },
            expect_response=True,
        )
        if not resp:
            raise RuntimeError(f"Empty response for tool {name}")
        if "error" in resp:
            raise RuntimeError(f"Tool {name} error: {resp['error']}")
        result = resp.get("result", {})
        if result.get("isError"):
            raise RuntimeError(f"Tool {name} returned isError: {result}")
        contents = result.get("content", [])
        return "\n".join(c.get("text", "") for c in contents if c.get("type") == "text")


def build_synthetic_note(idx: int) -> tuple[str, str, list[str]]:
    topic = TOPICS[idx % len(TOPICS)]
    title = f"Synthetic Note {idx:04d} on {topic[0]} and {topic[1]}"
    tags = [topic[0], topic[1], f"batch-{idx // 50}"]
    sections = []
    for s in range(1, 11):
        kw = topic[s % len(topic)]
        body = (
            f"Note {idx:04d} section {s:02d} examines {kw} behavior under sustained workload. "
            f"Design pattern {idx % 17} combines {topic[0]}, {topic[1]}, and {topic[2]} "
            f"for predictable latency and compact storage across {topic[3]} and {topic[4]} pipelines."
        )
        sections.append(f"## Section {s} ({kw})\n\n{body}")
    return title, "\n\n".join(sections), tags


def wait_for_tcp(host: str, port: int, proc: subprocess.Popen, timeout_s: float = 60.0) -> float:
    t0 = time.perf_counter()
    deadline = t0 + timeout_s
    while time.perf_counter() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"Server exited prematurely with code {proc.returncode}")
        try:
            with socket.create_connection((host, port), timeout=0.2):
                return (time.perf_counter() - t0) * 1000.0
        except OSError:
            time.sleep(0.02)
    raise TimeoutError(f"Server did not accept TCP on {host}:{port} within {timeout_s}s")


def main() -> int:
    if not os.path.isfile(BINARY_PATH):
        print(f"Missing release binary at {BINARY_PATH}", file=sys.stderr)
        return 1
    if not os.path.isdir(MODELS_SRC):
        print(f"Missing models directory at {MODELS_SRC}", file=sys.stderr)
        return 1

    temp_dir = tempfile.mkdtemp(prefix="sb_perf_")
    proc: subprocess.Popen | None = None

    try:
        # Prepare isolated temp data dir with symlinked models and temp token hash.
        os.chmod(temp_dir, 0o700)
        os.symlink(MODELS_SRC, os.path.join(temp_dir, "models"))

        token = secrets.token_hex(32)
        token_hash = hashlib.sha256(token.encode("utf-8")).hexdigest()
        token_path = os.path.join(temp_dir, "token.sha256")
        with open(token_path, "w", encoding="utf-8") as f:
            f.write(f"{token_hash}\n")
        os.chmod(token_path, 0o600)

        env = os.environ.copy()
        env["BIND_ADDR"] = BIND_ADDR
        env["ALLOWED_HOSTS"] = f"{BIND_ADDR},localhost:{BIND_PORT}"
        env["DATA_DIR"] = temp_dir

        t_launch = time.perf_counter()
        proc = subprocess.Popen(
            [BINARY_PATH, "serve"],
            cwd=REPO_ROOT,
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        _ = wait_for_tcp(BIND_HOST, BIND_PORT, proc, timeout_s=60.0)
        startup_ms = (time.perf_counter() - t_launch) * 1000.0

        idle_rss_kb = get_rss_kb(proc.pid)
        print(f"startup_ms={startup_ms:.1f}")
        print(f"idle_rss_mb={idle_rss_kb / 1024.0:.2f} ({idle_rss_kb} KiB)")

        client = McpClient(BIND_HOST, BIND_PORT, token)
        client.initialize()

        # Ingest 500 synthetic notes (~10 chunks each = ~5,000 chunks).
        t_ingest = time.perf_counter()
        for i in range(500):
            title, md, tags = build_synthetic_note(i)
            client.call_tool(
                "memory_save",
                {
                    "title": title,
                    "markdown": md,
                    "type": "note",
                    "tags": tags,
                },
            )
            if (i + 1) % 100 == 0:
                print(f"ingested={i + 1}/500 elapsed_s={time.perf_counter() - t_ingest:.2f}")
        ingest_s = time.perf_counter() - t_ingest
        print(f"ingest_total_s={ingest_s:.2f} notes_per_s={500.0 / ingest_s:.2f}")

        # 40 sequential searches.
        queries = [
            f"{TOPICS[i % len(TOPICS)][0]} {TOPICS[i % len(TOPICS)][2]} workload pattern {i % 17}"
            for i in range(40)
        ]
        seq_latencies_ms: list[float] = []
        total_chars = 0
        for q in queries:
            t0 = time.perf_counter()
            out = client.call_tool("memory_search", {"query": q, "limit": 5})
            seq_latencies_ms.append((time.perf_counter() - t0) * 1000.0)
            total_chars += len(out)

        p50_ms = percentile(seq_latencies_ms, 50.0)
        p95_ms = percentile(seq_latencies_ms, 95.0)
        avg_tokens = (total_chars / 4.0) / len(queries)
        print(
            f"seq_search_40 p50_ms={p50_ms:.2f} p95_ms={p95_ms:.2f} "
            f"avg_tokens_per_search={avg_tokens:.1f}"
        )

        # 10 parallel searches with RSS sampling during and right after load.
        parallel_queries = queries[:10]
        peak_rss_kb = get_rss_kb(proc.pid)
        stop_sampling = threading.Event()

        def sample_rss() -> None:
            nonlocal peak_rss_kb
            while not stop_sampling.is_set():
                try:
                    rss = get_rss_kb(proc.pid)
                    if rss > peak_rss_kb:
                        peak_rss_kb = rss
                except Exception:
                    pass
                time.sleep(0.02)

        def timed_search(q_str: str) -> float:
            t0 = time.perf_counter()
            client.call_tool("memory_search", {"query": q_str, "limit": 5})
            return (time.perf_counter() - t0) * 1000.0

        sampler = threading.Thread(target=sample_rss, daemon=True)
        sampler.start()
        t_par = time.perf_counter()
        par_latencies_ms: list[float] = []
        with ThreadPoolExecutor(max_workers=10) as pool:
            futs = [pool.submit(timed_search, pq) for pq in parallel_queries]
            for fut in as_completed(futs):
                par_latencies_ms.append(fut.result())
        par_wall_ms = (time.perf_counter() - t_par) * 1000.0
        stop_sampling.set()
        sampler.join(timeout=1.0)
        after_par_rss_kb = get_rss_kb(proc.pid)
        if after_par_rss_kb > peak_rss_kb:
            peak_rss_kb = after_par_rss_kb

        print(
            f"parallel_search_10 wall_ms={par_wall_ms:.2f} "
            f"peak_rss_mb={peak_rss_kb / 1024.0:.2f} ({peak_rss_kb} KiB) "
            f"after_rss_mb={after_par_rss_kb / 1024.0:.2f} ({after_par_rss_kb} KiB)"
        )

        # Disk sizes of temp memory.db (+ -wal/-shm) and ./data/models.
        db_files = ["memory.db", "memory.db-wal", "memory.db-shm"]
        total_db_bytes = 0
        for fname in db_files:
            fpath = os.path.join(temp_dir, fname)
            if os.path.exists(fpath):
                st = os.stat(fpath)
                total_db_bytes += st.st_size
                print(f"disk_{fname}_bytes={st.st_size} du={du_sh(fpath)}")
            else:
                print(f"disk_{fname}_bytes=0 du=0")
        print(f"disk_db_total_mb={total_db_bytes / (1024.0 * 1024.0):.2f}")
        print(f"disk_models_du={du_sh(MODELS_SRC)}")
        return 0
    finally:
        if proc is not None and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5)
        shutil.rmtree(temp_dir, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
