#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f repos/onza-docs/docs.oz ]; then
  echo 'The Onza documentation checkout is missing at repos/onza-docs.' >&2
  exit 1
fi
if [ -z "${ONZA_BIN:-}" ]; then
  cargo build --release --bin onza
  export ONZA_BIN="$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)/onza"
fi
export ORKALIO_BIN="$ONZA_BIN"
bash repos/onza-docs/scripts/build.sh
