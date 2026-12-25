#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f repos/onza-docs/docs.oz ]; then
  echo 'The Smoke documentation checkout is missing at repos/onza-docs.' >&2
  exit 1
fi
if [ -z "${SMOKE_BIN:-}" ]; then
  cargo build --release --bin smoke
  export SMOKE_BIN="$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)/smoke"
fi
# The documentation repository still reads the earlier names.
export ONZA_BIN="$SMOKE_BIN" ORKALIO_BIN="$SMOKE_BIN"
bash repos/onza-docs/scripts/build.sh
