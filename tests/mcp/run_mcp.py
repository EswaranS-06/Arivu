#!/usr/bin/env python3
"""End-to-end test of a built Arivu, with the standard library only.

Usage: python3 -I tests/mcp/run_mcp.py PATH_TO_ARIVU [--numbers]

It starts the server on a free port of 127.0.0.1 with a temporary state folder,
and removes both when it ends.
"""
import json
import os
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

BIN = os.path.abspath(sys.argv[1])
NUMBERS = {}
# The server's limit of open connections (`MAX_CONNS` in app/server.blood).
MAX_CONNS = 1000
# Nothing with one of these marks may ever appear in the server's log.
TITLE_MARK, TEXT_MARK, QUERY_MARK = "TitleMark7q", "TextMark7q", "QueryMark7q"
TOOLS = ["memory_search", "memory_read", "memory_create", "memory_alter", "memory_update",
         "memory_append", "memory_link", "memory_merge", "memory_remove", "memory_undo"]


def check(condition, what):
    if not condition:
        raise AssertionError(what)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Arivu:
    def __init__(self, folder):
        self.folder = folder
        self.state = os.path.join(folder, "state")
        self.port = free_port()
        self.log_path = os.path.join(folder, "server.log")
        self.env = {"PATH": os.environ["PATH"], "ARIVU_STATE": self.state,
                    "ARIVU_BIND": "127.0.0.1:%d" % self.port}
        self.process = None
        self.keys = []

    def run(self, *args, env=None, text=None):
        return subprocess.run([BIN, *args], env=env or self.env, input=text, capture_output=True,
                              text=True, timeout=20, cwd=self.folder)

    def key(self, name, read_only=False):
        done = self.run("key", "add", name, *(["--read-only"] if read_only else []))
        check(done.returncode == 0, "key add failed: " + done.stderr)
        key = done.stdout.strip()
        check(len(key) == 49 and key.startswith("arivu_") and done.stdout.count("\n") == 1,
              "stdout must hold only the key")
        self.keys.append(key)
        return key

    def start(self):
        self.process = subprocess.Popen([BIN, "serve"], env=self.env, cwd=self.folder,
                                        stdout=subprocess.DEVNULL, stderr=open(self.log_path, "ab"))
        for _ in range(200):
            try:
                if self.request("GET", "/healthz")[0] == 200:
                    return
            except OSError:
                time.sleep(0.02)
        raise AssertionError("the server did not start: " + self.log())

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
            self.process.wait(timeout=10)

    def log(self):
        with open(self.log_path, encoding="utf-8", errors="replace") as f:
            return f.read()

    def alive(self):
        check(self.process.poll() is None, "the server stopped: " + self.log()[-2000:])
        check(self.request("GET", "/healthz")[0] == 200, "the health check failed")

    def connect(self):
        return socket.create_connection(("127.0.0.1", self.port), timeout=10)

    def raw(self, data, timeout=10):
        """Sends bytes and returns everything read until the reply is complete."""
        with self.connect() as s:
            s.settimeout(timeout)
            try:
                s.sendall(data)
            except OSError:
                pass  # refused early, the reply is still there to read
            return read_reply(s)

    def request(self, method, path, body=b"", headers=None):
        head = "%s %s HTTP/1.1\r\nHost: x\r\nConnection: close\r\n" % (method, path)
        for name, value in (headers or {}).items():
            head += "%s: %s\r\n" % (name, value)
        if body:
            head += "Content-Length: %d\r\n" % len(body)
        return parse(self.raw(head.encode() + b"\r\n" + body))

    def post(self, key, body, extra=None):
        headers = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
        if key is not None:
            headers["Authorization"] = "Bearer " + key
        headers.update(extra or {})
        return self.request("POST", "/mcp", body, headers)

    def rpc(self, key, method, params=None, session="s1"):
        message = {"jsonrpc": "2.0", "id": 1, "method": method}
        if params is not None:
            message["params"] = params
        status, _, body = self.post(key, json.dumps(message).encode(), {"Mcp-Session-Id": session})
        check(status == 200, "%s gave %d %s" % (method, status, body[:300]))
        return json.loads(body)

    def tool(self, key, name, arguments):
        """(is_error, Arivu's words, the other blocks)."""
        result = self.rpc(key, "tools/call", {"name": name, "arguments": arguments})["result"]
        texts = [block["text"] for block in result["content"]]
        return result.get("isError", False), texts[0], "\n".join(texts[1:])

    def ok(self, key, name, arguments):
        failed, said, data = self.tool(key, name, arguments)
        check(not failed, "%s failed: %s" % (name, said))
        return said, data


