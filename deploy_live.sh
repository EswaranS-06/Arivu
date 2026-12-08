#!/usr/bin/env bash
# Deploy Arivu (second-brain) release binary to LIVE_DIR (port 8000).
# Supports `--check` (read-only copy test on port 8001; never touches live data or token.sha256).
# NEVER touches data/token.sha256. Review before running.
set -euo pipefail

WORK_DIR="${WORK_DIR:-$(cd "$(dirname "$0")" && pwd)}"
LIVE_DIR="${LIVE_DIR:-${WORK_DIR}}"
TMP_ROOT="${TMP_ROOT:-/tmp}"
BACKUP_ROOT="${BACKUP_ROOT:-${TMP_ROOT}/arivu-backups}"
ALLOWED_HOSTS="${ALLOWED_HOSTS:-127.0.0.1:8000,localhost:8000}"

if [[ "${1:-}" == "--check" ]]; then
  echo "=== --check: Read-only copy verification on 127.0.0.1:8001 ==="
  CHK_DIR="${TMP_ROOT}/arivu_live_check"
  rm -rf "${CHK_DIR}"
  mkdir -p "${CHK_DIR}"
  chmod 700 "${CHK_DIR}"

  for f in memory.db memory.db-wal memory.db-shm; do
    if [[ -f "${LIVE_DIR}/data/${f}" ]]; then
      cp -a "${LIVE_DIR}/data/${f}" "${CHK_DIR}/"
    fi
  done
  ln -sfn "${LIVE_DIR}/data/models" "${CHK_DIR}/models"

  CHK_TOK="$(openssl rand -hex 32)"
  printf '%s' "${CHK_TOK}" | sha256sum | awk '{print $1}' > "${CHK_DIR}/token.sha256"
  chmod 600 "${CHK_DIR}/token.sha256"
  export CHK_TOK CHK_DIR

  BEFORE_COUNT="$(python3 -c 'import sqlite3, os; c=sqlite3.connect(os.environ["CHK_DIR"]+"/memory.db"); print(c.execute("SELECT COUNT(*) FROM notes").fetchone()[0])')"

  BIND_ADDR="127.0.0.1:8001" \
  ALLOWED_HOSTS="127.0.0.1:8001,localhost:8001" \
  DATA_DIR="${CHK_DIR}" \
  SEARCH_MODE="${SEARCH_MODE:-hybrid}" \
  GATE_TYPE="${GATE_TYPE:-g4d}" \
  LOW_MATCH_THRESHOLD="${LOW_MATCH_THRESHOLD:-0.90}" \
  GATE_SOFT="${GATE_SOFT:-1}" \
  GATE_W="${GATE_W:--4.0,5.0,2.5,1.5}" \
  "${WORK_DIR}/target/release/second-brain" serve > "${CHK_DIR}/server.log" 2>&1 &
  CHK_PID=$!

  cleanup_chk() {
    kill "${CHK_PID}" 2>/dev/null || true
    wait "${CHK_PID}" 2>/dev/null || true
    rm -rf "${CHK_DIR}"
  }
  trap cleanup_chk EXIT

  READY=0
  for _ in $(seq 1 40); do
    CODE="$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:8001/mcp -H 'Content-Type: application/json' -d '{}' || true)"
    if [[ "${CODE}" == "401" ]]; then
      READY=1
      break
    fi
    sleep 0.25
  done
  test "${READY}" -eq 1 || { echo "Server failed to start:"; cat "${CHK_DIR}/server.log" >&2; exit 1; }

  python3 - <<'PY'
import json, os, sqlite3, urllib.request
tok = os.environ["CHK_TOK"]
chk_dir = os.environ["CHK_DIR"]
sid = None
def rpc(method, params, is_notif=False):
    global sid
    hdrs = {"Authorization": f"Bearer {tok}", "Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
    if sid: hdrs["Mcp-Session-Id"] = sid
    body = {"jsonrpc": "2.0", "method": method}
    if params is not None: body["params"] = params
    if not is_notif: body["id"] = 1
    with urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:8001/mcp", data=json.dumps(body).encode(), headers=hdrs), timeout=10) as r:
        if r.headers.get("Mcp-Session-Id"): sid = r.headers.get("Mcp-Session-Id")
        raw = r.read().decode()
        if is_notif or not raw.strip(): return {}
        for line in raw.splitlines():
            if line.startswith("data:") and line[5:].strip(): return json.loads(line[5:].strip())
        return json.loads(raw)

rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "chk", "version": "1"}})
rpc("notifications/initialized", None, is_notif=True)
tl = rpc("tools/list", {})
tl_tok = len(json.dumps(tl)) / 4.0
assert tl_tok <= 480, f"tools/list too large: {tl_tok}"
for q in ["test", "notes", "rust"]:
    res = rpc("tools/call", {"name": "memory_search", "arguments": {"query": q, "limit": 3}})
    assert "result" in res

