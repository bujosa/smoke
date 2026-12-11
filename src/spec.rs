//! Compact 1-page language reference designed to fit cleanly in an AI agent's context window.

pub const AETHER_AGENT_SPEC: &str = r##"# Aether (.ae) v1.3 — AI-Agent Quick Reference

Compiles modular `.ae` files & capability-sandboxed packages into Backend (Node/Bun HTTP REST/Webhooks + Native AI/LLM `ai.*` & streaming + Durable Job Queues `@worker`/`queue.*` + Email `email.*` + AES-256-GCM `crypto.*` + Turso/LibSQL Cloud Sync + Binary Uploads `/_aether/upload` + RFC 6455 WebSockets + Prometheus `/_aether/metrics` + OpenAPI 3.1 + Cache/RateLimit + Cron + Live SSE + SQLite FKs + Auth), Reactive Web (DOM + SSR/SEO + Optimistic UI + FileUpload + SVG Charts + Accordion), Mobile (Expo), Edge Workers (`--target edge`), Typed TS/Python SDKs (`aether sdk`), and Deploy Bundles (`aether deploy`).

## Core Rules
1. `let` (immutable) / `let mut` (mutable) — NEVER `const`/`var`. `fn` — NEVER `function`/`def`.
2. NO `async`/`await` — inferred transitively across calls (`E0304`/`E0305` reject async inside `derived`/`render`/non-handler lambdas; use `for`/`while`).
3. Strict equality `==`/`!=` (NEVER `===`). Compound ops: `+=`, `-=`, `*=`, `/=`. Loops: `for x in xs {}`, `while cond {}`, `break`, `continue`.
4. NO `null`/`undefined` — use `Option<T>` (`some(x)`/`None`) & `Result<T, E>` (`ok(x)`/`err(e)`). Unwrap safely via `match` (exhaustive `E0120`), `if let Some(x) = opt`, `.unwrap_or(def)`, or `?` + `.ok_or("msg")`.
5. Strings interpolate `{expr}`. Use raw strings `r"..."` or `r#"{"a":1}"#` for JSON/regex without escaping `{`.
6. Map literals: `{ "key": val }` and empty `{:}` (index `m["k"]`, `.get(k)->Option`, `.has(k)`, `.set(k, v)`, `.remove(k)->Bool`, `.keys()`, `.values()`). Ranges: `0..n` & `0..=n`.
7. Unified `snake_case` stdlib:
   - `String`: `.len()`, `.is_empty()`, `.trim()`, `.to_lower()`, `.to_upper()`, `.contains(s)`, `.starts_with(s)`, `.ends_with(s)`, `.split(sep)`, `.chars()`, `.repeat(n)`, `.replace(a, b)`, `.slice(a, b)`, `.parse_int()->Option<Int>`, `.parse_float()->Option<Float>`
   - `List<T>`: `.len()`, `.is_empty()`, `.first()->Option`, `.last()->Option`, `.find(f)->Option`, `.contains(x)`, `.push(x)`, `.filter(f)`, `.map(f)`, `.flat_map(f)`, `.reduce(init, f)`, `.sum()`, `.unique()`, `.any(f)`, `.all(f)`, `.sorted(f)`, `.take(n)`, `.skip(n)`, `.reverse()`, `.join(sep)`
   - `Int`/`Float`/`Bool`: `.to_string()` | `Option`/`Result`: `.is_some()`, `.is_none()`, `.is_ok()`, `.is_err()`, `.unwrap()`, `.unwrap_or(def)`, `.ok_or(msg)`
