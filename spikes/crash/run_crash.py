#!/usr/bin/env python3
"""Sudden-stop test for bsqlite: kill the writer with SIGKILL, then check with normal SQLite.

    python3 spikes/crash/run_crash.py WORKDIR [--seed N] [--only stops,two,fsize,enospc,speed]

WORKDIR holds every database file and is safe to delete afterwards.
This tests a stopped program. It does NOT test a power cut or an operating system crash:
the page cache survives a killed process.
"""
import argparse, collections, os, random, resource, shutil, signal, sqlite3, struct
import subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BLOOD = os.path.expanduser("~/.local/share/arivu-blood/bin")
CACHE = {}


def body_and_sum(i, ver):
    """Same text and checksum as make_body and checksum in main.blood."""
    got = CACHE.get((i, ver))
    if got is None:
        want = 60000 if i % 97 == 0 else 2000 + (i * 7919 + ver * 131) % 2000
        parts, size, k = [f"tok{i}x{ver}"], len(f"tok{i}x{ver}"), 0
        while size < want:
            part = f" w{(i * 31 + ver * 17 + k) % 1009}"
            parts.append(part)
            size += len(part)
            k += 1
        text = "".join(parts)
        h = 0
        for b in text.encode():
            h = (h * 131 + b) % 1000000007
        got = CACHE[(i, ver)] = (text, h)
    return got


def files(db):
    return [db + s for s in ("", "-wal", "-shm")]


def copy_db(db, dest):
    os.makedirs(dest, exist_ok=True)
    for f in files(os.path.join(dest, "copy.db")):
        if os.path.exists(f):
            os.remove(f)
    for suffix, src in zip(("", "-wal", "-shm"), files(db)):
        if os.path.exists(src):
            shutil.copyfile(src, os.path.join(dest, "copy.db" + suffix))
    return os.path.join(dest, "copy.db")


def wal_tail(db):
    """Frames of the current generation after the last commit frame: a save cut in half."""
    try:
        with open(db + "-wal", "rb") as f:
            head = f.read(32)
            if len(head) < 32:
                return 0
            page = struct.unpack(">I", head[8:12])[0]
            salt, tail = head[16:24], 0
            while True:
                frame = f.read(24)
                if len(frame) < 24 or frame[8:16] != salt:
                    break
                data = f.read(page)
                if len(data) < page:
                    tail += 1
                    break
                tail = 0 if struct.unpack(">I", frame[4:8])[0] else tail + 1
            return tail
    except FileNotFoundError:
        return 0


def check(db, work, acked):
    """Open a COPY with Python's SQLite. Returns (problems, missing acks, snapshot)."""
    problems = []
    con = sqlite3.connect(copy_db(db, os.path.join(work, "check")))
    try:
        result = con.execute("PRAGMA integrity_check").fetchall()
        if result != [("ok",)]:
            problems.append(("damaged", f"integrity_check: {result[:5]}"))
        tables = {r[0] for r in con.execute("SELECT name FROM sqlite_schema")}
        if "log" not in tables:
            if acked:
                problems.append(("damaged", "tables are gone"))
            return problems, set(acked), None
        try:
            con.execute("INSERT INTO fts(fts) VALUES('integrity-check')")
            con.rollback()
        except sqlite3.DatabaseError as e:
            problems.append(("damaged", f"FTS5 integrity-check: {e}"))
        log = con.execute("SELECT n, upd, del FROM log ORDER BY n").fetchall()
        rows = con.execute("SELECT id, ver, sum, body FROM rows ORDER BY id").fetchall()
        old = con.execute("SELECT id, ver, sum, body FROM versions ORDER BY id, ver").fetchall()
        fts = con.execute("SELECT rowid, body FROM fts ORDER BY rowid").fetchall()

        saved = [r[0] for r in log]
        missing = set(acked) - set(saved)
        if saved != list(range(1, len(saved) + 1)):
            problems.append(("half", "log numbers have a gap"))
        vers = collections.Counter(r[1] for r in log if r[1])
        gone = {r[2] for r in log if r[2]}
        live = {n: vers[n] for n in saved if n not in gone}
        kept = {(n, v) for n in saved for v in range(vers[n] + (n in gone))}

        if {r[0]: r[1] for r in rows} != live:
            problems.append(("half", "rows do not agree with the log"))
        if {(r[0], r[1]) for r in old} != kept:
            problems.append(("half", "versions do not agree with the log"))
        for table in (rows, old):
            bad = [(i, v) for i, v, s, b in table if (b, s) != body_and_sum(i, v)]
            if bad:
                problems.append(("damaged", f"wrong text or checksum: {bad[:5]}"))
        if fts != [(r[0], r[3]) for r in rows]:
            problems.append(("half", "FTS5 contents do not agree with rows"))
        for i in list(live)[-20:]:
            def found(v):
                q = "SELECT rowid FROM fts WHERE fts MATCH ?"
                return [x[0] for x in con.execute(q, (f"tok{i}x{v}",))]
            if found(live[i]) != [i] or (live[i] and found(live[i] - 1) != []):
                problems.append(("half", f"word search is wrong for row {i}"))
                break
        snapshot = {
            "R": [(i, v, s, s) for i, v, s, _ in rows],
            "V": [(i, v, s, s) for i, v, s, _ in old],
            "F": [(i, body_and_sum(i, live.get(i, 0))[1]) for i, _ in fts],
            "L": log,
        }
        return problems, missing, snapshot
    except sqlite3.DatabaseError as e:
        problems.append(("damaged", f"SQLite cannot read it: {e}"))
        return problems, set(), None
    finally:
        con.close()