def read_reply(s):
    got = b""
    while True:
        head, sep, body = got.partition(b"\r\n\r\n")
        if sep:
            length = [l.split(b":")[1] for l in head.split(b"\r\n") if l.lower().startswith(b"content-length:")]
            if length and len(body) >= int(length[0]):
                return got
        try:
            more = s.recv(65536)
        except ConnectionResetError:
            return got
        if not more:
            return got
        got += more


def parse(reply):
    head, _, body = reply.partition(b"\r\n\r\n")
    lines = head.split(b"\r\n")
    check(lines[0].startswith(b"HTTP/1.1 "), "no HTTP reply: %r" % reply[:200])
    headers = {}
    for line in lines[1:]:
        name, _, value = line.partition(b":")
        if name.lower() != b"date":
            headers[name.decode().lower()] = value.strip().decode()
    return int(lines[0].split()[1]), headers, body


INIT = {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}


def test_protocol(a, full, small):
    for version in ["2025-06-18", "2025-11-25"]:
        reply = a.rpc(full, "initialize", dict(INIT, protocolVersion=version))["result"]
        check(reply["protocolVersion"] == version and "Start here" in reply["instructions"], "initialize")
    status, _, _ = a.post(full, b'{"jsonrpc":"2.0","method":"notifications/initialized"}',
                          {"Mcp-Session-Id": "s1"})
    check(status == 202, "notifications/initialized")
    modern = {"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                        "io.modelcontextprotocol/clientCapabilities": {}}}
    check("instructions" in a.rpc(full, "server/discover", modern)["result"], "server/discover")
    check(len(a.rpc(full, "tools/list", modern)["result"]["tools"]) == 10, "modern tools/list")

    status, _, body = a.post(full, b'{"jsonrpc":"2.0","id":1,"method":"tools/list"}', {"Mcp-Session-Id": "s1"})
    NUMBERS["tools/list reply, bytes (read and change)"] = len(body)
    check([t["name"] for t in json.loads(body)["result"]["tools"]] == TOOLS, "full tool list")
    status, _, body = a.post(small, b'{"jsonrpc":"2.0","id":1,"method":"tools/list"}', {"Mcp-Session-Id": "s1"})
    NUMBERS["tools/list reply, bytes (read only)"] = len(body)
    names = [t["name"] for t in json.loads(body)["result"]["tools"]]
    check(names == ["memory_search", "memory_read", "memory_link"], "read-only tool list")

    prompts = a.rpc(full, "prompts/list")["result"]["prompts"]
    check([p["title"] for p in prompts] == ["Save this chat", "Tidy pasted chats"], "prompts")
    for prompt in prompts:
        got = a.rpc(full, "prompts/get", {"name": prompt["name"]})["result"]
        check(got["messages"][0]["content"]["text"], "prompt text")
    check("error" in a.rpc(full, "tools/call", {"name": "memory_purge", "arguments": {}}), "unknown tool")


def test_tools(a, full, second, small):
    said, data = a.ok(full, "memory_create", {"title": "Alpha " + TITLE_MARK, "text": "one " + TEXT_MARK})
    one = int(said.split()[2].rstrip(","))
    said, _ = a.ok(full, "memory_create", {"title": "Beta", "text": "two [[Missing]]\n\n## Notes\nn"})
    two = int(said.split()[2].rstrip(","))
    check(TITLE_MARK in a.ok(full, "memory_search", {"query": "alpha"})[1], "search")
    a.ok(full, "memory_search", {"query": QUERY_MARK})
    check(TEXT_MARK in a.ok(small, "memory_read", {"ids": [one]})[1], "read")
    a.ok(full, "memory_alter", {"id": one, "version": 1, "old": "one", "new": "uno"})

    # Two AIs read version 2; the second to save is refused and shown the first's text.
    a.ok(full, "memory_update", {"id": one, "version": 2, "text": "first writer " + TEXT_MARK})
    failed, said, data = a.tool(second, "memory_update", {"id": one, "version": 2, "text": "second"})
    check(failed and "now version 3" in said and "first writer" in data, "conflict: " + said)

    a.ok(full, "memory_append", {"id": two, "text": "more", "section": "Notes"})
    a.ok(full, "memory_link", {"id": two, "action": "add", "title": "Alpha " + TITLE_MARK})
    check("links to" in a.ok(small, "memory_link", {"id": two, "action": "list"})[1], "links")
    a.ok(full, "memory_link", {"id": two, "action": "remove", "title": "Alpha " + TITLE_MARK, "version": 3})
    said, _ = a.ok(full, "memory_merge", {"id": one, "version": 3, "sources": [{"id": two, "version": 4}],
                                          "title": "Gamma " + TITLE_MARK, "text": "joined " + TEXT_MARK})
    a.ok(full, "memory_remove", {"id": one, "version": 4})
    listing = a.ok(full, "memory_undo", {})[1]
    change = int(listing.split()[1].rstrip(":"))
    check("Undid change %d" % change in a.ok(full, "memory_undo", {"change": change})[0], "undo")

    for name, arguments in [("memory_create", {"title": "x", "text": "y"}),
                            ("memory_remove", {"id": one, "version": 6}),
                            ("memory_link", {"id": one, "action": "add", "title": "z"})]:
        failed, said, _ = a.tool(small, name, arguments)
        check(failed and "read only" in said, "read-only call to " + name)
    failed, said, _ = a.tool(full, "memory_create", {"title": TITLE_MARK, "txt": TEXT_MARK})
    check(failed and '"txt"' in said, "misspelt argument")


def test_search(a, key):
    """The size limit of a search, and suggested links."""
    for i in range(12):
        a.ok(key, "memory_create", {"title": "Walrus %d" % i, "text": "walrus " + "tusk " * 60})
    said, data = a.ok(key, "memory_search", {"query": "walrus", "limit": 20, "max_chars": 500})
    check(len(data) <= 500 and "more match" in said, "max_chars was passed: %d %s" % (len(data), said))
    _, long = a.ok(key, "memory_search", {"query": "walrus", "limit": 1, "max_chars": 2000})
    _, plain = a.ok(key, "memory_search", {"query": "walrus", "limit": 1})
    check(len(plain) < 260 < len(long) <= 2000, "snippet sizes: %d %d" % (len(plain), len(long)))
    for bad in [10, 100000]:
        check(a.tool(key, "memory_search", {"query": "walrus", "max_chars": bad})[0], "accepted max_chars")
    said, _ = a.ok(key, "memory_create", {"title": "Ice floe", "text": "Where Walrus 3 rests."})
    one = int(said.split()[2].rstrip(","))
    said, data = a.ok(key, "memory_link", {"id": one, "action": "list"})
    check("no links." in said and "suggested, not linked:" in data and "Walrus 3 (names)" in data, said + data)


def test_similar():
    """With the model, if it is there: a near copy is saved, with a warning."""
    model = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "state", "model", "arivu-embed-v1.bin")
    if not os.path.isfile(model):
        print("SKIPPED: the similar-memory warning needs the model file")
        return
    folder = tempfile.mkdtemp(prefix="arivu-similar-")
    a = Arivu(folder)
    a.env["ARIVU_MODEL"] = os.path.abspath(model)
    try:
        key = a.key("Writer")
        a.start()
        text = "Descale the kettle every month with vinegar and rinse it twice."
        said, data = a.ok(key, "memory_create", {"title": "Kettle care", "text": text})
        check("Warning" not in said, said)
        said, data = a.ok(key, "memory_create", {"title": "Cleaning the kettle", "text": text})
        # The warning is Arivu's words; the title it names is data, in a block of its own.
        check("[id 1] Kettle care" in data and "very similar memory" in data and "Kettle" not in said, said + data)
        two = int(said.split()[2].rstrip(","))
        check(text in a.ok(key, "memory_read", {"ids": [two]})[1], "the text was changed")
        check("search is by words only" not in a.log(), a.log())
    finally:
        a.stop()
        shutil.rmtree(folder, ignore_errors=True)


