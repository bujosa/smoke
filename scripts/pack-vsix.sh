#!/usr/bin/env bash
# Zero-dependency VS Code / Cursor .vsix packager for Smoke (0 npm / 0 vsce required)
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
EXT_DIR="$ROOT_DIR/editors/vscode"
VERSION="$(node -p 'require(process.argv[1]).version' "$EXT_DIR/package.json")"
OUT_VSIX="${1:-$EXT_DIR/smoke-vscode-${VERSION}.vsix}"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p "$STAGE/extension"
cp -R "$EXT_DIR/package.json" "$EXT_DIR/extension.js" "$EXT_DIR/commands.js" "$EXT_DIR/binary.js" "$EXT_DIR/snippets.json" "$EXT_DIR/smoke.png" "$EXT_DIR/language-configuration.json" "$EXT_DIR/README.md" "$EXT_DIR/syntaxes" "$EXT_DIR/themes" "$STAGE/extension/"

cat > "$STAGE/[Content_Types].xml" <<'XML'
<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension=".png" ContentType="image/png" />
  <Default Extension=".json" ContentType="application/json" />
  <Default Extension=".js" ContentType="application/javascript" />
  <Default Extension=".md" ContentType="text/markdown" />
  <Default Extension=".vsixmanifest" ContentType="text/xml" />
</Types>
XML

cat > "$STAGE/extension.vsixmanifest" <<XML
<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="en-US" Id="smoke-lang" Version="${VERSION}" Publisher="smoke-lang" />
    <DisplayName>Smoke · Full-stack language</DisplayName>
    <Description xml:space="preserve">Zero-dependency syntax highlighting, diagnostics, hover, go-to-definition, completion, document outline, formatting, autofix and two color themes for Smoke (.smoke).</Description>
    <Categories>Programming Languages,Linters,Formatters,Themes</Categories>
    <Icon>extension/smoke.png</Icon>
    <Tags>smoke,oz,full-stack,ai-agent,lsp</Tags>
  </Metadata>
  <Installation>
    <InstallationTarget Id="Microsoft.VisualStudio.Code" />
  </Installation>
  <Dependencies />
  <Assets>
    <Asset Type="Microsoft.VisualStudio.Services.Icons.Default" Path="extension/smoke.png" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true" />
  </Assets>
</PackageManifest>
XML

(cd "$STAGE" && zip -qr extension.vsix "[Content_Types].xml" "extension.vsixmanifest" "extension")
install -m 644 "$STAGE/extension.vsix" "$OUT_VSIX"
echo "Packed installable VSIX -> $OUT_VSIX ($(du -h "$OUT_VSIX" | awk '{print $1}'))"
echo "Install in VS Code / Cursor: code --install-extension \"$OUT_VSIX\""
