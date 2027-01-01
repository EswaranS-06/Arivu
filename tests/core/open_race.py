# Three processes open one new (or schema 1) file at once, 150 times each.
# Not part of check.sh. Build the app in release, then:
#   python3 -I tests/core/open_race.py BINARY EMPTY_FOLDER
import collections, os, re, shutil, sqlite3, subprocess, sys, tempfile, time
binary, root = sys.argv[1], sys.argv[2]
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), '../../core/store.blood')).read()
first = src[src.index('let first: Vec<str> = ['):src.index('let second: Vec<str>')]
statements = re.findall(r'^\s+"(.*)",$', first, re.M)
for kind in ('new', 'schema1'):
    bad, errors = 0, collections.Counter()
    for round_ in range(150):
        d = tempfile.mkdtemp(dir=root)
        if kind == 'schema1':
            path = os.path.join(d, 'arivu.db')
            os.close(os.open(path, os.O_CREAT | os.O_WRONLY, 0o600))
            db = sqlite3.connect(path)
            db.execute('PRAGMA journal_mode=WAL')
            for s in statements: db.execute(s)
            db.execute('PRAGMA user_version=1')
            db.commit(); db.close()
        env = dict(os.environ, ARIVU_STATE=d)
        t0 = time.time()
        ps = [subprocess.Popen([binary, 'key', 'list'], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) for _ in range(3)]
        for p in ps:
            out, err = p.communicate(timeout=60)
            if p.returncode:
                bad += 1
                errors['%s after %.2fs' % ((err or out).decode().rsplit(':', 1)[1].strip(), time.time() - t0)] += 1
        shutil.rmtree(d)
    print(kind, 'failed', bad, 'of 450', dict(errors))
