#!/bin/sh
# Sends one request (stdin) to the model machine over SSH and prints its answer.
# Usage: send.sh [SETTINGS_FILE]   (default: .env in the Arivu folder)
# Signing in wakes a paused machine. It pauses again by itself when nothing uses it.
set -eu
env_file=${1:-$(dirname "$0")/../../.env}
# Read the values as plain text: the file is never run as a script.
value() { sed -n "s/^$1=//p" "$env_file" 2>/dev/null | tail -1 | tr -d '\r"' ; }
fail() { printf '{"ok":false,"error":"%s"}' "$1"; exit 0; }
host=$(value MODEL_HOST); user=$(value MODEL_USER); port=$(value MODEL_PORT); key=$(value MODEL_KEY_FILE)
remote=$(value MODEL_COMMAND)
[ -n "$host" ] && [ -n "$user" ] || fail "The model machine is not set up. Fill in MODEL_HOST and MODEL_USER in .env."
case "$user$host" in -*|*[!A-Za-z0-9._@-]*) fail "MODEL_USER or MODEL_HOST in .env has characters that are not allowed.";; esac
case "${port:=22}" in *[!0-9]*) fail "MODEL_PORT in .env must be a number.";; esac
: "${remote:=python3 /data/workspace/arivu-model/compact.py}"

request=$(mktemp); answer=$(mktemp); errors=$(mktemp)
trap 'rm -f "$request" "$answer" "$errors"' EXIT
cat > "$request"
set -- -p "$port" -o BatchMode=yes -o ConnectTimeout=30 -o StrictHostKeyChecking=accept-new \
  -o ServerAliveInterval=30 -o ServerAliveCountMax=6
[ -z "$key" ] || set -- "$@" -i "$key" -o IdentitiesOnly=yes
for try in 1 2 3 4; do
  code=0
  timeout 1500 ssh "$@" "$user@$host" "$remote" < "$request" > "$answer" 2> "$errors" || code=$?
  [ "$code" = 0 ] && [ -s "$answer" ] && { cat "$answer"; exit 0; }
  # 255 is SSH itself failing, often while the machine is still waking.
  [ "$code" = 255 ] && [ "$try" != 4 ] && { sleep 10; continue; }
  break
done
[ "$code" = 124 ] && fail "The model took too long. Pick fewer memories."
fail "Could not reach the model machine. Check that the key in .env is still valid and the machine is not stopped."
