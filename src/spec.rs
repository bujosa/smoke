//! Compact 1-page language reference designed to fit cleanly in an AI agent's context window.

pub const AETHER_AGENT_SPEC: &str = r#"# Aether (.ae) v0.4 — AI-Agent Quick Reference

Aether compiles `.ae` modules into:
- Backend HTTP + Typed RPC Server (Node/Bun, native SQLite WAL via `node:sqlite`/`bun:sqlite` with JSON fallback, real HMAC-SHA256 Bearer token auth via `AsyncLocalStorage`)
- Reactive Web App (HTML/CSS/JS with keyed VDOM patching, stateful component lifecycle, SPA History router, motion engine)
- Mobile App (React Native / Expo `App.tsx` with top-level stateful components & stack router)

## Core Rules (Read First)
1. Use `let` (immutable) and `let mut` (mutable) — NEVER `const` or `var`. Reassigning an immutable `let` is error `E0112`.
2. Use `fn` — NEVER `function` or `def`.
3. NO `async` or `await` keywords — Aether handles RPC/async automatically.
4. Strict equality is `==` and `!=` — NEVER `===` or `!==`.
5. NO `null` or `undefined` — use `Option<T>` (`some(x)` / `None`) and `Result<T, E>` (`ok(x)` / `err(msg)`).
6. Use `.` (NEVER `::`) for enum variants: `OrderStatus.Confirmed`, `OrderStatus.Cancelled("reason")`.
7. `match` works in BOTH expressions AND `render {}` blocks, and is exhaustively checked (`E0120`): cover all enum variants, `Ok`/`Err`, `Some`/`None`, or add `_ => ...`. `if let Some(x) = opt { ... } else { ... }` works in both expressions and `render {}`.
8. Propagate errors with `?` + `.ok_or("msg")`: `let prod = db.find("Product", id).ok_or("Not found")?`. Legal only in functions returning `Result` or `Option` (never inside lambdas).
9. Explicit effects via `uses [...]`:
   - Server-only (`service` / server `fn`, stripped from client bundles): `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `auth.user`, `auth.admin`
   - Client-only (`view`): `ui`, `storage.local`
   - Mobile-only (`view`): `device.camera`, `device.gps`, `device.haptics`, `device.push`, `device.biometrics`
   - Universal: `net`, `time`, `rand`, `log`
   - Calling `auth.issue_token(id, role)` or `auth.verify_token(tok)` requires `uses [secrets]` (server-only).
   - Declaring `uses [auth.user]` or `uses [auth.admin]` on a `service` method automatically enforces HMAC-SHA256 Bearer auth (`401`/`403`) on HTTP RPC AND inside inline tests.
   - Calling any `Service.method(...)` from a `view` requires `net` on BOTH the enclosing `view` AND any view-local `fn`. `on_mount` inherits the view's effects.
   - NEVER call `db.*` or `auth.issue_token` inside a `view`; always go through a `service`.
   - Inside a `view`, never shadow a `state` or `derived` variable name with a param, `let`, `for`, lambda, or `match` binding (`E0109`).

## Top-Level Declarations
- `import "./relative/file.ae"` — Multi-file module loading with diamond deduplication, cycle checks (`E0040`), missing-file checks (`E0041`), and exact per-file diagnostics.
- `enum Name { VariantA, VariantB, VariantC(PayloadType) }`
  Unit variants serialize as strings (`"VariantA"`); `Name.values()` returns all unit variants (ideal for `Select`). Payload variants carry 1 positional value.
- `model Name { field: Type [where expr] [= default] }` (newline-separated fields)
  Built-in types: `String`, `Int`, `Float`, `Bool`, `Void`, `List<T>`, `Option<T>`, `Result<T, E>`, `Map<K, V>`, `Id<T>`, `Action`, `Action<T>`.
- `fn name(a: Type) -> RetType [uses [...]] [requires expr] { ... }` (shared pure logic or server-only helper; last expr is returned)
- `service Name { fn method(...) -> RetType uses [...] [requires expr] { ... } }`
  Auto-exposed at `POST /_aether/rpc/Name/method`. Returning `Result<T, String>` turns failed `requires` or failed auth into `Err(...)`.
- `view ComponentName(prop: Type, on_action: Action) uses [ui] { state ...; derived ...; on_mount { ... }; fn ...; render { ... Slot() ... } }`
  ANY view can declare local `state`, `derived`, `on_mount`, `fn` methods, and `Slot()` to render passed children blocks! Call with named props + optional `key`: `ReviewComposer(product_id: p.id, on_posted: reload, key: p.id)`.
- `route "/" -> HomeView` / `route "/product/:id" -> ProductPage`
  Dynamic `:param` segments are extracted as `String` props and validated against the target view's parameters (`E0132`). Navigate with `ui.navigate("/product/{id}")` and `ui.back()`.
- `test "description" { assert cond }` (runs with isolated `:memory:` SQLite DB and cleared auth per test; use `auth.act_as(id, role)` / `auth.clear()` to test protected endpoints).

## Gradual Type Checker & Built-ins
Aether validates types (`E0111`), model fields + `.with()` (`E0110`), mutability (`E0112`), `Bool` conditions (`E0113`), method names (`E0114`), `db` table names (`E0115`), UI tags/props (`E0130`/`E0131`/`E0134`/`E0136`), routes (`E0132`), and `Option?` in `Result` fns (`E0403`).
- Globals: `ok(v)`, `err(e)`, `some(v)`, `None`, `len(x)`, `uid()`, `now()`, `print(x)`, `floor(x)`, `ceil(x)`, `round(x)`, `min(a, b)`, `max(a, b)`, `abs(x)`
- Result/Option methods: `.is_ok()`, `.is_err()`, `.is_some()`, `.is_none()`, `.unwrap()`, `.ok_or(err_msg)`
- String methods: `.len()`, `.trim()`, `.toLowerCase()`, `.toUpperCase()`, `.includes(sub)`, `.startsWith(p)`, `.endsWith(s)`, `.slice(...)`, `.split(sep)`, `.replace(...)`
- List methods: `.len()`, `.push(item)`, `.filter((x) => ...)`, `.map((x) => ...)`, `.sorted((a, b) => Int)`, `.some((x) => ...)`, `.find((x) => ...)`, `.includes(x)`, `.join(sep)`, `list[0]`
- Record update: `record.with(field1: val1, field2: val2)`
- Client UI helpers (`uses [ui]`): `ui.navigate(path)`, `ui.back()`, `ui.set_token(tok)`, `ui.clear_token()`, `ui.get_token()`, `ui.focus(control_id)`, `ui.toast(msg)`, `ui.celebrate()`, `ui.pulse(control_id)`, `ui.burst(control_id, "+1")`
- Client storage (`uses [storage.local]`): `storage.get(key) -> String`, `storage.set(key, val)`, `storage.remove(key)`
- Auth (`uses [secrets]` / `uses [auth.user]` / `uses [auth.admin]`): `auth.issue_token(id, role)`, `auth.verify_token(tok)`, `auth.user`, `auth.admin`, `auth.act_as(id, role)`, `auth.clear()`
- Async timer (`uses [time]`): `time.wait(ms)`

## Backend `db` API (`db.read` / `db.write` — SQLite WAL + JSON Fallback)
- Read: `db.all("Model") -> List<Model>`, `db.find("Model", id) -> Option<Model>`, `db.count("Model") -> Int`
- Write: `db.insert("Model", record)`, `db.update("Model", id, record)`, `db.delete("Model", id) -> Bool`

## Declarative UI Components (validated statically inside `render { ... }`)
- Layout: `Page(title, theme: "focus"|"store"|"dark")`, `Column(gap, padding)`, `Grid(columns, gap, padding)`, `Split(gap, padding)`, `Row(gap, align, justify, compact: "wrap"|"stack"|"keep")`, `Card(padding, variant: "default"|"elevated"|"list"|"item"|"product", key)`, `Divider()`, `Slot()`
- Display: `Image(src, alt, height, on_click)`, `Price(cents, size: "lg"|"md"|"sm")`, `SpecRow(label, value)`, `Heading(text)`, `Subheading(text)`, `Text(text, strike, muted)`, `Badge(text, tone, control_id)`, `Stat(label, value, tone)`, `ProgressBar(value, max, label)`, `Banner(tone, text) { ... }`, `EmptyState(title, subtitle) { ... }`
- Overlays: `Splash(title, subtitle, badge, visible) { ... }`, `Modal(open, title, subtitle, on_close) { ... }`
- Controls: `Input(value: bind s, placeholder, label, disabled, control_id, grow, on_submit, on_cancel)`, `Select(value: bind s, options, label, disabled, control_id, on_cancel)`, `Button(label, variant, size, active, disabled, control_id, on_click, on_cancel)`, `Checkbox(checked, label, disabled, control_id, on_change)`
- Control Flow in `render {}`: `if`, `if let`, `match` (exhaustive), `for x in list { ... }`

## CLI Workflow for Agents
1. `aether check app.ae --json`  — Type, exhaustiveness, UI, route, effect & boundary check with `suggested_fixes`
2. `aether fix app.ae --json`    — Auto-apply deterministic compiler fixes
3. `aether test app.ae --json`   — Run inline `test` blocks with isolated `:memory:` SQLite DBs
4. `aether outline app.ae --json`— Compact symbol/enum/component/RPC map
5. `aether build app.ae --target all --out dist` — Emit Backend + Web + Mobile
"#;
