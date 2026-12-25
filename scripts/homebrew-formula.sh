#!/usr/bin/env bash
# Print the Homebrew formula of a release: homebrew-formula.sh <version> <SHA256SUMS.txt>
set -euo pipefail
version="$1"
sums="$2"
formula="$(cat "$(dirname "$0")/../packaging/homebrew/smoke.rb")"
formula="$(printf '%s\n' "$formula" | sed -e '1,2d' -e "s/@version@/$version/g")"
for target in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl; do
  digest="$(awk -v name="smoke-$target.tar.gz" '$2 == name { print $1 }' "$sums")"
  if [ "${#digest}" != 64 ]; then
    echo "No checksum for $target in $sums" >&2
    exit 1
  fi
  formula="${formula//@$target@/$digest}"
done
printf '%s\n' "$formula"
