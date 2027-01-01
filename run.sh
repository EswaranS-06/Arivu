#!/usr/bin/env bash
# Builds Arivu if the source changed, then runs it: ./run.sh, or ./run.sh key list.
# Settings: ARIVU_BIND, ARIVU_STATE.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
export PATH="$HOME/.local/share/arivu-blood/bin:$PATH"

if [[ ! -x build/arivu ]] || [[ -n "$(find app auth core mcp_tools workspace.blood package.lock -newer build/arivu -print -quit)" ]]; then
    mkdir -p build
    blood build app.main --release -o build/arivu >&2
fi
exec build/arivu "$@"
