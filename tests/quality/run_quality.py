#!/usr/bin/env python3
"""How good search is, and how quick, on a release binary.

python3 -I tests/quality/run_quality.py BINARY [--speed] [--misses] [--old BINARY]

Loads the 200 sample memories and asks the 50 questions of questions.jsonl, by
words only and by words and meaning. Fails below 90% in the top 5, or if adding
meaning loses a word-type question. `--speed` also times 5,000 memories, and
`--old` compares the save time with an earlier binary. Needs the model file
(ARIVU_MODEL or state/model/arivu-embed-v1.bin), which is only read.
Standard library only; everything happens in a temporary folder.
"""
import argparse, http.client, json, os, random, shutil, socket, sqlite3, subprocess, sys, tempfile, time, urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
SAMPLES = os.path.join(HERE, "..", "samples")
PASSWORD = "correct horse battery"  # FAKE, made up for tests

parser = argparse.ArgumentParser()
parser.add_argument("binary")
parser.add_argument("--speed", action="store_true")
parser.add_argument("--misses", action="store_true")
parser.add_argument("--old")
args = parser.parse_args()
binary = os.path.abspath(args.binary)
model = os.path.abspath(os.environ.get("ARIVU_MODEL") or os.path.join(HERE, "..", "..", "state", "model", "arivu-embed-v1.bin"))
if not os.path.isfile(model):
    print("SKIPPED: the search quality check needs the model file, and %s is not there (tools/shrink_model.py makes it)" % model)
    sys.exit(0)


