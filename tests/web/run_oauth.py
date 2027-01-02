#!/usr/bin/env python3
"""Walks the whole sign-in of an app (OAuth) as Claude or ChatGPT would, and every refusal.

python3 -I tests/web/run_oauth.py BINARY

Standard library only. Random port, temporary state folder, made-up names.
"""
import base64, hashlib, http.client, json, os, secrets, shutil, socket, sqlite3, subprocess, sys, tempfile, time
from urllib.parse import parse_qs, quote, urlencode, urlsplit

PASSWORD = "correct horse battery"  # FAKE, made up for tests
PUBLIC = "https://memory.example.test"
NAME = "memory.example.test"
CLAUDE = "https://claude.ai/api/mcp/auth_callback"
CHATGPT = "https://chatgpt.com/connector/oauth/made-up-id"

binary = os.path.abspath(sys.argv[1])
repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
root = tempfile.mkdtemp(prefix="arivu-oauth-")
state = os.path.join(root, "state")
server = None
log = open(os.path.join(root, "server.log"), "w+b")
secrets_seen = [PASSWORD]


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


port = free_port()
base_env = {k: v for k, v in os.environ.items() if not k.startswith("ARIVU_")}
base_env.update(ARIVU_STATE=state, ARIVU_SITE=os.path.join(repo, "web", "site"),
                ARIVU_BIND="127.0.0.1:%d" % port, ARIVU_MODEL=os.path.join(root, "no-model"))


def start(public=PUBLIC):
    global server
    env = dict(base_env)
    if public:
        env["ARIVU_PUBLIC_URL"] = public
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


class Reply:
    def __init__(self, status, headers, body):
        self.status, self.headers, self.body = status, headers, body

    def json(self):
        return json.loads(self.body)

    def header(self, name):
        return ", ".join(v for k, v in self.headers if k.lower() == name)


def call(method, path, body=None, headers=None, host=NAME):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    sent = {"Host": host}
    sent.update(headers or {})
    c.request(method, path, body, sent)
    r = c.getresponse()
    out = Reply(r.status, r.getheaders(), r.read())
    c.close()
    return out


def post_json(path, value, headers=None, host=NAME):
    h = {"Content-Type": "application/json"}
    h.update(headers or {})
    return call("POST", path, json.dumps(value), h, host)


def page_post(path, value, headers=None, host=NAME):
    """As Arivu's own page sends it."""
    h = {"X-Arivu": "1", "Origin": "https://" + host}
    h.update(headers or {})
    return post_json(path, value, h, host)


def form(value, headers=None):
    h = {"Content-Type": "application/x-www-form-urlencoded"}
    h.update(headers or {})
    return call("POST", "/oauth/token", urlencode(value), h)


def register(redirects=(CLAUDE,), name="Claude"):
    r = post_json("/oauth/register", {"redirect_uris": list(redirects), "client_name": name,
                                      "grant_types": ["authorization_code", "refresh_token"],
                                      "token_endpoint_auth_method": "none", "scope": "x"})
    assert r.status == 201, (r.status, r.body)
    return r.json()


def pkce():
    verifier = secrets.token_urlsafe(48)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    return verifier, challenge


def authorize_query(client, challenge, redirect=CLAUDE, **extra):
    q = {"response_type": "code", "client_id": client, "redirect_uri": redirect, "code_challenge": challenge,
         "code_challenge_method": "S256", "state": "st /&=1", "resource": PUBLIC + "/mcp",
         "scope": "memory:read memory:write"}
    q.update(extra)
    return urlencode({k: v for k, v in q.items() if v is not None})


def allow(query, access="write"):
    """The password step: a ticket for Continue, and no code yet."""
    r = page_post("/api/login/connect", {"request": query, "password": PASSWORD, "access": access})
    assert r.status == 200, (r.status, r.body)
    assert set(r.json()) == {"ticket", "seconds"} and r.json()["seconds"] == 600, r.body
    secrets_seen.append(r.json()["ticket"])
    return r


def proceed(query, ticket, **extra):
    return page_post("/api/login/continue", dict(extra, request=query, ticket=ticket))


