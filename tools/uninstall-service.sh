#!/usr/bin/env bash
# Stops and removes what install-service.sh made: tools/uninstall-service.sh [--name NAME]
# Your memories, backups and the settings file are kept.
set -euo pipefail
name=arivu
if (($#)); then
    [[ $# == 2 && $1 == --name && $2 =~ ^[A-Za-z0-9_-]+$ ]] || { echo "use: $0 [--name NAME]" >&2; exit 2; }
    name="$2"
fi
units="${HOME:?}/.config/systemd/user"
systemctl --user disable --now --quiet "$name.service" "$name-backup.timer" 2>/dev/null || true
systemctl --user stop "$name-backup.service" 2>/dev/null || true
rm -f "${units:?}/${name:?}.service" "${units:?}/${name:?}-backup.service" "${units:?}/${name:?}-backup.timer"
systemctl --user daemon-reload
systemctl --user reset-failed "$name.service" "$name-backup.service" 2>/dev/null || true
echo "Removed $name. Kept: your memories, backups and ~/.config/arivu/$name.env"
