# Aether Language Specification (v1.0)

**Aether** (`.ae`) es un lenguaje de programación **full-stack (Backend, Web, Mobile)** diseñado desde cero para ser **extraordinariamente fácil de leer, escribir, refactorizar y verificar para agentes de IA y humanos**, con **cero dependencias externas** en el compilador Rust y **cero paquetes npm** en el código Backend/Web generado.

---

## 1. Filosofía: ¿Por qué Aether es "AI-Agent First"?

1. **Localidad de razonamiento (Cero magia implícita):**
   Cada función, servicio y vista declara sus efectos (`uses [...]`), contratos (`requires` / `ensures`) y tipos en su firma. Un agente nunca necesita adivinar si una función toca base de datos, red, entorno, secretos o UI.
2. **Sin "function coloring" (`async`/`await` inferido por punto fijo):**
   En Aether se llama `Store.checkout(...)`, `net.get(...)`, `extern fn` o `time.wait(1100)` de forma directa. El compilador calcula el grafo transitivo de asincronía en todos los targets y rechaza en compilación cualquier llamada async dentro de `derived`, `render`, defaults o constraints de `model`, y `db.transaction` (`E0304`, `E0305`, `E0306`).
3. **Sin `null` ni `undefined`:**
   Solo `Option<T>` (`some(x)` / `None`) y `Result<T, E>` (`ok(x)` / `err(e)`), con `match` exhaustivo (`E0120`), `if let`, propagación temprana con `?` y `.ok_or("msg")`, y decodificación tipada en fronteras RPC, `json.decode` y `extern fn`.
