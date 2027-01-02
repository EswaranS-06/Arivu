#!/usr/bin/env python3
"""Backup while the server saves, then a restore into an empty folder.

python3 -I tests/ops/run_backup.py BINARY

Standard library only. Uses a random port and temporary folders.
"""
import datetime, http.client, json, os, shutil, socket, sqlite3, subprocess, sys, tempfile, threading, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BACKUP, RESTORE = os.path.join(ROOT, "tools", "backup.py"), os.path.join(ROOT, "tools", "restore.py")
PASSWORD = "correct horse battery"  # FAKE, made up for tests
AI_KEY = "FAKE-ai-key-9q3"  # made up; must never reach a backup
binary = os.path.abspath(sys.argv[1])
root = tempfile.mkdtemp(prefix="arivu-backup-")
state, folder = os.path.join(root, "state"), os.path.join(root, "backups")
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
server, cookie = None, ""


def env(state_folder):
    return dict(os.environ, ARIVU_STATE=state_folder, ARIVU_BIND="127.0.0.1:%d" % port, ARIVU_BACKUP_DIR=folder,
                ARIVU_SITE=os.path.join(ROOT, "web", "site"), ARIVU_MODEL=os.path.join(root, "no-model"))


def start(state_folder):
    global server
    server = subprocess.Popen([binary, "serve"], env=env(state_folder), stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL)
    for _ in range(500):
        assert server.poll() is None, "the server stopped while starting"
        try:
            socket.create_connection(("127.0.0.1", port), 1).close()
            return
        except OSError:
            time.sleep(0.02)
    raise AssertionError("the server did not start")


def stop():
    server.terminate()
    server.wait(10)


def send(method, path, body=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
    headers = {"Cookie": cookie}
    if method != "GET":
        headers.update({"X-Arivu": "1", "Content-Type": "application/json"})
    c.request(method, path, None if body is None else json.dumps(body).encode(), headers)
    r = c.getresponse()
    answer, got = r.read(), r.getheaders()
    c.close()
    assert r.status == 200, (method, path, r.status, answer[:200])
    return json.loads(answer), [v for k, v in got if k.lower() == "set-cookie"]


def sign_in():
    global cookie
    _, cookies = send("POST", "/api/login", {"password": PASSWORD})
    cookie = "; ".join(c.split(";")[0] for c in cookies)


def run(script, *args):
    return subprocess.run([sys.executable, "-I", script, *args], env=env(state), capture_output=True,
                          text=True, timeout=120)


def count(path):
    db = sqlite3.connect(path)
    try:
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "integrity_check " + path
        return db.execute("SELECT count(*) FROM memory WHERE trashed IS NULL").fetchone()[0]
    finally:
        db.close()


try:
    os.mkdir(state, 0o700)
    done = subprocess.run([binary, "password"], env=env(state), input=(PASSWORD + "\n").encode(),
                          capture_output=True, timeout=60)
    assert done.returncode == 0, done.stderr
    with open(os.path.join(state, "ai.json"), "w") as f:
        f.write('{"key": "%s"}' % AI_KEY)
    start(state)
    sign_in()
    filler = "A sentence that only takes room. " * 300
    for i in range(250):
        send("POST", "/api/memories", {"title": "Before %d" % i, "text": filler})

    saved, errors, over = [], [], threading.Event()

    def keep_saving():
        while not over.is_set():
            try:
                send("POST", "/api/memories", {"title": "During %d" % len(saved), "text": filler})
                saved.append(1)
                time.sleep(0.005)
            except Exception as e:  # reported below
                errors.append(e)
                return

    writer = threading.Thread(target=keep_saving)
    writer.start()
    final = os.path.join(folder, "arivu-%s.db" % datetime.date.today().isoformat())
    try:
        last = 250
        for _ in range(8):
            done = run(BACKUP)
            assert done.returncode == 0, done.stderr
            now = count(final)
            assert now >= last, "a later backup holds less"
            last = now
    finally:
        over.set()
        writer.join()
    assert not errors and saved, "saving failed during a backup: %s" % errors
    assert server.poll() is None, "the server stopped"

    # Old days go, other files stay.
    old = [os.path.join(folder, "arivu-2000-01-%02d.db" % day) for day in range(1, 21)]
    other = os.path.join(folder, "arivu-2000-01-01.tar.gz")
    for path in old + [other]:
        open(path, "w").close()
    done = run(BACKUP)
    assert done.returncode == 0, done.stderr
    names = sorted(os.listdir(folder))
    days = [n for n in names if n.endswith(".db")]
    assert len(days) == 14 and os.path.basename(final) in days and "arivu-2000-01-07.db" not in days, names
    assert "arivu-2000-01-08.db" in days and os.path.basename(other) in names and len(names) == 15, names
    assert os.stat(folder).st_mode & 0o077 == 0 and os.stat(final).st_mode & 0o077 == 0, "backup is not private"
    with open(final, "rb") as f:
        assert AI_KEY.encode() not in f.read(), "the API key is in the backup"
    total = 1 + 250 + len(saved)  # 1: the "Start here" memory
    assert count(final) == total
    stop()

    # Restore into an empty folder, and use it.
    restored = os.path.join(root, "restored")
    os.mkdir(restored, 0o700)
    done = run(RESTORE, final, restored)
    assert done.returncode == 0, done.stderr
    assert os.listdir(restored) == ["arivu.db"], os.listdir(restored)
    assert run(RESTORE, final, restored).returncode != 0, "restore overwrote a memory file"
    damaged = os.path.join(root, "damaged.db")
    with open(final, "rb") as f, open(damaged, "wb") as g:
        g.write(f.read()[:20000])
    assert run(RESTORE, damaged, os.path.join(root, "empty")).returncode != 0, "a damaged backup was accepted"
    assert not os.path.exists(os.path.join(root, "empty", "arivu.db"))
    start(restored)
    sign_in()  # the password came back too
    newest = send("GET", "/api/memories?limit=1")[0]["items"][0]["title"]
    assert newest == "During %d" % (len(saved) - 1), newest
    assert send("GET", "/api/memories?q=Before+7&limit=1")[0]["items"][0]["title"] == "Before 7"
    send("POST", "/api/memories", {"title": "After the restore", "text": "saved"})
    stop()
    assert count(os.path.join(restored, "arivu.db")) == total + 1
    print("backup and restore: ok (%d saves during 8 backups, %d memories restored)" % (len(saved), total))
finally:
    if server and server.poll() is None:
        server.kill()
    shutil.rmtree(root, ignore_errors=True)