def approve(client, access="write", redirect=CLAUDE, **extra):
    verifier, challenge = pkce()
    query = authorize_query(client, challenge, redirect, **extra)
    r = allow(query, access)
    done = proceed(query, r.json()["ticket"])
    assert done.status == 200, (done.status, done.body)
    back = done.json()["redirect"]
    assert back.startswith(redirect + "?"), back
    got = parse_qs(urlsplit(back).query)
    assert got["state"] == ["st /&=1"] and got["iss"] == [PUBLIC], got
    code = got["code"][0]
    secrets_seen.append(code)
    return {"grant_type": "authorization_code", "code": code, "redirect_uri": redirect, "client_id": client,
            "code_verifier": verifier, "resource": PUBLIC + "/mcp"}, r


def tokens(exchange):
    r = form(exchange)
    assert r.status == 200, (r.status, r.body)
    assert r.header("cache-control") == "no-store"
    t = r.json()
    assert t["token_type"] == "Bearer" and t["expires_in"] == 3600
    secrets_seen.extend([t["access_token"], t["refresh_token"]])
    return t


def refused(r, error, status=400):
    assert r.status == status and r.json()["error"] == error, (r.status, r.body)


def mcp(token, method, params=None, path="/mcp"):
    body = {"jsonrpc": "2.0", "id": 1, "method": method}
    if params is not None:
        body["params"] = params
    h = {"Accept": "application/json, text/event-stream", "Mcp-Session-Id": "from-an-earlier-start"}
    if token:
        h["Authorization"] = "Bearer " + token
    return post_json(path, body, h)


def answer_of(r):
    assert r.status == 200, (r.status, r.body)
    text = r.body.decode()
    if text.startswith("event:") or text.startswith("data:"):
        text = [l[5:] for l in text.splitlines() if l.startswith("data:")][-1]
    return json.loads(text)["result"]


def tool(token, name, args):
    return answer_of(mcp(token, "tools/call", {"name": name, "arguments": args}))


def names(token):
    return {t["name"] for t in answer_of(mcp(token, "tools/list"))["tools"]}


def sql(statement):
    db = sqlite3.connect(os.path.join(state, "arivu.db"), timeout=10)
    with db:
        rows = db.execute(statement).fetchall()
    db.close()
    return rows


def check_off():
    start(public=None)
    for path in ["/.well-known/oauth-protected-resource", "/.well-known/oauth-protected-resource/mcp",
                 "/.well-known/oauth-authorization-server", "/oauth/authorize"]:
        assert call("GET", path, host="127.0.0.1").status == 404, path
    for path in ["/oauth/register", "/oauth/token"]:
        assert call("POST", path, "{}", host="127.0.0.1").status == 404, path
    r = post_json("/mcp", {}, host="127.0.0.1")
    assert r.status == 401 and r.header("www-authenticate") == "Bearer"
    assert page_post("/api/oauth/ask", {"request": ""}, host="127.0.0.1").status == 401
    assert page_post("/api/login/connect", {"request": ""}, host="127.0.0.1").status == 401
    assert call("GET", "/", host=NAME).status == 403  # the public name means nothing yet
    assert post_json("/mcp", {}, {"Origin": "https://claude.ai"}, "127.0.0.1").status == 403
    assert call("GET", "/", headers={"Cf-Connecting-Ip": "203.0.113.9"}, host="127.0.0.1").status == 200
    stop()


def check_bad_setting():
    for bad in ["http://memory.example.test", "https://memory.example.test/arivu", "memory.example.test"]:
        r = subprocess.run([binary, "serve"], env=dict(base_env, ARIVU_PUBLIC_URL=bad), capture_output=True, timeout=20)
        assert r.returncode == 2 and b"ARIVU_PUBLIC_URL" in r.stderr, (bad, r.stderr)


