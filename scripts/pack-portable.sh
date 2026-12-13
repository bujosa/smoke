#!/usr/bin/env bash
# Assemble previously compiled and tested artifacts. Nothing is published.
set -euo pipefail
cd "$(dirname "$0")/.."
target="$PWD/target"
base="$target/orkalio-macos-arm64.zip"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
kit="$stage/Orkalio"
mkdir -p "$kit/bin"
unzip -q "$base" -x '*/bin/*' -d "$stage"
cp -R "$stage/orkalio-macos-arm64/." "$kit/"
install -m 755 "$target/orkalio-macos-universal" "$kit/bin/orkalio-macos"
install -m 755 "$target/windows/x86_64-pc-windows-gnu/release/orkalio.exe" "$kit/bin/orkalio.exe"
for arch in aarch64 x86_64; do
  install -m 755 "$target/$arch-unknown-linux-musl/release/orkalio" "$kit/bin/orkalio-linux-$arch"
done
cat > "$kit/bin/orkalio" <<'LAUNCHER'
#!/bin/sh
set -eu
base=$(CDPATH='' cd "$(dirname "$0")" && pwd)
case "$(uname -s)/$(uname -m)" in
  Darwin/arm64|Darwin/x86_64) exec "$base/orkalio-macos" "$@" ;;
  Linux/aarch64|Linux/arm64) exec "$base/orkalio-linux-aarch64" "$@" ;;
  Linux/x86_64|Linux/amd64) exec "$base/orkalio-linux-x86_64" "$@" ;;
  *) echo "Orkalio requires macOS or Linux on ARM64 or x86-64." >&2; exit 1 ;;
esac
LAUNCHER
chmod 755 "$kit/bin/orkalio"
python3 scripts/pack-source.py
cp "$target/orkalio-fuentes.zip" docs/ESTADO.md "$kit/"
cp -R "$target/Marea.app" "$target/Orbita.app" "$kit/"
(
  cd "$kit"
  codesign --verify --strict Marea.app
  codesign --verify --strict Orbita.app
  codesign --verify --strict bin/orkalio-macos
  ./bin/orkalio run examples/hola.oki --strict | grep -Fx 'Hello, world!'
  ./bin/orkalio verify examples/genericos.oki --strict --out "$stage/demo"
  node scripts/check-mcp.mjs
  shasum -a 256 bin/* orkalio-fuentes.zip *.vsix Marea.app/Contents/MacOS/Marea Orbita.app/Contents/MacOS/Orbita > SHA256SUMS
)
(cd "$stage" && zip -qr Orkalio.zip Orkalio)
install -m 644 "$stage/Orkalio.zip" "$target/Orkalio.zip"
unzip -tq "$target/Orkalio.zip"
