#!/usr/bin/env bash
# Builds the program on this machine, then the Docker image arivu:latest.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")/.."
export PATH="$HOME/.local/share/arivu-blood/bin:$PATH"

mkdir -p build/model
blood build app.main --release -o build/arivu
model="${ARIVU_MODEL:-state/model/arivu-embed-v1.bin}"
rm -f build/model/arivu-embed-v1.bin
if [[ -f "$model" ]]; then
    cp "$model" build/model/arivu-embed-v1.bin
    chmod 644 build/model/arivu-embed-v1.bin
else
    echo "WARNING: no model file at $model, so the image searches by words only"
fi
docker build -t arivu:latest .
