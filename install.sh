#!/usr/bin/env bash
# Install Smoke (.smoke) — downloads a prebuilt GitHub Release binary in ~1s, or builds from source.
set -euo pipefail

REPO="${SMOKE_REPO:-bujosa/smoke}"
INSTALL_DIR="${SMOKE_INSTALL_DIR:-$HOME/.local/bin}"
FROM_SOURCE="${SMOKE_FROM_SOURCE:-0}"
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
    Linux:x86_64|Linux:amd64)    echo "x86_64-unknown-linux-musl" ;;
    Linux:aarch64|Linux:arm64)   echo "aarch64-unknown-linux-musl" ;;
    *)                           echo "" ;;
  esac
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  fi
}

install_prebuilt() {
  local target url tmp expected actual
  target="$(detect_target)"
  [ -n "$target" ] || return 1
  command -v curl >/dev/null 2>&1 || return 1
  command -v tar >/dev/null 2>&1 || return 1
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' RETURN
  echo "Downloading prebuilt Smoke (${target})…"
  url="https://github.com/${REPO}/releases/latest/download"
  curl -fsSL "$url/smoke-${target}.tar.gz" -o "$tmp/smoke.tar.gz" 2>/dev/null || return 1
  curl -fsSL "$url/SHA256SUMS.txt" -o "$tmp/SHA256SUMS.txt" 2>/dev/null || return 1
  expected="$(awk -v name="smoke-${target}.tar.gz" '$2 == name { print $1 }' "$tmp/SHA256SUMS.txt")"
  actual="$(sha256_of "$tmp/smoke.tar.gz")"
  if [ -z "$actual" ]; then
    echo "Cannot check the download: install sha256sum or shasum." >&2
    rm -rf "$tmp"
    exit 1
  fi
  if [ "$expected" != "$actual" ]; then
    echo "The download does not match its checksum, so nothing was installed." >&2
    echo "Try again. If it happens twice, report it at https://github.com/${REPO}/issues" >&2
    rm -rf "$tmp"
    exit 1
  fi
  tar -xzf "$tmp/smoke.tar.gz" -C "$tmp"
  [ -x "$tmp/smoke" ] || return 1
  mkdir -p "$INSTALL_DIR"
  install -m 755 "$tmp/smoke" "$INSTALL_DIR/smoke"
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
    git clone --depth 1 "https://github.com/${REPO}.git" "$TMP_SRC/smoke"
    SCRIPT_DIR="$TMP_SRC/smoke"
  fi
  echo "Building Smoke from source (0 external crates)…"
  (cd "$SCRIPT_DIR" && cargo build --release --bin smoke --quiet)
  BIN_DIR="$SCRIPT_DIR/target/release"
  if [ ! -x "$BIN_DIR/smoke" ]; then
    echo "Build failed: expected '$BIN_DIR/smoke'." >&2
    exit 1
  fi
  mkdir -p "$INSTALL_DIR"
  install -m 755 "$BIN_DIR/smoke" "$INSTALL_DIR/smoke"
fi

"$INSTALL_DIR/smoke" --version
"$INSTALL_DIR/smoke" doctor || true

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) printf '\nAdd Smoke to your PATH:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" ;;
esac
printf '\nCreate your first app:\n  smoke new simple hello\n  cd hello\n  smoke dev\n'
printf '\nDocs & help:  smoke help   |   Español: smoke help --es\n'