def check_public_surface():
    for path in ["/", "/index.html", "/app.js", "/start-here.md", "/api/session", "/api/memories", "/api/connections"]:
        assert call("GET", path).status == 404, path
    assert page_post("/api/login", {"password": PASSWORD}).status == 404
    for path in ["/connect.js", "/guide.js", "/guides.js", "/ui.js", "/style.css", "/pages.css"]:
        assert call("GET", path).status == 200, path
    page = call("GET", "/oauth/authorize?client_id=x")
    assert page.status == 200 and b"connect.js" in page.body
    assert "default-src 'none'" in page.header("content-security-policy")
    assert "frame-ancestors 'none'" in page.header("content-security-policy")
    assert not page.header("cross-origin-opener-policy")
    # A private address still serves the whole website.
    assert call("GET", "/", host="127.0.0.1").status == 200
    assert call("GET", "/", host="other.example").status == 403


def check_discovery():
    r = mcp(None, "tools/list")
    assert r.status == 401
    challenge = r.header("www-authenticate")
    assert challenge.startswith('Bearer resource_metadata="%s/.well-known/oauth-protected-resource/mcp"' % PUBLIC), challenge
    assert 'scope="memory:read memory:write"' in challenge
    for path in ["/.well-known/oauth-protected-resource/mcp", "/.well-known/oauth-protected-resource"]:
        meta = call("GET", path).json()
        assert meta["resource"] == PUBLIC + "/mcp" and meta["authorization_servers"] == [PUBLIC]
    server_meta = call("GET", "/.well-known/oauth-authorization-server").json()
    assert server_meta["issuer"] == PUBLIC
    assert server_meta["code_challenge_methods_supported"] == ["S256"]
    assert server_meta["token_endpoint_auth_methods_supported"] == ["none"]
    assert server_meta["authorization_response_iss_parameter_supported"] is True
    for name in ["authorization", "token", "registration"]:
        assert server_meta[name + "_endpoint"].startswith(PUBLIC + "/oauth/")


def check_registration():
    for value in [{}, {"redirect_uris": []}, {"redirect_uris": CLAUDE}, {"redirect_uris": ["http://evil.example/cb"]},
                  {"redirect_uris": ["https://a.example/cb#x"]}, {"redirect_uris": [CLAUDE] * 6},
                  {"redirect_uris": [5]}, {"redirect_uris": ["https://a.example/" + "a" * 400]}]:
        refused(post_json("/oauth/register", value), "invalid_redirect_uri")
    refused(call("POST", "/oauth/register", "not json"), "invalid_client_metadata")
    # Too large is refused from the head, before it is read.
    assert call("POST", "/oauth/register", "x" * 9000).status == 413
    assert call("POST", "/oauth/token", "x" * 9000).status == 413
    assert page_post("/api/login/connect", {"request": "x" * 9000}).status == 413
    # A stranger registering again and again writes nothing.
    register()
    before = sql("SELECT (SELECT count(*) FROM setting), (SELECT count(*) FROM connection)")
    for i in range(200):
        register(name="x" * 500)
    assert sql("SELECT (SELECT count(*) FROM setting), (SELECT count(*) FROM connection)") == before
    made = register(name="A\u202eB")
    assert made["client_name"] == "AB" and made["token_endpoint_auth_method"] == "none"


