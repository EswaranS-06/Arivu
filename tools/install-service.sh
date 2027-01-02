#!/usr/bin/env bash
# Makes Arivu start by itself, and back itself up every night, with systemd user units.
#
#   tools/install-service.sh [--bind ADDRESS:PORT] [--state FOLDER] [--backup-dir FOLDER]
#                            [--name NAME] [--binary PROGRAM]
#
# Settings are kept outside the Arivu folder, in ~/.config/arivu/NAME.env.
# Options change that file; without them an existing file is left as it is.
set -euo pipefail
repo="$(dirname "$(dirname "$(readlink -f "$0")")")"
name=arivu binary="" bind="" state="" backups=""
while (($#)); do
    case "$1" in
        --bind | --state | --backup-dir | --name | --binary)
            (($# >= 2)) || { echo "$1 needs a value" >&2; exit 2; }
            case "$1" in
                --bind) bind="$2" ;;
                --state) state="$(realpath -m "$2")" ;;
                --backup-dir) backups="$(realpath -m "$2")" ;;
                --name) name="$2" ;;
                --binary) binary="$(realpath "$2")" ;;
            esac
            shift 2 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done
[[ $name =~ ^[A-Za-z0-9_-]+$ ]] || { echo "--name may hold letters, digits, - and _" >&2; exit 2; }
[[ "$repo$binary" != *[[:space:]%\"\\\$]* ]] || { echo "the Arivu folder's path may not hold spaces or % \" \\ \$" >&2; exit 1; }
systemctl --user show-environment >/dev/null || { echo "systemd user services are not available here" >&2; exit 1; }

if [[ -z $binary ]]; then
    "$repo/run.sh" help >/dev/null # builds build/arivu if the source changed
    binary="$repo/build/arivu"
fi
[[ -x $binary ]] || { echo "no program at $binary" >&2; exit 1; }

settings="${HOME:?}/.config/arivu/$name.env"
units="${HOME:?}/.config/systemd/user"
mkdir -p -m 700 "$(dirname "$settings")"
mkdir -p "$units"
if [[ ! -f $settings ]]; then
    (umask 077; printf '%s\n' "# Arivu's settings. After a change: systemctl --user restart $name" >"$settings")
    bind="${bind:-127.0.0.1:9010}"
fi
put() { # NAME VALUE: sets one line of the settings file; an empty value changes nothing
    [[ -n $2 ]] || return 0
    local rest
    rest="$(grep -v "^$1=" "$settings" || true)"
    printf '%s\n%s=%s\n' "$rest" "$1" "$2" >"$settings"
}
put ARIVU_BIND "$bind"
put ARIVU_STATE "$state"
put ARIVU_BACKUP_DIR "$backups"

cat >"$units/$name.service" <<UNIT
[Unit]
Description=Arivu memory server
# Never give up: a private network address may not be there yet after a reboot.
StartLimitIntervalSec=0

[Service]
WorkingDirectory=$repo
EnvironmentFile=$settings
ExecStart=$binary serve
Restart=always
RestartSec=5
UMask=0077

[Install]
WantedBy=default.target
UNIT
cat >"$units/$name-backup.service" <<UNIT
[Unit]
Description=Arivu backup

[Service]
Type=oneshot
WorkingDirectory=$repo
EnvironmentFile=$settings
ExecStart=/usr/bin/python3 -I $repo/tools/backup.py
UMask=0077
UNIT
cat >"$units/$name-backup.timer" <<UNIT
[Unit]
Description=Arivu backup every night

[Timer]
OnCalendar=*-*-* 02:30:00
# A night when the computer was off is made up after it starts.
Persistent=true

[Install]
WantedBy=timers.target
UNIT

systemctl --user daemon-reload
systemctl --user enable --quiet "$name.service" "$name-backup.timer"
systemctl --user restart "$name.service" "$name-backup.timer"
loginctl show-user "$(id -un)" -p Linger 2>/dev/null | grep -q '=yes' ||
    echo "To start after a reboot without signing in, run: sudo loginctl enable-linger $(id -un)"

address="$(sed -n 's/^ARIVU_BIND=//p' "$settings" | tail -n 1)"
for _ in $(seq 20); do
    sleep 0.5
    # The unit must be the one answering, not another program on the same port.
    if [[ "$(systemctl --user show -p SubState --value "$name.service")" == running ]] &&
        curl -fsS --max-time 2 "http://${address:-127.0.0.1:9010}/healthz" >/dev/null 2>&1; then
        echo "$name is running on http://${address:-127.0.0.1:9010}, with a backup every night."
        exit 0
    fi
done
echo "$name is installed but does not answer yet. It tries again every 5 seconds."
echo "See why: journalctl --user -u $name -n 20"
exit 1
