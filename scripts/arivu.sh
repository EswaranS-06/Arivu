#!/usr/bin/env bash
set -euo pipefail

# Arivu (second-brain) systemd service manager
# Usage: arivu.sh <install|uninstall|start|stop|restart|status|logs|update> [options]

SERVICE_NAME="${ARIVU_SERVICE_NAME:-arivu}"
ARIVU_USER="${ARIVU_USER:-arivu}"
ARIVU_GROUP="${ARIVU_GROUP:-arivu}"
BIN_PATH="${ARIVU_BIN_PATH:-/usr/local/bin/second-brain}"
DATA_DIR="${ARIVU_DATA_DIR:-/var/lib/arivu}"
CONFIG_DIR="${ARIVU_CONFIG_DIR:-/etc/arivu}"
ENV_FILE="${ARIVU_ENV_FILE:-$CONFIG_DIR/arivu.env}"
SERVICE_FILE="${ARIVU_SERVICE_FILE:-/etc/systemd/system/${SERVICE_NAME}.service}"
REPO="${ARIVU_REPO:-EswaranS-06/Arivu}"

log() {
  printf '[arivu] %s\n' "$*"
}

err() {
  printf '[arivu] ERROR: %s\n' "$*" >&2
}

require_root() {
  if [ "$(id -u)" -ne 0 ]; then
    err "This command must be run as root (try: sudo $0 $*)"
    exit 1
  fi
}

detect_target() {
  local arch
  arch="$(uname -m)"
  case "$arch" in
    x86_64|amd64) echo "x86_64-unknown-linux-gnu" ;;
    aarch64|arm64) echo "aarch64-unknown-linux-gnu" ;;
    *)
      err "Unsupported architecture: $arch"
      exit 1
      ;;
  esac
}

verify_sha256() {
  local file="$1"
  local sha_file="$2"
  local expected actual

  expected="$(awk '{print $1}' "$sha_file")"
  if [ -z "$expected" ]; then
    err "Empty checksum in $sha_file"
    return 1
  fi

  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$file" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$file" | awk '{print $1}')"
  else
    err "Neither sha256sum nor shasum found"
    return 1
  fi

  if [ "$expected" != "$actual" ]; then
    err "SHA256 mismatch: expected $expected, got $actual"
    return 1
  fi
}

ensure_user() {
  if ! id -u "$ARIVU_USER" >/dev/null 2>&1; then
    log "Creating system user $ARIVU_USER"
    useradd --system --no-create-home --shell /usr/sbin/nologin "$ARIVU_USER"
  fi
}

write_env_file() {
  mkdir -p "$CONFIG_DIR"
  if [ -f "$ENV_FILE" ]; then
    log "Existing env file found at $ENV_FILE; preserving it"
    chmod 600 "$ENV_FILE"
    chown "$ARIVU_USER:$ARIVU_GROUP" "$ENV_FILE"
    return 0
  fi

  log "Writing default env file to $ENV_FILE (mode 600)"
  cat > "$ENV_FILE" <<EOF
BIND_ADDR=127.0.0.1:8000
ALLOWED_HOSTS=127.0.0.1:8000,localhost:8000
DATA_DIR=$DATA_DIR
MODEL_CACHE_DIR=$DATA_DIR/models
USER_ID=default
SEARCH_MODE=hybrid
GATE_TYPE=g4d
LOW_MATCH_THRESHOLD=0.90
GATE_SOFT=1
EOF
  chmod 600 "$ENV_FILE"
  chown "$ARIVU_USER:$ARIVU_GROUP" "$ENV_FILE"
}

write_service_file() {
  log "Writing systemd unit $SERVICE_FILE"
  cat > "$SERVICE_FILE" <<EOF
[Unit]
Description=Arivu (second-brain) MCP Memory Server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=$ARIVU_USER
Group=$ARIVU_GROUP
EnvironmentFile=$ENV_FILE
WorkingDirectory=$DATA_DIR
ExecStart=$BIN_PATH serve
Restart=always
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true
ReadWritePaths=$DATA_DIR

[Install]
WantedBy=multi-user.target
EOF
  chmod 644 "$SERVICE_FILE"
}

cmd_install() {
  require_root "$@"
  if [ ! -x "$BIN_PATH" ]; then
    err "Binary not found or not executable at $BIN_PATH. Install it first (e.g. via install.sh)."
    exit 1
  fi

  ensure_user

  mkdir -p "$DATA_DIR" "$DATA_DIR/models"
  chown -R "$ARIVU_USER:$ARIVU_GROUP" "$DATA_DIR"
  chmod 700 "$DATA_DIR"

  write_env_file

  if [ ! -f "$DATA_DIR/token.sha256" ]; then
    log "Initializing bearer token (non-existing token.sha256)"
    su -s /bin/sh "$ARIVU_USER" -c "DATA_DIR='$DATA_DIR' '$BIN_PATH' init-token"
  else
    log "Existing token found at $DATA_DIR/token.sha256; never overwriting"
  fi

  write_service_file
  systemctl daemon-reload
  systemctl enable "$SERVICE_NAME"
  systemctl restart "$SERVICE_NAME"
  log "Installed and started $SERVICE_NAME"
}