def check_permission_page(client):
    _, challenge = pkce()
    ask = lambda query: page_post("/api/oauth/ask", {"request": query})
    ok = ask(authorize_query(client, challenge)).json()
    assert ok == {"app": "Claude", "host": "claude.ai", "known": True, "local": False, "may_write": True}, ok
    assert ask(authorize_query(client, challenge, scope="memory:read")).json()["may_write"] is False
    other = register(["https://elsewhere.example/cb"], "Claude")["client_id"]
    assert ask(authorize_query(other, challenge, "https://elsewhere.example/cb")).json()["known"] is False
    # Never sent anywhere: an unknown app, or an address that is not exactly one of its own.
    for query in [authorize_query(client + "x", challenge), authorize_query("abc", challenge),
                  authorize_query(client, challenge, CLAUDE + "/"), authorize_query(client, challenge, "https://evil.example/"),
                  authorize_query(client, challenge) + "&redirect_uri=" + quote(CLAUDE, safe="")]:
        r = ask(query)
        assert r.status == 400 and r.json().get("back") is None, r.body
        assert page_post("/api/login/connect", {"request": query, "password": PASSWORD, "access": "read"}).status == 400
    for extra, error in [({"response_type": "token"}, "unsupported_response_type"),
                         ({"code_challenge": None}, "invalid_request"),
                         ({"code_challenge_method": "plain"}, "invalid_request"),
                         ({"code_challenge_method": None}, "invalid_request"),
                         ({"resource": "https://other.example/mcp"}, "invalid_target")]:
        r = ask(authorize_query(client, challenge, **extra))
        back = parse_qs(urlsplit(r.json()["back"]).query)
        assert r.status == 400 and back["error"] == [error] and back["iss"] == [PUBLIC], r.body

    query = authorize_query(client, challenge)
    body = {"request": query, "password": PASSWORD, "access": "write"}
    assert post_json("/api/login/connect", body).status == 403  # no X-Arivu
    assert page_post("/api/login/connect", body, {"Origin": "https://evil.example"}).status == 403
    assert page_post("/api/oauth/ask", {"request": query}, {"Origin": "https://evil.example"}).status == 403
    assert page_post("/api/login/connect", dict(body, access="admin")).status == 400
    read_only = authorize_query(client, challenge, scope="memory:read")
    assert page_post("/api/login/connect", dict(body, request=read_only)).status == 400
    r = page_post("/api/login/connect", dict(body, password="wrong guess"))  # FAKE
    assert r.status == 401 and r.json()["error"]["code"] == "wrong_password"
    r = page_post("/api/login/connect", {"request": query, "deny": True})
    back = parse_qs(urlsplit(r.json()["redirect"]).query)
    assert r.status == 200 and back["error"] == ["access_denied"] and "code" not in back
    assert sql("SELECT count(*) FROM oauth") == [(0,)]


def expired(r):
    assert r.status == 400 and r.json()["error"]["code"] == "expired", (r.status, r.body)


def check_tickets(client):
    _, challenge = pkce()
    query = authorize_query(client, challenge)
    other = authorize_query(client, challenge, scope="memory:read")
    ticket = allow(query).json()["ticket"]
    # Arivu's own page only.
    body = {"request": query, "ticket": ticket}
    assert post_json("/api/login/continue", body).status == 403
    assert page_post("/api/login/continue", body, {"Origin": "https://evil.example"}).status == 403
    assert page_post("/api/login/continue", dict(body, access="write")).status == 400
    assert proceed(query, ticket).status == 200
    expired(proceed(query, ticket))  # once only
    expired(proceed(query, "A" * 43))  # made up
    expired(proceed(query, ""))
    # Bound to the request it was given for, and one try.
    ticket = allow(query, "read").json()["ticket"]
    expired(proceed(other, ticket))
    expired(proceed(query, ticket))
    ticket = allow(query).json()["ticket"]
    expired(proceed(query + "&x=1", ticket))
    # Cancel on the guide page tells the app no, and uses the ticket up.
    ticket = allow(query).json()["ticket"]
    r = proceed(query, ticket, cancel=True)
    back = parse_qs(urlsplit(r.json()["redirect"]).query)
    assert r.status == 200 and back["error"] == ["access_denied"] and "code" not in back, r.body
    expired(proceed(query, ticket))
    # A password changed in between ends it.
    ticket = allow(query).json()["ticket"]
    (record,), = sql("SELECT value FROM setting WHERE name = 'password'")
    sql("UPDATE setting SET value = 'changed' WHERE name = 'password'")
    expired(proceed(query, ticket))
    sql("UPDATE setting SET value = '%s' WHERE name = 'password'" % record)
    # The 20 newest wait; older ones are forgotten.
    first_ticket = allow(query).json()["ticket"]
    for _ in range(20):
        last_ticket = allow(query).json()["ticket"]
    expired(proceed(query, first_ticket))
    assert proceed(query, last_ticket).status == 200
    assert sql("SELECT count(*) FROM oauth") == [(0,)]


