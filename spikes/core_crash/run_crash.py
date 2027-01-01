#!/usr/bin/env python3
"""Sudden-stop test for the memory core: kill it with SIGKILL, check with normal SQLite.

    blood build core_crash.main --release -o BINARY
    python3 -I spikes/core_crash/run_crash.py BINARY WORKDIR [--rounds N] [--seed N]

WORKDIR must not exist. It holds every database file and is removed after a clean run.
This tests a stopped program. It does NOT test a power cut or an operating system crash.
"""
import argparse, collections, os, random, re, shutil, sqlite3, subprocess, sys, time

sys.dont_write_bytecode = True

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "crash"))
from run_crash import copy_db, wal_tail, read_lines, wait_for  # noqa: E402

LINK = re.compile(r"\[\[([^\[\]\n|#]*)(?:[|#][^\[\]\n]*)?\]\]")


def checksum(text):
    h = 0
    for b in text.encode():
        h = (h * 131 + b) % 1000000007
    return h


def check(db, work, acked):
    """Open a COPY with Python's SQLite. Returns (problems, change count, purged ids)."""
    problems = []
    con = sqlite3.connect(copy_db(db, os.path.join(work, "check")))
    try:
        result = con.execute("PRAGMA integrity_check").fetchall()
        if result != [("ok",)]:
            problems.append(f"integrity_check: {result[:5]}")
        memories = con.execute("SELECT id, version, title, fold, text, trashed, merged_into FROM memory").fetchall()
        versions = con.execute("SELECT memory, number, title, text, trashed, merged_into, change FROM version "
                               "ORDER BY memory, number").fetchall()
        changes = con.execute("SELECT id, kind, touched FROM change ORDER BY id").fetchall()
        links = set(con.execute("SELECT source, fold FROM link").fetchall())
        seq = dict(con.execute("SELECT name, seq FROM sqlite_sequence").fetchall())

        history = collections.defaultdict(list)
        for row in versions:
            history[row[0]].append(row)
        live, wanted = set(), set()
        for i, number, title, fold, text, trashed, merged in memories:
            rows = history.pop(i, [])
            if [r[1] for r in rows] != list(range(1, number + 1)):
                problems.append(f"memory {i}: version numbers have a gap")
            elif rows[-1][2:6] != (title, text, trashed, merged):
                problems.append(f"memory {i}: differs from its newest version")
            if fold != title.casefold():
                problems.append(f"memory {i}: wrong fold")
            if trashed is None:
                if fold in live:
                    problems.append(f"memory {i}: live title used twice")
                live.add(fold)
                wanted |= {(i, m.strip().casefold()) for m in LINK.findall(text) if m.strip()}
        if history:
            problems.append(f"versions without a memory: {sorted(history)[:5]}")
        if links != wanted:
            problems.append(f"link table: {len(links - wanted)} extra, {len(wanted - links)} missing")

        # Ids are never reused, so every gap must be accounted for by a purge.
        purged = set(range(1, seq.get("memory", 0) + 1)) - {m[0] for m in memories}
        purges = sum(t for _, kind, t in changes if kind in ("purge", "empty_trash"))
        if len(purged) != purges:
            problems.append(f"{len(purged)} memories gone, purge changes say {purges}")
        ids = [c[0] for c in changes]
        if ids != list(range(1, len(ids) + 1)):
            problems.append("change numbers have a gap")
        written = collections.Counter(r[6] for r in versions)
        for i, kind, touched in changes:
            if kind in ("purge", "empty_trash"):
                continue
            if touched < 1 or written[i] > touched or (written[i] < touched and not purged):
                problems.append(f"change {i} ({kind}) is half done: {written[i]} of {touched}")

        stored = {(r[0], r[1]): checksum(r[2] + "\n" + r[3]) for r in versions}
        for change, parts in acked.items():
            if change > len(ids):
                problems.append(f"acknowledged change {change} is missing")
            for i, number, total in parts:
                if i not in purged and stored.get((i, number)) != total:
                    problems.append(f"acknowledged change {change}: memory {i} version {number} lost or altered")
        return problems, len(ids), purged
    except sqlite3.DatabaseError as e:
        problems.append(f"SQLite cannot read it: {e}")
        return problems, 0, set()
    finally:
        con.close()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("work")
    ap.add_argument("--rounds", type=int, default=60)
    ap.add_argument("--seed", type=int, default=20270101)
    args = ap.parse_args()
    work = os.path.abspath(args.work)
    os.makedirs(work)
    state, out = os.path.join(work, "state"), os.path.join(work, "out")
    db = os.path.join(state, "arivu.db")
    rng = random.Random(args.seed)
    acked, counts, failed = {}, collections.Counter(), False
    unacked_before, total, purged = 0, 0, set()
    began = time.time()
    for round_no in range(1, args.rounds + 1):
        with open(out, "wb") as log:
            proc = subprocess.Popen([args.binary, "work", state, str(rng.randrange(1, 2**31))],
                                    stdout=log, stderr=subprocess.STDOUT)
        # One round in eight is stopped while it is still opening the file.
        if round_no > 1 and rng.random() < 0.125:
            time.sleep(rng.uniform(0, 0.03))
        else:
            if not wait_for(out, b"READY\n", proc):
                print(f"round {round_no}: not ready:", read_lines(out)[-5:])
                failed = True
                proc.kill(); proc.wait()
                break
            time.sleep(rng.uniform(0.05, 0.8))
        died = proc.poll()
        proc.kill()
        proc.wait()
        lines = read_lines(out)
        if died is not None:
            print(f"round {round_no}: ended by itself ({died}):", lines[-5:])
            failed = True
        for line in lines:
            if line.startswith("OK "):
                change, *parts = line.split()[1:]
                acked[int(change)] = [tuple(int(x) for x in p.split(":")) for p in parts]
            elif line.startswith("E "):
                counts["refused: " + line[2:]] += 1
        last = next((l for l in reversed(lines) if l), "")
        counts["stopped during an operation" if last == "B" else
               "stopped while opening" if "READY" not in lines else "stopped between operations"] += 1
        counts["stops leaving an unfinished save in the WAL"] += wal_tail(db) > 0
        if not os.path.exists(db):
            continue
        problems, total, purged = check(db, work, acked)
        # A change may commit just before the stop and not be acknowledged: at most one per round.
        unacked = total - len(acked)
        if not 0 <= unacked - unacked_before <= 1:
            problems.append(f"unacknowledged changes went from {unacked_before} to {unacked}")
        counts["saved but not yet acknowledged"] += unacked > unacked_before
        unacked_before = unacked
        if problems:
            print(f"round {round_no}: {problems[:8]}")
            failed = True
            break
    kinds = collections.Counter()
    if os.path.exists(db):
        con = sqlite3.connect(copy_db(db, os.path.join(work, "check")))
        kinds.update(dict(con.execute("SELECT kind, count(*) FROM change GROUP BY kind")))
        con.close()
    print(f"STOPS: {round_no} rounds in {time.time() - began:.0f}s, {len(acked)} acknowledged changes, "
          f"{total} stored, {len(purged)} memories purged, file {os.path.getsize(db) >> 20} MB")
    print("  kinds:", dict(sorted(kinds.items())))
    for name, n in sorted(counts.items()):
        print(f"  {name}: {n}")
    print("FAILED: files kept in " + work if failed else "PASSED")
    if not failed:
        shutil.rmtree(work)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