cmd_uninstall() {
  require_root "$@"
  local purge=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --purge) purge=1 ;;
      *)
        err "Unknown option for uninstall: $1"
        exit 1
        ;;
    esac
    shift
  done

  if systemctl list-unit-files | grep -q "^${SERVICE_NAME}\.service"; then
    systemctl stop "$SERVICE_NAME" || true
    systemctl disable "$SERVICE_NAME" || true
  fi

  if [ -f "$SERVICE_FILE" ]; then
    rm -f "$SERVICE_FILE"
    systemctl daemon-reload
  fi

  if [ -f "$BIN_PATH" ]; then
    rm -f "$BIN_PATH"
  fi

  if [ "$purge" -eq 1 ]; then
    printf "WARNING: This will permanently delete %s and %s (including DB and tokens).\n" "$DATA_DIR" "$CONFIG_DIR"
    printf "Type 'PURGE' to confirm: "
    local confirm=""
    if ! read -r confirm; then
      err "No confirmation received; aborting purge"
      exit 1
    fi
    if [ "$confirm" != "PURGE" ]; then
      err "Confirmation did not match 'PURGE'; aborting purge"
      exit 1
    fi
    rm -rf "$DATA_DIR" "$CONFIG_DIR"
    log "Purged data and configuration"
  else
    log "Uninstalled service and binary. Data preserved at $DATA_DIR and $CONFIG_DIR"
  fi
}

cmd_start() {
  require_root "$@"
  systemctl start "$SERVICE_NAME"
}

cmd_stop() {
  require_root "$@"
  systemctl stop "$SERVICE_NAME"
}

cmd_restart() {
  require_root "$@"
  systemctl restart "$SERVICE_NAME"
}

cmd_status() {
  systemctl status "$SERVICE_NAME" --no-pager
}

cmd_logs() {
  journalctl -u "$SERVICE_NAME" -n 100 -f
}

cmd_update() {
  require_root "$@"
  local version="${1:-latest}"
  local target url sha_url tmpdir archive sha_file backup

  if [ ! -f "$BIN_PATH" ]; then
    err "Existing binary not found at $BIN_PATH"
    exit 1
  fi

  target="$(detect_target)"
  if [ "$version" = "latest" ]; then
    url="https://github.com/${REPO}/releases/latest/download/second-brain-${target}.tar.gz"
    sha_url="${url}.sha256"
  else
    url="https://github.com/${REPO}/releases/download/${version}/second-brain-${target}.tar.gz"
    sha_url="${url}.sha256"
  fi

  tmpdir="$(mktemp -d)"
  trap 'rm -rf "$tmpdir"' EXIT

  archive="$tmpdir/second-brain.tar.gz"
  sha_file="$tmpdir/second-brain.tar.gz.sha256"

  log "Downloading $url"
  curl -fsSL "$url" -o "$archive"
  curl -fsSL "$sha_url" -o "$sha_file"
  verify_sha256 "$archive" "$sha_file"

  tar -xzf "$archive" -C "$tmpdir"
  if [ ! -f "$tmpdir/second-brain" ]; then
    err "Downloaded archive did not contain second-brain binary"
    exit 1
  fi

  backup="${BIN_PATH}.bak.$(date +%Y%m%d%H%M%S)"
  log "Backing up $BIN_PATH to $backup"
  cp -p "$BIN_PATH" "$backup"

  rollback() {
    err "Update failed; rolling back to $backup"
    cp -p "$backup" "$BIN_PATH"
    chmod 755 "$BIN_PATH"
    systemctl restart "$SERVICE_NAME" || true
    exit 1
  }

  install -m 755 "$tmpdir/second-brain" "$BIN_PATH" || rollback
  if ! systemctl restart "$SERVICE_NAME"; then
    rollback
  fi

  sleep 2
  if ! systemctl is-active --quiet "$SERVICE_NAME"; then
    rollback
  fi

  log "Updated $SERVICE_NAME successfully (backup kept at $backup)"
}

usage() {
  cat <<EOF
Usage: $(basename "$0") <command> [args]

Commands:
  install            Install systemd service, env file (mode 600), and init token if missing
  uninstall [--purge] Stop/disable service and remove binary (keeps data unless --purge)
  start              Start the $SERVICE_NAME service
  stop               Stop the $SERVICE_NAME service
  restart            Restart the $SERVICE_NAME service
  status             Show systemd service status
  logs               Follow journald logs for $SERVICE_NAME
  update [version]   Download release, verify SHA256, backup binary, restart, rollback on failure
EOF
}

main() {
  if [ $# -lt 1 ]; then
    usage
    exit 1
  fi

  local cmd="$1"
  shift

  case "$cmd" in
    install) cmd_install "$@" ;;
    uninstall) cmd_uninstall "$@" ;;
    start) cmd_start "$@" ;;
    stop) cmd_stop "$@" ;;
    restart) cmd_restart "$@" ;;
    status) cmd_status "$@" ;;
    logs) cmd_logs "$@" ;;
    update) cmd_update "$@" ;;
    -h|--help|help) usage ;;
    *)
      err "Unknown command: $cmd"
      usage
      exit 1
      ;;
  esac
}

main "$@"
