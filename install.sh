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
  from_dir=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --from)
        [ $# -ge 2 ] || err "--from requires a directory argument"
        from_dir="$2"
        shift 2
        ;;
      -h|--help)
        echo "Usage: $0 [--from <local_dir>]"
        exit 0
        ;;
      *)
        err "Unknown argument: $1"
        ;;
    esac
  done

  need_cmd tar
  need_cmd awk

  detect_os >/dev/null
  target="$(detect_target)"

  archive_name="${BIN_NAME}-${target}.tar.gz"

  tmpdir="$(mktemp -d)"
  trap 'rm -rf "$tmpdir"' EXIT

  archive="${tmpdir}/${archive_name}"
  sha_file="${tmpdir}/${archive_name}.sha256"

  if [ -n "$from_dir" ]; then
    [ -d "$from_dir" ] || err "Local directory not found: $from_dir"
    if [ -f "${from_dir}/${archive_name}" ]; then
      cp "${from_dir}/${archive_name}" "$archive"
      if [ -f "${from_dir}/${archive_name}.sha256" ]; then
        cp "${from_dir}/${archive_name}.sha256" "$sha_file"
        verify_sha256 "$archive" "$sha_file"
      fi
      tar -xzf "$archive" -C "$tmpdir"
    elif [ -f "${from_dir}/${BIN_NAME}" ]; then
      cp "${from_dir}/${BIN_NAME}" "${tmpdir}/${BIN_NAME}"
    else
      err "Neither ${archive_name} nor ${BIN_NAME} found in ${from_dir}"
    fi
  else
    need_cmd curl
    if [ "$VERSION" = "latest" ]; then
      base_url="https://github.com/${REPO}/releases/latest/download"
    else
      base_url="https://github.com/${REPO}/releases/download/${VERSION}"
    fi

    url="${base_url}/${archive_name}"
    sha_url="${url}.sha256"

    log "Downloading ${url}"
    curl -fsSL "$url" -o "$archive"
    log "Downloading ${sha_url}"
    curl -fsSL "$sha_url" -o "$sha_file"

    verify_sha256 "$archive" "$sha_file"

    tar -xzf "$archive" -C "$tmpdir"
  fi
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
  install_ocr_deps
  log "Next: run 'sudo scripts/arivu.sh install' to set up the systemd service."
}

install_ocr_deps() {
  if command -v tesseract >/dev/null 2>&1 && command -v pdftotext >/dev/null 2>&1; then
    return 0
  fi
  if command -v apt-get >/dev/null 2>&1; then
    log "Installing OCR/PDF dependencies (tesseract-ocr, poppler-utils)..."
    if [ "$(id -u)" -eq 0 ]; then
      apt-get update -qq && apt-get install -y -qq tesseract-ocr poppler-utils || log "Warning: failed to install tesseract-ocr / poppler-utils"
    elif command -v sudo >/dev/null 2>&1; then
      sudo apt-get update -qq && sudo apt-get install -y -qq tesseract-ocr poppler-utils || log "Warning: failed to install tesseract-ocr / poppler-utils"
    else
      log "Warning: please install tesseract-ocr and poppler-utils for PDF/image OCR support."
    fi
  else
    log "Warning: please install tesseract-ocr and poppler-utils for PDF/image OCR support."
  fi
}

main "$@"
