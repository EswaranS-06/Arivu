#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

if [ -f .env ]; then
  set -a
  # shellcheck disable=SC1091
  source .env
  set +a
fi

export BIND_ADDR="${BIND_ADDR:-127.0.0.1:8000}"
export ALLOWED_HOSTS="${ALLOWED_HOSTS:-127.0.0.1:8000,localhost:8000}"
export DATA_DIR="${DATA_DIR:-./data}"

if [ ! -f "$DATA_DIR/token.sha256" ]; then
  echo "Missing $DATA_DIR/token.sha256. Run ./target/release/second-brain init-token in an interactive terminal first." >&2
  exit 1
fi

exec ./target/release/second-brain serve