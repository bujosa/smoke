//! Compact 1-page language reference designed to fit cleanly in an AI agent's context window.

pub const AETHER_AGENT_SPEC: &str = r#"# Aether (.ae) v0.3 — AI-Agent Quick Reference

Aether compiles ONE `.ae` file into:
- Backend HTTP + Typed RPC Server (Node/Bun, atomic JSON persistence in `.aether-data/db.json`)
- Reactive Web App (HTML/CSS/JS with keyed VDOM patching + motion engine)
- Mobile App (React Native / Expo `App.tsx`)

## Core Rules (Read First)
1. Use `let` (immutable) and `let mut` (mutable) — NEVER `const` or `var`. Reassigning an immutable `let` is error `E0112`.
2. Use `fn` — NEVER `function` or `def`.
3. NO `async` or `await` keywords — Aether handles RPC/async automatically.
4. Strict equality is `==` and `!=` — NEVER `===` or `!==`.
5. NO `null` or `undefined` — use `Option<T>` (`some(x)` / `None`) and `Result<T, E>` (`ok(x)` / `err(msg)`).
6. Use `.` (NEVER `::`) for enum variants: `OrderStatus.Confirmed`, `OrderStatus.Cancelled("reason")`.
7. `match` is exhaustively checked as a hard error (`E0120`): cover all enum variants, `Ok`/`Err`, `Some`/`None`, or add `_ => ...`. Always qualify enum patterns (`Tab.Shop => ...`).
8. Propagate errors with `?` + `.ok_or("msg")`: `let prod = db.find("Product", id).ok_or("Not found")?`. Legal only in functions returning `Result` or `Option` (never inside lambdas).
9. Explicit effects via `uses [...]`:
   - Server-only (`service` / server `fn`, stripped from client bundles): `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `auth.user`, `auth.admin`
   - Client-only (`view`): `ui`, `storage.local`
   - Mobile-only (`view`): `device.camera`, `device.gps`, `device.haptics`, `device.push`, `device.biometrics`
   - Universal: `net`, `time`, `rand`, `log`
   - Calling any `Service.method(...)` from a `view` requires `net` on BOTH the enclosing `view` AND any view-local `fn`. `on_mount` inherits the view's effects.
   - NEVER call `db.*` directly inside a `view`; always go through a `service`.
   - Inside a `view`, never shadow a `state` or `derived` variable name with a param, `let`, `for`, lambda, or `match` binding (`E0109`).

## Top-Level Declarations
- `enum Name { VariantA, VariantB, VariantC(PayloadType) }`
  Unit variants serialize as strings (`"VariantA"`); `Name.values()` returns all unit variants (ideal for `Select`). Payload variants carry 1 positional value.
- `model Name { field: Type [where expr] [= default] }` (newline-separated fields)
  Built-in types: `String`, `Int`, `Float`, `Bool`, `Void`, `List<T>`, `Option<T>`, `Result<T, E>`, `Map<K, V>`, `Id<T>`, `Action`, `Action<T>`.
  Construct with named args: `Task(id: uid(), title: "Hi", done: false)`.
- `fn name(a: Type) -> RetType [uses [...]] [requires expr] { ... }` (shared pure logic or server-only helper; last expr is returned)
- `service Name { fn method(...) -> RetType uses [...] [requires expr] { ... } }`
  Auto-exposed at `POST /_aether/rpc/Name/method`. Returning `Result<T, String>` turns failed `requires` into `Err(...)`.
- `view ComponentName(prop: Type, on_action: Action) uses [ui] { derived ...; render { ... } }`
  Parameterized views are stateless composable components (no `state`, `on_mount`, `fn`, or children block). Call with named props + optional `key`: `ProductCard(product: p, on_add: () => add(p), key: p.id)`.
- `view RootApp() uses [ui, net] { state ...; derived ...; on_mount { ... }; fn ...; render { ... } }`
- `route "/" -> RootApp` (must target a root view with no parameters)
- `test "description" { assert cond }` (runs with isolated empty DB per test)

## Gradual Type Checker & Built-ins
Aether validates types (`E0111`), model fields + `.with()` (`E0110`), mutability (`E0112`), `Bool` conditions (`E0113`), method names (`E0114`), `db` table names (`E0115`), UI tags/props (`E0130`/`E0131`/`E0136`), and `Option?` in `Result` fns (`E0403`).
- Globals: `ok(v)`, `err(e)`, `some(v)`, `None`, `len(x)`, `uid()`, `now()`, `print(x)`
- Result/Option methods: `.is_ok()`, `.is_err()`, `.is_some()`, `.is_none()`, `.unwrap()`, `.ok_or(err_msg)`
- String methods: `.len()`, `.trim()`, `.toLowerCase()`, `.toUpperCase()`, `.includes(sub)`, `.startsWith(p)`, `.endsWith(s)`, `.slice(...)`, `.split(sep)`, `.replace(...)`
- List methods: `.len()`, `.push(item)`, `.filter((x) => ...)`, `.map((x) => ...)`, `.sorted((a, b) => Int)` (non-mutating), `.some((x) => ...)`, `.find((x) => ...)`, `.includes(x)`, `.join(sep)`, `list[0]`
- Numbers: `.toFixed(n)`, `.toString()`
- Record update: `record.with(field1: val1, field2: val2)` (checked against model fields & types)
- Client UI helpers (`uses [ui]`): `ui.focus(control_id)`, `ui.toast(msg)`, `ui.celebrate()`, `ui.pulse(control_id)`, `ui.burst(control_id, "+1")`
- Async timer (`uses [time]`): `time.wait(ms)` (auto-awaited inside `on_mount`, view methods, and event lambdas)
- String interpolation: `"Pending: {count} of {total}"`
- Match patterns: `Enum.Unit => ...`, `Enum.Payload(x) => ...`, `Ok(v) => ...`, `Err(e) => ...`, `Some(v) => ...`, `None => ...`, `_ => ...`, literals.
- Control flow: `if`/`else if`/`else`, `match`, `for x in list { ... }`, `return expr` (works inside statement-level `let x = match ...`).

## Backend `db` API (`db.read` / `db.write`)
- Read: `db.all("Model") -> List<Model>`, `db.find("Model", id) -> Option<Model>`, `db.count("Model") -> Int`
- Write: `db.insert("Model", record)`, `db.update("Model", id, record)`, `db.delete("Model", id) -> Bool` (atomic temp-file + rename)

## Declarative UI Components (validated statically inside `render { ... }`)
- Layout: `Page(title, theme: "focus"|"store"|"dark")`, `Column(gap, padding)`, `Grid(columns, gap, padding)`, `Split(gap, padding)`, `Row(gap, align, justify, compact: "wrap"|"stack"|"keep")`, `Card(padding, variant: "default"|"elevated"|"list"|"item"|"product", key)`, `Divider()`
- Display: `Image(src, alt, height, on_click)`, `Price(cents, size: "lg"|"md"|"sm")`, `SpecRow(label, value)`, `Heading(text)`, `Subheading(text)`, `Text(text, strike, muted)`, `Badge(text, tone, control_id)`, `Stat(label, value, tone)`, `ProgressBar(value, max, label)`, `Banner(tone, text) { ... }`, `EmptyState(title, subtitle) { ... }`
- Overlays: `Splash(title, subtitle, badge, visible) { ... }`, `Modal(open, title, subtitle, on_close) { ... }`
- Controls: `Input(value: bind s, placeholder, label, disabled, control_id, grow, on_submit, on_cancel)`, `Select(value: bind s, options, label, disabled, control_id, on_cancel)`, `Button(label, variant, size, active, disabled, control_id, on_click, on_cancel)`, `Checkbox(checked, label, disabled, control_id, on_change)`
- Custom components: any parameterized `view Name(...)` called with named props + optional `key`.

## CLI Workflow for Agents
1. `aether check app.ae --json`  — Type, exhaustiveness, UI, effect & boundary check with `suggested_fixes`
2. `aether fix app.ae --json`    — Auto-apply deterministic compiler fixes
3. `aether test app.ae --json`   — Run inline `test` blocks with isolated DBs
4. `aether outline app.ae --json`— Compact symbol/enum/component/RPC map
5. `aether build app.ae --target all --out dist` — Emit Backend + Web + Mobile
"#;