def check_codes(client):
    other = register([CHATGPT], "ChatGPT")["client_id"]
    refused(form({"grant_type": "client_credentials", "client_id": client}), "unsupported_grant_type")
    refused(form({"grant_type": "authorization_code", "client_id": "nobody", "code": "x"}), "invalid_client")
    refused(form({"grant_type": "authorization_code", "client_id": client, "code": "x"}), "invalid_grant")
    for wrong in [{"client_id": other}, {"redirect_uri": CHATGPT}, {"code_verifier": "a" * 43}, {"code_verifier": ""}]:
        exchange, _ = approve(client)
        refused(form(dict(exchange, **wrong)), "invalid_grant")
        refused(form(exchange), "invalid_grant")  # the code was used up
    exchange, _ = approve(client)
    refused(form(dict(exchange, resource="https://other.example/mcp")), "invalid_target")
    assert call("POST", "/oauth/token", urlencode(exchange) + "&code=again").json()["error"] == "invalid_request"
    assert sql("SELECT count(*) FROM oauth") == [(0,)]
    # A code used twice ends what the first use made.
    t = tokens(exchange)
    r = mcp(t["access_token"], "tools/list")
    assert r.status == 200, (r.status, r.body)
    refused(form(exchange), "invalid_grant")
    assert mcp(t["access_token"], "tools/list").status == 401
    refused(form({"grant_type": "refresh_token", "client_id": client, "refresh_token": t["refresh_token"]}), "invalid_grant")


def check_use(client, key):
    exchange, reply = approve(client)
    cookie = reply.header("set-cookie")
    assert cookie.startswith("arivu_browser=") and "Path=/api/login" in cookie and "Secure" in cookie and "HttpOnly" in cookie
    full = tokens(exchange)
    assert full["scope"] == "memory:read memory:write"
    a = full["access_token"]
    assert {"memory_create", "search", "fetch"} <= names(a)
    listed = answer_of(mcp(a, "tools/list"))["tools"]
    assert all(t["annotations"]["readOnlyHint"] == (t["name"] in ("memory_search", "memory_read", "search", "fetch")) for t in listed)
    assert not tool(a, "memory_create", {"title": "Kettle", "text": "Boils water."}).get("isError")
    found = tool(a, "search", {"query": "boils"})
    # Number 1 is the "Start here" memory.
    assert found["structuredContent"]["results"] == [{"id": "2", "title": "Kettle", "url": PUBLIC + "/#/memory/2"}]
    assert json.loads(found["content"][0]["text"]) == found["structuredContent"]
    got = tool(a, "fetch", {"id": "2"})["structuredContent"]
    assert got["text"] == "Boils water." and got["url"] == PUBLIC + "/#/memory/2"

    exchange, _ = approve(register([CHATGPT], "ChatGPT")["client_id"], "read", CHATGPT)
    reader = tokens(exchange)
    assert reader["scope"] == "memory:read"
    assert "memory_create" not in names(reader["access_token"]) and "search" in names(reader["access_token"])
    r = tool(reader["access_token"], "memory_remove", {"id": 2, "version": 1})
    assert r["isError"] and "read only" in r["content"][0]["text"]

    # A token in the address, or a made-up one, is refused.
    assert mcp(None, "tools/list", path="/mcp?access_token=" + a).status == 401
    wrong = mcp("arva_" + "A" * 43, "tools/list")
    assert wrong.status == 401 and "resource_metadata" in wrong.header("www-authenticate")
    assert mcp(full["refresh_token"], "tools/list").status == 401
    # Keys work as before, and see the ten tools only.
    assert "memory_create" in names(key) and "search" not in names(key) and len(names(key)) == 10

    items = call("GET", "/api/connections", headers={"Cookie": session}, host="127.0.0.1").json()
    assert items["public_url"] == PUBLIC
    apps = {i["name"]: i for i in items["items"] if i["app"] and not i["off"]}
    assert set(apps) == {"Claude", "ChatGPT"} and apps["ChatGPT"]["read_only"]
    return full, reader, apps