4. **Fronteras Server / Web / Mobile verificadas al compilar:**
   - Efectos server-only: `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `auth.user`, `auth.admin`.
   - Efectos client-only: `ui`, `storage.local`.
   - Efectos mobile-only: `device.camera`, `device.gps`, `device.haptics`, `device.push`, `device.biometrics`.
   - Efectos universales: `net`, `time`, `rand`, `log`.
   El compilador impide estáticamente usar `db.*`, `env` o `secrets` dentro de un `view` (`E0301`), o `ui` dentro de un `service` (`E0302`), y elimina funciones server-only de los bundles de cliente.
5. **Protocolo de Compilador y Tooling (`--json`, MCP, LSP, Formatter, Dev Server, Scaffolding):**
   - `aether spec`: referencia compacta pensada para entrar limpia en la ventana de contexto de un agente.
   - `aether context <file> [--json]`: snapshot ultra-compacto (~400 tokens) del proyecto entero en una sola llamada (archivos, salud de diagnósticos + auto-fixables, modelos con `@ref`/`@index`/`@unique`, servicios con REST/`@cache`/`@rate_limit`/`@every`/`@cron`, vistas, rutas, `on_live` y tests).
   - `aether mcp`: servidor nativo **Model Context Protocol (MCP)** sobre stdio (**12 herramientas estructuradas**: `aether_spec`, `aether_context`, `aether_check`, `aether_fix`, `aether_outline`, `aether_test`, `aether_build`, `aether_symbol`, `aether_fmt`, `aether_openapi`, `aether_pkg_audit`, `aether_migrate`).
   - `aether fmt <file> [--write|--check]`: formateador canónico de 2 espacios que preserva comentarios y es idempotente.
   - `aether new <name> [--template fullstack|api|minimal]`: scaffolding instantáneo con `aether.json`, `.env.example`, `.gitignore` y tests listos.
   - `aether dev <file> [--port 3000]`: servidor de desarrollo con hot-reload SSE (`/_aether/hmr`), overlay de errores en el navegador, recarga de `.env` y reinicio inteligente del backend.
   - `aether lsp`: Language Server Protocol sobre stdio (diagnósticos multi-archivo UTF-16, hover, go-to-definition, completion, documentSymbol, formatting y quick-fix) + extensión VS Code / Cursor sin npm (`editors/vscode/`).
   - `aether check / fix / outline / test <file> --json`: diagnósticos estructurados, auto-fix multi-archivo, mapa semántico y tests inline con SQLite `:memory:` y mocking de `net` y `env`.

---

## 2. Primitivas Full-Stack del Lenguaje (v1.0)

### `import` & Sistema de Paquetes con Sandboxing de Capacidades (`v0.10`)
```aether
import "./shop/models.ae"
import "aether-kit"
import "aether-kit/ui"
import { slugify, MetricPill } from "aether-kit"
import "aether-kit" as kit
```
Soporta módulos locales y paquetes reutilizables vía `aether.json` (`path` y `git` fijados con SHA-256 en `aether.lock`, sin scripts `postinstall`), re-exportación transitiva de barrels, `aether new --template package`, `aether add`, `aether install`, `aether pkg audit|pack`, detección de ciclos (`E0040`), paquete faltante (`E0046`) y **sandboxing estático de capacidades (`E0309`)** que garantiza en compilación que ningún paquete exceda su lista `"permissions"`.

### `enum` + `match` exhaustivo (`E0120`)
```aether
enum OrderStatus {
  Confirmed
  Shipped
  Cancelled(String)
}
```
Variantes unitarias serializan como strings y exponen `Enum.values()`; variantes con payload transportan 1 valor tipado. `match` funciona tanto en expresiones como dentro de `render {}` con verificación exhaustiva obligatoria (`E0120`).

### `model` (Esquema compartido + Tablas SQLite relacionales + `@index`/`@unique`)
```aether
model Task {
  id: String
  @unique slug: String
  @index category: String = "General"
  title: String where len(title) >= 1
  done: Bool = false
}
```
- Genera validación de constraints `where`, valores por defecto, `.with(...)` inmutable, decodificadores tipados `__ae_decode_<Model>` y verificación gradual de tipos (`E0110`–`E0119`).
- Cada `model` compila a su propia tabla SQLite relacional con columnas tipadas, índices declarativos (`@index` / `@unique`), evolución automática de esquema (`ALTER TABLE ADD COLUMN`) y migración automática desde v0.4 (`aether_records`).

### `service` (Backend HTTP + RPC + SQLite Relacional + Consultas Ricas + ACID + Live SSE + Auth)
```aether
service Store {
  fn search(q: String, max_cents: Int) -> Result<List<Product>, String> uses [db.read, net] {
    ok(db.where("Product", name_contains: q, price_cents_lte: max_cents, order_by: "-rating_tenths", limit: 20))
  }

  fn transfer(from_id: String, to_id: String, amount: Int) -> Result<Bool, String> uses [db.read, db.write, net] {
    db.transaction(() => {
      let src = db.find("Account", from_id).ok_or("Cuenta no encontrada")?
      if src.balance < amount {
        return err("Fondos insuficientes") // Rollback automático (sin eventos SSE espurios)
      }
      db.upsert("Account", src.with(balance: src.balance - amount))
      ok(true)
    })
  }
}
```
- **SQLite relacional (`db.*`):** `db.find`, `db.all`, `db.where` / `db.first` / `db.count` con filtros tipados (`field`, `_gt`, `_gte`, `_lt`, `_lte`, `_ne`, `_contains`, `_in`), ordenamiento (`order_by: "col"` / `"-col"`), paginación (`limit`, `offset`), `db.insert` (estricto), `db.upsert`, `db.delete`, y `db.transaction(() => { ... })` (`BEGIN IMMEDIATE` + `SAVEPOINT` anidados, rollback automático ante `Err` o `?`).
- **Live SSE (`GET /_aether/events`):** toda escritura confirmada notifica en tiempo real a los suscriptores `on_live [Model1, Model2] { ... }` en Web y Mobile; las transacciones revertidas nunca emiten eventos.
- **RPC hardened:** `POST /_aether/rpc/<Service>/<method>` con validación tipada de argumentos (`400`), `405` para métodos no-POST, límite de body 1 MiB (`413`), `application/json` (`415`), Bearer HMAC-SHA256 (`401`/`403`) y `PRAGMA busy_timeout = 5000`.

### Interop del Mundo Real (`env`, `net`, `json`, `extern fn`)
```aether
extern fn sign_payload(secret: String, msg: String) -> Result<String, String> from "./lib/crypto.mjs" uses [secrets]

