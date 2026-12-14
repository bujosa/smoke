#!/usr/bin/env bash
# Install Orkalio (plus compatible Aether and Toco aliases).
# Downloads a prebuilt GitHub Release binary in ~1s when available, or builds from source.
set -euo pipefail

REPO="${ORKALIO_REPO:-bujosa/orkalio}"
INSTALL_DIR="${ORKALIO_INSTALL_DIR:-${TOCO_INSTALL_DIR:-${AETHER_INSTALL_DIR:-$HOME/.orkalio/bin}}}"
FROM_SOURCE="${ORKALIO_FROM_SOURCE:-0}"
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
  url="https://github.com/${REPO}/releases/latest/download/orkalio-${target}.tar.gz"
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' RETURN
  echo "Downloading prebuilt Orkalio (${target})…"
  if ! curl -fsSL "$url" -o "$tmp/orkalio.tar.gz" 2>/dev/null; then
    return 1
  fi
  tar -xzf "$tmp/orkalio.tar.gz" -C "$tmp"
  [ -x "$tmp/orkalio" ] || return 1
  mkdir -p "$INSTALL_DIR"
  for bin in orkalio toco aether; do
    if [ -x "$tmp/$bin" ]; then
      install -m 755 "$tmp/$bin" "$INSTALL_DIR/$bin"
    fi
  done
  return 0
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)"
INSTALLED=0

# Prefer 1-second prebuilt binary unless building inside a local dev checkout or --source requested.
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
    git clone --depth 1 "https://github.com/${REPO}.git" "$TMP_SRC/orkalio"
    SCRIPT_DIR="$TMP_SRC/orkalio"
  fi
  echo "Building Orkalio, Toco, and Aether from source (0 external crates)…"
  (cd "$SCRIPT_DIR" && cargo build --release --bins --quiet)
  BIN_DIR="$SCRIPT_DIR/target/release"
  if [ ! -x "$BIN_DIR/orkalio" ]; then
    echo "Build failed: expected '$BIN_DIR/orkalio'." >&2
    exit 1
  fi
  mkdir -p "$INSTALL_DIR"
  for bin in orkalio toco aether; do
    install -m 755 "$BIN_DIR/$bin" "$INSTALL_DIR/$bin"
  done
fi

for bin in orkalio toco aether; do
  if [ -x "$INSTALL_DIR/$bin" ]; then
    "$INSTALL_DIR/$bin" --version
  fi
done
"$INSTALL_DIR/orkalio" doctor || true

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) printf '\nAdd Orkalio to your PATH:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" ;;
esac
printf '\nCreate your first app:\n  orkalio new hello\n  cd hello\n  orkalio dev\n'
printf '\nDocs & help:  orkalio help   |   Español: orkalio help --es\n'
