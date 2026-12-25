#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
name=__APP__
app="$name.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.onza.$name</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleExecutable</key><string>$name</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
__PLIST__
</dict></plist>
PLIST
sources=(Program.swift Runtime.swift Controls.swift Source.swift Host.swift __MODULES__)
options=(-swift-version 6 -target "$(uname -m)-apple-macosx14.0" -parse-as-library __FLAGS__)
if [[ ${1:-} == test ]]; then
    swiftc "${options[@]}" -D SMOKE_TEST "${sources[@]}" -o tests
    ./tests
    exit
fi
swiftc "${options[@]}" -O "${sources[@]}" -o "$contents/MacOS/$name"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $PWD/$app"