def compare_dump(lines, snapshot):
    """Does bsqlite's own reading of the file match what normal SQLite read?"""
    if snapshot is None:
        return []
    got = collections.defaultdict(list)
    matches = []
    check_line = None
    for line in lines:
        kind, _, rest = line.partition(" ")
        if kind in "RVFL" and len(kind) == 1:
            got[kind].append(tuple(int(x) for x in rest.split()))
        elif kind == "M":
            matches.append(rest.split())
        elif kind == "I":
            check_line = rest.strip()
    out = [("bsqlite", f"bsqlite reads different {k} data") for k in "RVFL" if got[k] != snapshot[k]]
    if check_line != "ok":
        out.append(("bsqlite", f"bsqlite integrity_check: {check_line}"))
    if any(m[1:] != [m[0] + ","] for m in matches):
        out.append(("bsqlite", "bsqlite word search is wrong"))
    return out


def start(binary, db, seed, dump, busy_ms, out, **kw):
    log = open(out, "wb")
    p = subprocess.Popen([binary, db, str(seed), "1" if dump else "0", str(busy_ms)],
                         stdout=log, stderr=subprocess.STDOUT, **kw)
    log.close()
    return p


def read_lines(path):
    """Complete lines only: a kill can cut the last one."""
    with open(path, "rb") as f:
        return f.read().decode(errors="replace").split("\n")[:-1]


def acks(lines):
    return [int(l.split()[1]) for l in lines if l.startswith("OK ")]


def where(lines):
    if "READY" not in lines:
        return "opening, recovery or bsqlite re-read"
    for line in reversed(lines):
        if line == "B":
            return "inside a transaction, before COMMIT"
        if line.startswith("C "):
            return "during COMMIT"
        if line == "KS":
            return "during a checkpoint"
        if line.startswith(("OK ", "KE", "BUSY", "ERR")) or line == "READY":
            return "between transactions"
    return "unknown"


def wait_for(path, word, proc, limit=120):
    end = time.time() + limit
    while time.time() < end:
        with open(path, "rb") as f:
            f.seek(max(0, os.path.getsize(path) - 4096))
            if word in f.read():
                return True
        if proc.poll() is not None:
            return False
        time.sleep(0.002)
    return False


def wait_marker(path, marker, proc, limit=20):
    """Spin on the output until the writer announces `marker` again."""
    end = time.time() + limit
    with open(path, "rb") as f:
        f.seek(0, os.SEEK_END)
        seen = b""
        while time.time() < end and proc.poll() is None:
            seen = seen[-8:] + f.read()
            if marker in seen:
                return


