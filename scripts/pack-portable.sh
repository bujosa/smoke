#!/usr/bin/env bash
# Assemble previously compiled and tested artifacts. Nothing is published.
set -euo pipefail
cd "$(dirname "$0")/.."
target="$PWD/target"
base="$target/smoke-macos-arm64.zip"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
kit="$stage/Smoke"
mkdir -p "$kit/bin"
unzip -q "$base" -x '*/bin/*' -d "$stage"
cp -R "$stage/smoke-macos-arm64/." "$kit/"
install -m 755 "$target/smoke-macos-universal" "$kit/bin/smoke-macos"
install -m 755 "$target/windows/x86_64-pc-windows-gnu/release/smoke.exe" "$kit/bin/smoke.exe"
for arch in aarch64 x86_64; do
  install -m 755 "$target/$arch-unknown-linux-musl/release/smoke" "$kit/bin/smoke-linux-$arch"
done
cat > "$kit/bin/smoke" <<'LAUNCHER'
#!/bin/sh
set -eu
base=$(CDPATH='' cd "$(dirname "$0")" && pwd)
case "$(uname -s)/$(uname -m)" in
  Darwin/arm64|Darwin/x86_64) exec "$base/smoke-macos" "$@" ;;
  Linux/aarch64|Linux/arm64) exec "$base/smoke-linux-aarch64" "$@" ;;
  Linux/x86_64|Linux/amd64) exec "$base/smoke-linux-x86_64" "$@" ;;
  *) echo "Smoke requires macOS or Linux on ARM64 or x86-64." >&2; exit 1 ;;
esac
LAUNCHER
chmod 755 "$kit/bin/smoke"
python3 scripts/pack-source.py
cp "$target/smoke-fuentes.zip" docs/ESTADO.md "$kit/"
cp -R "$target/Marea.app" "$target/Orbita.app" "$kit/"
(
  cd "$kit"
  codesign --verify --strict Marea.app
  codesign --verify --strict Orbita.app
  codesign --verify --strict bin/smoke-macos
  ./bin/smoke run examples/hola.smoke --strict | grep -Fx 'Hello, world!'
  ./bin/smoke verify examples/genericos.smoke --strict --out "$stage/demo"
  node scripts/check-mcp.mjs
  shasum -a 256 bin/* smoke-fuentes.zip *.vsix Marea.app/Contents/MacOS/Marea Orbita.app/Contents/MacOS/Orbita > SHA256SUMS
)
(cd "$stage" && zip -qr Smoke.zip Smoke)
install -m 644 "$stage/Smoke.zip" "$target/Smoke.zip"
unzip -tq "$target/Smoke.zip"
