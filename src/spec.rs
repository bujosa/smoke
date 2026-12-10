//! Compact 1-page language reference designed to fit cleanly in an AI agent's context window.

pub const AETHER_AGENT_SPEC: &str = r#"# Aether (.ae) v0.2 — AI-Agent Quick Reference

Aether compiles ONE `.ae` file into:
- Backend HTTP + Typed RPC Server (Node/Bun, JSON persistence in `.aether-data/db.json`)
- Reactive Web App (HTML/CSS/JS with fine-grained DOM patching)
- Mobile App (React Native / Expo `App.tsx`)

## Core Rules (Read First)
1. Use `let` (immutable) and `let mut` (mutable) — NEVER `const` or `var`.
2. Use `fn` — NEVER `function` or `def`.
3. NO `async` or `await` keywords — Aether handles RPC/async automatically.
4. Strict equality is `==` and `!=` — NEVER `===` or `!==`.
5. NO `null` or `undefined` — use `Option` (`some(x)` / `None`) and `Result` (`ok(x)` / `err(msg)`) with `match`.
6. Explicit effects via `uses [...]`:
   - Server-only (`service` / server `fn`): `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `auth.user`, `auth.admin`
   - Client-only (`view`): `ui`, `storage.local`
   - Mobile-only (`view`): `device.camera`, `device.gps`, `device.haptics`, `device.push`, `device.biometrics`
   - Universal: `net`, `time`, `rand`, `log`
   - Calling any `Service.method(...)` from a `view` requires `net` on BOTH the enclosing `view` AND any view-local `fn` that calls the service (e.g. `fn add_todo() uses [net] { ... }`). `on_mount` inherits the view's effects.
   - NEVER call `db.*` directly inside a `view`; always go through a `service`.

## Top-Level Declarations
- `model Name { field: Type [where expr] [= default] }` (newline-separated fields)
  Built-in types: `String`, `Int`, `Float`, `Bool`, `Void`, `List<T>`, `Option<T>`, `Result<T, E>`, `Map<K, V>`, `Id<T>`.
  Construct with named args: `Task(id: uid(), title: "Hi", done: false)`.
- `fn name(a: Type) -> RetType [uses [...]] [requires expr] { ... }` (shared pure logic; last expr is returned)
- `service Name { fn method(...) -> RetType uses [...] [requires expr] { ... } }`
  Auto-exposed at `POST /_aether/rpc/Name/method`. Returning `Result<T, String>` turns failed `requires` into `Err(...)`.
- `view Name() uses [ui, net] { ... }` containing:
  - `state items: List<Task> = []`
  - `derived count = len(items)`
  - `on_mount { items = Tasks.list() }`
  - `fn add() uses [net] { ... }` (remember `uses [net]` if calling any `Service.method`)
  - `render { ... }` (event props accept handlers or lambdas: `on_click: () => remove(item.id)`)
- `route "/" -> ViewName`
- `test "description" { assert cond }` (runs with isolated empty DB per test)

## Built-ins & Methods
- Globals (pure / no effect required): `ok(v)`, `err(e)`, `some(v)`, `None`, `len(x)`, `uid()`, `now()`, `print(x)`
- Result/Option methods: `.is_ok()`, `.is_err()`, `.is_some()`, `.is_none()`, `.unwrap()`
- String methods: `.trim()`, `.len()`, `.toLowerCase()`, `.toUpperCase()`, `.includes(sub)`, `.startsWith(p)`
- List methods: `.len()`, `.push(item)`, `.filter((x) => ...)`, `.map((x) => ...)`, `.some((x) => ...)`, `.find((x) => ...)`, `list[0]`
- String interpolation: `"Pending: {count} of {total}"`
- Match patterns (newline-separated): `Ok(v) => ...`, `Ok(_) => ...`, `Err(e) => ...`, `Some(v) => ...`, `None => ...`, `_ => ...`, literals.
- Control flow (`if` works as both statement and expression): `if cond { ... } else if cond2 { ... } else { ... }`, `for x in list { ... }`, `return expr`

## Backend `db` API (requires `db.read` / `db.write`)
- Read (`db.read`): `db.all("Table")`, `db.find("Table", id)` -> `Option<T>`, `db.count("Table")`
- Write (`db.write`): `db.insert("Table", record)`, `db.update("Table", id, record)`, `db.delete("Table", id)` -> `Bool`

## Declarative UI Components (inside `render { ... }`)
Supports nested `if cond { ... } else { ... }` and `for item in list { ... }`.
- `Page(title: "...") { ... }` — Centered responsive page container
- `Column(gap: 16, padding: 24) { ... }` — Vertical flex container
- `Row(gap: 8, align: "center", justify: "between") { ... }` — Horizontal flex container (`justify`: `"start"|"between"|"end"|"center"`)
- `Card(padding: 16, variant: "default"|"elevated"|"item") { ... }` — Glassmorphic surface card
- `Heading("Title")` / `Subheading("Subtitle")` / `Text("Body", strike: Bool, muted: Bool)`
- `Badge(text: "Alta", tone: "neutral"|"accent"|"success"|"warning"|"danger")`
- `Stat(label: "Pendientes", value: count, tone: "neutral"|"accent"|"warning"|"success"|"danger")` — KPI tile
- `ProgressBar(value: done, max: total, label: "Progreso")` — Animated progress bar with percentage
- `Banner(tone: "error"|"info"|"success", text: msg)`
- `EmptyState(title: "Sin tareas", subtitle: "Agrega tu primera tarea arriba")`
- `Divider()` — Horizontal separator line
- `Input(value: bind state_var, placeholder: "...", on_submit: action_fn)` — Two-way bound text input (Enter triggers `on_submit`)
- `Select(value: bind state_var, options: ["Alta", "Media", "Baja"])` — Two-way bound dropdown
- `Button(label: "Agregar", variant: "primary"|"secondary"|"ghost"|"danger", active: Bool, on_click: handler)`
- `Checkbox(checked: Bool, on_change: handler)`

## CLI Workflow for Agents
1. `aether check app.ae --json`  — Fast type, effect & boundary check with exact `suggested_fixes`
2. `aether fix app.ae --json`    — Auto-apply deterministic compiler fixes
3. `aether test app.ae --json`   — Run inline `test` blocks
4. `aether outline app.ae --json`— Compact symbol/RPC map
5. `aether build app.ae --target all --out dist` — Emit Backend + Web + Mobile
"#;