fn sync_rate() -> Result<Rate, String> uses [env, net] {
  let api_key = env.require("RATES_API_KEY")?
  let body = net.get("https://api.example.com/rate", headers: map_of("Authorization", "Bearer {api_key}"))?
  json.decode("Rate", body)
}
```
- **`env` (`uses [env]`):** `env.get(key, fallback)` y `env.require(key) -> Result<String, String>` (+ `env.set` en `test {}`).
- **`net` (`uses [net]`):** `net.get(url, headers:, timeout_ms:)` y `net.post(url, body, headers:, timeout_ms:)` con `net.mock(...)` obligatorio en `test {}` (red real bloqueada por defecto en tests).
- **`json` (puro):** `json.encode(val)` y `json.decode("Model", text) -> Result<Model, String>` con soporte nativo para campos `Option<T>` presentes o `null`.
- **`extern fn`:** bindings tipados a módulos ESM `.mjs` copiados automáticamente en `build` y observados en `aether dev`, con efectos obligatorios y verificación de realm (`E0021`, `E0043`, `E0308`).

### `view` (UI Full-Stack: Web + React Native / Expo)
```aether
view HomePage() uses [ui, net] {
  state note: String = ""
  state loading: Bool = false

  render {
    Page(title: "Notas", theme: "focus") {
      Column(gap: 16, width: "lg") {
        Textarea(value: bind note, rows: 3, max_length: 400, placeholder: "Escribe...")
        if loading {
          Spinner(label: "Guardando...", size: "md")
        }
        Link(to: "/about", label: "Acerca de →", variant: "muted")
      }
    }
  }
}
```
- **Primitivas UI:** `Page`, `Column`, `Row`, `Split`, `Grid`, `Card`, `Heading`, `Subheading`, `Text`, `Badge`, `Stat`, `ProgressBar`, `Banner`, `EmptyState`, `Divider`, `Image`, `Price`, `SpecRow`, `Splash`, `Modal`, `Slot`, `Input` (con `kind: "text|password|email|number|search|tel|url|date"`), `Textarea`, `Select`, `Button`, `Checkbox`, `Link`, `Spinner`, `Tabs`, `Avatar`, `Table`.
- **Tokens tipados de layout:** `width` (`sm|md|lg|full`), `grow` (`Bool`), `radius` (`none|sm|md|lg|full`), `tone` (`neutral|accent|success|warning|danger|info|error`), `hide_on` (`mobile|desktop`), verificados en compilación (`E0137`) y aplicados en Web y Mobile.
- **Persistencia cliente & Mobile:** `storage.local` y `ui.set_token`/`get_token` persisten en `localStorage` en Web y `@react-native-async-storage/async-storage` (con hidratación automática) en Mobile. `aether build --target mobile` genera `App.tsx`, `package.json` y `app.json` listos para Expo, con soporte nativo para `device.haptics.impact`, `device.camera.capture`, `device.gps.current`, `device.biometrics.authenticate` y `device.push.request_permission`.

### REST HTTP, Webhooks y Tareas Programadas (`v0.7`)
```aether
service Api {
  @get "/api/products/:id"
  fn get_product(id: String) -> Result<Product, String> uses [db.read] {
    db.find("Product", id).ok_or("Not found")
  }

  @post "/webhooks/stripe"
  fn stripe_webhook(body: String) -> Result<Bool, String> uses [db.write, secrets] {
    ok(body.contains("payment_intent.succeeded"))
  }

  @every 60
  fn heartbeat() uses [db.write] { ... }

  @cron "0 9 * * *"
  fn daily_summary() uses [db.read, log] { ... }
}
```
- **REST & Webhooks:** `@get`, `@post`, `@put`, `@patch`, `@delete` validan prefijo `/`, rutas reservadas `/_aether/` (`E0138`), parámetros `:param` (`E0132`), y colisiones normalizadas (`E0100`). Soportan parámetros de ruta, query params, cuerpo crudo (`body: String`) y modelos JSON decodificados automáticamente, aplicando `auth.user`/`auth.admin` (`401`/`403`) y mapeando `Result` a `200`/`400`/`404`.
- **Jobs en segundo plano:** `@every N` (segundos) y `@cron "m h dom mon dow"` (matcher 5 campos sin dependencias) validan 0 parámetros (`E0102`), sin `auth.*` (`E0301`) y sintaxis cron en compilación (`E0139`).

### Ergonomía del Lenguaje (`v0.6.1`)
- **Raw strings:** `r"..."` y `r#"{"a": 1}"#` sin interpolación ni escapes.
- **Map literals:** `{ "k": v }` y mapa vacío `{:}` con `m["k"]`, `.get(k)->Option`, `.has(k)`, `.keys()`, `.values()`.
- **Bucles & stdlib `snake_case`:** `while cond {}`, `break`, `continue` (`E0406` fuera de bucles), `.is_empty()`, `.first()`, `.last()`, `.to_lower()`, `.to_upper()`, `.starts_with()`, `.ends_with()`, `.unwrap_or(def)`.
- **Seguridad & FS:** `auth.hash_password` / `auth.verify_password` (`crypto.scryptSync` + `timingSafeEqual`, `uses [secrets]`) y `fs.read_text` / `fs.write_text` / `fs.exists` / `fs.delete` sandboxed en `.aether-data/files/` (en memoria durante `aether test`).