def check_rotation(client, full):
    ask = {"grant_type": "refresh_token", "client_id": client, "refresh_token": full["refresh_token"],
           "resource": PUBLIC + "/mcp"}
    other = register([CHATGPT])["client_id"]
    refused(form(dict(ask, client_id=other)), "invalid_grant")
    refused(form(dict(ask, refresh_token="arvr_" + "A" * 43)), "invalid_grant")
    next_ = tokens(ask)
    assert next_["refresh_token"] != full["refresh_token"] and next_["access_token"] != full["access_token"]
    assert mcp(full["access_token"], "tools/list").status == 401
    assert mcp(next_["access_token"], "tools/list").status == 200
    refused(form(ask), "invalid_grant")  # repeated at once: refused, nothing ends
    assert mcp(next_["access_token"], "tools/list").status == 200
    sql("UPDATE oauth SET access_until = 1")  # an hour later
    assert mcp(next_["access_token"], "tools/list").status == 401
    last = tokens(dict(ask, refresh_token=next_["refresh_token"]))
    assert mcp(last["access_token"], "tools/list").status == 200
    # Used again long after: taken as stolen.
    sql("UPDATE oauth_spent SET spent = 1")
    refused(form(ask), "invalid_grant")
    assert mcp(last["access_token"], "tools/list").status == 401
    refused(form(dict(ask, refresh_token=last["refresh_token"])), "invalid_grant")


def check_turn_off(client_of_reader, reader, apps):
    r = page_post("/api/connections/%d/off" % apps["ChatGPT"]["id"], {}, {"Cookie": session, "Origin": "http://127.0.0.1"}, "127.0.0.1")
    assert r.status == 200, r.body
    assert mcp(reader["access_token"], "tools/list").status == 401
    refused(form({"grant_type": "refresh_token", "client_id": client_of_reader, "refresh_token": reader["refresh_token"]}),
            "invalid_grant")


