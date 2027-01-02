#!/usr/bin/env python3
"""Backs up the memory file with normal SQLite, while Arivu runs or not.

python3 -I tools/backup.py

Writes arivu-YYYY-MM-DD.db into ARIVU_BACKUP_DIR (normally ~/arivu-backups),
checks it, and keeps the newest 14 days. The memory file is read from
ARIVU_STATE (normally `state` in the Arivu folder). Only the memory file is
copied: state/ai.json holds an API key and is never included.
"""
import datetime, os, re, sqlite3, sys, urllib.parse

KEEP = 14
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DAILY = re.compile(r"arivu-\d{4}-\d{2}-\d{2}\.db")
PARTIAL = re.compile(r"\.partial-\d+\.db(-journal|-wal|-shm)?")


def check(db):
    """The number of memories in an open database that passes SQLite's own check."""
    found = db.execute("PRAGMA integrity_check").fetchall()
    if found != [("ok",)]:
        raise RuntimeError("integrity_check failed: %s" % found[:3])
    return db.execute("SELECT count(*) FROM memory WHERE trashed IS NULL").fetchone()[0]


def sync(path):
    fd = os.open(path, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def backup(source, folder):
    if not os.path.isfile(source):
        raise RuntimeError("there is no memory file at %s" % source)
    os.umask(0o077)
    os.makedirs(folder, mode=0o700, exist_ok=True)
    for name in os.listdir(folder):  # left by a run that was stopped
        if PARTIAL.fullmatch(name):
            os.remove(os.path.join(folder, name))
    partial = os.path.join(folder, ".partial-%d.db" % os.getpid())
    # mode=rw: never make an empty file where the memories should be.
    src = sqlite3.connect("file:%s?mode=rw" % urllib.parse.quote(source), uri=True, timeout=30)
    try:
        dst = sqlite3.connect(partial)
        try:
            # One step, so it is the file as it was at one moment.
            src.backup(dst)
            # One file on its own, with no -wal beside it.
            dst.execute("PRAGMA journal_mode = DELETE").fetchone()
            count = check(dst)
        finally:
            dst.close()
    finally:
        src.close()
    sync(partial)
    final = os.path.join(folder, "arivu-%s.db" % datetime.date.today().isoformat())
    os.replace(partial, final)
    sync(folder)
    return final, count


def prune(folder):
    """Removes daily backups beyond the newest KEEP. Other files are left alone."""
    for name in sorted(n for n in os.listdir(folder) if DAILY.fullmatch(n))[:-KEEP]:
        os.remove(os.path.join(folder, name))


def main():
    state = os.path.join(ROOT, os.environ.get("ARIVU_STATE") or "state")
    folder = os.path.abspath(os.path.expanduser(os.environ.get("ARIVU_BACKUP_DIR") or "~/arivu-backups"))
    try:
        final, count = backup(os.path.join(state, "arivu.db"), folder)
        prune(folder)
    except (OSError, sqlite3.Error, RuntimeError) as e:
        sys.exit("arivu backup failed: %s" % e)
    print("arivu backup: %s, %d memories, checked ok" % (final, count))


if __name__ == "__main__":
    main()
