#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
name='__APP__'
contents="$name.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
cp index.html styles.css app.js "$contents/Resources/"
__MODULES__
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.onza.$name</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleExecutable</key><string>$name</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>NSHighResolutionCapable</key><true/>
__PLIST__
</dict></plist>
PLIST
plutil -lint "$contents/Info.plist"
swiftc -swift-version 6 -O __FLAGS__ Host.swift main.swift -o "$contents/MacOS/$name"
codesign --force --sign - "$name.app"
codesign --verify --strict "$name.app"
echo "Built $PWD/$name.app"