8. Explicit effects `uses [...]` (static boundaries `E0301`/`E0302`):
   - Server-only: `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `ai`, `auth.user`, `auth.admin`
   - Client-only: `ui`, `storage.local` | Mobile-only: `device.camera|gps|haptics|push|biometrics` | Universal: `net`, `time`, `rand`, `log`

## Declarations
- `import "./m.ae"` | `import "pkg"` | `import "pkg/sub"` | `import "pkg" as p` | `import { A, B as C } from "pkg"` — bare imports resolve via `aether.json` dependencies with compile-time capability sandboxing (`E0309` enforces package `permissions`).
- `enum E { Unit, Pay(Type) }` — use `.` (`E.Unit`, `E.values()`), NEVER `::`.
- `model M { id: String; @ref(Parent, cascade) @index @unique f: Type [where expr] [= def] }` — `db.*` requires `id: String` (`E0116`); `@ref(Target[, restrict|cascade|set_null])` enforces SQLite & JSON FKs; `rec.with(f: v)` updates immutably.
- `fn f(a: T) -> R [uses [...]] [requires expr] { ... }` | `extern fn f(...) -> R from "./mod.mjs" uses [...]`
- `service S { @get "/api/x/:id" @cache 30 @rate_limit 120 fn get_x(id: String) -> Result<X, String> ...; @post "/webhooks/hook" fn hook(body: String) ...; @every 60 fn tick() ...; @cron "0 9 * * *" fn daily() ... }` -> exposes typed RPC (`POST /_aether/rpc/S/m`), declarative HTTP REST/Webhook routes (`@get|@post|@put|@patch|@delete`), auto OpenAPI 3.1 (`/_aether/openapi.json` + `/_aether/docs`), sliding-window `@rate_limit N` (429), DB-write-invalidated `@cache N` (X-Aether-Cache), and background jobs (`@every`/`@cron`).
- `view V(p: T) uses [ui, net] { state x: T = init; derived d = expr; on_mount {} on_live [M1, M2] {} on_channel "room" (msg: String) {} fn act() { optimistic { ... } } render { ... Slot() ... } }` (`E0310` restricts `optimistic` to views; auto-rolls back state on `Err`).
- `route "/path/:id" -> V` (`E0132` param check) | `test "name" { assert cond }` (isolated `:memory:` SQLite, auth, env, fs & `net.mock`).

## Backend APIs
- `db` (`db.read`/`db.write`): `db.all("M")`, `db.find("M", id)->Option<M>`, `db.exists("M", id)->Bool`, `db.search("M", query [, limit, offset])->List<M>`, `db.children("Child", "fk", parent_id)->List<Child>`, `db.parent("Parent", fk_id)->Option<Parent>`, `db.where("M", f: v, f_gt|gte|lt|lte|ne|contains|in: ..., order_by: "col"|"-col", limit: Int, offset: Int)->List<M>`, `db.first(...)`, `db.count(...)`, `db.insert("M", r)` (strict), `db.upsert("M", r)`, `db.update("M", id, r)`, `db.patch("M", id, f: v, ...)->Option<M>`, `db.delete("M", id)->Bool`, `db.delete_where("M", f: v, ...)->Int`, `db.transaction(() => { ... ok(v) })`; optional zero-dep Turso/LibSQL HTTP cloud sync via `AETHER_DB_URL` + `AETHER_DB_TOKEN`.
- `auth`: `auth.issue_token(id, role)`, `auth.verify_token(tok)`, `auth.hash_password(pwd)`, `auth.verify_password(pwd, hash)`, `auth.hmac_sha256(secret, payload)`, `auth.timing_safe_eq(a, b)` (`uses [secrets]`); `auth.user`, `auth.admin`; `auth.act_as(id, role)` (test-only).
- `http` (server-only): `http.header(name)->Option<String>`, `http.cookie(name)->Option<String>`, `http.method()`, `http.path()`, `http.ip()`; `http.set_header(k, v)` (test-only).
- `queue` (`db.read`/`db.write`) & `@worker "topic" @retries 3`: `queue.enqueue(topic, payload)->String`, `queue.pending(topic)->Int`, `queue.dead_letters(topic)->Int`, `queue.drain()->Int`; `GET /_aether/queues`.
- `email` (`uses [net]`): `email.send(to:, subject:, body:, html?:, from?:)->Result<String,String>` (Resend/SendGrid/Postmark/dev mailbox `GET /_aether/mailbox`), `email.sent()`/`last_to()`/`last_subject()` (test-only).
- `crypto`: `crypto.sha256(s)`, `crypto.base64_encode(s)`, `crypto.base64_decode(s)->Result`, `crypto.uuid()` (pure universal); `crypto.encrypt(s)`/`decrypt(s)->Result` (AES-256-GCM, `uses [secrets]`).
- `fs` (`fs.read`/`fs.write`, sandboxed): `fs.read_text(p)->Result<String,String>`, `fs.write_text(p, s)->Result<Bool,String>`, `fs.exists(p)->Bool`, `fs.delete(p)->Result<Bool,String>`.
- `env` (`env`): `env.get(k)->Option<String>`, `env.require(k)->Result<String,String>`, `env.set(k, v)` (test-only).
- `net` (`net`): `net.get(url [, headers, auth, timeout_ms])`, `net.post(url, body [, headers, auth, timeout_ms])`, `net.mock(pat, status, body)` (test-only).
- `json`: `json.encode(x)`, `json.decode("M", text)->Result<M, String>`.
- `realtime` (`uses [net]`, Server/Web/Mobile): `realtime.publish(channel, payload)->Bool`, `realtime.presence(channel)->Int`; WebSocket endpoint `GET /_aether/ws?channel=<name>` + `on_channel "room" (msg: String) {}`.
- `ai` (`uses [ai]`, Server/Edge): `ai.complete(prompt [, system, model, temperature, max_tokens])->Result<String,String>`, `ai.stream(prompt [, channel, on_token, system, model])->Result<String,String>` (live SSE/WS token streaming), `ai.extract("Model", prompt [, system, model, temperature])->Result<Model,String>` (compile-time schema + `where` validation), `ai.embed(text [, model])->Result<List<Float>,String>`, `ai.cosine(a, b)->Float` (pure universal), `ai.mock(pattern, response)` (test-only).
- Media & Observability: `POST /_aether/upload` (raw/JSON/multipart) + `GET /_aether/files/:key` (immutable ETag); automatic `X-Request-Id`, `Server-Timing: app;dur=...`, and `GET /_aether/metrics` (Prometheus text or `?format=json`).
- Universal: `len`, `uid()`, `now()`, `print`, `floor`, `ceil`, `round`, `min`, `max`, `abs`, `time.wait(ms)`, `time.now()`, `time.iso()`, `rand.int(a, b)`, `rand.float()`, `rand.bool()`, `rand.uuid()`, `rand.pick(xs)`, `log.info/warn/error`.

## UI Primitives & Tokens
- Layout (`width: "auto|full|sm|md|lg"`, `grow: Bool`, `radius: "none|sm|md|lg|full"`, `tone`, `hide_on: "mobile|desktop"`): `Page(title, theme: "focus|store|dark|docs")`, `Column`, `Row`, `Grid`, `Split`, `Card`, `Divider`, `Slot`
- Display (20): `CodeBlock(code, lang?, title?, copyable?)`, `Chart(kind: "bar|line|area", title?, labels, values, tone?)`, `Accordion(title, open?) { ... }`, `Link(to, label, variant: "default|muted|button")`, `Spinner(label, size: "sm|md|lg")`, `Avatar(name, src?, size: "sm|md|lg", tone?)`, `Table(columns: List<String>, rows: List<List<String>>, empty_text?)`, `Image`, `Price`, `SpecRow`, `Heading`, `Subheading`, `Text`, `Badge`, `Stat`, `ProgressBar`, `Banner`, `EmptyState`, `Splash`, `Modal`
- Controls (7): `Input(value: bind s, kind: "text|password|email|number|search|tel|url|date", placeholder, label, on_submit)`, `Textarea`, `Select`, `Button`, `Checkbox`, `Tabs(items: List<String>, active: String, on_change: (tab) => ...)`, `FileUpload(label?, accept?, on_upload: (url) => ...)`
- Client helpers: `ui.navigate`, `ui.back`, `ui.copy`, `ui.set_token`, `ui.clear_token`, `ui.get_token`, `ui.toast`, `ui.focus`, `ui.celebrate`, `ui.pulse`, `ui.burst`, `storage.get/set/remove`, `device.haptics.impact`, `device.camera.capture`, `device.gps.current`, `device.biometrics.authenticate`, `device.push.request_permission`.

## CLI & MCP
`aether new [--template fullstack|api|minimal|package]` · `add <pkg> --path|--git` · `install` · `pkg audit|pack` · `migrate [--dialect sqlite|postgres] [--out]` · `sdk [--lang ts|python] [--out]` · `bench [--iterations N] [--json]` · `deploy [--out deploy] [--json]` · `context [--json]` · `check --json` · `fix --json` · `fmt [--write|--check]` · `outline --json` · `openapi [--out]` · `doctor [--json]` · `test --json` · `dev --port 3000` · `build --target all|edge [--minify]` · `lsp` · `mcp` (15 tools)
"##;
