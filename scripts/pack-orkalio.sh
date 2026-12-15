#!/usr/bin/env bash
# Produce a portable kit for the build machine. Keep generated app output out of the ZIP.
set -euo pipefail
cd "$(dirname "$0")/.."

case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux) os=linux ;;
  *) echo "Use a macOS or Linux host." >&2; exit 1 ;;
esac
case "$(uname -m)" in
  arm64|aarch64) arch=arm64 ;;
  x86_64) arch=x86_64 ;;
  *) arch="$(uname -m)" ;;
esac

name="orkalio-$os-$arch"
target="${CARGO_TARGET_DIR:-$PWD/target}"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
kit="$stage/$name"
mkdir -p "$kit/bin" "$kit/ejemplos" "$kit/brand" "$kit/scripts"

cargo build --release --bins
for bin in orkalio toco aether; do
  install -m 755 "$target/release/$bin" "$kit/bin/$bin"
done
version="$(node -p "require('./editors/vscode/package.json').version")"
bash scripts/pack-vsix.sh "$target/orkalio-$version.vsix"
cp "$target/orkalio-$version.vsix" LICENSE "$kit/"
sed 's|(ORKALIO.md#|(README.md#|g' docs/ESTADO.md > "$kit/ESTADO.md"
sed 's|(\.\./examples/|(examples/|g' docs/ORKALIO.md > "$kit/README.md"
# Keep the schema and migration examples in the reference runnable offline.
mkdir -p "$kit/apps/shop" "$kit/examples/migrations"
cp apps/{ai-studio,shop}.ae "$kit/apps/"
cp examples/{aurora,tareas,chat,reservas,panel,hola,guion,hello,nativo,genericos,archivos,marea,cajas,paralelo,rutinas,lotes,canales,orbita,pulso,ondas,eclipse}.oki "$kit/examples/"
cp apps/shop/{models,store,components}.ae "$kit/apps/shop/"
cp examples/migrations/{before,after}.ae "$kit/examples/migrations/"
sed -e 's/(ORKALIO\.md/(README.md/g' -e 's|(\.\./apps/|(apps/|g' docs/LANGUAGE_SPEC.md > "$kit/LANGUAGE_SPEC.md"
cp scripts/{local-compiler,check-examples,check-hello,check-mcp,eval-agents,registro,preparar-tiendas}.mjs scripts/test-data.sh "$kit/scripts/"
mkdir -p "$kit/examples/datos" "$kit/tests"
mkdir -p "$kit/examples/norte" "$kit/examples/checkout"
cp -R examples/modular "$kit/examples/"
cp examples/checkout/{app.oki,stripe.mjs,README.md} "$kit/examples/checkout/"
cp docs/REGISTRO.md "$kit/"
cp examples/norte/{app.oki,norte.css} "$kit/examples/norte/"
"$kit/bin/orkalio" build "$kit/examples/norte/app.oki" --target html --out "$stage/norte-html" --strict --minify
cp "$stage/norte-html/html/index.html" "$kit/Norte.html"
"$kit/bin/orkalio" build "$kit/examples/pulso.oki" --target html --out "$stage/pulso-html" --strict --minify
cp "$stage/pulso-html/html/index.html" "$kit/Pulso.html"
"$kit/bin/orkalio" build "$kit/examples/ondas.oki" --target html --out "$stage/ondas-html" --strict --minify
cp "$stage/ondas-html/html/index.html" "$kit/Ondas.html"
"$kit/bin/orkalio" build "$kit/examples/eclipse.oki" --target html --out "$stage/eclipse-html" --strict --minify
cp "$stage/eclipse-html/html/index.html" "$kit/Eclipse.html"
mkdir -p "$kit/examples/luna"
cp examples/luna/{app.oki,tema.css} "$kit/examples/luna/"
cp examples/datos/{*.oki,*.mjs,*.sql,*.md,package*.json} "$kit/examples/datos/"
cp tests/{data_runtime.mjs,pg_api.oki,pg_server.mjs,registro.mjs,tiendas.mjs,checkout.mjs,task_groups.mjs} "$kit/tests/"
export ORKALIO_BIN="$kit/bin/orkalio"
node "$kit/scripts/eval-agents.mjs" --reference
node "$kit/scripts/check-mcp.mjs" "$kit/bin/orkalio"
node "$kit/scripts/check-examples.mjs"
(cd "$kit" && unset ORKALIO_BIN && node --test tests/{checkout,tiendas,registro,task_groups}.mjs)
if [ -f repos/orkalio-docs/docs.oki ]; then
  ORKALIO_BIN="$kit/bin/orkalio" bash scripts/build-docs.sh
  (
    cd repos/orkalio-docs
    mkdir -p "$kit/portal/docs" "$kit/portal/scripts" "$kit/portal/guides"
    cp README.md LICENSE docs.oki orkalio.json llms.txt leer.html "$kit/portal/"
    cp docs/*.oki docs/*.svg docs/playground.mjs "$kit/portal/docs/"
    cp guides/*.md "$kit/portal/guides/"
    cp scripts/{build.sh,check-examples.mjs,sync-reference.mjs,offline.mjs} "$kit/portal/scripts/"
  )
fi
cp brand/{README.md,orkalio.svg,orkalio-noche.svg,symbol.svg,symbol-night.svg} "$kit/brand/"

(
  cd "$kit/ejemplos"
  while read -r template example; do
    "$kit/bin/orkalio" new "$template" "$example" --es >/dev/null
  done <<'STARTERS'
fullstack notas
simple tareas
endpoint mi-saludo
api tienda
web portada
mobile movil
edge saludo
worker articulos
minimal saludo-web
animation luna-polar
console hola
routines rutinas
package utilidades
STARTERS
  cd tienda
  "$kit/bin/orkalio" generate crud Product >/dev/null
)
# Keep the headless kit build independent of Xcode. A local Mac build may
# also include the six Swift/WebKit demos compiled from these exact sources.
if [[ "$os" == macos && "${ORKALIO_DESKTOP_DEMOS:-0}" == 1 ]]; then
  for demo in aurora marea orbita norte pulso eclipse; do
    out="$stage/$demo"
    entry="$kit/examples/$demo.oki"
    if [[ -d "$kit/examples/$demo" ]]; then entry="$kit/examples/$demo/app.oki"; fi
    "$kit/bin/orkalio" build "$entry" --target desktop --strict --minify --out "$out"
    bash "$out/desktop/build.sh"
    cp -R "$out"/desktop/*.app "$kit/"
  done
  for app in "$kit"/*.app; do codesign --verify --strict "$app"; done
fi
(cd "$stage" && zip -qr "$name.zip" "$name")
install -m 644 "$stage/$name.zip" "$target/$name.zip"
echo "Orkalio kit ready at $target/$name.zip"
