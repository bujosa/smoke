//! Compact 1-page language reference designed to fit cleanly in an AI agent's context window.

pub const AETHER_AGENT_SPEC: &str = r#"# Aether (.ae) v0.6 — AI-Agent Quick Reference

Aether compiles modular `.ae` files into:
- Backend HTTP + Typed RPC + Live SSE Server (Node/Bun, relational per-model SQLite WAL + `@index`/`@unique` + auto schema evolution + ACID transactions + rich parameterized queries + `/_aether/events` SSE + HMAC-SHA256 Bearer auth)
- Reactive Web App (HTML/CSS/JS with keyed VDOM, stateful components, `on_live` SSE reactivity, SPA History router, localStorage, motion engine)
- Mobile App (React Native / Expo `App.tsx` with top-level stateful components, `on_live` hooks & stack router)

## Core Rules (Read First)
1. Use `let` (immutable) and `let mut` (mutable) — NEVER `const` or `var` (`E0112` on immutable reassignment).
2. Use `fn` — NEVER `function` or `def`.
3. NO `async` or `await` keywords — Aether infers async transitively across the call graph on every target (seeds: `time.wait`, `net.get`/`net.post`, `extern fn`, client RPCs). Async calls inside non-handler lambdas (`.map`/`.filter`) are rejected (`E0305` — use a `for` loop).
4. Strict equality is `==` and `!=` — NEVER `===` or `!==`.
5. NO `null` or `undefined` — use `Option<T>` (`some(x)` / `None` / `none`) and `Result<T, E>` (`ok(x)` / `err(msg)`).
6. Use `.` (NEVER `::`) for enum variants: `OrderStatus.Confirmed`, `OrderStatus.Cancelled("reason")`.
7. `match` works in expressions AND `render {}` and is exhaustively checked (`E0120`). `if let Some(x) = opt { ... } else { ... }` works in both expressions and `render {}`.
8. Propagate errors with `?` + `.ok_or("msg")`: legal in functions returning `Result`/`Option` AND inside `db.transaction(() => { ... })` callbacks (where `?` or `err(...)` rolls back atomically!).
9. Explicit effects via `uses [...]`:
   - Server-only (`service` / server `fn`, stripped from clients): `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `auth.user`, `auth.admin`, `server.<custom>`
   - Client-only (`view`): `ui`, `storage.local`, `client.<custom>`
   - Mobile-only (`view`): `device.camera`, `device.gps`, `device.haptics`, `device.push`, `device.biometrics`
   - Universal: `net`, `time`, `rand`, `log`, `shared.<custom>`
   - `uses [auth.user]` / `uses [auth.admin]` on a `service` method automatically enforces Bearer HMAC-SHA256 auth (`401`/`403`) on HTTP RPC and inline tests.
   - `uses [secrets]` is required for `auth.issue_token` / `auth.verify_token` (server-only).
   - Never shadow a view's `state` or `derived` name (`E0109`), and never name top-level items after JS globals like `Math` or `process` (`E0036`).

## Top-Level Declarations
- `import "./models.ae"` (glob), `import "./models.ae" as m` (`m.Product`, `m.Svc.method()`), `import { Product, Cart as C } from "./models.ae"` (selective; `E0040` cycle, `E0041` missing, `E0042` unknown export, `E0045` alias collision).
- `enum Name { UnitA, PayloadB(Type) }` — `Name.values()` lists unit variants.
- `model Name { id: String; @index @unique field: Type [where expr] [= default] }` — models persisted with `db.*` must declare `id: String` (`E0116`); `@index` / `@unique` emit SQLite indexes automatically; RPC arguments are decoded and `where`-validated automatically.
- `fn name(a: Type) -> RetType [uses [...]] [requires expr] { ... }` — supports named arguments in any order and compound assignments (`+=`, `-=`, `*=`, `/=`).
- `extern fn name(a: Type) -> RetType from "./mod.mjs" uses [server.x | client.x | shared.x]` — effect-tracked JS/TS FFI (always awaited; `E0308` mixed realms, `E0043` unsafe path).
- `service Name { fn method(...) -> RetType uses [...] [requires expr] { ... } }` — auto-exposed at `POST /_aether/rpc/Name/method` (GET returns `405`).
- `view Name(prop: Type, on_act: Action) uses [ui, net] { state ...; derived ...; on_mount { ... }; on_live [Model1, Model2] { ... }; fn ...; render { ... Slot() ... } }` — any view may hold local state, subscribe to real-time DB model commits via `on_live [...]`, and accept children via `Slot()`.
- `route "/" -> Home` / `route "/product/:id" -> ProductPage` — dynamic `:param` validated against view params (`E0132`).
- `test "description" { assert cond }` — isolated `:memory:` SQLite, cleared auth, and strict `net.mock` per test.

## Backend `db`, `env`, `net`, `json` & `auth` APIs
- **Relational SQLite `db`** (`db.read` / `db.write`, one table per model + auto `ALTER TABLE ADD COLUMN`):
  - Read (`db.read`): `db.all("M")`, `db.find("M", id) -> Option<M>`, `db.where("M", field: val, field_gt|gte|lt|lte|ne|contains|in: ..., order_by: "col"|"-col", limit: Int, offset: Int) -> List<M>`, `db.first("M", field: val, order_by: ...) -> Option<M>`, `db.count("M" [, field: val, ...]) -> Int` (`E0117`–`E0119` static filter & `order_by` checks).
  - Write (`db.write`): `db.insert("M", rec)` (strict on duplicate id), `db.upsert("M", rec)`, `db.update("M", id, rec)`, `db.delete("M", id) -> Bool`.
  - ACID Transaction (`db.write`): `db.transaction(() => { ... ok(v) }) -> Result<T, E>` (`BEGIN IMMEDIATE`, nested `SAVEPOINT`s, rolls back on `err(...)` or `?`; callback must return `Result` `E0405` and be synchronous `E0306`).
- **Env (`uses [env]`, server-only):** `env.get(key) -> Option<String>`, `env.require(key) -> Result<String, String>`, `env.set(key, val)` (test-only `E0307`).
- **HTTP Client (`uses [net]`):** `net.get(url [, headers, auth, timeout_ms]) -> Result<String, String>`, `net.post(url, body [, headers, auth, content_type, timeout_ms]) -> Result<String, String>`, `net.mock(pattern, status, body)` (test-only `E0307`).
- **JSON:** `json.encode(x) -> String`, `json.decode("Model", text) -> Result<Model, String>`.
- **Auth:** `auth.issue_token(id, role)`, `auth.verify_token(tok)`, `auth.user`, `auth.admin`, `auth.act_as(id, role)`, `auth.clear()`.
- **Globals & Built-ins:** `ok`, `err`, `some`, `None`/`none`, `len`, `uid()` (64-bit hex), `now()`, `print`, `floor`, `ceil`, `round`, `min`, `max`, `abs`, `record.with(...)`, `time.wait(ms)`.

## Declarative UI Primitives & Layout Tokens
- Layout (+ typed tokens `width: "auto"|"full"|"sm"|"md"|"lg"`, `grow: Bool`, `radius: "none"|"sm"|"md"|"lg"|"full"`, `tone`, `hide_on: "mobile"|"desktop"`, checked by `E0137`):
  `Page(title, theme: "focus"|"store"|"dark")`, `Column`, `Row`, `Grid`, `Split`, `Card`, `Divider()`, `Slot()`
- Display & Navigation: `Link(to, label, variant: "default"|"muted"|"button")`, `Spinner(label, size: "sm"|"md"|"lg")`, `Image`, `Price`, `SpecRow`, `Heading`, `Subheading`, `Text`, `Badge`, `Stat`, `ProgressBar`, `Banner`, `EmptyState`, `Splash`, `Modal`
- Controls: `Input`, `Textarea(value: bind s, rows, max_length, placeholder, label, on_submit)`, `Select`, `Button`, `Checkbox`
- Client helpers (`uses [ui]` / `uses [storage.local]`): `ui.navigate`, `ui.back`, `ui.set_token`, `ui.clear_token`, `ui.get_token`, `ui.toast`, `ui.focus`, `ui.celebrate`, `ui.pulse`, `ui.burst`, `storage.get`, `storage.set`, `storage.remove`

## CLI & Agent Tooling Workflow
1. `aether new <name> [--template fullstack|api|minimal]` — Scaffold ready-to-run project with `aether.json` & `AGENTS.md`
2. `aether check app.ae --json`   — Multi-file check with exact spans & `suggested_fixes`
3. `aether fix app.ae --json`     — Multi-file deterministic auto-fix
4. `aether fmt app.ae [--write|--check]` — Canonical 2-space comment-preserving formatter
5. `aether outline app.ae --json` — Compact cross-file symbol/RPC map
6. `aether test app.ae --json`    — Inline tests on isolated `:memory:` SQLite
7. `aether dev app.ae --port 3000`— Live file watcher + `.env` + SSE browser hot-reload & error overlay
8. `aether lsp`                   — Stdio Language Server Protocol (diagnostics, hover, definition, completion, documentSymbol, formatting, quickfix)
9. `aether mcp`                   — Stdio Model Context Protocol server exposing 8 structured AI-agent tools
10. `aether build app.ae --target all --out dist` — Emit Backend + Web + Mobile
"#;
