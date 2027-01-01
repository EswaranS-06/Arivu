#!/usr/bin/env python3
"""End to end checks of the website's server side (docs/WEB.md) against a release binary.

python3 -I tests/web/run_web.py BINARY

Standard library only. Uses a random port and a temporary state folder.
"""
import gzip, http.client, json, os, pty, select, shutil, socket, sqlite3, subprocess, sys, tempfile, time

PASSWORD = "correct horse battery"  # FAKE, made up for tests
NEW_PASSWORD = "another long password"  # FAKE, made up for tests
SECRET_TITLE = "Zebra <script>alert(1)</script> தமிழ் \"q\" \\ & 'x'"
SECRET_TEXT = "quokka <img src=x onerror=alert(1)> \" \\ \u0001 \u2028 😀 [[Nowhere yet]]"
CSP = ("default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self'; connect-src 'self'; "
       "base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
HEADERS = {"content-security-policy": CSP, "x-content-type-options": "nosniff", "referrer-policy": "no-referrer",
           "cross-origin-opener-policy": "same-origin"}

binary = os.path.abspath(sys.argv[1])
root = tempfile.mkdtemp(prefix="arivu-web-")
state, site = os.path.join(root, "state"), os.path.join(root, "site")
server, cookies, seen_cookies, known, password_is_new = None, [""], [], [""], [False]


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


port = free_port()
env = dict(os.environ, ARIVU_STATE=state, ARIVU_SITE=site, ARIVU_BIND="127.0.0.1:%d" % port)
env.pop("ARIVU_HTTPS", None)
env["ARIVU_HOST"] = "arivu.test, Box.tail0.ts.net"
# "Compact" always gets a stand-in here: never the real script or settings.
fake, model_env, box = (os.path.join(root, n) for n in ("fake-send", "model.env", "fake-box"))
env["ARIVU_COMPACT_CMD"], env["ARIVU_COMPACT_ENV"] = fake, model_env
log = open(os.path.join(root, "server.log"), "w+b")


def start():
    global server
    server = subprocess.Popen([binary, "serve"], env=env, stdout=log, stderr=log)
    for _ in range(200):
        try:
            socket.create_connection(("127.0.0.1", port), 1).close()
            return
        except OSError:
            time.sleep(0.02)
    raise AssertionError("the server did not start")


def stop():
    server.terminate()
    server.wait(10)


def set_password(text):
    return subprocess.run([binary, "password"], env=env, input=(text + "\n").encode(), capture_output=True, timeout=30)


def typed_password(first, second):
    """`arivu password` on a terminal: nothing typed may be shown."""
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(binary, [binary, "password"], env)
    shown, answers = b"", [first, second]
    asked = [b"New password: ", b"Same password again: "]
    end = time.time() + 20
    while time.time() < end:
        if asked and asked[0] in shown:
            asked.pop(0)
            os.write(fd, answers.pop(0).encode() + b"\r")
        if select.select([fd], [], [], 0.1)[0]:
            try:
                part = os.read(fd, 1000)
            except OSError:
                break
            if not part:
                break
            shown += part
    _, status = os.waitpid(pid, 0)
    os.close(fd)
    return os.waitstatus_to_exitcode(status), shown.decode()


def send(method, path, body=None, headers=None, cookie=None, raw=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    sent = {} if method == "GET" else {"X-Arivu": "1", "Content-Type": "application/json"}
    if cookie is None:
        cookie = cookies[0]
    if cookie:
        sent["Cookie"] = cookie
    sent.update(headers or {})
    sent = {k: v for k, v in sent.items() if v is not None}
    data = raw if raw is not None else (None if body is None else json.dumps(body).encode())
    c.request(method, path, data, sent)
    r = c.getresponse()
    got = {k.lower(): v for k, v in r.getheaders()}
    answer = r.read()
    c.close()
    return r.status, got, answer


def check_headers(got, path):
    for name, value in HEADERS.items():
        assert got.get(name) == value, (path, name, got.get(name))


def api(method, path, body=None, status=200, **more):
    code, got, answer = send(method, path, body, **more)
    assert code == status, (method, path, code, answer[:300])
    check_headers(got, path)
    assert got["cache-control"] == "no-store" and got["content-type"] == "application/json", (path, got)
    return json.loads(answer)


def refused(method, path, status, code, body=None, **more):
    answer = api(method, path, body, status, **more)
    assert answer["error"]["code"] == code and answer["error"]["message"], (path, answer)
    return answer


def set_cookies(password, browser="", status=200):
    """Signs in and returns the Set-Cookie lines by cookie name, each split into parts."""
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    sent = {"X-Arivu": "1", "Content-Type": "application/json"}
    if browser:
        sent["Cookie"] = browser
    c.request("POST", "/api/login", json.dumps({"password": password}).encode(), sent)
    r = c.getresponse()
    answer = json.loads(r.read())
    lines = [v.split("; ") for k, v in r.getheaders() if k.lower() == "set-cookie"]
    c.close()
    assert r.status == status, (r.status, answer)
    got = {parts[0].split("=", 1)[0]: parts for parts in lines}
    for parts in lines:
        seen_cookies.append(parts[0].split("=", 1)[1])
    return got


def login(password=PASSWORD):
    got = set_cookies(password)
    parts = got["arivu_session"]
    assert "HttpOnly" in parts and "SameSite=Strict" in parts and "Path=/" in parts and "Secure" not in parts, parts
    browser = got["arivu_browser"]
    assert "HttpOnly" in browser and "SameSite=Strict" in browser and "Path=/api/login" in browser, browser
    known[0] = browser[0]
    return parts[0]


def head_only(method, path, headers):
    """Sends a head that promises a large body, and none of it. Returns the status."""
    head = "%s %s HTTP/1.1\r\nHost: 127.0.0.1\r\n%s\r\n" % (method, path, "".join("%s: %s\r\n" % h for h in headers))
    with socket.create_connection(("127.0.0.1", port), 3) as s:
        s.sendall(head.encode())
        # Times out if the server is waiting for the body.
        return int(s.recv(4096).split()[1])


def bodies_unread():
    big = [("X-Arivu", "1"), ("Content-Length", "8000000")]
    chunked = [("X-Arivu", "1"), ("Transfer-Encoding", "chunked")]
    for headers in [big, chunked, big + [("Expect", "100-continue")]]:
        for method in ["POST", "PUT", "PATCH", "DELETE"]:
            for path in ["/api/session", "/api/memories", "/api/nothing", "/api/logout"]:
                assert head_only(method, path, headers) == 401, (method, path, headers)
            if method != "POST":
                assert head_only(method, "/api/login", headers) == 401, (method, headers)
        assert head_only("POST", "/api/login", headers) == 413


def hosts():
    for host in ["evil.example", "evil.example:%d" % port, "127.0.0.1.evil.example"]:
        for path in ["/", "/style.css", "/api/session", "/api/graph"]:
            code, got, body = send("GET", path, headers={"Host": host}, cookie="")
            assert code == 403 and b"ARIVU_HOST" in body, (host, path, code, body)
            check_headers(got, path)
        refused("POST", "/api/login", 403, "unknown_host", {"password": PASSWORD}, headers={"Host": host}, cookie="")
        assert send("GET", "/healthz", headers={"Host": host}, cookie="")[0] == 200
        assert send("POST", "/mcp", {}, headers={"Host": host}, cookie="")[0] == 401
    for host in ["localhost:%d" % port, "192.168.1.5", "[::1]:9010", "arivu.test", "box.tail0.ts.net:9010"]:
        assert send("GET", "/api/session", headers={"Host": host}, cookie="")[0] == 200, host


def long_query_and_nul():
    made = api("POST", "/api/memories", {"title": "Nul", "text": "before\u0000after"})
    assert api("GET", "/api/memories?limit=1")["items"][0]["snippet"] == "before after"
    empty = api("POST", "/api/memories", {"title": "Nothing in it", "text": ""})
    assert api("GET", "/api/memories?limit=1")["items"][0]["snippet"] == ""
    # Sixteen different words count; a seventeenth that is nowhere is left out.
    words = ["before"] * 40 + ["w%d" % i for i in range(15)]
    api("PUT", "/api/memories/%d" % made["id"], {"version": 1, "text": " ".join(words[39:]) + " end"})
    found = api("GET", "/api/memories?q=" + "+".join(words + ["zzzz"]))["items"]
    assert [i["id"] for i in found] == [made["id"]], found
    for one in [made, empty]:
        version = api("GET", "/api/memories/%d" % one["id"])["version"]
        api("POST", "/api/memories/%d/remove" % one["id"], {"version": version})
    api("POST", "/api/trash/empty", {})


def lockout():
    # A flood of wrong passwords from elsewhere does not lock out a browser that signed in before.
    mine = known[0]
    for _ in range(5):
        send("POST", "/api/login", {"password": "wrong guess here"}, cookie="")
    refused("POST", "/api/login", 429, "wait", {"password": PASSWORD}, cookie="")
    forged = mine[:-4] + ("AAAA" if not mine.endswith("AAAA") else "BBBB")
    refused("POST", "/api/login", 429, "wait", {"password": PASSWORD}, cookie=forged)
    got = set_cookies(NEW_PASSWORD if password_is_new[0] else PASSWORD, browser=mine)
    assert got["arivu_browser"][0] == mine
    # Its own wrong tries are still counted.
    for _ in range(5):
        refused("POST", "/api/login", 401, "wrong_password", {"password": "wrong guess here"}, cookie=mine)
    refused("POST", "/api/login", 429, "wait", {"password": PASSWORD}, cookie=mine)


def keys(value, names):
    assert set(value) == set(names.split()), (sorted(value), names)


def raw_status(target):
    with socket.create_connection(("127.0.0.1", port), 10) as s:
        s.sendall(b"GET " + target + b" HTTP/1.1\r\nHost: localhost\r\n\r\n")
        data = b""
        while True:
            part = s.recv(4096)
            if not part:
                break
            data += part
    return int(data.split()[1]), data


def site_files():
    keys_of = {"/": ("index.html", "text/html; charset=utf-8"), "/index.html": ("index.html", "text/html; charset=utf-8"),
               "/style.css": ("style.css", "text/css; charset=utf-8"), "/pages/map.js": ("pages/map.js", "text/javascript; charset=utf-8"),
               "/icons.svg": ("icons.svg", "image/svg+xml"), "/font.woff2": ("font.woff2", "font/woff2")}
    for path, (name, kind) in keys_of.items():
        code, got, body = send("GET", path, cookie="")
        assert code == 200 and got["content-type"] == kind, (path, code, got)
        check_headers(got, path)
        assert got["cache-control"] == "no-cache" and got["etag"], got
        with open(os.path.join(site, name), "rb") as f:
            want = f.read()
        assert body == want, path
        code, again, body = send("GET", path, headers={"If-None-Match": got["etag"]}, cookie="")
        assert code == 304 and not body and again["etag"] == got["etag"], (path, code)
        check_headers(again, path)
        code, small, body = send("GET", path, headers={"Accept-Encoding": "gzip, br"}, cookie="")
        assert code == 200
        if small.get("content-encoding") == "gzip":
            assert small["etag"] != got["etag"]
            body = gzip.decompress(body)
        else:
            assert name == "font.woff2" or len(want) < 100, path
        assert body == want, path
    code, got, body = send("HEAD", "/style.css", cookie="")
    assert code == 200 and body == b"", (code, body)
    for target in [b"/../secret.js", b"/%2e%2e/secret.js", b"/..%2fsecret.js", b"/pages/../../secret.js", b"//secret.js",
                   b"/secret.js", b"/pages", b"/pages/", b"/.hidden.js", b"/notes.txt", b"/index.html%00", b"/index.html\x00",
                   b"/style.css/", b"/%69ndex.html", b"/pages\\map.js", b"/api/../index.html", b"/etc/passwd", b"//etc/passwd"]:
        code, data = raw_status(target)
        assert code in (400, 401, 404), (target, code)
        assert b"TOP-SECRET" not in data and b"root:" not in data and b"<!doctype" not in data, target
    code, got, _ = send("GET", "/nothing", cookie="")
    assert code == 404
    check_headers(got, "/nothing")
    assert send("POST", "/index.html", {}, cookie="")[0] == 404


def signed_out_routes():
    gets = ["/api/memories", "/api/titles", "/api/memories/1", "/api/find?title=a", "/api/memories/1/history",
            "/api/memories/1/versions/1", "/api/changes", "/api/trash", "/api/graph", "/api/connections", "/api/nothing", "/api"]
    posts = ["/api/logout", "/api/memories", "/api/memories/1/remove", "/api/memories/1/restore", "/api/memories/1/purge",
             "/api/changes/1/undo", "/api/trash/empty", "/api/connections", "/api/connections/1/off"]
    for cookie in ["", "arivu_session=" + "A" * 43, "arivu_session=short"]:
        for path in gets:
            refused("GET", path, 401, "signed_out", cookie=cookie)
        for method, path in [("POST", p) for p in posts] + [("PUT", "/api/memories/1"), ("DELETE", "/api/memories/1")]:
            refused(method, path, 401, "signed_out", {}, cookie=cookie)
            refused(method, path, 403, "forbidden", {}, cookie=cookie, headers={"X-Arivu": None})
            refused(method, path, 403, "forbidden", {}, cookie=cookie, headers={"Origin": "http://evil.example"})
    refused("POST", "/api/login", 403, "forbidden", {"password": PASSWORD}, headers={"X-Arivu": None}, cookie="")
    refused("POST", "/api/login", 403, "forbidden", {"password": PASSWORD}, headers={"Origin": "null"}, cookie="")
    refused("POST", "/api/login", 413, "too_large", {"password": "a" * 9000}, cookie="")


def sign_in_and_throttle():
    assert api("GET", "/api/session", cookie="") == {"signed_in": False, "password_set": True}
    refused("POST", "/api/login", 400, "bad_request", {"password": PASSWORD, "remember": True}, cookie="")
    refused("POST", "/api/login", 400, "bad_request", {}, cookie="")
    for _ in range(5):
        refused("POST", "/api/login", 401, "wrong_password", {"password": "wrong guess here"}, cookie="")
    began = time.time()
    answer = refused("POST", "/api/login", 429, "wait", {"password": PASSWORD}, cookie="")
    assert answer["seconds"] in (1, 2) and time.time() - began < 0.1, (answer, time.time() - began)
    time.sleep(2.05)
    began = time.time()
    cookies[0] = login()
    print("  login %.0f ms" % ((time.time() - began) * 1000))
    # A success forgets the wrong tries.
    refused("POST", "/api/login", 401, "wrong_password", {"password": "wrong again now"}, cookie="")
    refused("POST", "/api/login", 401, "wrong_password", {"password": "wrong again now"}, cookie="")
    assert api("GET", "/api/session") == {"signed_in": True, "password_set": True}


def memories():
    made = api("POST", "/api/memories", {"title": SECRET_TITLE.replace("[", ""), "text": SECRET_TEXT},
               headers={"Origin": "http://127.0.0.1:%d" % port})
    keys(made, "id version change")
    one = made["id"]
    got = api("GET", "/api/memories/%d" % one)
    keys(got, "id title text version created updated by change trashed merged_into links")
    keys(got["links"], "out incoming not_written")
    assert got["title"] == SECRET_TITLE and got["text"] == SECRET_TEXT and got["by"] is None
    assert got["trashed"] is None and got["merged_into"] is None and got["change"] == made["change"]
    assert got["links"]["not_written"] == ["Nowhere yet"] and abs(got["created"] - time.time()) < 60
    two = api("POST", "/api/memories", {"title": "Second", "text": "See [[%s]]." % "Third"})["id"]
    three = api("POST", "/api/memories", {"title": "Third", "text": "[[Second]] quokka"})["id"]
    got = api("GET", "/api/memories/%d" % two)
    assert got["links"]["out"] == [{"id": three, "title": "Third"}] and got["links"]["incoming"] == [{"id": three, "title": "Third"}]

    taken = refused("POST", "/api/memories", 409, "title_taken", {"title": "second", "text": ""})
    assert taken["id"] == two
    refused("POST", "/api/memories", 400, "title_empty", {"title": " ", "text": ""})
    refused("POST", "/api/memories", 400, "title_bad_char", {"title": "a|b", "text": ""})
    refused("POST", "/api/memories", 413, "text_too_large", {"title": "Big", "text": "a" * 1048577})
    answer = refused("POST", "/api/memories", 400, "bad_request", {"title": "x", "text": "", "colour": 1})
    assert "colour" in answer["error"]["message"]
    refused("POST", "/api/memories", 400, "bad_request", {"title": 5, "text": ""})
    refused("POST", "/api/memories", 400, "bad_request", {"title": "x"})
    refused("POST", "/api/memories", 400, "bad_request", raw=b"[1]")
    refused("POST", "/api/memories", 400, "bad_request", raw=b"{")
    refused("POST", "/api/memories", 400, "bad_request", raw=b"[" * 100000)
    refused("GET", "/api/memories?sort=1", 400, "bad_request")
    refused("GET", "/api/memories?offset=-1", 400, "bad_request")
    refused("GET", "/api/memories?q=%FF", 400, "bad_request")
    refused("GET", "/api/graph?x=1", 400, "bad_request")
    refused("GET", "/api/memories/999", 404, "not_found")
    refused("GET", "/api/memories/abc", 404, "not_found")
    refused("GET", "/api/memories/99999999999999999999", 404, "not_found")
    refused("GET", "/api/nothing", 404, "not_found")
    refused("POST", "/api/nothing/at/all", 404, "not_found", {})
    refused("DELETE", "/api/memories/1", 404, "not_found")
    body = b"x" * (8 * 1024 * 1024 + 1)
    try:
        assert send("POST", "/api/memories", raw=body)[0] == 413
    except (BrokenPipeError, ConnectionResetError):
        pass

    listed = api("GET", "/api/memories")
    keys(listed, "items more")
    keys(listed["items"][0], "id title version updated snippet")
    assert [i["id"] for i in listed["items"]] == [three, two, one] and listed["more"] is False
    page = api("GET", "/api/memories?offset=1&limit=1")
    assert [i["id"] for i in page["items"]] == [two] and page["more"] is True
    found = api("GET", "/api/memories?q=quokka&offset=0&limit=1")
    keys(found["items"][0], "id title version updated snippet")
    assert found["more"] is True and "quokka" in found["items"][0]["snippet"]
    rest = api("GET", "/api/memories?q=QUOKKA&offset=1&limit=5")
    # The other match, then what is linked with a match, since there is room.
    assert rest["more"] is False and rest["items"][0]["id"] != found["items"][0]["id"]
    assert [i["id"] for i in rest["items"][1:]] == [two] and rest["items"][1]["snippet"].startswith("(linked with id ")
    assert api("GET", "/api/memories?q=quokka+zebra")["items"][0]["id"] == one
    assert api("GET", "/api/memories?q=%E0%AE%A4%E0%AE%AE%E0%AE%BF%E0%AE%B4%E0%AF%8D")["items"][0]["id"] == one

    titles = api("GET", "/api/titles?q=se&limit=10")
    assert titles == {"items": [{"id": two, "title": "Second"}]}
    assert len(api("GET", "/api/titles")["items"]) == 3
    assert api("GET", "/api/find?title=THIRD") == {"id": three}
    refused("GET", "/api/find?title=absent", 404, "not_found")
    graph = api("GET", "/api/graph")
    keys(graph, "nodes edges")
    assert graph["nodes"][0] == {"id": one, "title": SECRET_TITLE} and sorted(graph["edges"]) == [[two, three], [three, two]]

    # Change, conflict and undo.
    changed = api("PUT", "/api/memories/%d" % two, {"version": 1, "title": "Renamed"})
    keys(changed, "id version change")
    assert api("GET", "/api/memories/%d" % three)["text"] == "[[Renamed]] quokka"
    conflict = refused("PUT", "/api/memories/%d" % two, 409, "conflict", {"version": 1, "text": "late"})
    keys(conflict["current"], "version title text")
    assert conflict["current"]["version"] == 2 and conflict["current"]["title"] == "Renamed"
    refused("POST", "/api/memories/%d/remove" % two, 409, "conflict", {"version": 1})
    refused("PUT", "/api/memories/%d" % two, 400, "nothing_to_change", {"version": 2})
    refused("PUT", "/api/memories/%d" % two, 400, "bad_request", {"text": "x"})
    text_change = api("PUT", "/api/memories/%d" % two, {"version": 2, "text": "new text"})
    refused("POST", "/api/changes/%d/undo" % changed["change"], 409, "changed_since", {})
    undone = api("POST", "/api/changes/%d/undo" % text_change["change"], {})
    keys(undone, "change")
    assert api("GET", "/api/memories/%d" % two)["text"] == "See [[Third]]."
    refused("POST", "/api/changes/999/undo", 404, "not_found", {})

    history = api("GET", "/api/memories/%d/history?offset=0" % two)
    keys(history, "items more")
    keys(history["items"][0], "version title by time change kind")
    assert [h["kind"] for h in history["items"]] == ["undo", "update", "update", "create"], history
    assert len(api("GET", "/api/memories/%d/history?offset=3" % two)["items"]) == 1
    version = api("GET", "/api/memories/%d/versions/1" % two)
    keys(version, "version title text by time")
    assert version["title"] == "Second"
    refused("GET", "/api/memories/%d/versions/99" % two, 404, "not_found")
    refused("GET", "/api/memories/999/history", 404, "not_found")

    # Trash, restore, purge.
    refused("POST", "/api/memories/%d/purge" % one, 409, "not_in_trash")
    refused("POST", "/api/memories/%d/restore" % one, 409, "not_in_trash", {})
    removed = api("POST", "/api/memories/%d/remove" % one, {"version": 1})
    assert api("GET", "/api/memories/%d" % one)["trashed"] > 0
    refused("PUT", "/api/memories/%d" % one, 409, "in_trash", {"version": 2, "text": "x"})
    trash = api("GET", "/api/trash")
    keys(trash, "items more total")
    keys(trash["items"][0], "id title trashed")
    assert trash["total"] == 1 and trash["items"][0]["title"] == SECRET_TITLE
    back = api("POST", "/api/memories/%d/restore" % one, {"title": "Back again"})
    keys(back, "id version change")
    api("POST", "/api/memories/%d/remove" % one, {"version": back["version"]})
    assert api("POST", "/api/memories/%d/purge" % one) == {"ok": True}
    refused("GET", "/api/memories/%d" % one, 404, "not_found")
    version = api("GET", "/api/memories/%d" % three)["version"]
    api("POST", "/api/memories/%d/remove" % three, {"version": version})
    assert api("POST", "/api/trash/empty", {}) == {"count": 1}
    assert api("GET", "/api/trash") == {"items": [], "more": False, "total": 0}

    changes = api("GET", "/api/changes")
    keys(changes, "items more")
    for row in changes["items"]:
        keys(row, "id kind by time undoes can_undo memories count")
        assert len(row["memories"]) <= 5
    by_id = {row["id"]: row for row in changes["items"]}
    assert changes["items"][0]["kind"] == "empty_trash" and not changes["items"][0]["can_undo"]
    assert by_id[undone["change"]]["undoes"] == text_change["change"] and not by_id[removed["change"]]["can_undo"]
    assert len(api("GET", "/api/changes?offset=1")["items"]) == len(changes["items"]) - 1


def connections():
    assert api("GET", "/api/connections") == {"items": []}
    made = api("POST", "/api/connections", {"name": " Web AI ", "read_only": True})
    keys(made, "id name key")
    assert made["name"] == "Web AI" and made["key"].startswith("arivu_")
    refused("POST", "/api/connections", 409, "name_taken", {"name": "web ai", "read_only": False})
    refused("POST", "/api/connections", 400, "bad_name", {"name": "  ", "read_only": False})
    refused("POST", "/api/connections", 400, "bad_request", {"name": "x"})
    items = api("GET", "/api/connections")["items"]
    keys(items[0], "id name read_only created used off")
    assert items[0]["read_only"] is True and items[0]["used"] is None and items[0]["off"] is None

    # The key works on /mcp, which is as before.
    ask = {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
    mcp = {"Authorization": "Bearer " + made["key"], "Accept": "application/json, text/event-stream", "Mcp-Session-Id": "s1", "X-Arivu": None}
    code, _, answer = send("POST", "/mcp", ask, headers=mcp, cookie="")
    assert code == 200 and b"memory_search" in answer, (code, answer[:300])
    assert send("POST", "/mcp", ask, headers=dict(mcp, Origin="http://127.0.0.1:%d" % port), cookie="")[0] == 403
    assert send("POST", "/mcp", ask, headers={"X-Arivu": "1"})[0] == 401
    assert send("GET", "/mcp", cookie="")[0] == 401
    assert send("PUT", "/mcp", {}, cookie="")[0] == 405
    assert send("GET", "/healthz", cookie="")[0] == 200
    refused("GET", "/api/memories", 401, "signed_out", headers={"Authorization": "Bearer " + made["key"]}, cookie="")

    assert api("POST", "/api/connections/%d/off" % made["id"], {}) == {"ok": True}
    assert api("GET", "/api/connections")["items"][0]["off"] > 0
    assert send("POST", "/mcp", ask, headers=mcp, cookie="")[0] == 401
    refused("POST", "/api/connections/99/off", 404, "not_found", {})


def sessions():
    # Only a hash of each token is stored.
    db = sqlite3.connect(os.path.join(state, "arivu.db"), timeout=10)
    stored = db.execute("SELECT fingerprint FROM session").fetchall()
    record = db.execute("SELECT value FROM setting WHERE name = 'password'").fetchone()[0]
    assert record.startswith("argon2id$47104$6$") and PASSWORD not in record
    assert stored and all(len(f) == 64 and f not in seen_cookies for (f,) in stored)
    other = login()
    assert api("GET", "/api/session", cookie=other)["signed_in"]
    code, got, _ = send("POST", "/api/logout", {}, cookie=other)
    assert code == 200 and "Max-Age=0" in got["set-cookie"]
    refused("GET", "/api/graph", 401, "signed_out", cookie=other)
    # Unused for 31 days.
    old = time.time_ns() - 31 * 86400 * 10**9
    db.execute("UPDATE session SET used = ?", (old,))
    db.commit()
    db.close()
    refused("GET", "/api/graph", 401, "signed_out")
    cookies[0] = login()

    assert set_password("short").returncode == 1
    api("GET", "/api/graph")
    code, shown = typed_password(NEW_PASSWORD, NEW_PASSWORD + "x")
    assert code == 1 and "differ" in shown and NEW_PASSWORD not in shown, shown
    api("GET", "/api/graph")
    code, shown = typed_password(NEW_PASSWORD, NEW_PASSWORD)
    assert code == 0 and "password is set" in shown and NEW_PASSWORD not in shown, shown
    refused("GET", "/api/graph", 401, "signed_out")
    refused("POST", "/api/login", 401, "wrong_password", {"password": PASSWORD}, cookie="")
    cookies[0] = login(NEW_PASSWORD)
    password_is_new[0] = True
    api("GET", "/api/graph")


def https_cookie():
    stop()
    env["ARIVU_HTTPS"] = "1"
    start()
    # Sessions outlive a restart.
    api("GET", "/api/graph")
    got = set_cookies(NEW_PASSWORD)
    assert "Secure" in got["arivu_session"] and "Secure" in got["arivu_browser"]
    stop()
    bad = subprocess.run([binary, "serve"], env=dict(env, ARIVU_HTTPS="yes"), capture_output=True, timeout=20)
    assert bad.returncode == 2 and b"ARIVU_HTTPS" in bad.stderr


def suggestions():
    """Without a model file: words only, said once, and titles named in a text."""
    log.seek(0)
    assert b"search is by words only" in log.read()
    mine = api("POST", "/api/memories", {"title": "Rain barrel", "text": "Beside the Garden Shed."})["id"]
    shed = api("POST", "/api/memories", {"title": "Garden shed", "text": "Green door"})["id"]
    notes = api("POST", "/api/memories", {"title": "Chores", "text": "Empty the rain barrel."})["id"]
    found = api("GET", "/api/memories/%d/related" % mine)
    keys(found, "items")
    keys(found["items"][0], "id title why")
    assert [(i["id"], i["why"]) for i in found["items"]] == [(shed, "names"), (notes, "named")], found
    graph = api("GET", "/api/graph?suggested=1")
    keys(graph, "nodes edges suggested")
    assert sorted(graph["suggested"]) == [[mine, shed], [mine, notes]], graph["suggested"]
    keys(api("GET", "/api/graph?suggested=0"), "nodes edges")
    refused("GET", "/api/graph?suggested=yes", 400, "bad_request")
    refused("GET", "/api/memories/999/related", 404, "not_found")
    refused("POST", "/api/memories/%d/related" % mine, 404, "not_found", {})

    link = "/api/memories/%d/link" % mine
    refused("POST", link, 409, "conflict", {"version": 9, "title": "Garden shed"})
    refused("POST", link, 400, "bad_request", {"title": "Garden shed"})
    refused("POST", link, 403, "forbidden", {"version": 1, "title": "x"}, headers={"X-Arivu": None})
    done = api("POST", link, {"version": 1, "title": "Garden shed"})
    keys(done, "id version change")
    assert done["version"] == 2 and api("GET", "/api/memories/%d" % mine)["text"].endswith("- [[Garden shed]]\n")
    assert [i["id"] for i in api("GET", "/api/memories/%d/related" % mine)["items"]] == [notes]
    for one in [mine, shed, notes]:
        version = api("GET", "/api/memories/%d" % one)["version"]
        api("POST", "/api/memories/%d/remove" % one, {"version": version})
        api("POST", "/api/memories/%d/purge" % one)


FAKE = """#!/usr/bin/env python3
import json, os, sys, time
box = %r
def note(name, data):
    with open(os.path.join(box, name), "wb") as f:
        f.write(data)
request = sys.stdin.buffer.read()
with open(os.path.join(box, "mode")) as f:
    mode = f.read()
parents, pid = [], os.getppid()
while pid > 1 and len(parents) < 4:
    with open("/proc/%%d/cmdline" %% pid, "rb") as f:
        parents.append(f.read().decode("utf-8", "replace"))
    with open("/proc/%%d/stat" %% pid) as f:
        pid = int(f.read().rsplit(") ", 1)[1].split()[1])
with open("/proc/self/status") as f:
    blocked = [line.split()[1] for line in f if line.startswith("SigBlk")][0]
fds = []
for n in os.listdir("/proc/self/fd"):
    try:
        fds.append(os.readlink("/proc/self/fd/" + n))
    except OSError:
        pass
note("seen.json", json.dumps({"argv": sys.argv, "parents": parents, "blocked": blocked, "fds": fds}).encode())
note("request.json", request)
if mode == "slow":
    for _ in range(600):
        if os.path.exists(os.path.join(box, "go")):
            break
        time.sleep(0.05)
if mode in ("slow", "ok"):
    print(json.dumps({"ok": True, "text": "- short\\n- <b>\u0ba4</b>", "cut": mode == "ok", "seconds": 1}))
elif mode == "fail":
    print(json.dumps({"ok": False, "error": "Could not reach the model machine."}))
elif mode == "bad":
    print("Traceback: quokka secret")
elif mode == "crash":
    sys.exit(3)
elif mode == "deep":
    sys.stdout.write("[" * 400000)
elif mode == "huge":
    sys.stdout.write('{"ok":true,"text":"' + "a" * 5000000 + '"}')
"""
HOSTILE = "quokka $(touch PWNED) `touch PWNED`; touch PWNED ' \" \\ | & > PWNED\n-rf * $HOME \u0001 தமிழ்"


def fake_mode(mode):
    with open(os.path.join(box, "mode"), "w") as f:
        f.write(mode)
    for name in ["go", "seen.json", "request.json"]:
        if os.path.exists(os.path.join(box, name)):
            os.remove(os.path.join(box, name))


def seen(name):
    path = os.path.join(box, name)
    for _ in range(300):
        try:
            with open(path, "rb") as f:
                return json.loads(f.read())
        except (OSError, ValueError):
            time.sleep(0.02)
    raise AssertionError("the script did not run: " + name)


def finished(job):
    for _ in range(400):
        got = api("GET", "/api/compact/%d" % job)
        if got["state"] != "running":
            return got
        time.sleep(0.02)
    raise AssertionError("the job did not end")


def job_files():
    folder = os.path.join(state, "compact")
    return sorted(os.listdir(folder)) if os.path.isdir(folder) else []


def compact():
    cookies[0] = login(NEW_PASSWORD)
    os.makedirs(box)
    with open(fake, "w") as f:
        f.write(FAKE % box)
    os.chmod(fake, 0o700)
    one = api("POST", "/api/memories", {"title": "Compact one", "text": HOSTILE})["id"]
    two = api("POST", "/api/memories", {"title": "Compact two", "text": "Second quokka note"})["id"]
    ask = {"ids": [one, two, one], "words": 200}

    for method, path in [("GET", "/api/compact"), ("GET", "/api/compact/1")]:
        refused(method, path, 401, "signed_out", cookie="")
    refused("POST", "/api/compact", 401, "signed_out", ask, cookie="")
    refused("POST", "/api/compact", 403, "forbidden", ask, headers={"X-Arivu": None})
    refused("POST", "/api/compact", 403, "forbidden", ask, headers={"Origin": "http://evil.example"})

    # No settings, or only half of them: not set up.
    for settings in [None, "MODEL_HOST=box.invalid\nMODEL_USER=\n"]:
        if settings:
            with open(model_env, "w") as f:
                f.write(settings)
        got = api("GET", "/api/compact")
        keys(got, "ready instruction words max_bytes job")
        assert got["ready"] is False and got["job"] is None, got
        assert got["words"] == {"min": 150, "max": 2000, "default": 500} and got["max_bytes"] == 80000
        assert got["instruction"].startswith("Compact the text below.") and got["instruction"].count("\n") == 6
        refused("POST", "/api/compact", 503, "not_set_up", ask)
    with open(model_env, "w") as f:
        f.write("MODEL_HOST=SECRET-HOST.invalid\nMODEL_USER=SECRET-USER\n")
    got = api("GET", "/api/compact")
    assert got["ready"] is True and "SECRET" not in json.dumps(got), got
    refused("GET", "/api/compact/1", 404, "not_found")

    for body in [{"ids": [], "words": 200}, {"ids": [one], "words": 149}, {"ids": [one], "words": 2001},
                 {"ids": [one]}, {"words": 200}, {"ids": ["1"], "words": 200}, {"ids": one, "words": 200},
                 {"ids": [one], "words": 200, "focus": "a" * 501}, {"ids": [one], "words": 200, "instruction": "a" * 2001},
                 {"ids": [one], "words": 200, "max_tokens": 9}]:
        refused("POST", "/api/compact", 400, "bad_request", body)
    refused("POST", "/api/compact", 404, "not_found", {"ids": [99999], "words": 200})
    big = api("POST", "/api/memories", {"title": "Compact big", "text": "b" * 80000})["id"]
    refused("POST", "/api/compact", 400, "too_big", {"ids": [big], "words": 200})
    assert job_files() == []

    # Slow: everything else answers, and a second job is refused.
    key = api("POST", "/api/connections", {"name": "Compact AI", "read_only": True})["key"]
    fake_mode("slow")
    began = time.time()
    job = api("POST", "/api/compact", dict(ask, focus=HOSTILE[:80], instruction=""))["id"]
    assert time.time() - began < 2
    request = seen("request.json")
    keys(request, "instruction text max_tokens")
    assert request["max_tokens"] == 500 and request["text"] == "## Compact one\n\n%s\n\n## Compact two\n\nSecond quokka note" % HOSTILE, request
    assert request["instruction"] == api("GET", "/api/compact")["instruction"] + "\nWrite at most about 200 words.\nPay most attention to: " + HOSTILE[:80].strip()
    how = seen("seen.json")
    assert how["argv"] == [fake, model_env], how["argv"]
    assert not any("quokka" in line or "PWNED" in line or "Compact one" in line for line in how["argv"] + how["parents"]), how
    assert int(how["blocked"], 16) == 0, how["blocked"]
    assert not any(t.startswith("socket:") or "arivu.db" in t for t in how["fds"]), how["fds"]
    assert not os.path.exists("PWNED") and not os.path.exists(os.path.join(root, "PWNED"))
    assert os.stat(os.path.join(state, "compact")).st_mode & 0o777 == 0o700
    assert job_files() == ["%d.out" % job, "%d.request" % job], job_files()
    for name in job_files():
        assert os.stat(os.path.join(state, "compact", name)).st_mode & 0o077 == 0, name
    mcp = {"Authorization": "Bearer " + key, "Accept": "application/json, text/event-stream", "Mcp-Session-Id": "s1", "X-Arivu": None}
    search = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "memory_search", "arguments": {"query": "quokka"}}}
    for _ in range(3):
        began = time.time()
        code, _, answer = send("POST", "/mcp", search, headers=mcp, cookie="")
        assert code == 200 and b"Compact two" in answer, (code, answer[:300])
        assert api("GET", "/api/memories?q=quokka")["items"]
        assert send("GET", "/", cookie="")[0] == 200 and send("GET", "/healthz", cookie="")[0] == 200
        got = api("GET", "/api/compact/%d" % job)
        keys(got, "id state seconds")
        assert got["state"] == "running" and time.time() - began < 1, (got, time.time() - began)
        assert api("GET", "/api/compact")["job"]["id"] == job
        refused("POST", "/api/compact", 409, "busy", ask)
        time.sleep(0.4)
    assert api("GET", "/api/compact/%d" % job)["seconds"] >= 1
    open(os.path.join(box, "go"), "w").close()
    got = finished(job)
    keys(got, "id state text seconds cut")
    assert got["state"] == "done" and got["text"] == "- short\n- <b>\u0ba4</b>" and got["cut"] is False, got
    assert api("GET", "/api/compact")["job"] == got and job_files() == []

    ends = {"ok": None, "fail": "Could not reach the model machine.", "bad": "cannot read", "crash": "cannot read",
            "deep": "cannot read", "huge": "far too long"}
    for mode, words in ends.items():
        fake_mode(mode)
        next_job = api("POST", "/api/compact", ask)["id"]
        assert next_job > job
        refused("GET", "/api/compact/%d" % job, 404, "not_found")
        job = next_job
        got = finished(job)
        if words is None:
            assert got["state"] == "done" and got["cut"] is True, got
        else:
            keys(got, "id state message")
            assert got["state"] == "failed" and words in got["message"] and "quokka" not in got["message"], (mode, got)
        assert job_files() == [], (mode, job_files())

    # A script that is not there.
    os.rename(fake, fake + ".away")
    assert api("GET", "/api/compact")["ready"] is False
    refused("POST", "/api/compact", 503, "not_set_up", ask)
    os.rename(fake + ".away", fake)

    # A restart in the middle of a job.
    fake_mode("slow")
    job = api("POST", "/api/compact", ask)["id"]
    seen("request.json")
    stop()
    start()
    got = api("GET", "/api/compact")["job"]
    assert got["id"] == job and got["state"] == "failed" and "restarted" in got["message"], got
    assert job_files() == []
    # The left-over script ends later and disturbs nothing.
    open(os.path.join(box, "go"), "w").close()
    time.sleep(0.3)
    fake_mode("ok")
    assert finished(api("POST", "/api/compact", ask)["id"])["state"] == "done"
    assert job_files() == []


def nothing_private_in_log():
    log.seek(0)
    text = log.read().decode("utf-8", "replace")
    for secret in [PASSWORD, NEW_PASSWORD, "Zebra", "quokka", "Renamed", "Nowhere", "Second", "Web AI", "wrong guess", "arivu_",
                   "SECRET-HOST", "SECRET-USER", "PWNED", "Compact one", "Traceback"] + seen_cookies:
        assert secret not in text, secret


def main():
    os.makedirs(os.path.join(site, "pages"))
    for name, data in [("index.html", b"<!doctype html>\n" + b"<p>Arivu</p>\n" * 50), ("style.css", b"body { margin: 0 }\n" * 30),
                       ("pages/map.js", b"export const a = 1;\n" * 30), ("icons.svg", b"<svg/>" * 40),
                       ("font.woff2", os.urandom(2000)), ("notes.txt", b"TOP-SECRET"), (".hidden.js", b"TOP-SECRET")]:
        with open(os.path.join(site, name), "wb") as f:
            f.write(data)
    with open(os.path.join(root, "secret.js"), "wb") as f:
        f.write(b"TOP-SECRET")
    start()
    assert api("GET", "/api/session", cookie="") == {"signed_in": False, "password_set": False}
    refused("POST", "/api/login", 401, "wrong_password", {"password": PASSWORD}, cookie="")
    done = set_password(PASSWORD)
    assert done.returncode == 0 and PASSWORD.encode() not in done.stdout + done.stderr, done
    for check in [site_files, signed_out_routes, bodies_unread, hosts, sign_in_and_throttle, memories,
                  long_query_and_nul, suggestions, connections, sessions, compact, lockout, https_cookie, nothing_private_in_log]:
        check()
        print("ok " + check.__name__)


began = time.time()
try:
    main()
    print("web checks passed in %.1f s" % (time.time() - began))
finally:
    if server and server.poll() is None:
        server.kill()
        server.wait()
    shutil.rmtree(root, ignore_errors=True)