def test_keys(a, full):
    listing = a.run("key", "list").stdout
    for key in a.keys:
        check(key not in listing and key[6:14] not in listing, "key material in key list")
    check(a.run("key", "add", "Writer").returncode == 1, "duplicate name accepted")
    check(a.run("key", "add", " ").returncode == 1, "empty name accepted")
    check(a.run("key", "add", "n" * 61).returncode == 1, "long name accepted")
    check(a.run("key", "off", "999").returncode == 1, "unknown id accepted")
    check(a.run("help").returncode == 0, "help")
    check(a.run("stdio", full).returncode == 2, "a key on the command line was accepted")

    doomed = a.key("Doomed")
    a.rpc(doomed, "tools/list")
    number = [l for l in a.run("key", "list").stdout.splitlines() if "  Doomed  " in l][0].split()[0]
    check("last used never" not in a.run("key", "list").stdout.splitlines()[-1], "last used not saved")
    check(a.run("key", "off", number).returncode == 0, "key off")
    body = b'{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
    refusals = [a.post(doomed, body), a.post(None, body), a.post("arivu_" + "A" * 43, body),
                a.request("POST", "/mcp?key=" + full, body, {"Content-Type": "application/json"}),
                a.post(None, b"not even json")]
    check(all(r[0] == 401 for r in refusals), "401: %s" % [r[0] for r in refusals])
    check(all(r == refusals[0] for r in refusals), "the 401s differ")
    check(refusals[0][1]["www-authenticate"] == "Bearer", "WWW-Authenticate")
    check(a.post(full, body, {"Origin": "http://127.0.0.1"})[0] == 403, "Origin accepted")