### Motor de Contexto IA, Ultra-Optimización y Producción API (`v0.7.1` – `v0.9`)
- **Relaciones `@ref` y Migraciones (`v0.10`):** `db.children("Child", "fk_field", parent_id) -> List<Child>`, `db.parent("Parent", fk_id) -> Option<Parent>` y `aether migrate <file.ae> [--out migrations/]` (DDL SQLite idempotente ordenado topológicamente con huella `sha256:`).
- **Context Engine para Agentes IA (`v0.9`):** `aether context <file.ae> [--json]` y MCP `aether_context` entregan el mapa semántico completo + paquetes instalados + estado de errores + rutas/jobs/vistas en ~400 tokens, ahorrando 4–6 llamadas de exploración.
- **Ultra-Optimización de Bundles y Runtime (`v0.8.1`):** deduplicación de vistas raíz en Web, tree-shaking por alcanzabilidad en Server/Web/Mobile, minificación zero-dep `aether build --minify` (JS y CSS), compresión automática `node:zlib` Gzip + caché en memoria + `ETag`/`304 Not Modified` para assets estáticos y OpenAPI (**-39.3% JS sin comprimir / -88.3% wire gzip**).
- **OpenAPI 3.1.0 + Explorer interactivo (`v0.8`):** todo servidor expone `GET /_aether/openapi.json` y `GET /_aether/docs` sin dependencias externas; disponibles también vía `aether openapi <file.ae> [--out]` y MCP `aether_openapi`, más diagnóstico local con `aether doctor [--json]`.
- **Políticas declarativas (`v0.8`):** `@rate_limit <rpm>` (ventana deslizante por IP con `429` + `Retry-After`) y `@cache <ttl_secs>` (invalidación automática ante escrituras en `db`, cabecera `X-Aether-Cache: HIT|MISS`), más cabeceras de seguridad y logs JSON opcionales (`AETHER_LOG=json`).
- **Integridad relacional & DB (`v0.7.2`):** `@ref(Model[, restrict|cascade|set_null])` en SQLite (`PRAGMA foreign_keys = ON`) y JSON fallback, junto a `db.exists`, `db.patch` y `db.delete_where`.
- **Runtime universal y Webhooks (`v0.7.1`):** `log`, `rand`, `time.now`/`time.iso` en Server/Web/Mobile, rangos inclusivos (`..=`), `list.find` (`Option<T>`), `reduce`, `flat_map`, `sum`, `unique`, `parse_int`, `parse_float`, `map.set`/`remove`, `auth.hmac_sha256`/`timing_safe_eq` y `http.header`/`method`/`path`/`ip`.

### `route` & `test`
- `route "/product/:id" -> ProductPage` valida parámetros en compilación (`E0132`).
- `test "nombre" { ... }` corre en SQLite `:memory:` aislado por test con `auth.act_as(...)`, `env.set(...)`, `http.set_header(...)`, `fs.*` en memoria y `net.mock(...)`.

---

## 3. Características v1.0 (UI Optimista, WebSockets, Edge Workers y Distribución)

1. **UI Optimista declarativa (`optimistic { ... }`):** captura instantáneamente el estado reactivo de la vista (`view`), aplica los cambios en `0ms`, y revierte automáticamente el estado ante cualquier `Err` (`E0310` impide su uso fuera de `view`).
2. **WebSockets bidireccionales y presencia (`on_channel` + `realtime.*`):** motor RFC 6455 sin dependencias en Node 24 y `Bun.serve` nativo en Bun en el mismo puerto (`/_aether/ws?channel=...`, `/_aether/ws/publish`, `/_aether/ws/stats`), con `realtime.publish(ch, msg)`, `realtime.presence(ch)` y `on_channel "room" (msg: String) { ... }` en Web y Mobile.
3. **Target Web-Standard Edge (`--target edge`):** compila servicios, REST, OpenAPI 3.1, `@cache`, `@rate_limit` y relaciones `@ref` a `edge/worker.mjs` + `wrangler.toml` con **cero imports `node:*`** listo para Cloudflare Workers, Deno Deploy y Vercel Edge.
4. **Distribución oficial:** empaquetador `.vsix` sin npm ([scripts/pack-vsix.sh](scripts/pack-vsix.sh)), instalador universal ([install.sh](install.sh)) y Playground interactivo en vivo dentro del portal de docs escrito en Aether (`aether-docs`).