def lines(name):
    with open(os.path.join(SAMPLES, name), encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


class Server:
    def __init__(self, binary, root, name):
        self.binary = binary
        self.state = os.path.join(root, name)
        self.log = open(os.path.join(root, name + ".log"), "w+b")
        self.process = None
        self.cookie = ""
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]

    def env(self, model_path):
        return dict(os.environ, ARIVU_STATE=self.state, ARIVU_BIND="127.0.0.1:%d" % self.port,
                    ARIVU_SITE=os.path.join(HERE, "..", "..", "web", "site"), ARIVU_MODEL=model_path)

    def start(self, model_path):
        """Returns the seconds until the server says it listens."""
        self.log.seek(0, 2)
        seen = self.log.tell()
        started = time.time()
        self.process = subprocess.Popen([self.binary, "serve"], env=self.env(model_path), stdout=self.log, stderr=self.log)
        while time.time() - started < 120:
            self.log.seek(seen)
            if b"listening on" in self.log.read():
                return time.time() - started
            assert self.process.poll() is None, "the server stopped while starting"
            time.sleep(0.005)
        raise AssertionError("the server did not start")

    def stop(self):
        if self.process:
            self.process.terminate()
            self.process.wait(20)
            self.process = None

    def send(self, method, path, body=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        headers = {"Cookie": self.cookie}
        if method != "GET":
            headers.update({"X-Arivu": "1", "Content-Type": "application/json"})
        c.request(method, path, None if body is None else json.dumps(body).encode(), headers)
        r = c.getresponse()
        answer = r.read()
        cookie = [v for k, v in r.getheaders() if k.lower() == "set-cookie"]
        c.close()
        assert r.status == 200, (method, path, r.status, answer[:300])
        return json.loads(answer), cookie

    def sign_in(self):
        done = subprocess.run([self.binary, "password"], env=self.env(model), input=(PASSWORD + "\n").encode(),
                              capture_output=True, timeout=60)
        assert done.returncode == 0, done.stderr
        _, cookies = self.send("POST", "/api/login", {"password": PASSWORD})
        self.cookie = "; ".join(c.split(";")[0] for c in cookies)

    def create(self, title, text):
        return self.send("POST", "/api/memories", {"title": title, "text": text})[0]["id"]

    def search(self, query, limit=5):
        return self.send("GET", "/api/memories?" + urllib.parse.urlencode({"q": query, "limit": limit}))[0]["items"]

    def memory(self, field):
        with open("/proc/%d/status" % self.process.pid) as f:
            for line in f:
                if line.startswith(field):
                    return int(line.split()[1]) / 1024


def ask(server, ids, questions):
    right, misses = {}, []
    for q in questions:
        found = [ids.get(hit["id"]) for hit in server.search(q["question"])]
        ok = any(a in found for a in q["answers"])
        right[q["id"]] = ok
        if not ok:
            misses.append("%s [%s] want %s got %s: %s" % (q["id"], q["kind"], q["answers"], found, q["question"]))
    return right, misses


def score(name, questions, right):
    kinds = {}
    for q in questions:
        kinds.setdefault(q["kind"], []).append(right[q["id"]])
    total = sum(right.values())
    print("%-18s top 5: %d of %d (%.0f%%)   %s" % (name, total, len(questions), 100 * total / len(questions),
          "  ".join("%s %d/%d" % (k, sum(v), len(v)) for k, v in kinds.items())))
    return total


def check_suggestions(server, ids, memories):
    graph = server.send("GET", "/api/graph?suggested=1")[0]
    linked = {frozenset(e) for e in graph["edges"]}
    degree = {}
    for a, b in graph["suggested"]:
        assert a != b and frozenset((a, b)) not in linked, "a suggested pair is linked already"
        for one in (a, b):
            degree[one] = degree.get(one, 0) + 1
    assert graph["suggested"] and max(degree.values()) <= 2, "suggested pairs"
    # The model does not read Tamil, so Tamil notes must not look alike.
    tamil = {n for n, m in zip(ids, memories) if sum("\u0b80" <= c <= "\u0bff" for c in m["body"]) > len(m["body"]) / 2}
    assert tamil
    for one in tamil:
        items = server.send("GET", "/api/memories/%d/related" % one)[0]["items"]
        assert not [i for i in items if i["why"] == "similar"], "Tamil memories look alike: %s" % items
    # A second copy of a memory has its first among the suggestions.
    first = next(iter(ids))
    copy = server.create("A second copy", memories[0]["body"])
    items = server.send("GET", "/api/memories/%d/related" % copy)[0]["items"]
    assert [i for i in items if i["id"] == first and i["why"] == "similar"], items
    server.send("POST", "/api/memories/%d/remove" % copy, {"version": 1})
    print("suggested pairs on the map: %d" % len(graph["suggested"]))


def quality(root):
    memories, questions = lines("memories.jsonl"), lines("questions.jsonl")
    server = Server(binary, root, "quality")
    try:
        server.start(model)
        server.sign_in()
        ids = {server.create(m["title"], m["body"]): m["id"] for m in memories}
        both, both_misses = ask(server, ids, questions)
        check_suggestions(server, ids, memories)
        server.stop()
        server.start(os.path.join(root, "no-such-model"))
        server.sign_in()
        words, words_misses = ask(server, ids, questions)
    finally:
        server.stop()
    score("words only", questions, words)
    total = score("words and meaning", questions, both)
    if args.misses:
        print("missed by words only:", *words_misses, sep="\n  ")
        print("missed by words and meaning:", *both_misses, sep="\n  ")
    # A normal SQLite must be able to read the file Arivu wrote.
    db = sqlite3.connect(os.path.join(server.state, "arivu.db"))
    assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",), "integrity_check"
    assert db.execute("SELECT count(*) FROM pending").fetchone() == (0,), "passages without a vector"
    db.close()
    lost = [q["id"] for q in questions if q["kind"] in ("words", "exact") and words[q["id"]] and not both[q["id"]]]
    assert not lost, "adding meaning lost word-type questions: %s" % lost
    assert total * 10 >= len(questions) * 9, "under 90%"


def made_up(count):
    """Memories built from the sentences of the samples, with unique titles."""
    memories = lines("memories.jsonl")
    sentences = [s.strip() + "." for m in memories for s in m["body"].split(".") if len(s.strip()) > 20]
    r = random.Random(7)
    out = []
    for i in range(count):
        title = "%s %d" % (memories[i % len(memories)]["title"], i)
        text = " ".join(r.choice(sentences) for _ in range(r.randint(3, 9)))
        if i:
            text += " See [[%s]]." % out[r.randrange(i)][0]
        out.append((title, text))
    return out


def median(values):
    return sorted(values)[len(values) // 2]


def save_times(server, items):
    taken = []
    for title, text in items:
        started = time.time()
        server.create(title, text)
        taken.append((time.time() - started) * 1000)
    return taken


def speed(root):
    questions = [q["question"] for q in lines("questions.jsonl")]
    items = made_up(5200)
    if args.old:
        old = Server(os.path.abspath(args.old), root, "old")
        try:
            old.start(model)
            old.sign_in()
            save_times(old, items[:5000])
            t = save_times(old, items[5000:])
            print("earlier binary: save at 5,000, median %.1f ms, worst %.1f ms" % (median(t), max(t)))
        finally:
            old.stop()
    server = Server(binary, root, "speed")
    none = os.path.join(root, "no-such-model")
    try:
        server.start(none)
        server.sign_in()
        save_times(server, items[:5000])
        server.stop()
        took = server.start(model)
        print("first start with the model, 5,000 memories to embed: %.2f s" % took)
        server.stop()
        # As a file from an earlier version is: no index at all.
        db = sqlite3.connect(os.path.join(server.state, "arivu.db"))
        db.executescript("DROP TABLE passage_words; DROP TABLE passage; DROP TABLE pending;"
                         "DELETE FROM setting WHERE name IN ('index_stamp', 'model'); PRAGMA user_version = 3;")
        db.close()
        took = server.start(model)
        print("first start on an earlier version's file of 5,000 memories: %.2f s" % took)
        server.stop()
        print("start, indexed: %.2f s" % server.start(model))
        server.sign_in()
        print("memory at rest %.0f MB" % server.memory("VmRSS"))
        t = save_times(server, items[5000:5100])
        print("save at 5,000, median %.1f ms, worst %.1f ms" % (median(t), max(t)))
        t = []
        for q in questions + ["the", "garden", "கூட்டம்", "a e i o u n t s", "no-such-word-here"]:
            started = time.time()
            server.search(q, 20)
            t.append((time.time() - started) * 1000)
        print("search at 5,000 (no change between): median %.1f ms, worst %.1f ms" % (median(t), max(t)))
        worst_search = max(t)
        t = []
        for title, text in items[5100:5120]:
            server.create(title, text)
            started = time.time()
            server.search(questions[0], 20)
            t.append((time.time() - started) * 1000)
        print("first search after a save: median %.1f ms, worst %.1f ms" % (median(t), max(t)))
        worst_search = max(worst_search, max(t))
        for path in ["/api/memories/1/related", "/api/memories/2500/related", "/api/graph", "/api/graph?suggested=1"]:
            started = time.time()
            answer = server.send("GET", path)[0]
            found = answer.get("suggested", answer.get("items"))
            print("%s: %.0f ms%s" % (path, (time.time() - started) * 1000, "" if found is None else ", %d given" % len(found)))
        peak = server.memory("VmHWM")
        print("memory at its highest %.0f MB" % peak)
    finally:
        server.stop()
    assert worst_search < 50, "search took %.0f ms" % worst_search
    assert peak < 150, "memory reached %.0f MB" % peak


root = tempfile.mkdtemp(prefix="arivu-quality-")
try:
    quality(root)
    if args.speed:
        speed(root)
finally:
    shutil.rmtree(root, ignore_errors=True)
