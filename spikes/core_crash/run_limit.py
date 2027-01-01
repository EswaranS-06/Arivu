#!/usr/bin/env python3
"""Real write errors: cap the file size of a running writer, then lift the cap.

    blood build core_crash.main --release -o BINARY
    python3 -I spikes/core_crash/run_limit.py BINARY WORKDIR

WORKDIR must not exist and is removed after a clean run. Checks that the same
Store works again once there is space, that every acknowledged create is present
exactly once, and that every create reported as failed is absent (so a caller who
retries cannot save twice).
"""
import os, resource, shutil, signal, sqlite3, subprocess, sys, time

sys.dont_write_bytecode = True


def run(binary, work, cap_mb):
    state, out = os.path.join(work, f"state{cap_mb}"), os.path.join(work, "out")
    cap = cap_mb << 20

    def limit():
        signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
        resource.setrlimit(resource.RLIMIT_FSIZE, (cap, resource.RLIM_INFINITY))

    with open(out, "wb") as log:
        proc = subprocess.Popen([binary, "limit", state, "40"], stdout=log, stderr=subprocess.STDOUT,
                                preexec_fn=limit, restore_signals=False)
    lifted, end = False, time.time() + 90
    while proc.poll() is None and time.time() < end:
        if not lifted and open(out, "rb").read().count(b"\nERR ") >= 5:
            resource.prlimit(proc.pid, resource.RLIMIT_FSIZE, (resource.RLIM_INFINITY, resource.RLIM_INFINITY))
            lifted = True
        time.sleep(0.001)
    if proc.poll() is None:
        proc.kill()
    proc.wait()
    lines = open(out).read().split("\n")
    ok = {int(l.split()[1]) for l in lines if l.startswith("OK ")}
    err = {int(l.split()[1]): l.split()[2] for l in lines if l.startswith("ERR ")}
    con = sqlite3.connect(os.path.join(state, "arivu.db"))
    stored = [int(r[0].split()[1]) for r in con.execute("SELECT title FROM memory")]
    integrity = con.execute("PRAGMA integrity_check").fetchall()
    versions = con.execute("SELECT count(*) FROM version").fetchone()[0]
    changes = con.execute("SELECT count(*) FROM change").fetchone()[0]
    con.close()
    after = len([i for i in ok if err and i > max(err)])
    problems = []
    if integrity != [("ok",)]:
        problems.append(f"integrity: {integrity[:3]}")
    if not err:
        problems.append("no write failed")
    if "DONE" not in lines or after < 40:
        problems.append(f"the Store did not recover: {after} saves after the last failure")
    if ok - set(stored):
        problems.append(f"acknowledged but missing: {sorted(ok - set(stored))[:5]}")
    doubled = sorted(set(err) & set(stored))
    if doubled:
        problems.append(f"reported as failed but saved: {doubled[:5]} ({len(doubled)})")
    if len(stored) != len(set(stored)) or versions != len(stored) or changes != len(stored):
        problems.append(f"{len(stored)} memories, {versions} versions, {changes} changes")
    codes = sorted(set(err.values()))
    print(f"cap {cap_mb} MB: exit {proc.returncode}, {len(ok)} saved, {len(err)} failed {codes}, "
          f"{after} saved after the last failure: {problems or 'PASSED'}")
    return not problems


def main():
    binary, work = sys.argv[1], os.path.abspath(sys.argv[2])
    os.makedirs(work)
    results = [run(binary, work, cap) for cap in (6, 9, 13, 20)]
    if all(results):
        shutil.rmtree(work)
        return 0
    print("FAILED: files kept in " + work)
    return 1


if __name__ == "__main__":
    sys.exit(main())
