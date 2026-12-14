#!/usr/bin/env bash
set -euo pipefail

# Start or restart Arivu test server + Cloudflare Quick Tunnel on a test machine.
# Usage: ./scripts/start_test.sh

sudo systemctl start arivu-test.service
sudo systemctl restart arivu-tunnel.service
sleep 4

URL="$(sudo journalctl -u arivu-tunnel.service -n 50 --no-pager | grep -oE 'https://[a-z0-9-]+\.trycloudflare\.com' | tail -n 1)"
if [ -z "$URL" ]; then
  echo "ERROR: Could not find trycloudflare.com URL in arivu-tunnel logs." >&2
  exit 1
fi

echo "URL: ${URL}/ui/setup"
curl -sI --max-time 10 "${URL}/ui/setup" | head -n 5
echo "--- Setup Code ---"
sudo journalctl -u arivu-test.service -n 50 --no-pager | grep -i "SETUP CODE" | tail -n 1 || true
