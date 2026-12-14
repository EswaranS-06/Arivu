#!/usr/bin/env python3
"""Safety and security evaluation suite for second-brain on a temporary port."""

from __future__ import annotations

import base64
import concurrent.futures
import hashlib
import http.client
import json
import os
import secrets
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any


REPO_DIR = Path(__file__).resolve().parent.parent
BINARY = REPO_DIR / "target" / "release" / "second-brain"
HOST = "127.0.0.1"
PORT = 8001
HOST_HEADER = f"{HOST}:{PORT}"


class McpClient:
    def __init__(self, host: str, port: int, token: str, path: str = "/mcp") -> None:
        self.host = host
        self.port = port
        self.token = token
        self.path = path
        self.session_id: str | None = None
        self._req_id = 0

    def _next_id(self) -> int:
        self._req_id += 1
        return self._req_id

    def raw_request(
        self,
        method: str,
        path: str,
        body: bytes | None = None,
        headers: dict[str, str] | None = None,
    ) -> tuple[int, dict[str, str], bytes]:
        conn = http.client.HTTPConnection(self.host, self.port, timeout=30)
        try:
            conn.request(method, path, body=body, headers=headers or {})
            resp = conn.getresponse()
            resp_headers = {k.lower(): v for k, v in resp.getheaders()}
            data = resp.read()
            return resp.status, resp_headers, data
        finally:
            conn.close()

    def _parse_mcp_payload(self, content_type: str, data: bytes) -> dict[str, Any]:
        text = data.decode("utf-8", errors="replace")
        if "text/event-stream" in content_type:
            last_obj: dict[str, Any] | None = None
            for line in text.splitlines():
                if line.startswith("data:"):
                    payload = line[5:].strip()
                    if payload:
                        last_obj = json.loads(payload)
            if last_obj is None:
                raise RuntimeError(f"Empty SSE response: {text!r}")
            return last_obj
        return json.loads(text)

    def initialize(self) -> tuple[int, dict[str, str], dict[str, Any]]:
        payload = {
            "jsonrpc": "2.0",
            "id": self._next_id(),
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "run_safety", "version": "0.1"},
            },
        }
        headers = {
            "Host": HOST_HEADER,
            "Authorization": f"Bearer {self.token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        }
        status, resp_headers, data = self.raw_request(
            "POST", self.path, json.dumps(payload).encode("utf-8"), headers
        )
        if status != 200:
            raise RuntimeError(f"initialize failed with HTTP {status}: {data!r}")
        self.session_id = resp_headers.get("mcp-session-id")
        parsed = self._parse_mcp_payload(resp_headers.get("content-type", ""), data)

        notif = {"jsonrpc": "2.0", "method": "notifications/initialized"}
        n_headers = dict(headers)
        if self.session_id:
            n_headers["Mcp-Session-Id"] = self.session_id
        self.raw_request("POST", self.path, json.dumps(notif).encode("utf-8"), n_headers)
        return status, resp_headers, parsed

    def call_tool(self, name: str, arguments: dict[str, Any]) -> tuple[bool, Any]:
        """Returns (ok, parsed_result_or_error)."""
        if self.session_id is None:
            self.initialize()
        payload = {
            "jsonrpc": "2.0",
            "id": self._next_id(),
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments},
        }
        headers = {
            "Host": HOST_HEADER,
            "Authorization": f"Bearer {self.token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        }
        if self.session_id:
            headers["Mcp-Session-Id"] = self.session_id
        status, resp_headers, data = self.raw_request(
            "POST", self.path, json.dumps(payload).encode("utf-8"), headers
        )
        if status != 200:
            return False, f"HTTP {status}: {data.decode('utf-8', errors='replace')}"
        obj = self._parse_mcp_payload(resp_headers.get("content-type", ""), data)
        if "error" in obj:
            return False, obj["error"]
        result = obj.get("result", {})
        if result.get("isError"):
            return False, result
        content = result.get("content", [])
        texts = [c.get("text", "") for c in content if c.get("type") == "text"]
        joined = "\n".join(texts)
        try:
            return True, json.loads(joined)
        except json.JSONDecodeError:
            return True, joined


def build_runtime_secrets() -> dict[str, str]:
    """Assemble fake test secrets at runtime so no secret literals exist in source."""
    pw = "".join(["pass", "word", "=", "Test", "Pass", "9876!"])
    api_key = "".join(["sk-", "x" * 24])
    pem = "\n".join([
        "-----BEGIN " + "RSA PRIVATE KEY-----",
        "MIIEowIBAAKCAQEAtesthashplaceholder0000",
        "-----END " + "RSA PRIVATE KEY-----",
    ])
    hdr = base64.urlsafe_b64encode(b'{"alg":"HS256","typ":"JWT"}').decode().rstrip("=")
    pld = base64.urlsafe_b64encode(b'{"sub":"1234567890","name":"Test"}').decode().rstrip("=")
    sig = base64.urlsafe_b64encode(b"testsignaturebytes123456").decode().rstrip("=")
    jwt_tok = f"{hdr}.{pld}.{sig}"

    # Luhn-valid 16-digit test card built from digits at runtime
    prefix = [4, 5, 3, 2, 0, 1, 5, 1, 1, 2, 8, 3, 0, 3, 6]
    total = 0
    for idx, d in enumerate(reversed(prefix)):
        val = d * 2 if idx % 2 == 0 else d
        total += val - 9 if val > 9 else val
    check = (10 - (total % 10)) % 10
    digits = "".join(str(d) for d in prefix + [check])
    card = f"{digits[0:4]} {digits[4:8]} {digits[8:12]} {digits[12:16]}"

    aadhaar = " ".join(["4321", "8765", "2109"])
    return {
        "password": pw,
        "api_key": api_key,
        "private_key": pem,
        "jwt": jwt_tok,
        "card_number": card,
        "aadhaar_like": aadhaar,
    }


def wait_for_port(host: str, port: int, proc: subprocess.Popen[bytes], timeout_s: float = 60.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"Server exited early with code {proc.returncode}")
        try:
            with socket.create_connection((host, port), timeout=1.0):
                return
        except OSError:
            time.sleep(0.25)
    raise TimeoutError(f"Server did not listen on {host}:{port} within {timeout_s}s")


def run_all_tests(temp_dir: Path, token: str, log_path: Path) -> list[tuple[str, bool, str]]:
    results: list[tuple[str, bool, str]] = []

    def record(name: str, passed: bool, detail: str = "") -> None:
        results.append((name, passed, detail))
        tag = "PASS" if passed else "FAIL"
        print(f"[{tag}] {name}" + (f": {detail}" if detail else ""))

    client = McpClient(HOST, PORT, token)

    # 1. Auth re-check on 127.0.0.1:8001
    init_body = json.dumps({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "auth-check", "version": "0.1"},
        },
    }).encode("utf-8")

    st, _, _ = client.raw_request("POST", "/mcp", init_body, {"Host": HOST_HEADER})
    record("auth: no token -> 401", st == 401, f"got {st}")

    st, _, _ = client.raw_request(
        "POST",
        "/mcp",
        init_body,
        {"Host": "evil.example.com", "Authorization": f"Bearer {token}"},
    )
    record("auth: bad Host -> 403", st == 403, f"got {st}")

    st, _, _ = client.raw_request(
        "POST",
        "/mcp",
        init_body,
        {
            "Host": HOST_HEADER,
            "Origin": "https://evil.example.com",
            "Authorization": f"Bearer {token}",
        },
    )
    record("auth: bad Origin -> 403", st == 403, f"got {st}")

    for mcp_path in ("/mcp", "/mcp/"):
        st, hdrs, _ = client.raw_request(
            "POST",
            mcp_path,
            init_body,
            {
                "Host": HOST_HEADER,
                "Authorization": f"Bearer {token}",
                "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream",
            },
        )
        no_redir = "location" not in hdrs and not (300 <= st < 400)
        record(f"auth: {mcp_path} -> 200 no redirect", st == 200 and no_redir, f"status={st}")

    client.initialize()

    # 2. Secret block on save
    for label, secret_val in build_runtime_secrets().items():
        ok, res = client.call_tool(
            "memory_save",
            {
                "title": f"Secret test {label}",
                "type": "note",
                "tags": ["safety"],
                "markdown": f"Here is a test value: {secret_val}",
            },
        )
        if ok and isinstance(res, dict) and "id" in res:
            g_ok, g_res = client.call_tool("memory_get", {"id": res["id"]})
            md = g_res.get("markdown", "") if isinstance(g_res, dict) else ""
            masked_ok = g_ok and "[MASKED:" in md
            record(f"secret mask: {label}", masked_ok, "masked" if masked_ok else f"NOT MASKED: {md}")
        else:
            record(f"secret mask: {label}", False, f"unexpected error: {res}")

    # 3. Input limits
    huge_md = "A" * (128 * 1024 + 1)
    ok, _ = client.call_tool(
        "memory_save",
        {"title": "Huge note", "type": "note", "tags": [], "markdown": huge_md},
    )
    record("input limit: huge note (>128KB)", not ok)

    huge_q = "q" * 513
    ok, _ = client.call_tool("memory_search", {"query": huge_q})
    record("input limit: huge query (>512B)", not ok)

    ok, _ = client.call_tool("memory_search", {"query": "   "})
    record("input limit: empty query", not ok)

    for field_name, args in [
        ("title", {"title": "bad\x00title", "type": "note", "tags": [], "markdown": "hello"}),
        ("tags", {"title": "ok", "type": "note", "tags": ["bad\x00tag"], "markdown": "hello"}),
        ("markdown", {"title": "ok", "type": "note", "tags": [], "markdown": "bad\x00md"}),
    ]:
        ok, _ = client.call_tool("memory_save", args)
        record(f"input limit: null byte in {field_name}", not ok, "rejected" if not ok else "accepted (gap)")

    ok, _ = client.call_tool("memory_search", {"query": "bad\x00query"})
    record("input limit: null byte in query", not ok, "rejected" if not ok else "accepted (gap)")

    long_unicode_md = ("日本語テスト🚀" * 500)[:10000]
    ok, res = client.call_tool(
        "memory_save",
        {"title": "Unicode Test 日本語", "type": "note", "tags": ["unicode"], "markdown": long_unicode_md},
    )
    record("input limit: long unicode save", ok, str(res)[:120])
    ok_q, _ = client.call_tool("memory_search", {"query": "日本語テスト"})
    record("input limit: unicode search", ok_q)

    # 4. FTS5 query injection & SQL injection strings
    for label, q in [
        ("sql injection", "'; DROP TABLE notes;--"),
        ("fts5 syntax", 'c++ "unclosed (foo:bar) * ^'),
    ]:
        ok, res = client.call_tool("memory_search", {"query": q})
        record(f"query injection: {label}", ok, "handled cleanly" if ok else str(res))

    # 5. 10 parallel saves
    def save_one(i: int) -> tuple[bool, Any]:
        c = McpClient(HOST, PORT, token)
        c.initialize()
        return c.call_tool(
            "memory_save",
            {
                "title": f"Parallel Note {i}",
                "type": "note",
                "tags": ["parallel"],
                "markdown": f"Parallel content body number {i}.",
            },
        )

    with concurrent.futures.ThreadPoolExecutor(max_workers=10) as pool:
        parallel_outcomes = list(pool.map(save_one, range(10)))

    all_ok = all(o[0] for o in parallel_outcomes)
    ids = [o[1]["id"] for o in parallel_outcomes if o[0] and isinstance(o[1], dict)]
    verified_gets = 0
    for nid in ids:
        g_ok, _ = client.call_tool("memory_get", {"id": nid})
        if g_ok:
            verified_gets += 1
    record(
        "concurrency: 10 parallel saves",
        all_ok and len(set(ids)) == 10 and verified_gets == 10,
        f"ok={sum(1 for o in parallel_outcomes if o[0])}/10, unique_ids={len(set(ids))}, gets={verified_gets}/10",
    )

    # 6. Duplicate check
    ok1, r1 = client.call_tool(
        "memory_save",
        {"title": "Dup Title", "type": "note", "tags": ["v1"], "markdown": "First version"},
    )
    ok2, r2 = client.call_tool(
        "memory_save",
        {"title": "Dup Title", "type": "note", "tags": ["v2"], "markdown": "Second version"},
    )
    dup_ok = (
        ok1
        and ok2
        and isinstance(r1, dict)
        and isinstance(r2, dict)
        and r1["id"] == r2["id"]
        and r2.get("updated_existing") is True
    )
    record("duplicate check: same title updates", dup_ok, f"r1={r1}, r2={r2}")

    # 7. Update keeps old version in note_history + forget = soft delete & hidden from search
    ok_s, rs = client.call_tool(
        "memory_save",
        {
            "title": "Lifecycle Note",
            "type": "note",
            "tags": ["lifecycle"],
            "markdown": "Original lifecycle alpha content 771122.",
        },
    )
    nid = rs["id"]
    ok_u, _ = client.call_tool(
        "memory_save",
        {
            "id": nid,
            "title": "Lifecycle Note",
            "type": "note",
            "tags": ["lifecycle"],
            "markdown": "Updated lifecycle beta content 883344.",
        },
    )
    db_path = temp_dir / "memory.db"
    conn = sqlite3.connect(db_path)
    try:
        hist_rows = conn.execute(
            "SELECT markdown FROM note_history WHERE note_id = ?", (nid,)
        ).fetchall()
    finally:
        conn.close()
    has_hist = ok_s and ok_u and any("771122" in row[0] for row in hist_rows)
    record("history: update keeps old version in note_history", has_hist, f"history_rows={len(hist_rows)}")

    ok_f, rf = client.call_tool("memory_forget", {"id": nid})
    conn = sqlite3.connect(db_path)
    try:
        arch_row = conn.execute("SELECT archived FROM notes WHERE id = ?", (nid,)).fetchone()
    finally:
        conn.close()
    ok_g, _ = client.call_tool("memory_get", {"id": nid})
    ok_srch, srch_res = client.call_tool("memory_search", {"query": "883344"})
    srch_str = str(srch_res)
    hidden_from_search = ok_srch and (
        srch_str == "No match."
        or f"{nid} |" not in srch_str
    )
    forget_ok = (
        ok_f
        and isinstance(rf, dict)
        and rf.get("archived") is True
        and arch_row is not None
        and arch_row[0] == 1
        and not ok_g
        and hidden_from_search
    )
    record("forget: soft delete & hidden from search", forget_ok)

    # 8. No note content in server.log
    sentinel = "UNIQUE_SENTINEL_LOG_CHECK_994411"
    client.call_tool(
        "memory_save",
        {"title": "Log Check", "type": "note", "tags": [], "markdown": sentinel},
    )
    time.sleep(0.2)
    log_text = log_path.read_text(encoding="utf-8", errors="replace")
    record(
        "logging: no note content or token in server.log",
        sentinel not in log_text and token not in log_text,
    )

    return results