def stops(binary, work, rounds, seed):
    rng = random.Random(seed)
    db, out = os.path.join(work, "stops.db"), os.path.join(work, "stops.out")
    acked, counts, phases = set(), collections.Counter(), collections.Counter()
    startup, busy_time, commits, began = 0.05, 0.0, 0, time.time()
    snapshot, done = None, 0
    for round_no in range(1, rounds + 1):
        # 15% during start-up, 45% at any moment, 20% aimed at COMMIT, 20% at a checkpoint.
        aim = rng.random()
        early = aim < 0.15 and round_no > 1
        proc = start(binary, db, rng.randrange(1, 2**31), True, 5000, out)
        t0 = time.time()
        if early:
            time.sleep(rng.uniform(0, startup * 1.1))
            ready_at = None
        else:
            if not wait_for(out, b"\nREADY\n", proc):
                print("writer did not become ready:", read_lines(out)[-10:])
                counts["writer failed"] += 1
                proc.kill(); proc.wait()
                break
            ready_at = time.time()
            startup = ready_at - t0
            time.sleep(rng.uniform(0, 0.4))
            if 0.6 <= aim < 0.8:
                wait_marker(out, b"\nC ", proc)
                time.sleep(rng.uniform(0, 0.00008))
            elif aim >= 0.8:
                wait_marker(out, b"\nKS\n", proc)
                time.sleep(rng.uniform(0, 0.0003))
        died = proc.poll()
        proc.kill()
        proc.wait()
        stopped_at = time.time()
        lines = read_lines(out)
        if died is not None:
            print(f"round {round_no}: writer ended by itself ({died}):", lines[-10:])
            counts["writer failed"] += 1
        # What bsqlite read at the start of this round, against what SQLite saw after the last one.
        problems = compare_dump(lines, snapshot) if "DUMPED" in lines else []
        counts["re-reads compared"] += "DUMPED" in lines and snapshot is not None
        new = acks(lines)
        acked.update(new)
        if ready_at:
            busy_time += stopped_at - ready_at
            commits += len(new)
        phases[where(lines)] += 1
        counts["stops leaving an unfinished save in the WAL"] += wal_tail(db) > 0
        if os.path.exists(db):
            found, missing, snapshot = check(db, work, acked)
            problems += found
            if snapshot:
                last = len(snapshot["L"])
                unacked = last - max(acked, default=0)
                counts["saved but not yet acknowledged"] += unacked > 0
                if unacked > 1:
                    problems.append(("half", "more than one unacknowledged save: output not flushed?"))
        else:
            missing = set(acked)
        if missing:
            problems.append(("missing", f"{len(missing)} acknowledged rows: {sorted(missing)[:5]}"))
            counts["missing acknowledged rows"] += len(missing)
        for kind in {k for k, _ in problems}:
            counts[f"rounds with {kind}"] += 1
        done = round_no
        if problems:
            print(f"round {round_no}: {problems}")
            shutil.copytree(os.path.join(work, "check"), os.path.join(work, f"failed-{round_no}"), dirs_exist_ok=True)
            if counts["failures"] >= 4:
                break
            counts["failures"] += 1
        if round_no % 20 == 0:
            print(f"... round {round_no}: {len(acked)} acknowledged, file {os.path.getsize(db) >> 20} MB, "
                  f"{time.time() - began:.0f}s", flush=True)
    # One more start, so the state left by the last stop is also read back by bsqlite.
    proc = start(binary, db, 1, True, 5000, out)
    ok = wait_for(out, b"\nREADY\n", proc)
    proc.kill(); proc.wait()
    final = compare_dump(read_lines(out), snapshot) if ok else [("bsqlite", "could not reopen")]
    counts["re-reads compared"] += ok
    if final:
        print("final reopen:", final)
        counts["rounds with bsqlite"] += 1
    print(f"STOPS: {done} rounds, {len(acked)} acknowledged saves, file {os.path.getsize(db) >> 20} MB")
    for name in ("rounds with damaged", "rounds with half", "rounds with bsqlite", "rounds with missing",
                 "missing acknowledged rows", "writer failed"):
        print(f"  {name}: {counts[name]}")
    for name in ("re-reads compared", "saved but not yet acknowledged", "stops leaving an unfinished save in the WAL"):
        print(f"  {name}: {counts[name]}")
    for name, n in sorted(phases.items()):
        print(f"  stopped {name}: {n}")
    print(f"  commits per second between stops: {commits / busy_time:.0f}")


def report(title, db, work, acked):
    problems, missing, _ = check(db, work, acked)
    print(f"  {title}: acknowledged {len(acked)}, missing {len(missing)}, problems {problems or 'none'}")


def reopen(binary, db, work, acked, label):
    """bsqlite opens the file again, reads it back, and keeps writing."""
    out = os.path.join(work, "reopen.out")
    _, _, before = check(db, work, acked)
    proc = start(binary, db, 7, True, 5000, out)
    ok = wait_for(out, b"\nOK ", proc)
    time.sleep(0.3)
    proc.kill(); proc.wait()
    lines = read_lines(out)
    print(f"  {label}: bsqlite reopened and saved more: {ok}; read-back: {compare_dump(lines, before) or 'agrees'}")
    if not ok:
        print("   ", lines[-6:])
    report(f"{label}, after more saves", db, work, acked + acks(lines))


def two_writers(binary, work, seconds=20):
    db = os.path.join(work, "two.db")
    outs = [os.path.join(work, f"two{i}.out") for i in (1, 2)]
    first = start(binary, db, 11, False, 20, outs[0])
    wait_for(outs[0], b"\nOK ", first)
    procs = [first, start(binary, db, 22, False, 20, outs[1])]
    time.sleep(seconds)
    died = [p.poll() for p in procs]
    for p in procs:
        p.kill(); p.wait()
    everything = []
    print(f"TWO WRITERS ({seconds}s, 20 ms busy wait):")
    for i, out in enumerate(outs):
        lines = read_lines(out)
        errors = collections.Counter(l for l in lines if l.startswith(("ERR", "KE ERR", "crash:", "BUSY")))
        print(f"  writer {i + 1}: {len(acks(lines))} saves, ended by itself: {died[i]}, errors: {dict(errors)}")
        if died[i] is not None:
            print("   ", lines[-6:])
        everything += acks(lines)
    print(f"  same number acknowledged by both: {len(everything) - len(set(everything))}")
    report("normal SQLite check", db, work, everything)
    reopen(binary, db, work, everything, "two writers")


