<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/orkalio-noche.svg">
  <img src="brand/orkalio.svg" alt="Orkalio" width="320">
</picture>

# Orkalio · Un proyecto para API, web y móvil

Escribe modelos, servicios, pantallas y pruebas en archivos **`.oki`**. El compilador genera un servidor para Node.js o Bun, una web y un proyecto móvil para Expo. También admite programas de consola, servicios edge y aplicaciones locales de una pantalla para macOS.

[Primeros pasos](docs/ORKALIO.md) · [Animaciones](docs/ORKALIO.md#anima-una-escena) · [Marea](examples/marea.oki) · [Lenguaje](docs/LANGUAGE_SPEC.md) · [Editor](editors/vscode/README.md) · [Agentes](docs/ORKALIO.md#agentes-de-ia-y-mcp)

Lee el [estado de esta compilación](docs/ESTADO.md) para conocer las pruebas realizadas, los cambios de compatibilidad y los límites de cada destino.

Para crear tu primera API, abre [el tutorial de GET /hello](docs/ORKALIO.md#tu-primer-endpoint-http) o ejecuta `orkalio dev examples/hello.oki` y abre [el saludo](http://localhost:3000/hello).

## Hello, world!

Guarda esta línea en `hola.oki`.

```oki
print("Hello, world!")
```

Ejecuta `orkalio run hola.oki` en la misma carpeta. Verás `Hello, world!` y volverás a la terminal.

Un programa completo cabe en el mismo archivo. Las sentencias sueltas se ejecutan en orden, sin `main`.

```oki
fn doble(n: Int) -> Int { n * 2 }

let numeros = [1, 2, 3]
for n in numeros {
  print("{n} → {doble(n)}")
}
print(parallel.map(numeros, doble))
```

La última línea duplica los tres números a la vez e imprime `ok([2, 4, 6])`. Sigue con [Tu primer programa](docs/ORKALIO.md#tu-primer-programa). Si quieres un proyecto con una prueba incluida, ejecuta

```sh
orkalio new console hola --es
cd hola
orkalio run
orkalio verify
```

## Crea tu primera app

Esta guía corresponde a la versión de desarrollo de este repositorio. Necesitas Rust 1.80 o posterior y Cargo para compilar, además de Bun o Node.js con SQLite para las pruebas y el servidor. Si tienes el ZIP, sigue [la guía del paquete](docs/ORKALIO.md#prueba-el-paquete-local).

```sh
cargo build --release --bins
export PATH="$PWD/target/release:$PATH"
orkalio doctor --es
orkalio new simple tareas --es
cd tareas
orkalio dev
```

Abre [localhost:3000](http://localhost:3000), añade una tarea y márcala. Recarga para verificar que sigue ahí. Edita el título en `app.oki` para ver el cambio. [Ver todo el código de la lista](examples/tareas.oki).

La lista se comparte entre los clientes. Las rutas CRUD son públicas. Para controlar el acceso por usuario, consulta [reservas con sesiones de visitante y pagos simulados](examples/reservas.oki). También puedes probar el [chat](examples/chat.oki), el [panel de gastos ficticios](examples/panel.oki) y la [tienda](apps/shop.ae).

Detén el servidor con **Ctrl+C** y ejecuta `orkalio verify --minify`. El comando revisa el código, ejecuta las pruebas y genera `dist/server`, `dist/web` y `dist/mobile` si todo pasa.

`orkalio verify` comprueba, prueba y compila todo el proyecto. Detecta conversiones de decimales a enteros, colecciones con tipos incompatibles, errores en los argumentos de eventos y resultados que nadie revisa. Los agentes usan `orkalio_verify`.

[Prueba la subida de archivos](docs/ORKALIO.md#sube-un-archivo) con [el mismo ejemplo](examples/archivos.oki) en la web y en el móvil.

## Elige qué construir

| Objetivo | En una carpeta de trabajo |
|---|---|
| Crear un endpoint GET con una prueba | `orkalio new endpoint saludo --es` |
| Crear una API con SQLite | `orkalio new api tienda --es` |
| Generar una web o una app móvil | `orkalio new web portada --es` o `orkalio new mobile movil --es` |
| [Cambiar de tema en web y móvil con Orilla](docs/ORKALIO.md#temas-compartidos) | `orkalio dev examples/aurora.oki` |
| [Probar CSS con el club de lectura Luna](docs/ORKALIO.md#diseña-con-css) | `orkalio dev examples/luna/app.oki` |
| [Comunicar rutinas por canales](docs/ORKALIO.md#envía-un-mensaje-entre-rutinas) | `orkalio run examples/canales.oki` |
| [Llamar lambdas y limitar la concurrencia](docs/ORKALIO.md#lambda-y-rutinas-concurrentes) | `orkalio new routines demo --es` |
| Procesar tareas con [una cola de SQLite](docs/ORKALIO.md#procesa-tareas-en-segundo-plano) | `orkalio new worker articulos --es` |
| Animar una escena y exportarla a HTML | `orkalio new animation luna --es` |
| Explorar las trece plantillas | `orkalio new --list --es` |
| Consultar una propiedad de interfaz | `orkalio help ui Button --es` |
| Obtener ayuda sobre un comando | `orkalio help generate --es` |

En una API nueva entra en `tienda` y previsualiza el cambio con `orkalio generate crud Product --dry-run`. Quita `--dry-run` para generar el módulo. La [guía](docs/ORKALIO.md#añade-un-recurso-a-la-api) indica cómo comprobarlo.

## Anima el mar

Abre `Norte.html` en el kit o genera el ejemplo desde el repositorio. Puedes pausar la escena, cambiar el cielo y calmar el oleaje.

```sh
orkalio build examples/norte/app.oki --target html --minify
```

Abre `dist/html/index.html` directamente en el navegador. [Norte](examples/norte/app.oki) usa el componente [Landscape](docs/ORKALIO.md#luz-del-norte) y una hoja CSS local para situar los controles. Los proyectos que omiten `Landscape` se ahorran ese motor y su dependencia móvil.

### Programa cada fotograma

```sh
orkalio new animation luna --es
cd luna
orkalio verify
```

Abre `dist/html/index.html`. Para cambiar la trayectoria, modifica `arc` en `app.oki`. El comando `orkalio help ui Canvas --es` muestra las variables disponibles. Consulta [Pulso polar](examples/pulso.oki) para ver colisiones, nieve y una estela calculada en Orkalio.

[Eclipse en el mar](examples/eclipse.oki) combina un cielo calculado por píxel con trazados de islas, un halo y reflejos animados. Para definir el color de cada píxel, prueba [Ondas de tinta](examples/ondas.oki). La fórmula usa `u` para la posición horizontal, `v` para la vertical y `progress` para avanzar por el ciclo. Guarda este ejemplo en `ondas.oki` y compílalo con `orkalio build ondas.oki --target html`.

```oki
view Ondas() {
  render {
    Canvas(duration: 6000) {
      Shader(field: 0.5 + 0.5 * math.sin(6 * u + 2 * math.pi() * progress),
        color: "#100F42", accent: "#66EFCD")
    }
  }
}
route "/" -> Ondas
```

Para exportar desde esa misma carpeta, instala Node y FFmpeg con libx264. Añade el módulo de dibujo una vez y guarda el vídeo con un nombre nuevo.

```sh
npm install --prefix target/render --no-save @napi-rs/canvas@0.1.100
orkalio video --out luna.mp4
```

`orkalio video` ejecuta el programa local. Úsalo solo con código de confianza. Graba el dibujo en su estado inicial, sin controles. Para incluir sonido añade `--audio pista.mp3`. FFmpeg codifica la pista local en AAC y ajusta su duración al vídeo. También puedes grabar el ejemplo de Norte desde la raíz del repositorio con `orkalio video examples/norte/app.oki --out norte.mp4`.

### Mide el motor de paisajes

Este paso opcional se ejecuta desde las fuentes del compilador. Usa Node, el módulo de Canvas indicado y FFmpeg con libx264. El primer comando de Node comprueba los nueve ciclos y mide el dibujo a 960 × 540. El segundo genera un vídeo de 20 segundos, a 1920 × 1080 y 30 fps, sin controles ni sonido. Elige un archivo de salida nuevo.

```sh
npm install --prefix target/render --ignore-scripts --no-save @napi-rs/canvas@0.1.100
node scripts/render-landscape.mjs
node scripts/render-landscape.mjs target/Norte.mp4 aurora fjord
```

El último comando admite un cielo (`aurora`, `night` o `dawn`) y un relieve (`fjord`, `islands` u `open`). Graba el dibujo de `Landscape` con los demás parámetros predeterminados. Para compartir una página con sus botones y estilos, usa la exportación HTML.

## Una función con su prueba

Guarda este ejemplo en `saludo.oki` y ejecuta `orkalio test saludo.oki`. El último valor de la función es el resultado.

```oki
fn saludar(nombre: String) -> String {
  "Hola, {nombre}"
}

test "incluye el nombre" {
  assert saludar("Ana") == "Hola, Ana"
}
```

## Trabaja con un agente

Empieza por `orkalio spec` para conocer el lenguaje y `orkalio context --json` para entender el proyecto. `orkalio check --json` devuelve diagnósticos sin ejecutar la app. `orkalio mcp` ofrece las mismas operaciones a clientes compatibles a través de stdio. Inícialo en una carpeta de confianza. [Flujo de creación y verificación](docs/ORKALIO.md#agentes-de-ia-y-mcp).

## Más proyectos

- [Una compra en modo de prueba](examples/checkout/README.md) con tres endpoints y validación del pago en el servidor.
- [Bibliotecas con dependencias](docs/REGISTRO.md) con versiones exactas, permisos y huellas de contenido.
- [Consola nativa experimental](examples/nativo.oki) con `orkalio build examples/nativo.oki --target native`. Necesita `rustc` y el enlazador de tu sistema.

## Datos, contratos y migraciones

Ejecuta estos ejemplos desde la raíz del compilador. Los proyectos de demostración conservan su extensión original.

```sh
orkalio schema apps/ai-studio.ae --model Insight
orkalio migrate examples/migrations/after.ae --from examples/migrations/before.ae --json
```

[El esquema JSON](docs/LANGUAGE_SPEC.md#contratos-json-para-agentes) describe los tipos y señala restricciones que se validan en ejecución. [La comparación de modelos](docs/LANGUAGE_SPEC.md#migraciones-incrementales) genera un plan SQL para revisar. El compilador desconoce el contenido de la base real.

## Desarrollo del compilador y del portal

- Comprueba el formato con `cargo fmt --check` y las advertencias con `cargo clippy --all-targets -- -D warnings`.
- Ejecuta `cargo test` y `node --test tests/editor_commands.cjs`. Para elegir un entorno de pruebas usa `AETHER_TEST_RUNTIME=node` o `AETHER_TEST_RUNTIME=bun`.
- Para probar la interfaz generada con demoras y cortes de red simulados, compila con `cargo build --release --bins`. Instala la dependencia de prueba con `npm install --prefix target/notes-ui --ignore-scripts --no-save jsdom@26.1.0` y ejecuta `NODE_PATH="$PWD/target/notes-ui/node_modules" node --test tests/notes_web.cjs tests/uploads_web.cjs`.
- Tras compilar en modo release, `node scripts/check-mcp.mjs` comprueba las 23 herramientas del servidor MCP en una carpeta temporal.
- Ejecuta `node scripts/check-examples.mjs` para comprobar en carpetas temporales los diecisiete proyectos de referencia del kit. Necesita el compilador en modo release o la ruta absoluta en `ORKALIO_BIN`.
- Los ejemplos completos están en [apps](apps). [src](src) contiene el compilador y [templates](templates) las plantillas integradas.
- El portal vive en un repositorio aparte. Si su copia de desarrollo está en `repos/orkalio-docs`, ejecuta `bash scripts/build-docs.sh` para validar las referencias, probar los ejemplos y generar el portal.
- `bash scripts/pack-orkalio.sh` prepara los ejecutables locales, el VSIX y diez ejemplos en `target/`. Incluye el portal cuando está disponible.

Los proyectos con `.toco` o `.ae` siguen abriendo sin migración. Se conservan el nombre interno del paquete Rust, las variables `AETHER_*` y las rutas `/_aether/` para los clientes existentes.

Para preparar el kit local ejecuta `bash scripts/pack-orkalio.sh`. En macOS con las herramientas de Apple instaladas, `ORKALIO_DESKTOP_DEMOS=1 bash scripts/pack-orkalio.sh` incluye también las demos Orilla, Marea y Órbita compiladas desde los ejemplos del kit y firmadas para uso local.