---

## Novedades en `v1.1.0`

1. **Stdlib nativa de IA y extracción tipada (`uses [ai]`):** efecto server-only `ai` (bloqueado en vistas vía `E0301` y sandboxeado en paquetes vía `E0309`), `ai.complete`, `ai.extract("Model", prompt)` con esquema inferido en tiempo de compilación (`E0115`) y validación completa de invariantes `where`, `ai.embed`, similitud coseno pura universal `ai.cosine(a, b)` y `ai.mock(pattern, response)` exclusivo para tests (`E0307`). Enrutamiento multi-proveedor sin dependencias para OpenAI/Ollama, Anthropic y Gemini en Node, Bun y Edge Workers.
2. **Observabilidad de producción:** cabeceras automáticas `X-Request-Id` y `Server-Timing: app;dur=...` en cada respuesta HTTP/RPC/Edge y endpoint `GET /_aether/metrics` (formato Prometheus 0.0.4 o `?format=json`).
3. **SEO, OpenGraph y SSR Shell compilado:** `web/index.html` incluye `<meta name="description">`, etiquetas OpenGraph, `<meta name="theme-color">`, favicon SVG inline sin 404, estilos críticos anti-FOUC y `<div id="app" data-ae-ssr="1">` pre-renderizado antes de hidratar.
4. **Benchmark integrado y 13 herramientas MCP:** `aether bench <file.ae> [--iterations N] [--json]` + herramienta MCP `aether_bench`.

---

## Novedades en `v1.2.0`

1. **Streaming de tokens de IA (`ai.stream`):** `ai.stream(prompt, channel:, on_token:, system:, model:)` transmite tokens SSE en vivo desde OpenAI/Anthropic/Gemini (o chunks determinísticos de `ai.mock`) directo a canales WebSocket (`on_channel`) y callbacks `on_token`.
2. **Búsqueda full-text, migraciones PostgreSQL y Turso/LibSQL Cloud Sync sin dependencias:** `db.search("Model", query, limit:, offset:)`, `aether migrate --dialect postgres|sqlite` (`BIGINT`, `DOUBLE PRECISION`, `BOOLEAN`, `JSONB`, FKs), y sincronización write-through + hidratación inicial contra LibSQL `/v2/pipeline` vía `AETHER_DB_URL` + `AETHER_DB_TOKEN`.
3. **Uploads binarios y primitiva UI #33 (`FileUpload`):** `POST /_aether/upload` (binario raw, JSON base64 y `multipart/form-data`, límite 5 MiB) + `GET /_aether/files/:key` (inmutable con ETag 304 y protección contra traversal) + `FileUpload(label:, accept:, on_upload:)` en Web y Mobile.
4. **Empaquetador de despliegue en producción (`aether deploy`) + 14ª herramienta MCP (`aether_deploy`):** genera `Dockerfile`, `docker-compose.yml`, `fly.toml`, `render.yaml`, `wrangler.toml`, migraciones SQLite + PostgreSQL y builds minificados de 4 targets en un solo paso. Incluye app showcase full-stack [apps/ai-studio.ae](../apps/ai-studio.ae).

---

## Novedades en `v1.3.0`

1. **Colas duraderas con reintentos (`@worker` + `queue.*`):** `@worker "topic"` `@retries N` con ejecución en segundo plano, dead-letter queue, `GET /_aether/queues` y `queue.drain()` determinístico en tests.
2. **Email transaccional sin dependencias (`email.*`):** `email.send(to:, subject:, body:, html?:, from?:)` con soporte Resend, SendGrid, Postmark y buzón local (`GET /_aether/mailbox` + `email.sent()`/`last_to()`/`last_subject()` en tests).
3. **Criptografía universal y cookies (`crypto.*` + `http.cookie`):** `crypto.sha256`, `base64_encode`/`decode`, `uuid` universales, cifrado autenticado **AES-256-GCM** (`crypto.encrypt`/`decrypt`, `uses [secrets]`) y `http.cookie(name)`.
4. **Gráficos SVG nativos (`Chart` #34) y `Accordion` (#35):** visualización responsiva bar/line/area sin librerías en Web (SVG VDOM) y Mobile (Expo).
5. **Generador de SDKs tipados (`aether sdk`) + 15ª herramienta MCP (`aether_sdk`):** genera clientes sin dependencias en **TypeScript** (`aether-client.ts`) y **Python 3.10+** (`aether_client.py`) directo desde los modelos y servicios `.ae`.
