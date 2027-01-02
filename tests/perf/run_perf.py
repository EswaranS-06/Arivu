#!/usr/bin/env python3
"""Measures the targets of docs/PLAN.md section 12 with 5,000 made-up memories.

python3 -I tests/perf/run_perf.py BINARY [--large]

`--large` makes memories of about 3 KB instead of sample-sized ones. Needs the
model file (ARIVU_MODEL or state/model/arivu-embed-v1.bin), which is only read.
Standard library only; everything happens in a temporary folder and on a random
port. It prints numbers and MET or MISSED, and takes a few minutes.
"""
import http.client, json, os, random, re, shutil, socket, sqlite3, subprocess, sys, tempfile, time, urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SITE = os.path.join(ROOT, "web", "site")
PASSWORD = "correct horse battery"  # FAKE, made up for tests
COUNT = 5000
binary = os.path.abspath(sys.argv[1])
large = "--large" in sys.argv[2:]
model = os.path.abspath(os.environ.get("ARIVU_MODEL") or os.path.join(ROOT, "state", "model", "arivu-embed-v1.bin"))
assert os.path.isfile(model), "no model file at " + model
root = tempfile.mkdtemp(prefix="arivu-perf-")
state = os.path.join(root, "state")
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
env = dict(os.environ, ARIVU_STATE=state, ARIVU_BIND="127.0.0.1:%d" % port, ARIVU_SITE=SITE, ARIVU_MODEL=model)
for name in ("ARIVU_PUBLIC_URL", "ARIVU_HOST", "ARIVU_HTTPS"):
    env.pop(name, None)
server, cookie = None, ""


