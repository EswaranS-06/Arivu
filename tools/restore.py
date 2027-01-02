#!/usr/bin/env python3
"""Puts a backup back into a state folder that has no memory file.

python3 -I tools/restore.py BACKUP.db [STATE_FOLDER]

STATE_FOLDER is normally `state` in the Arivu folder. Nothing is overwritten:
if there is a memory file already, move the folder aside first.
"""
import os, shutil, sqlite3, sys, urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def restore(backup, state):
    if not os.path.isfile(backup):
        raise RuntimeError("there is no backup at %s" % backup)
    # A -wal left behind would be applied on top of the restored file.
    for end in ("", "-wal", "-shm", "-journal"):
        there = os.path.join(state, "arivu.db" + end)
        if os.path.lexists(there):
            raise RuntimeError("%s exists. Stop Arivu and move the folder aside first" % there)
    db = sqlite3.connect("file:%s?mode=ro" % urllib.parse.quote(os.path.abspath(backup)), uri=True)
    try:
        found = db.execute("PRAGMA integrity_check").fetchall()
        if found != [("ok",)]:
            raise RuntimeError("the backup is damaged: %s" % found[:3])
        count = db.execute("SELECT count(*) FROM memory WHERE trashed IS NULL").fetchone()[0]
    finally:
        db.close()
    os.umask(0o077)
    os.makedirs(state, mode=0o700, exist_ok=True)
    partial = os.path.join(state, "restore.partial")
    shutil.copyfile(backup, partial)
    os.chmod(partial, 0o600)
    with open(partial, "rb") as f:
        os.fsync(f.fileno())
    os.replace(partial, os.path.join(state, "arivu.db"))
    return count


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit("use: python3 -I tools/restore.py BACKUP.db [STATE_FOLDER]")
    state = os.path.abspath(sys.argv[2] if len(sys.argv) == 3 else os.path.join(ROOT, "state"))
    try:
        count = restore(sys.argv[1], state)
    except (OSError, sqlite3.Error, RuntimeError) as e:
        sys.exit("arivu restore failed: %s" % e)
    print("arivu restore: %d memories in %s" % (count, state))


if __name__ == "__main__":
    main()
