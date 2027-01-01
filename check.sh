#!/usr/bin/env bash
# Every check in one command. Blood 0.0.30 has no format check.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
export PATH="$HOME/.local/share/arivu-blood/bin:$PATH"

blood check
blood lint
blood test
python3 -I tests/samples/check_data.py
# End to end, against a release build in a folder of its own.
e2e="$(mktemp -d)"
trap 'rm -rf "$e2e"' EXIT
blood build app.main --release -o "$e2e/arivu"
python3 -I tests/mcp/run_mcp.py "$e2e/arivu"
[[ -f state/model/arivu-embed-v1.bin ]] || echo "WARNING: model file missing, so the model checks were skipped"
