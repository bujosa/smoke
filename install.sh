#!/usr/bin/env bash
# Install Onza (.oz) — downloads a prebuilt GitHub Release binary in ~1s, or builds from source.
set -euo pipefail

REPO="${ONZA_REPO:-bujosa/onza}"
INSTALL_DIR="${ONZA_INSTALL_DIR:-$HOME/.local/bin}"
FROM_SOURCE="${ONZA_FROM_SOURCE:-0}"
for arg in "$@"; do
  if [ "$arg" = "--source" ]; then
    FROM_SOURCE="1"
  fi
done

detect_target() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os:$arch" in
    Darwin:arm64|Darwin:aarch64) echo "aarch64-apple-darwin" ;;
    Darwin:x86_64)               echo "x86_64-apple-darwin" ;;
    Linux:x86_64|Linux:amd64)    echo "x86_64-unknown-linux-gnu" ;;
    Linux:aarch64|Linux:arm64)   echo "aarch64-unknown-linux-gnu" ;;
    *)                           echo "" ;;
  esac
}

install_prebuilt() {
  local target url tmp
  target="$(detect_target)"
  [ -n "$target" ] || return 1
  command -v curl >/dev/null 2>&1 || return 1
  command -v tar >/dev/null 2>&1 || return 1
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' RETURN
  echo "Downloading prebuilt Onza (${target})…"
  url="https://github.com/${REPO}/releases/latest/download/onza-${target}.tar.gz"
  if ! curl -fsSL "$url" -o "$tmp/onza.tar.gz" 2>/dev/null; then
    return 1
  fi
  tar -xzf "$tmp/onza.tar.gz" -C "$tmp"
  [ -x "$tmp/onza" ] || return 1
  mkdir -p "$INSTALL_DIR"
  install -m 755 "$tmp/onza" "$INSTALL_DIR/onza"
  return 0
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)"
INSTALLED=0

if [ "$FROM_SOURCE" != "1" ] && [ ! -f "$SCRIPT_DIR/Cargo.toml" ]; then
  if install_prebuilt; then
    INSTALLED=1
  else
    echo "No prebuilt release found for this platform yet; falling back to source build…"
  fi
fi

if [ "$INSTALLED" != "1" ]; then
  if [ ! -f "$SCRIPT_DIR/Cargo.toml" ]; then
    TMP_SRC="$(mktemp -d)"
    trap 'rm -rf "$TMP_SRC"' EXIT
    git clone --depth 1 "https://github.com/${REPO}.git" "$TMP_SRC/onza"
    SCRIPT_DIR="$TMP_SRC/onza"
  fi
  echo "Building Onza from source (0 external crates)…"
  (cd "$SCRIPT_DIR" && cargo build --release --bin onza --quiet)
  BIN_DIR="$SCRIPT_DIR/target/release"
  if [ ! -x "$BIN_DIR/onza" ]; then
    echo "Build failed: expected '$BIN_DIR/onza'." >&2
    exit 1
  fi
  mkdir -p "$INSTALL_DIR"
  install -m 755 "$BIN_DIR/onza" "$INSTALL_DIR/onza"
fi

"$INSTALL_DIR/onza" --version
"$INSTALL_DIR/onza" doctor || true

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) printf '\nAdd Onza to your PATH:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" ;;
esac
printf '\nCreate your first app:\n  onza new simple hello\n  cd hello\n  onza dev\n'
printf '\nDocs & help:  onza help   |   Español: onza help --es\n'