def head_of(key, length, extra=""):
    return ("POST /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer %s\r\nContent-Type: application/json\r\n"
            "Accept: application/json, text/event-stream\r\n%sContent-Length: %d\r\n\r\n"
            % (key, extra, length)).encode()


def test_limits(a, full, second):
    # Refused from the head alone: none of the body is ever sent.
    check(parse(a.raw(head_of("arivu_" + "B" * 43, 5_000_000)))[0] == 401, "401 before the body")
    check(parse(a.raw(head_of(second, 9_000_000)))[0] == 413, "oversized body")
    check(parse(a.raw(head_of(second, 10**18)))[0] in (400, 413), "absurd length")
    # 1 MB of control characters is 6 MB once escaped, and still fits.
    started = time.time()
    a.ok(second, "memory_create", {"title": "Big", "text": "\x01" * 1048576})
    NUMBERS["create 1 MB (6 MB on the wire), seconds"] = round(time.time() - started, 3)
    failed, said, _ = a.tool(second, "memory_create", {"title": "Bigger", "text": "a" * 1048577})
    check(failed and "limit" in said, "text over 1 MB")
    said, data = a.ok(second, "memory_search", {"query": "big"})
    big = int(data.split()[1].rstrip(","))
    said, data = a.ok(second, "memory_read", {"ids": [big]})
    check(len(data.encode()) < 110_000 and "from=" in data + said, "a long read was not capped")

    limited = a.key("Busy one")
    body = b'{"jsonrpc":"2.0","id":1,"method":"ping"}'
    statuses = [a.post(limited, body, {"Mcp-Session-Id": "s"}) for _ in range(330)]
    codes = [s[0] for s in statuses]
    check(codes[:300] == [200] * 300, "under the limit")
    refused = [s for s in statuses if s[0] == 429]
    check(refused and b"Too many calls" in refused[0][2] and "retry-after" in refused[0][1], "429")
    check(a.post(second, body, {"Mcp-Session-Id": "s"})[0] == 200, "the limit is per connection")
    test_stdio_refused(a, limited)


def quick(a, key):
    started = time.time()
    a.ok(key, "memory_search", {"limit": 1})
    taken = time.time() - started
    check(taken < 1.0, "another client waited %.1f s" % taken)


def open_stalled(a, key):
    """Connections that never finish: silent, half a head, half a body."""
    held = []
    for data in [b"", b"POST /mcp HTTP/1.1\r\nHost: x\r\nAuthor", head_of(key, 1000) + b'{"js']:
        for _ in range(20):
            s = a.connect()
            if data:
                s.sendall(data)
            held.append((s, data))
    # Asks for a long reply and never reads it.
    slow = socket.socket()
    slow.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
    slow.connect(("127.0.0.1", a.port))
    one = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                      "params": {"name": "memory_read", "arguments": {"titles": ["Big"]}}}).encode()
    slow.sendall((head_of(key, len(one), "Mcp-Session-Id: s\r\n") + one) * 40)
    held.append((slow, None))
    return held, time.time()


def check_stalled(a, held, since):
    closed_after = None
    for s, data in held:
        if not data or not data.endswith(b'{"js'):
            continue
        s.settimeout(max(0.1, since + 25 - time.time()))
        try:
            while s.recv(4096):
                pass
        except ConnectionResetError:
            pass
        except socket.timeout:
            raise AssertionError("a half-sent body was never dropped")
        closed_after = time.time() - since
        break
    NUMBERS["half-sent body dropped after, seconds"] = round(closed_after, 1)
    for s, _ in held:
        s.close()
    a.alive()


