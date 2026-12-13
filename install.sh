#!/bin/sh
set -eu

# Arivu (second-brain) installer for: curl -fsSL <URL> | sh
REPO="${ARIVU_REPO:-EswaranS-06/Arivu}"
VERSION="${ARIVU_VERSION:-latest}"
INSTALL_DIR="${ARIVU_INSTALL_DIR:-/usr/local/bin}"
BIN_NAME="second-brain"

log() {
  printf '[install] %s\n' "$*"
}

err() {
  printf '[install] ERROR: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || err "Required command not found: $1"
}

detect_os() {
  os="$(uname -s)"
  case "$os" in
    Linux) echo "linux" ;;
    *) err "Unsupported OS: $os (only Linux is supported)" ;;
  esac
}

detect_target() {
  arch="$(uname -m)"
  case "$arch" in
    x86_64|amd64) echo "x86_64-unknown-linux-gnu" ;;
    aarch64|arm64) echo "aarch64-unknown-linux-gnu" ;;
    *) err "Unsupported architecture: $arch" ;;
  esac
}

verify_sha256() {
  file="$1"
  sha_file="$2"
  expected="$(awk '{print $1}' "$sha_file")"
  [ -n "$expected" ] || err "Empty checksum in $sha_file"

  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$file" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$file" | awk '{print $1}')"
  else
    err "Neither sha256sum nor shasum found for SHA256 verification"
  fi

  if [ "$expected" != "$actual" ]; then
    err "SHA256 mismatch: expected $expected, got $actual"
  fi
  log "SHA256 verified: $actual"
}

main() {
  need_cmd curl
  need_cmd tar
  need_cmd awk

  detect_os >/dev/null
  target="$(detect_target)"

  if [ "$VERSION" = "latest" ]; then
    base_url="https://github.com/${REPO}/releases/latest/download"
  else
    base_url="https://github.com/${REPO}/releases/download/${VERSION}"
  fi

  archive_name="${BIN_NAME}-${target}.tar.gz"
  url="${base_url}/${archive_name}"
  sha_url="${url}.sha256"

  tmpdir="$(mktemp -d)"
  trap 'rm -rf "$tmpdir"' EXIT

  archive="${tmpdir}/${archive_name}"
  sha_file="${tmpdir}/${archive_name}.sha256"

  log "Downloading ${url}"
  curl -fsSL "$url" -o "$archive"
  log "Downloading ${sha_url}"
  curl -fsSL "$sha_url" -o "$sha_file"

  verify_sha256 "$archive" "$sha_file"

  tar -xzf "$archive" -C "$tmpdir"
  [ -f "${tmpdir}/${BIN_NAME}" ] || err "Archive did not contain ${BIN_NAME}"

  dest="${INSTALL_DIR}/${BIN_NAME}"
  if [ -w "$INSTALL_DIR" ]; then
    install -m 755 "${tmpdir}/${BIN_NAME}" "$dest"
  elif command -v sudo >/dev/null 2>&1; then
    sudo install -m 755 "${tmpdir}/${BIN_NAME}" "$dest"
  else
    err "No write permission to ${INSTALL_DIR} and sudo is not available"
  fi

  log "Installed ${BIN_NAME} to ${dest}"
  log "Next: run 'sudo scripts/arivu.sh install' to set up the systemd service."
}

main "$@"
