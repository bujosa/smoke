#!/usr/bin/env bash
# Run a Linux build of the compiler on an old distribution and on one without glibc.
set -euo pipefail
binary="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
for image in debian:11-slim alpine:3.20; do
  echo "== $image"
  docker run --rm -v "$binary:/usr/local/bin/smoke:ro" "$image" sh -euc '
    smoke --version
    cd /tmp
    smoke new minimal hello
    cd hello
    smoke check
  '
done
