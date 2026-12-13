#!/usr/bin/env bash
# Build the local Orkalio compiler and the compatible Toco and Aether commands.
set -euo pipefail

INSTALL_DIR="${ORKALIO_INSTALL_DIR:-${TOCO_INSTALL_DIR:-${AETHER_INSTALL_DIR:-$HOME/.orkalio/bin}}}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)"
if [ ! -f "$SCRIPT_DIR/Cargo.toml" ]; then
  TMP_SRC="$(mktemp -d)"
  trap 'rm -rf "$TMP_SRC"' EXIT
  git clone --depth 1 https://github.com/bujosa/orkalio.git "$TMP_SRC/orkalio"
  SCRIPT_DIR="$TMP_SRC/orkalio"
fi

echo "Building Orkalio, Toco and Aether…"
(cd "$SCRIPT_DIR" && cargo build --release --bins --quiet)
BIN_DIR="$SCRIPT_DIR/target/release"
if [ ! -x "$BIN_DIR/orkalio" ]; then
  echo "Use the development checkout that includes Orkalio." >&2
  exit 1
fi
mkdir -p "$INSTALL_DIR"
for bin in orkalio toco aether; do
  install -m 755 "$BIN_DIR/$bin" "$INSTALL_DIR/$bin"
  "$INSTALL_DIR/$bin" --version
done
"$INSTALL_DIR/orkalio" doctor || true

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) printf '\nAdd the compiler directory to your PATH\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" ;;
esac
printf '\nCreate your first app\n  orkalio new hello\n  cd hello\n  orkalio dev\n'
printf '\nHelp    orkalio help\nEspañol    orkalio help --es\n'
