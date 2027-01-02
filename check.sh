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
python3 -I tests/web/run_web.py "$e2e/arivu"
# Apps that sign in: the whole flow and its refusals.
python3 -I tests/web/run_oauth.py "$e2e/arivu"
# Search quality on the samples; says SKIPPED without the model file.
python3 -I tests/quality/run_quality.py "$e2e/arivu"
# A backup while the server saves, and a restore into an empty folder.
python3 -I tests/ops/run_backup.py "$e2e/arivu"
# The "Start here" memory is made once.
python3 -I tests/ops/run_start_here.py "$e2e/arivu"
# The pages' Markdown reader. It is the only check that needs Node.
if command -v node >/dev/null; then
    node tests/web/markdown_test.mjs
else
    echo "WARNING: node is not installed, so the Markdown checks of the website were skipped"
fi
[[ -f state/model/arivu-embed-v1.bin ]] || echo "WARNING: model file missing, so the model checks were skipped"