def file_limit(binary, work, ignore_signal):
    db = os.path.join(work, f"fsize{int(ignore_signal)}.db")
    out = os.path.join(work, "fsize.out")

    def limit():
        signal.signal(signal.SIGXFSZ, signal.SIG_IGN if ignore_signal else signal.SIG_DFL)
        resource.setrlimit(resource.RLIMIT_FSIZE, (6 << 20, 6 << 20))

    proc = start(binary, db, 3, False, 5000, out, preexec_fn=limit, restore_signals=False)
    try:
        code = proc.wait(timeout=60)
    except subprocess.TimeoutExpired:
        proc.kill(); code = "still running after 60s"; proc.wait()
    lines = read_lines(out)
    how = "signal ignored" if ignore_signal else "default signal"
    print(f"FILE SIZE LIMIT 6 MB ({how}): exit {code}, last lines {lines[-4:]}")
    print(f"  file sizes: {[os.path.getsize(f) for f in files(db) if os.path.exists(f)]}")
    report("normal SQLite check", db, work, acks(lines))
    reopen(binary, db, work, acks(lines), "limit removed")


def full_disk(binary, work):
    """A real 'no space left' on a tiny private tmpfs (needs unprivileged user namespaces)."""
    for size in (1, 2, 3, 5, 8, 13):
        if not one_full_disk(binary, work, size):
            return


def one_full_disk(binary, work, size):
    mount, saved = os.path.join(work, "small"), os.path.join(work, f"small-saved{size}")
    os.makedirs(mount, exist_ok=True)
    os.makedirs(saved, exist_ok=True)
    out = os.path.join(work, f"full{size}.out")
    script = (f'mount -t tmpfs -o size={size}m none "$1" || exit 90; '
              'timeout -s KILL 60 "$2" "$1/full.db" 3 0 5000 >"$3" 2>&1; code=$?; '
              'cp "$1"/full.db* "$4"/; exit $code')
    code = subprocess.run(["unshare", "-rm", "sh", "-c", script, "sh", mount, binary, out, saved]).returncode
    if code == 90 or not os.path.exists(out):
        print("FULL DISK: not run, cannot mount a private tmpfs here")
        return False
    lines = read_lines(out)
    db = os.path.join(saved, "full.db")
    print(f"FULL DISK {size} MB: exit {code}, stopped {where(lines[:-2])}, last lines {lines[-3:]}")
    report("normal SQLite check", db, work, acks(lines))
    reopen(binary, db, work, acks(lines), "space back")
    return True


def speed(binary, work, seconds=10):
    db, out = os.path.join(work, "speed.db"), os.path.join(work, "speed.out")
    proc = start(binary, db, 5, False, 5000, out)
    wait_for(out, b"\nREADY\n", proc)
    t0 = time.time()
    time.sleep(seconds)
    proc.kill(); proc.wait()
    n = len(acks(read_lines(out)))
    print(f"SPEED: {n} saves in {time.time() - t0:.1f}s on a fresh file = {n / (time.time() - t0):.0f} per second")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("workdir")
    ap.add_argument("--seed", type=int, default=None)
    ap.add_argument("--rounds", type=int, default=200)
    ap.add_argument("--only", default="stops,two,fsize,enospc,speed")
    args = ap.parse_args()
    seed = args.seed if args.seed is not None else random.randrange(1, 10**9)
    work = os.path.abspath(args.workdir)
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    binary = os.path.join(work, "crash")
    env = dict(os.environ, PATH=BLOOD + os.pathsep + os.environ["PATH"])
    subprocess.run(["blood", "build", "crash.main", "-o", binary], cwd=ROOT, env=env, check=True)
    print(f"seed {seed}  (SQLite {sqlite3.sqlite_version}; repeat with --seed {seed})", flush=True)
    parts = args.only.split(",")
    if "stops" in parts:
        stops(binary, work, args.rounds, seed)
    if "two" in parts:
        two_writers(binary, work)
    if "fsize" in parts:
        file_limit(binary, work, True)
        file_limit(binary, work, False)
    if "enospc" in parts:
        full_disk(binary, work)
    if "speed" in parts:
        speed(binary, work)


if __name__ == "__main__":
    main()