def lines(name):
    with open(os.path.join(ROOT, "tests", "samples", name), encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


def made_up(count):
    """Memories built from the sentences of the samples, with unique titles."""
    memories = lines("memories.jsonl")
    sentences = [s.strip() + "." for m in memories for s in m["body"].split(".") if len(s.strip()) > 20]
    r, out = random.Random(7), []
    for i in range(count):
        title = "%s %d" % (memories[i % len(memories)]["title"], i)
        text = " ".join(r.choice(sentences) for _ in range(r.randint(3, 9)))
        if large:
            text = "\n\n".join(" ".join(r.choice(sentences) for _ in range(9)) for _ in range(5))[:3000]
        if i:
            text += " See [[%s]]." % out[r.randrange(i)][0]
        out.append((title, text))
    return out


def request(method, path, body=None, headers=None):
    """(status, headers, body as sent)."""
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    c.request(method, path, body, headers or {})
    r = c.getresponse()
    answer, got = r.read(), r.getheaders()
    c.close()
    return r.status, got, answer


def send(method, path, body=None):
    headers = {"Cookie": cookie}
    if method != "GET":
        headers.update({"X-Arivu": "1", "Content-Type": "application/json"})
    status, got, answer = request(method, path, None if body is None else json.dumps(body).encode(), headers)
    assert status == 200, (method, path, status, answer[:300])
    return json.loads(answer), got


def sign_in():
    global cookie
    _, got = send("POST", "/api/login", {"password": PASSWORD})
    cookie = "; ".join(v.split(";")[0] for k, v in got if k.lower() == "set-cookie")


def cli(*args, text=None):
    done = subprocess.run([binary, *args], env=env, input=text, capture_output=True, text=True, timeout=60)
    assert done.returncode == 0, done.stderr
    return done.stdout.strip()


def start():
    """Seconds from starting the program until /healthz answers."""
    global server
    started = time.perf_counter()
    server = subprocess.Popen([binary, "serve"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    while time.perf_counter() - started < 120:
        assert server.poll() is None, "the server stopped while starting"
        try:
            if request("GET", "/healthz")[0] == 200:
                return time.perf_counter() - started
        except OSError:
            time.sleep(0.002)
    raise AssertionError("the server did not start")


def stop():
    server.terminate()
    server.wait(20)


def forget_cache():
    """Asks Linux to drop these files from its cache, so that they come from the disk."""
    os.sync()
    paths = [binary, model] + [os.path.join(state, n) for n in os.listdir(state) if n.startswith("arivu.db")]
    paths += [os.path.join(d, n) for d, _, names in os.walk(SITE) for n in names]
    for path in paths:
        fd = os.open(path, os.O_RDONLY)
        os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
        os.close(fd)


def memory(field):
    with open("/proc/%d/status" % server.pid) as f:
        for line in f:
            if line.startswith(field):
                return int(line.split()[1]) / 1024


def timed(call):
    started = time.perf_counter()
    call()
    return (time.perf_counter() - started) * 1000


def spread(name, taken):
    ordered = sorted(taken)
    print("%-42s %4d calls: median %.0f ms, 95%% %.0f ms, worst %.0f ms, %d over 50 ms" % (
        name, len(ordered), ordered[len(ordered) // 2], ordered[len(ordered) * 95 // 100], ordered[-1],
        sum(t >= 50 for t in ordered)))
    return ordered[-1]


def verdict(name, value, goal, unit):
    print("TARGET %-38s %s (goal under %s %s): %s" % (name, value[0], goal, unit, "MET" if value[1] < goal else "MISSED"))


def closure(entry):
    """A page script and everything it imports at once."""
    found, todo = [], [entry]
    while todo:
        path = todo.pop()
        if path in found:
            continue
        found.append(path)
        with open(SITE + path, encoding="utf-8") as f:
            for name in re.findall(r"^import\s[^;]*?from\s+'([^']+)'", f.read(), re.M):
                todo.append(os.path.normpath(os.path.join(os.path.dirname(path), name)))
    return found


def first_load():
    """Bytes of bodies and headers for a browser that has nothing yet."""
    shell = ["/", "/style.css", "/tools.css", "/pages.css", "/font.woff2", "/icons.svg"] + closure("/app.js")
    newest = send("GET", "/api/memories?offset=0&limit=1")[0]["items"][0]["id"]
    screens = {
        "sign-in screen": shell + closure("/pages/signin.js") + ["/api/session"],
        "first memory, signed in": shell + closure("/pages/memory.js") + closure("/markdown.js")
        + closure("/minimap.js") + ["/api/session", "/api/memories?offset=0&limit=1",
                                    "/api/memories?offset=0&limit=50", "/api/trash?offset=0", "/api/connections",
                                    "/api/memories/%d" % newest, "/api/memories/%d/related" % newest],
    }
    worst = 0
    for name, paths in screens.items():
        total = files = 0
        for path in dict.fromkeys(paths):
            status, got, body = request("GET", path, headers={"Accept-Encoding": "gzip", "Cookie": cookie})
            assert status == 200, (path, status)
            size = len(body) + sum(len(k) + len(v) + 4 for k, v in got) + 17
            total += size
            files += 0 if path.startswith("/api/") else size
        print("first load, %-26s %.1f KB (%.1f KB site files, %d requests)" % (
            name, total / 1000, files / 1000, len(dict.fromkeys(paths))))
        worst = max(worst, total)
    return worst / 1000


try:
    os.mkdir(state, 0o700)
    cli("password", text=PASSWORD + "\n")
    items = made_up(COUNT + 40)
    start()
    sign_in()
    for title, text in items[:COUNT]:
        send("POST", "/api/memories", {"title": title, "text": text})
    stop()
    db = sqlite3.connect(os.path.join(state, "arivu.db"))
    passages = db.execute("SELECT count(*) FROM passage").fetchone()[0]
    db.close()
    size = os.path.getsize(os.path.join(state, "arivu.db"))
    print("%d memories, average %d bytes of text, %d passages, file %.0f MB" % (
        COUNT, sum(len(t.encode()) for _, t in items[:COUNT]) / COUNT, passages, size / 1e6))

    warm = []
    for _ in range(10):
        warm.append(start())
        stop()
    cold = []
    for _ in range(5):
        forget_cache()
        cold.append(start())
        stop()
    print("start: warm median %.3f s, worst %.3f s; files not cached, worst %.3f s" % (
        sorted(warm)[5], max(warm), max(cold)))
    # Once only: a file written by a version with no search index.
    db = sqlite3.connect(os.path.join(state, "arivu.db"))
    db.executescript("DROP TABLE passage_words; DROP TABLE passage; DROP TABLE pending; DROP TABLE oauth;"
                     "DROP TABLE oauth_spent; DELETE FROM setting WHERE name IN ('index_stamp', 'model');"
                     "PRAGMA user_version = 3;")
    db.close()
    upgrade = start()
    print("start, once, indexing a file of an earlier version: %.2f s" % upgrade)
    stop()
    verdict("start time", ("%.2f s, %.2f s once after that upgrade" % (max(warm + cold), upgrade), max(warm + cold)), 1, "s")

    start()
    at_rest = memory("VmRSS")
    sign_in()
    questions = [q["question"] for q in lines("questions.jsonl")]
    common = ["the", "garden", "கூட்டம்", "a e i o u n t s", "no-such-word-here", "the meeting is on monday",
              "water plants every week before the meeting with the team about the new plan and money for home"]
    queries = questions + common

    def find(q):
        send("GET", "/api/memories?" + urllib.parse.urlencode({"q": q, "limit": 20}))

    worst = spread("website search", [timed(lambda: find(q)) for q in queries * 4])
    after = []
    for title, text in items[COUNT:COUNT + 20]:
        send("POST", "/api/memories", {"title": title, "text": text})
        after.append(timed(lambda: find(questions[len(after)])))
    worst = max(worst, spread("website search, first after a save", after))
    key = cli("key", "add", "Perf")

    def tool(q):
        status, _, body = request("POST", "/mcp", json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                                  "params": {"name": "memory_search", "arguments": {"query": q}}}).encode(),
                                  {"Authorization": "Bearer " + key, "Content-Type": "application/json",
                                   "Accept": "application/json, text/event-stream", "Mcp-Session-Id": "p"})
        assert status == 200 and not json.loads(body)["result"].get("isError"), body[:300]

    worst = max(worst, spread("AI search (memory_search over MCP)", [timed(lambda: tool(q)) for q in queries * 3]))
    verdict("search with 5,000 memories", ("worst %.0f ms" % worst, worst), 50, "ms")

    loaded = first_load()
    verdict("first website load", ("%.0f KB" % loaded, loaded), 150, "KB")
    for path in ["/api/memories/2500/related", "/api/graph", "/api/graph?suggested=1", "/api/changes", "/api/memories?offset=4950&limit=50"]:
        print("%s: %.0f ms" % (path, timed(lambda: send("GET", path))))
    peak = memory("VmHWM")
    print("server memory: %.0f MB after start, %.0f MB at its highest" % (at_rest, peak))
    verdict("memory used by the server", ("%.0f MB" % peak, peak), 150, "MB")
    stop()

    total = os.path.getsize(binary) + os.path.getsize(model)
    site = sum(os.path.getsize(os.path.join(d, n)) for d, _, names in os.walk(SITE) for n in names)
    print("program %.1f MB, model %.1f MB, website files %.2f MB" % (
        os.path.getsize(binary) / 1e6, os.path.getsize(model) / 1e6, site / 1e6))
    verdict("program and model together", ("%.1f MB" % (total / 1e6), total / 1e6), 40, "MB")
finally:
    if server and server.poll() is None:
        server.kill()
    shutil.rmtree(root, ignore_errors=True)
