#!/usr/bin/env bash
# Aether (.ae) v1.0.0 Installer — Zero-Dependency Rust Full-Stack Compiler
set -euo pipefail

INSTALL_DIR="${AETHER_INSTALL_DIR:-$HOME/.aether/bin}"
mkdir -p "$INSTALL_DIR"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)"

if [ -f "$SCRIPT_DIR/Cargo.toml" ]; then
  echo "✦ Building Aether v1.0.0 release compiler (0 external Rust crates)..."
  (cd "$SCRIPT_DIR" && cargo build --release --quiet)
  cp "$SCRIPT_DIR/target/release/aether" "$INSTALL_DIR/aether"
  chmod +x "$INSTALL_DIR/aether"
else
  TMP_SRC="$(mktemp -d)"
  trap 'rm -rf "$TMP_SRC"' EXIT
  echo "✦ Cloning Aether compiler..."
  git clone --depth 1 https://github.com/bujosa/aether.git "$TMP_SRC/aether"
  (cd "$TMP_SRC/aether" && cargo build --release --quiet)
  cp "$TMP_SRC/aether/target/release/aether" "$INSTALL_DIR/aether"
  chmod +x "$INSTALL_DIR/aether"
fi

echo "✓ Installed Aether to $INSTALL_DIR/aether"
"$INSTALL_DIR/aether" --version
"$INSTALL_DIR/aether" doctor || true

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    echo ""
    echo "Add Aether to your PATH:"
    echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
    ;;
esac