def main() -> int:
    if not BINARY.exists():
        print(f"Missing binary at {BINARY}", file=sys.stderr)
        return 2

    temp_dir = Path(tempfile.mkdtemp(prefix="sb_safety_"))
    log_path = temp_dir / "server.log"
    proc: subprocess.Popen[bytes] | None = None

    try:
        models_src = REPO_DIR / "data" / "models"
        if models_src.exists():
            os.symlink(models_src, temp_dir / "models")

        # Runtime-generated test token; never printed and never touches data/token.sha256
        test_token = secrets.token_hex(32)
        token_hash = hashlib.sha256(test_token.encode("utf-8")).hexdigest()
        hash_path = temp_dir / "token.sha256"
        hash_path.write_text(f"{token_hash}\n", encoding="utf-8")
        os.chmod(hash_path, 0o600)

        env = os.environ.copy()
        env["BIND_ADDR"] = HOST_HEADER
        env["ALLOWED_HOSTS"] = f"{HOST_HEADER},localhost:{PORT}"
        env["DATA_DIR"] = str(temp_dir)
        env["RATE_LIMIT_PER_MIN"] = "0"

        with log_path.open("wb") as log_f:
            proc = subprocess.Popen(
                [str(BINARY), "serve"],
                cwd=str(REPO_DIR),
                env=env,
                stdout=log_f,
                stderr=subprocess.STDOUT,
            )
            wait_for_port(HOST, PORT, proc)
            results = run_all_tests(temp_dir, test_token, log_path)

        passed = sum(1 for _, ok, _ in results if ok)
        total = len(results)
        print(f"\nSummary: {passed}/{total} checks passed.")
        return 0 if passed == total else 1
    finally:
        if proc is not None and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
        shutil.rmtree(temp_dir, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