def check_origins(token):
    body = {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
    h = {"Accept": "application/json, text/event-stream", "Mcp-Session-Id": "s"}
    for origin in ["https://claude.ai", "https://chatgpt.com", PUBLIC]:
        r = post_json("/mcp", body, dict(h, Origin=origin, Authorization="Bearer " + token))
        assert r.status == 200 and not r.header("access-control-allow-origin"), (origin, r.status)
        assert post_json("/mcp", body, dict(h, Origin=origin)).status == 401
    for origin in ["https://evil.example", "https://claude.ai.evil.example", "http://claude.ai", "null", ""]:
        assert post_json("/mcp", body, dict(h, Origin=origin, Authorization="Bearer " + token)).status == 403, origin
    log.seek(0)
    assert b"event=origin_refused" in log.read()


def check_from_cloudflare():
    cf = {"Cf-Connecting-Ip": "203.0.113.9"}
    for host in ["127.0.0.1", "localhost", "other.example"]:
        for path in ["/", "/app.js", "/api/session", "/api/memories"]:
            assert call("GET", path, headers=cf, host=host).status == 404, (host, path)
        assert page_post("/api/login", {"password": PASSWORD}, cf, host).status == 404
        assert call("GET", "/.well-known/oauth-authorization-server", headers=cf, host=host).status == 200


def check_preselected():
    script = call("GET", "/connect.js").body.decode()
    assert "choice('write', 'Read and change your memories', false)" in script
    assert "choice('read', 'Read your memories only', true)" in script


def check_full_name():
    made = register(name="Full")["client_id"]
    for i in range(50):
        name = "Full" if i == 0 else "Full %d" % (i + 1)
        sql("INSERT INTO connection (name, fold, fingerprint, permission, created) VALUES ('%s', '%s', 'f%d', 'read', 1)"
            % (name, name.lower(), i))
    _, challenge = pkce()
    r = page_post("/api/login/connect", {"request": authorize_query(made, challenge), "password": PASSWORD, "access": "read"})
    assert r.status == 409 and r.json()["error"]["code"] == "too_many_apps", r.body
    assert "Connected AIs" in r.json()["error"]["message"]
    sql("DELETE FROM connection WHERE name LIKE 'Full%'")


def check_renewals():
    client = register()["client_id"]
    exchange, _ = approve(client)
    t = tokens(exchange)
    for i in range(10):
        t = tokens({"grant_type": "refresh_token", "client_id": client, "refresh_token": t["refresh_token"]})
    r = form({"grant_type": "refresh_token", "client_id": client, "refresh_token": t["refresh_token"]})
    refused(r, "temporarily_unavailable", 429)
    assert r.header("retry-after") and mcp(t["access_token"], "tools/list").status == 200


def check_new_password(key):
    client = register()["client_id"]
    exchange, _ = approve(client)
    t = tokens(exchange)
    waiting, _ = approve(client)
    r = subprocess.run([binary, "password"], env=base_env, input=(PASSWORD + "\n").encode(), capture_output=True, timeout=30)
    assert r.returncode == 0 and b"turned off" in r.stderr, r.stderr
    assert mcp(t["access_token"], "tools/list").status == 401
    refused(form({"grant_type": "refresh_token", "client_id": client, "refresh_token": t["refresh_token"]}), "invalid_grant")
    refused(form(waiting), "invalid_grant")
    assert mcp(key, "tools/list").status == 200
    assert sql("SELECT count(*) FROM connection WHERE off IS NULL AND fingerprint LIKE 'oauth:%'") == [(0,)]


def check_guessing():
    _, challenge = pkce()
    query = authorize_query(register()["client_id"], challenge)
    body = {"request": query, "password": "a wrong guess", "access": "read"}
    statuses = [page_post("/api/login/connect", body).status for _ in range(7)]
    assert statuses[:5] == [401] * 5 and statuses[5:] == [429] * 2, statuses
    # Strangers on the public name do not make the owner wait at a private address.
    r = page_post("/api/login", {"password": PASSWORD}, {"Origin": "http://127.0.0.1"}, "127.0.0.1")
    assert r.status == 200, r.body


try:
    os.makedirs(state, mode=0o700)
    check_bad_setting()
    r = subprocess.run([binary, "password"], env=base_env, input=(PASSWORD + "\n").encode(), capture_output=True, timeout=30)
    assert r.returncode == 0, r.stderr
    key = subprocess.run([binary, "key", "add", "Laptop"], env=base_env, capture_output=True, timeout=30).stdout.decode().strip()
    print_ = lambda name: print("ok " + name)
    check_off(); print_("off_without_a_public_address")
    start()
    r = page_post("/api/login", {"password": PASSWORD}, {"Origin": "http://127.0.0.1"}, "127.0.0.1")
    assert r.status == 200
    session = r.header("set-cookie").split(";")[0]
    assert session.startswith("arivu_session=") and "Secure" not in r.header("set-cookie")
    check_public_surface(); print_("public_surface")
    check_discovery(); print_("discovery")
    check_registration(); print_("registration")
    client = register()["client_id"]
    check_permission_page(client); print_("permission_page")
    check_tickets(client); print_("tickets")
    check_codes(client); print_("codes")
    full, reader, apps = check_use(client, key); print_("use")
    stop(); start()
    assert mcp(full["access_token"], "tools/list").status == 200
    print_("tokens_and_client_ids_outlive_a_restart")
    check_rotation(client, full); print_("rotation")
    # The reader's client id is needed for its refresh: register and approve another.
    chat = register([CHATGPT], "ChatGPT")["client_id"]
    exchange, _ = approve(chat, "read", CHATGPT)
    second = tokens(exchange)
    items = call("GET", "/api/connections", headers={"Cookie": session}, host="127.0.0.1").json()["items"]
    latest = [i for i in items if i["app"] and not i["off"] and i["name"] == "ChatGPT 2"]
    check_turn_off(chat, second, {"ChatGPT": latest[0]}); print_("turned_off_at_once")
    check_origins(key); print_("origins")
    check_from_cloudflare(); print_("from_cloudflare")
    check_preselected(); print_("read_only_preselected")
    check_full_name(); print_("a_full_name")
    check_renewals(); print_("renewals_limited")
    check_new_password(key); print_("new_password_ends_apps")
    check_guessing(); print_("guessing")

    stored = b"".join(open(os.path.join(state, f), "rb").read() for f in os.listdir(state) if f.startswith("arivu.db"))
    log.seek(0)
    said = log.read()
    for secret in secrets_seen:
        assert secret.encode() not in said, "a secret is in the log"
        assert secret.encode() not in stored, "a secret is stored as it is"
    assert b"Claude" not in said and b"Kettle" not in said
    print_("only_fingerprints_stored_and_nothing_private_logged")
    stop()
    print("oauth checks passed")
finally:
    if server and server.poll() is None:
        server.kill()
    shutil.rmtree(root, ignore_errors=True)
