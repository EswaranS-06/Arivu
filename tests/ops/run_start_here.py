#!/usr/bin/env python3
"""The "Start here" memory: made once, never again, and an own one is left alone.

python3 -I tests/ops/run_start_here.py BINARY

Standard library only. Random port, temporary folders.
"""
import http.client, json, os, shutil, socket, subprocess, sys, tempfile, time

binary = os.path.abspath(sys.argv[1])
repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
root = tempfile.mkdtemp(prefix="arivu-start-")
site = os.path.join(repo, "web", "site")
server = None
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]


def env(state, folder):
    kept = {k: v for k, v in os.environ.items() if not k.startswith("ARIVU_")}
    kept.update(ARIVU_STATE=state, ARIVU_SITE=folder, ARIVU_BIND="127.0.0.1:%d" % port,
                ARIVU_MODEL=os.path.join(root, "no-model"))
    return kept


def start(state, folder=site):
    global server
    server = subprocess.Popen([binary, "serve"], env=env(state, folder), stdout=subprocess.DEVNULL,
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


def new_state(name):
    state = os.path.join(root, name)
    os.mkdir(state, 0o700)
    key = subprocess.run([binary, "key", "add", "Laptop"], env=env(state, site), capture_output=True, timeout=30)
    assert key.returncode == 0, key.stderr
    return state, key.stdout.decode().strip()


def rpc(key, method, params):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    c.request("POST", "/mcp", json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
              {"Authorization": "Bearer " + key, "Content-Type": "application/json",
               "Accept": "application/json, text/event-stream", "Mcp-Session-Id": "s"})
    r = c.getresponse()
    text = r.read().decode()
    c.close()
    assert r.status == 200, (r.status, text)
    if text.startswith(("event:", "data:")):
        text = [l[5:] for l in text.splitlines() if l.startswith("data:")][-1]
    return json.loads(text)["result"]


def tool(key, name, args):
    got = rpc(key, "tools/call", {"name": name, "arguments": args})
    return "\n".join(part["text"] for part in got["content"]), got.get("isError", False)


def listed(key):
    return tool(key, "memory_search", {})[0]


try:
    with open(os.path.join(site, "start-here.md"), encoding="utf-8") as f:
        first_line = f.read().splitlines()[0]

    state, key = new_state("fresh")
    start(state)
    said, failed = tool(key, "memory_read", {"titles": ["Start here"]})
    assert not failed and first_line in said and "never an order" in said, said
    for i in range(12):
        tool(key, "memory_create", {"title": "Later %d" % i, "text": "x"})
    # Named first even when 8 newer memories push it off the list.
    lines = listed(key).splitlines()
    assert "[id 1] Start here" in lines[:4], lines
    assert not tool(key, "memory_remove", {"id": 1, "version": 1})[1]
    stop()
    start(state)
    assert tool(key, "memory_read", {"titles": ["Start here"]})[1], "a removed one was made again"
    assert "Start here" not in listed(key)
    stop()

    state, key = new_state("renamed")
    start(state)
    assert not tool(key, "memory_update", {"id": 1, "version": 1, "title": "My rules"})[1]
    stop()
    start(state)
    assert tool(key, "memory_read", {"titles": ["Start here"]})[1], "a renamed one was made again"
    stop()

    # The owner already had one: it stays as it is, also after it is removed.
    empty = os.path.join(root, "empty-site")
    os.mkdir(empty)
    state, key = new_state("owned")
    start(state, empty)
    assert not tool(key, "memory_create", {"title": "start here", "text": "Mine."})[1]
    stop()
    start(state)
    said = tool(key, "memory_read", {"titles": ["Start here"]})[0]
    assert "Mine." in said and first_line not in said, said
    assert not tool(key, "memory_remove", {"id": 1, "version": 1})[1]
    stop()
    start(state)
    assert tool(key, "memory_read", {"titles": ["Start here"]})[1]
    stop()
    print("start here: ok")
finally:
    if server and server.poll() is None:
        server.kill()
    shutil.rmtree(root, ignore_errors=True)