c = sqlite3.connect(chk_dir + "/memory.db")
after_count = c.execute("SELECT COUNT(*) FROM notes").fetchone()[0]
cols = [r[1] for r in c.execute("PRAGMA table_info(notes)").fetchall()]
assert "status" in cols and "content_hash" in cols
print(f"CHECK_OK tools_list_tok={tl_tok:.1f} after_count={after_count}")
PY
  AFTER_COUNT="$(python3 -c 'import sqlite3, os; c=sqlite3.connect(os.environ["CHK_DIR"]+"/memory.db"); print(c.execute("SELECT COUNT(*) FROM notes").fetchone()[0])')"
  test "${BEFORE_COUNT}" = "${AFTER_COUNT}"
  echo "PASS: migration verified, notes=${BEFORE_COUNT}==${AFTER_COUNT}, 3 searches OK, live data & token.sha256 untouched."
  exit 0
fi

BACKUP_DIR="${BACKUP_ROOT}/$(date +%Y%m%d-%H%M%S)"

echo "=== 1. Pre-flight checks ==="
test -x "${WORK_DIR}/target/release/second-brain"
test -f "${LIVE_DIR}/data/token.sha256"
TOKEN_META_BEFORE="$(stat -c '%Y:%s' "${LIVE_DIR}/data/token.sha256")"

echo "=== 2. Backup live SQLite DB & old binary ==="
mkdir -p "${BACKUP_DIR}"
chmod 700 "${BACKUP_DIR}"
for f in memory.db memory.db-wal memory.db-shm; do
  if [[ -f "${LIVE_DIR}/data/${f}" ]]; then
    cp -a "${LIVE_DIR}/data/${f}" "${BACKUP_DIR}/"
  fi
done
if [[ -f "${LIVE_DIR}/target/release/second-brain" ]]; then
  cp -a "${LIVE_DIR}/target/release/second-brain" "${LIVE_DIR}/target/release/second-brain.old"
fi
echo "DB backed up to ${BACKUP_DIR}; old binary saved as second-brain.old"

echo "=== 3. Stop live server on port 8000 ==="
LIVE_PIDS="$(pgrep -f "${LIVE_DIR}/target/release/second-brain" || true)"
if [[ -n "${LIVE_PIDS}" ]]; then
  kill ${LIVE_PIDS}
  sleep 2
fi

echo "=== 4. Copy release binary ==="
cp -f "${WORK_DIR}/target/release/second-brain" "${LIVE_DIR}/target/release/second-brain"
chmod 755 "${LIVE_DIR}/target/release/second-brain"

echo "=== 5. Start live server with ./start.sh ==="
cd "${LIVE_DIR}"
export ALLOWED_HOSTS
export SEARCH_MODE="${SEARCH_MODE:-hybrid}"
export GATE_TYPE="${GATE_TYPE:-g4d}"
export LOW_MATCH_THRESHOLD="${LOW_MATCH_THRESHOLD:-0.90}"
export GATE_SOFT="${GATE_SOFT:-1}"
export GATE_W="${GATE_W:--4.0,5.0,2.5,1.5}"
export CHUNK_TOKENS="${CHUNK_TOKENS:-400}"
export CHUNK_CONTEXT="${CHUNK_CONTEXT:-1}"
export EMBED_MODEL="${EMBED_MODEL:-bge-small}"
export EMBED_BATCH="${EMBED_BATCH:-16}"
export EMBED_SORT="${EMBED_SORT:-1}"
export IMPORT_EXCLUDE_HEADINGS="${IMPORT_EXCLUDE_HEADINGS:-change log,changelog}"
export IMPORT_TERMS="${IMPORT_TERMS:-0}"
export RATE_LIMIT_PER_MIN="${RATE_LIMIT_PER_MIN:-60}"
export RATE_BURST="${RATE_BURST:-30}"
export TRUST_PROXY="${TRUST_PROXY:-0}"
setsid ./start.sh >> "${LIVE_DIR}/data/server.log" 2>&1 < /dev/null &
sleep 3

echo "=== 6. Local curl checks ==="
CODE_UNAUTH="$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:8000/mcp -H 'Content-Type: application/json' -d '{}')"
CODE_BAD_HOST="$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:8000/mcp -H 'Host: evil.example.com' -H 'Content-Type: application/json' -d '{}')"
echo "no-auth -> HTTP ${CODE_UNAUTH} (expected 401)"
echo "bad-Host -> HTTP ${CODE_BAD_HOST} (expected 403)"
test "${CODE_UNAUTH}" = "401"
test "${CODE_BAD_HOST}" = "403"

TOKEN_META_AFTER="$(stat -c '%Y:%s' "${LIVE_DIR}/data/token.sha256")"
test "${TOKEN_META_BEFORE}" = "${TOKEN_META_AFTER}"
echo "Deploy OK. data/token.sha256 untouched."

# === ROLLBACK STEPS (manual) ===
# 1. pkill -f "${LIVE_DIR}/target/release/second-brain" || true
# 2. cp -f "${LIVE_DIR}/target/release/second-brain.old" "${LIVE_DIR}/target/release/second-brain"
# 3. cp -a "${BACKUP_DIR}"/memory.db* "${LIVE_DIR}/data/"
# 4. cd "${LIVE_DIR}" && setsid ./start.sh >> "${LIVE_DIR}/data/server.log" 2>&1 < /dev/null &