def test_hostile(a, key):
    nest = b'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"memory_search","arguments":{"query":'
    call = lambda args: (b'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"memory_create",'
                         b'"arguments":' + args + b'}}')
    bodies = [b"", b"{", b"null", b"[]", b"5", b'"x"', b"[" * 200_000, nest + b"[" * 100_000 + b"]" * 100_000 + b"}}}",
              nest + b"[" * 100 + b"]" * 100 + b"}}}", b"\x00\x00\x00", b"\xff\xfe{}", call(b'{"title":"a\\u0000b","text":"t"}'),
              call(b'{"title":"\\ud800","text":"t"}'), call(b'{"title":"s","text":"\\udc00"}'),
              call(b'{"title":"\xc3","text":"t"}'), call(b'{"title":1e999999,"text":-1}'),
              call(b'{"title":' + b"9" * 100_000 + b',"text":"t"}'), call(b"[1,2]"), call(b'"x"'), call(b"null"),
              call(b'{"title":{"a":1},"text":[]}'),
              b'{"jsonrpc":"2.0","id":' + b"9" * 400 + b',"method":"ping"}',
              b'{"jsonrpc":"2.0","id":{},"method":"ping"}', b'{"jsonrpc":"2.0","id":1,"method":5}',
              b'[{"jsonrpc":"2.0","id":1,"method":"ping"}]']
    for body in bodies:
        status, _, reply = a.post(key, body or b" ", {"Mcp-Session-Id": "s"})
        check(status < 500, "%d for %r" % (status, body[:80]))
        check(b'"Created' not in reply, "hostile input was saved: %r" % body[:80])
    for name, args in [("memory_read", {"ids": [10**30]}), ("memory_read", {"ids": [-(2**63)]}),
                       ("memory_read", {"ids": [1], "from": 2**62}), ("memory_search", {"limit": 2**63}),
                       ("memory_undo", {"change": 2**63 - 1}), ("memory_search", {"query": "a " * 100_000}),
                       ("memory_read", {"titles": ["x" * 100_000]}), ("memory_append", {"id": 2**62, "text": "x"})]:
        check(a.tool(key, name, args)[0], "accepted " + name)
    # NUL in a text is kept exactly, not cut short.
    said, _ = a.ok(key, "memory_create", {"title": "Nul", "text": "before\x00after"})
    number = int(said.split()[2].rstrip(","))
    check("before\x00after" in a.ok(key, "memory_read", {"ids": [number]})[1], "NUL was lost")
    for session in ["", " ", "x" * 300, "é", "a b"]:
        a.post(key, b'{"jsonrpc":"2.0","id":1,"method":"ping"}', {"Mcp-Session-Id": session})
    for data in [b"garbage\r\n\r\n", b"GET /healthz HTTP/9.9\r\n\r\n", b"\x16\x03\x01\x02\x00" * 10,
                 b"POST /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer " + b"a" * 100_000 + b"\r\n\r\n",
                 b"POST /mcp HTTP/1.1\r\n" + b"X: y\r\n" * 5000 + b"\r\n",
                 b"OPTIONS * HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
                 head_of(key, 0).replace(b"Content-Length: 0", b"Transfer-Encoding: chunked") + b"zz\r\n"]:
        a.raw(data, timeout=3)
        a.alive()


