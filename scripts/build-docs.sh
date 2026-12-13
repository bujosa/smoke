#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f repos/aether-docs/docs.oki ]; then
  echo 'The Orkalio documentation checkout is missing at repos/aether-docs.' >&2
  exit 1
fi
if [ -z "${ORKALIO_BIN:-}" ]; then
  cargo build --release --bin orkalio
  export ORKALIO_BIN="$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)/orkalio"
fi
bash repos/aether-docs/scripts/build.sh