def add_memories(a, count):
    """Writes straight into the file with the system SQLite: making 5,000 over
    HTTP would take the rate limit many minutes."""
    db = sqlite3.connect(os.path.join(a.state, "arivu.db"), timeout=5)
    words = "meeting garden recipe invoice server backup travel doctor school music".split()
    now = time.time_ns()
    with db:
        for i in range(count):
            title = "Filler %d %s" % (i, words[i % 10])
            text = ("Notes about the %s and the %s, கூட்டம் நாளை. " % (words[i % 10], words[(i // 10) % 10])) * 8
            db.execute("INSERT INTO memory (title, fold, text, version, origin, created, updated)"
                       " VALUES (?, ?, ?, 1, 1, ?, ?)", (title, title.lower(), text, now - i * 1000, now - i * 1000))
    db.close()


def test_speed(a):
    key = a.key("Speed")
    taken = []
    for i in range(100):
        started = time.time()
        a.ok(key, "memory_create", {"title": "Speed %d" % i, "text": "x " * 340})
        taken.append(time.time() - started)
    NUMBERS["create over HTTP, median ms"] = round(sorted(taken)[50] * 1000, 2)
    add_memories(a, 4900)
    slowest = 0
    for query in ["garden", "MEETING Backup", "கூட்டம்", "filler 4321", "no-such-word-here", "",
                  "a e i o u n t s"]:
        best = 9
        for _ in range(3):
            started = time.time()
            a.ok(key, "memory_search", {"query": query, "limit": 20})
            best = min(best, time.time() - started)
        slowest = max(slowest, best)
    NUMBERS["search at 5,000 memories, slowest query ms"] = round(slowest * 1000, 1)
    check(slowest < 0.1, "search took %.0f ms" % (slowest * 1000))
    with open("/proc/%d/status" % a.process.pid) as f:
        for line in f:
            if line.startswith(("VmRSS", "VmHWM")):
                NUMBERS["server memory " + line.split()[0].rstrip(":") + ", MB"] = round(int(line.split()[1]) / 1024, 1)


def closed_within(s, seconds):
    """Whether the server ends this connection in time. Anything it sends first is dropped."""
    end = time.time() + seconds
    try:
        while True:
            s.settimeout(max(0.05, end - time.time()))
            if not s.recv(65536):
                return True
    except ConnectionResetError:
        return True
    except socket.timeout:
        return False


def memory_mb(a):
    with open("/proc/%d/status" % a.process.pid) as f:
        for line in f:
            if line.startswith("VmRSS"):
                return round(int(line.split()[1]) / 1024, 1)


def test_refusal_shape(a, full):
    """The JSON-RPC error shape: some AI apps show the message only then."""
    body = b'{"jsonrpc":"2.0","id":1,"method":"ping"}'
    bearer = {"Authorization": "Bearer " + full}
    for status, reply in [(401, a.post(None, body)), (403, a.post(full, body, {"Origin": "null"})),
                          (405, a.request("GET", "/mcp", headers=bearer))]:
        check(reply[0] == status and reply[1]["content-type"].startswith("application/json"), "refusal %d" % status)
        said = json.loads(reply[2])
        check(set(said) == {"jsonrpc", "id", "error"} and said["jsonrpc"] == "2.0" and said["id"] is None
              and said["error"]["code"] == -32001 and said["error"]["message"], "shape: %r" % reply[2])
    check(json.loads(a.post(None, body)[2])["error"]["message"]
          == "A valid key is needed: Authorization: Bearer KEY.", "401 words")


def test_one_request_each(a, key):
    """No connection stays after its answer, so none can be kept open for ever."""
    ping = b'{"jsonrpc":"2.0","id":1,"method":"ping"}'
    keyed = head_of(key, len(ping), "Mcp-Session-Id: s\r\n") + ping
    for status, data in [(200, b"GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n"),
                         (401, head_of("arivu_" + "D" * 43, 0)),
                         (403, head_of(key, 0, "Origin: null\r\n")),
                         (404, b"GET /nope HTTP/1.1\r\nHost: localhost\r\n\r\n"),
                         (405, b"GET /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer %s\r\n\r\n" % key.encode()),
                         (204, b"OPTIONS * HTTP/1.1\r\nHost: x\r\n\r\n"),
                         (200, keyed)]:
        with a.connect() as s:
            s.sendall(data)
            got = read_reply(s)
            check(got.startswith(b"HTTP/1.1 %d " % status), "%d: %r" % (status, got[:100]))
            check(b"\r\nconnection: close\r\n" in got.lower(), "%d did not say Connection: close" % status)
            check(closed_within(s, 4), "the connection stayed open after %d" % status)


def test_strangers(a, key):
    """Without a key, a connection that sends no whole request head is gone in about 15 s."""
    held = [a.connect() for _ in range(256)]
    started = time.time()
    quick(a, key)
    part = a.connect()
    part.sendall(b"POST /mcp HTTP/1.1\r\nHost: x\r\nAuthor")
    # A byte now and then does not buy more time.
    slow = a.connect()
    for byte in b"GET /healthz HTTP/1.1":
        slow.sendall(bytes([byte]))
        if closed_within(slow, 1):
            break
    check(time.time() - started < 17, "a trickled head lived on")
    held.append(slow)
    for s in [part, held[0], held[255]]:
        check(closed_within(s, max(0.1, started + 20 - time.time())), "a silent connection lived over 20 s")
    NUMBERS["silent and trickling connections all dropped by, seconds"] = round(time.time() - started, 1)
    for s in held + [part]:
        s.close()


def test_max_conns(a, key):
    NUMBERS["server memory before filling, MB"] = memory_mb(a)
    part = b"POST /mcp HTTP/1.1\r\nHost: x\r\nX: " + b"a" * 16000
    held = []
    try:
        started = time.time()
        for _ in range(MAX_CONNS):
            s = a.connect()
            s.sendall(part)
            held.append(s)
        filled = time.time() - started
        with a.connect() as extra:
            check(closed_within(extra, 1), "connection %d was kept" % (MAX_CONNS + 1))
        check(not closed_within(held[-1], 0.05), "connection %d was not kept" % MAX_CONNS)
        NUMBERS["server memory with %d half heads of 16 KB, MB" % MAX_CONNS] = memory_mb(a)
        NUMBERS["time to open them, seconds"] = round(filled, 2)
        for s in held:
            check(closed_within(s, max(0.05, started + filled + 20 - time.time())), "a full server stayed full")
    finally:
        for s in held:
            s.close()
    quick(a, key)


def test_keys_while_writing(a):
    """Key commands wait their turn while the server writes large memories."""
    writers = [a.key("Big writer %d" % i) for i in range(2)]
    doomed = a.key("Doomed while busy")
    number = [l for l in a.run("key", "list").stdout.splitlines() if "  Doomed while busy  " in l][0].split()[0]
    done = threading.Event()
    wrote, failures = [], []

    # Many links make each save hold the file for long.
    large = "".join("word [[Note %d]] " % (i % 50) for i in range(50_000))

    def write(key, n):
        try:
            said, _ = a.ok(key, "memory_create", {"title": "Large %d" % n, "text": "x"})
            one, version = int(said.split()[2].rstrip(",")), 1
            while not done.is_set() and version < 60:
                a.ok(key, "memory_update", {"id": one, "version": version, "text": str(version) + large})
                version += 1
                wrote.append(1)
        except Exception as error:  # reported by the main thread
            failures.append(str(error)[:300])

    threads = [threading.Thread(target=write, args=(key, n)) for n, key in enumerate(writers)]
    for thread in threads:
        thread.start()
    try:
        time.sleep(0.5)
        commands = [("key", "off", number)] + [("key", "add", "Busy add %d" % i) for i in range(10)] \
            + [("key", "list")] * 9
        for command in commands:
            got = a.run(*command)
            check(got.returncode == 0, "%s %s while writing: %s" % (command[0], command[1], got.stderr))
            if command[1] == "off":
                check(a.post(doomed, b'{"jsonrpc":"2.0","id":1,"method":"ping"}')[0] == 401, "off key accepted")
            if command[1] == "add":
                a.keys.append(got.stdout.strip())
        NUMBERS["large writes during 20 key commands"] = len(wrote)
    finally:
        done.set()
        for thread in threads:
            thread.join()
    check(not failures, "a writer failed: %s" % failures)


class Mute:
    """Takes a request whole, then hangs up without a word."""

    def __init__(self):
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen()
        self.url = "http://127.0.0.1:%d/mcp" % self.listener.getsockname()[1]
        self.bodies = []
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self):
        while True:
            try:
                s = self.listener.accept()[0]
            except OSError:
                return
            with s:
                got = read_reply(s)  # a request is framed as a reply is
                self.bodies.append(got.partition(b"\r\n\r\n")[2])


def stdio_replies(a, env, lines):
    done = a.run("stdio", env=env, text=lines)
    return done, [json.loads(l) for l in done.stdout.splitlines()]


def test_stdio_failures(a, env):
    call = json.dumps({"jsonrpc": "2.0", "id": 5, "method": "tools/call",
                       "params": {"name": "memory_create", "arguments": {"title": "t", "text": "x"}}}) + "\n"
    mute = Mute()
    done, replies = stdio_replies(a, dict(env, ARIVU_URL=mute.url), call)
    mute.listener.close()
    check(len(mute.bodies) == 1, "sent %d times" % len(mute.bodies))
    said = replies[0]["error"]["message"]
    check(replies[0]["id"] == 5 and "no reply" in said and "may have been saved" in said
          and "memory_undo" in said and "cannot reach" not in said + done.stderr, "no reply: " + said)

    hello = json.dumps({"jsonrpc": "2.0", "id": 8, "method": "initialize", "params": INIT}) + "\n"
    long = "a" * (9 * 1024 * 1024)
    lines = ('{"jsonrpc":"2.0","id":"big","method":"tools/call","params":{"id":3,"text":"%s"}}\n' % long
             + '{"jsonrpc":"2.0","method":"tools/call","params":{"id":3,"text":"%s"},"id":9}\n' % long
             + hello)
    done, replies = stdio_replies(a, env, lines)
    check([r["id"] for r in replies] == ["big", None, 8], "over 8 MB: %s" % done.stdout[:300])
    check(all("8 MB" in r["error"]["message"] for r in replies[:2]) and "result" in replies[2], "over 8 MB words")

    padded = dict(env, ARIVU_KEY=" \t%s\r\n " % env["ARIVU_KEY"])
    done, replies = stdio_replies(a, padded, hello)
    check(done.returncode == 0 and "result" in replies[0], "white space around ARIVU_KEY: " + done.stderr)


def test_stdio_refused(a, key):
    """A refusal reaches the request that waits, with the server's own words."""
    env = dict(a.env, ARIVU_URL="http://127.0.0.1:%d/mcp" % a.port, ARIVU_KEY=key)
    lines = "".join('{"jsonrpc":"2.0","id":%d,"method":"ping"}\n' % i for i in range(40))
    done, replies = stdio_replies(a, env, lines + '{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
    check([r["id"] for r in replies] == list(range(40)), "ids after 429: %s" % done.stdout[-300:])
    refused = [r for r in replies if "error" in r]
    check(refused and all("Too many calls" in r["error"]["message"] for r in refused), "429 words over stdio")


def test_restart(a, key):
    first = a.rpc(key, "initialize", INIT)
    status, headers, _ = a.post(key, json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                                                 "params": INIT}).encode())
    session = headers["mcp-session-id"]
    a.stop()
    check(a.process.returncode == 0 and "arivu stopped" in a.log(), "clean stop")
    a.start()
    check(a.rpc(key, "tools/list", session=session)["result"]["tools"], "the old session after a restart")
    check("result" in first, "initialize")


def test_stdio(a, key, small):
    url = "http://127.0.0.1:%d/mcp" % a.port
    empty = os.path.join(a.folder, "stdio-state")
    env = dict(a.env, ARIVU_URL=url, ARIVU_KEY=key, ARIVU_STATE=empty)
    messages = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": INIT},
                {"jsonrpc": "2.0", "method": "notifications/initialized"},
                {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
                {"jsonrpc": "2.0", "id": "three", "method": "tools/call",
                 "params": {"name": "memory_search", "arguments": {"query": "garden"}}}]
    lines = "".join(json.dumps(m) + "\r\n" for m in messages) + "not json\n"
    done = a.run("stdio", env=env, text=lines)
    replies = [json.loads(l) for l in done.stdout.splitlines()]
    check(done.returncode == 0 and done.stderr == "", "stdio: " + done.stderr)
    check([r.get("id") for r in replies] == [1, 2, "three", None], "stdio replies: %s" % done.stdout[:300])
    check(len(replies[1]["result"]["tools"]) == 10 and replies[3]["error"]["code"] == -32700, "stdio content")
    check(not os.path.exists(empty), "stdio opened the memory file")

    done = a.run("stdio", env=dict(env, ARIVU_KEY="arivu_" + "C" * 43), text=lines)
    check(done.returncode == 1 and "refused the key" in done.stderr, "stdio wrong key: " + done.stderr)
    check(all(json.loads(l)["error"] for l in done.stdout.splitlines()), "stdio wrong key stdout")
    down = dict(env, ARIVU_URL="http://127.0.0.1:%d/mcp" % free_port())
    done = a.run("stdio", env=down, text=lines)
    check("cannot reach" in done.stderr and key not in done.stderr, "stdio server down: " + done.stderr)
    check([json.loads(l)["id"] for l in done.stdout.splitlines()] == [1, 2, "three"], "stdio down replies")
    missing = {k: v for k, v in env.items() if k != "ARIVU_KEY"}
    done = a.run("stdio", env=missing, text=lines)
    check(done.returncode == 2 and done.stdout == "" and "ARIVU_KEY" in done.stderr, "stdio without a key")
    test_stdio_failures(a, env)


def test_privacy(a):
    log = a.log()
    for secret in [TITLE_MARK, TEXT_MARK, QUERY_MARK, "Bearer", "arivu_", "Doomed", "Writer"]:
        check(secret not in log, "%r is in the log" % secret)
    stored = b""
    for name in os.listdir(a.state):
        with open(os.path.join(a.state, name), "rb") as f:
            stored += f.read()
    for key in a.keys:
        check(key.encode() not in stored and key[6:].encode() not in stored, "a key is stored")


def test_start_errors(a):
    done = a.run("serve")
    check(done.returncode == 1 and done.stderr.count("\n") == 1, "port in use: " + done.stderr)
    os.chmod(os.path.join(a.state, "arivu.db"), 0o644)
    done = a.run("key", "list")
    os.chmod(os.path.join(a.state, "arivu.db"), 0o600)
    check(done.returncode == 1 and done.stderr.count("\n") == 1 and "not_private" in done.stderr,
          "file others can read: " + done.stderr)


def main():
    started = time.time()
    folder = tempfile.mkdtemp(prefix="arivu-e2e-")
    a = Arivu(folder)
    try:
        full = a.key("Writer")
        second = a.key("Other writer")
        small = a.key("Reader", read_only=True)
        a.start()
        test_protocol(a, full, small)
        test_tools(a, full, second, small)
        test_keys(a, full)
        test_search(a, full)
        test_similar()
        test_refusal_shape(a, full)
        test_one_request_each(a, full)
        test_strangers(a, full)
        test_max_conns(a, full)
        test_limits(a, full, second)
        held, since = open_stalled(a, second)
        for _ in range(5):
            quick(a, full)
        test_hostile(a, a.key("Hostile"))
        quick(a, full)
        test_speed(a)
        check_stalled(a, held, since)
        restarted = a.key("After")
        test_restart(a, restarted)
        test_stdio(a, restarted, small)
        test_keys_while_writing(a)
        test_start_errors(a)
        a.alive()
        a.stop()
        test_privacy(a)
    finally:
        a.stop()
        shutil.rmtree(folder, ignore_errors=True)
    NUMBERS["whole test, seconds"] = round(time.time() - started, 1)
    if "--numbers" in sys.argv:
        for name, value in NUMBERS.items():
            print("  %s: %s" % (name, value))
    print("ok: end-to-end MCP test")


if __name__ == "__main__":
    main()
