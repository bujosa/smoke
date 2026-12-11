<div align="center">

# ✦ Aether (`.ae`)

**An AI-Agent-First, Full-Stack Programming Language for Backend, Web, and Mobile.**

*`.ae` modules & packages → Backend (HTTP REST/Webhooks + Native AI `ai.*`/`ai.stream` + Durable Job Queues `@worker`/`queue.*` + Email `email.*` + AES-256-GCM `crypto.*` + Turso/LibSQL Sync + Binary Uploads + RFC 6455 WebSockets + Prometheus `/_aether/metrics` + OpenAPI 3.1 + Cache/RateLimit + Cron + Live SSE + SQLite FKs + Auth) · Reactive Web (DOM + SSR/SEO + Optimistic UI + FileUpload + SVG Charts) · Mobile (Expo) · Edge (`--target edge`) · TS/Python SDKs (`aether sdk`) · Production Deploy (`aether deploy`)*

[![Version](https://img.shields.io/badge/version-1.3.0-6366f1?style=flat-square)](https://github.com/bujosa/aether)
[![Compiler](https://img.shields.io/badge/compiler-Rust-f97316?style=flat-square)](Cargo.toml)
[![Targets](https://img.shields.io/badge/targets-Backend%20%7C%20Web%20%7C%20Mobile%20%7C%20Edge-10b981?style=flat-square)](src/codegen)
[![Zero Deps](https://img.shields.io/badge/compiler%20deps-0%20crates-0ea5e9?style=flat-square)](Cargo.toml)
[![License](https://img.shields.io/badge/license-MIT-94a3b8?style=flat-square)](LICENSE)

[Documentation (`aether-docs`)](https://github.com/bujosa/aether-docs) · [Live Todo App (`aether-todo`)](https://github.com/bujosa/aether-todo) · [Language Spec](docs/LANGUAGE_SPEC.md)

</div>

---

## Why Aether?

Modern full-stack development forces humans and AI agents to keep **4+ languages and layers in sync** (SQL/ORM + REST/OpenAPI + TypeScript/React + Swift/Kotlin). Aether collapses the entire stack into **one canonical, strongly-checked language** built specifically for **AI-agent reasoning and instant iteration**:

| Pillar | What Aether Gives You |
|---|---|
| **Queues, Email, Crypto, Charts & SDKs (`v1.3`)** | Durable background job queues (`queue.enqueue`/`pending`/`dead_letters`/`drain`, `@worker "topic" @retries N`, `GET /_aether/queues`), zero-dep transactional email (`email.send` for Resend/SendGrid/Postmark + local `GET /_aether/mailbox`), universal `crypto.*` (`sha256`, `base64_encode`/`decode`, `uuid` + server AES-256-GCM `encrypt`/`decrypt`), `http.cookie(name)`, zero-dep SVG **`Chart`** (#34) & **`Accordion`** (#35) across Web & Mobile, plus **`aether sdk --lang ts|python`** & **15th MCP tool (`aether_sdk`)**! |
| **Streaming AI, Cloud DB, Uploads & Deploy (`v1.2`)** | Live LLM token streaming via **`ai.stream(prompt, channel:, on_token:)`** pushing directly into RFC 6455 WebSockets across OpenAI/Anthropic/Gemini/mocks, full-text **`db.search("Model", q)`**, **PostgreSQL + SQLite** DDL migrations (`aether migrate --dialect postgres`), **zero-dep Turso/LibSQL HTTP v2 Cloud Sync** (`AETHER_DB_URL` + `AETHER_DB_TOKEN`), **binary uploads (`POST /_aether/upload` raw/JSON/multipart + `GET /_aether/files/:key`)** with UI primitive #33 **`FileUpload`**, one-command **`aether deploy`** (`Dockerfile`, `docker-compose.yml`, `fly.toml`, `render.yaml`, `wrangler.toml`, SQL migrations & minified 4-target `dist/`) + **14th MCP tool (`aether_deploy`)**, and flagship full-stack **`apps/ai-studio.ae`**! |
| **Native AI Stdlib, Telemetry, SSR/SEO & Bench (`v1.1`)** | Server-only **`uses [ai]`** capability (`ai.complete`, compile-time schema-validated **`ai.extract("Model", ...)`** enforcing `where` invariants, `ai.embed`, pure universal **`ai.cosine`**, deterministic offline `ai.mock` across OpenAI/Anthropic/Gemini/Ollama), automatic **`X-Request-Id`**, **`Server-Timing`**, and **`GET /_aether/metrics`** (Prometheus 0.0.4 + JSON) on Server & Edge, compiled Web SEO/OpenGraph/SVG favicon/zero-FOUC SSR shell, plus **`aether bench`** CLI & **13th MCP tool (`aether_bench`)**. |
| **Optimistic UI, WebSockets & Edge Workers (`v1.0`)** | Declarative `optimistic { ... }` view blocks with automatic state rollback on `Err` (`E0310`), zero-dep **bidirectional RFC 6455 WebSockets** & presence rooms (`on_channel "room" (msg) {}`, `realtime.publish`/`presence`, `GET /_aether/ws`) on both Bun & Node 24, **Web-Standard Edge Worker target (`--target edge` → `worker.mjs` + `wrangler.toml`, 0 `node:*` imports)**, installable `.vsix` packager (`scripts/pack-vsix.sh`), and `install.sh`. |
| **Capability-Sandboxed Package System (`v0.10`)** | Share & reuse `.ae` packages via `aether new --template package`, `aether add <pkg> --path\|--git`, `aether install`, `aether.lock` (SHA-256), `aether pkg audit\|pack`, bare imports (`import "pkg"`, `import { X } from "pkg"`), and **compile-time capability sandboxing (`E0309`)** enforcing `aether.json` `"permissions"` (zero `postinstall` scripts!). |
| **Relational Preloads & SQL Migrations (`v0.10`)** | Typed `@ref` traversal helpers (`db.children("Child", "fk", id)` & `db.parent("Parent", fk_id)`) plus deterministic, topologically ordered SQLite DDL migrations via `aether migrate <file.ae> [--out migrations/]` (SHA-256 schema fingerprint) and MCP `aether_migrate` / `aether_pkg_audit` (**12 MCP tools**). |
| **AI-Agent Context Engine (`v0.9`)** | Single-call ~400-token project snapshot (`aether context <file> [--json]` & MCP `aether_context`) returning multi-file graph, installed packages & permissions, diagnostics health + fixable count, models, services, views, routes, `on_live`, and tests — plus `CodeBlock`, `ui.copy()` & `theme: "docs"` (`v0.9.1`). |
| **Ultra-Optimization Engine (`v0.8.1`)** | Routed-view deduplication, reachability tree-shaking across Server/Web/Mobile, zero-dep `aether build --minify` (JS & CSS), automatic `node:zlib` Gzip + ETag `304 Not Modified` on static assets & OpenAPI, and LTO-stripped Rust release builds (**Web JS -39.3% raw / -88.3% gzip wire**). |
| **Production API Engine (`v0.8`)** | Auto-generated **OpenAPI 3.1.0** (`GET /_aether/openapi.json` & `aether openapi` & MCP `aether_openapi`), zero-dep interactive API Explorer at `GET /_aether/docs`, per-IP sliding-window `@rate_limit N` (`429` + `Retry-After`), DB-write-auto-invalidated `@cache N` (`X-Aether-Cache`), security headers, JSON access logging (`AETHER_LOG=json`) and `aether doctor`. |
| **Relational Foreign Keys & Bulk DB (`v0.7.2`)** | Declarative `@ref(Model[, restrict\|cascade\|set_null])` enforced on **both** SQLite (`PRAGMA foreign_keys = ON`) and JSON fallback, plus `db.exists`, partial `db.patch`, and filtered `db.delete_where`. |
| **Universal Runtime & Webhook Crypto (`v0.7.1`)** | Universal `log`, `rand` (`int`/`float`/`bool`/`uuid`/`pick`), `time.now`/`time.iso`, inclusive ranges (`..=`), Option-safe `list.find`, `reduce`/`flat_map`/`sum`/`unique`/`parse_int`/`parse_float`, `map.set`/`remove`, `auth.hmac_sha256`/`timing_safe_eq` & server `http.header/method/path/ip`. |
| **Declarative REST, Webhooks & Cron Jobs (`v0.7`)** | Annotate `service` methods with `@get`, `@post`, `@put`, `@patch`, `@delete` (`:params`, query strings, raw `body: String` webhooks, decoded JSON models, automatic `auth.user`/`auth.admin` 401/403 & `Result` 200/400/404 mapping) and zero-arg `@every N` / `@cron "*/5 * * * *"` background jobs. |
| **First-Class Mobile Parity & New UI (`v0.6.2`)** | Real Expo `device.*` runtime (`haptics`, `camera`, `gps`, `biometrics`, `push`), animated Toast banner overlay, `AsyncStorage` persistence & token hydration, full layout tokens, auto-generated Expo `package.json`/`app.json`, plus `Tabs`, `Avatar`, and `Table` across Web & Mobile. |
| **Zero-Friction LLM Ergonomics (`v0.6.1`)** | Raw strings (`r"..."`, `r#"..."#`), map literals (`{ "k": v }`, `{:}`), `while`/`break`/`continue`, unified `snake_case` stdlib + `.unwrap_or()`, `scrypt` password hashing (`auth.hash_password`/`verify_password`), sandboxed `fs` capability, and `Input(kind: "password"|"email"|...)`. |
| **Real-Time Live SSE (`v0.6`)** | Declarative `on_live [Model1, Model2] { ... }` in any `view` subscribes to transaction-safe `GET /_aether/events` SSE streams (only committed writes emit; rolled-back transactions stay silent) with auto-reconnect and unmount cleanup on Web & Mobile. |
| **Indexed & Rich SQL Queries (`v0.6`)** | Declarative `@index` and `@unique` model field attributes plus statically typed `_gt`, `_gte`, `_lt`, `_lte`, `_ne`, `_contains`, `_in`, `order_by`, `limit`, and `offset` compiled to parameterized SQLite and JSON parity. |
| **AI-Native MCP + Formatter + Full LSP (`v0.6`–`v0.9`)** | Zero-dep `aether mcp` stdio server (**10 structured tools** including `aether_context`, `aether_openapi`, `aether_symbol`), canonical `aether fmt [--write|--check]`, and LSP `completion`, `documentSymbol`, and `formatting` wired into `editors/vscode/`. |
| **Relational SQLite + ACID Tx (`v0.5`)** | One SQLite table per `model` with schema evolution, parameterized `db.where`/`db.first`/`db.count`, ACID `db.transaction` (rollback on `Err` or `?`), strict `db.insert`/`db.upsert`, and validated RPC decoders. |
| **External Interop (`v0.5`)** | Server `env.get`/`env.require`, typed HTTP `net.get`/`net.post` (+ `net.mock` in tests), `json.encode`/`json.decode`, and effect-tracked `extern fn ... from "./mod.mjs"` FFI across Server/Web/Mobile. |
| **LSP, VS Code, HMR & Scaffolder (`v0.5`)** | Zero-dep `aether lsp` + `editors/vscode/` extension, live file-watching `aether dev` with SSE HMR + error overlay + `.env`, `aether new`, plus `Link`, `Textarea`, `Spinner`, layout tokens (`E0137`), and module aliases (`import ... as` / `import { ... }`). |
| **Multi-File Modules (`v0.4`)** | Split apps cleanly with `import "./models.ae"`, diamond deduplication, cycle (`E0040`) & missing-file (`E0041`) checks, and exact per-file diagnostics. |
| **Native SQLite + HMAC Auth (`v0.4`)** | Zero-dependency SQLite WAL storage (`node:sqlite`/`bun:sqlite` + JSON fallback) and real HMAC-SHA256 Bearer auth (`uses [secrets]`, `uses [auth.user]`, `uses [auth.admin]`) isolated per request via `AsyncLocalStorage`. |
| **Stateful Components, `Slot()` & Router (`v0.4`)** | Any `view` can hold local `state`, `on_mount`, `fn` methods, and `Slot()` children; `route "/product/:id" -> View` + `ui.navigate`/`ui.back` compile to SPA History (Web) and stack navigation (Mobile). |
| **`match` & `if let` in `render {}` (`v0.4`)** | Exhaustive `match` (`E0120`) and `if let Some(x) = opt` directly inside UI render trees, plus `if let` expressions and math builtins (`floor`, `ceil`, `round`, `min`, `max`, `abs`). |
| **Gradual Type Checker (`v0.3`)** | Infers literals, models, `.with()`, lambdas, `db.*` tables, and catches mismatches, unknown fields/methods/tables, and immutable reassignment (`E0110`–`E0115`) with autofixes. |
| **Typed `enum` + Exhaustive `match`** | Unit & single-payload enums (`Enum.Variant`, `Enum.values()`), qualified patterns, and hard-error exhaustiveness (`E0120`) for enums, `Result`, `Option`, `Bool`, and literals. |
| **Composable Views & UI Validation** | Stateless parameterized `view` components (`Action` props) compiled to Web & Mobile, plus static tag/prop checking with did-you-mean autofixes (`E0130`–`E0136`). |
| **Real `?` + `.ok_or()` Error Flow** | Early-return `?` propagation without throwing, `.ok_or()` Option-to-Result conversion (`E0401`–`E0404`), and lowered `let x = match ... { return ... }`. |
| **Zero Function Coloring** | Call backend services directly (`Store.checkout(...)`) — no `async`/`await`, no `fetch`, no REST glue. |
| **Explicit Effects (`uses [...]`)** | Every function declares its capabilities (`db.read`, `db.write`, `net`, `ui`, `device.camera`), and server-only helpers are stripped from client bundles. |
| **Static Server / Client Boundaries** | Impossible to leak `db.*` or `secrets` into a client `view` (`E0301`) or `ui` into a `service` (`E0302`). |
| **Built-In Contracts & Inline Tests** | `where`, `requires`, and `test "..." { ... }` live right next to logic and run in ~1ms with isolated DBs. |
| **AI-Native CLI Protocol** | `aether spec` (~1k-token guide), `check --json`, `outline --json`, and deterministic `aether fix` (`const`, `===`, `await`, `::`, `null`, UI typos). |

---

## Architecture

```mermaid
flowchart LR
    AE["app.ae<br/>model · service · view · route · test"] --> LEX["Lexer & Parser<br/>+ LLM Anti-Habit Recovery"]
    LEX --> CHK["Type, Effect &<br/>Boundary Checker"]
    CHK --> JSON["Agent Protocol<br/>check --json · outline --json · fix"]
    CHK --> BE["Backend Target<br/>Node/Bun HTTP + RPC + DB"]
    CHK --> WEB["Web Target<br/>Reactive DOM Patcher + CSS"]
    CHK --> MOB["Mobile Target<br/>React Native / Expo TSX"]
    CHK --> TST["Inline Test Runner<br/>Isolated DB per test"]
```

---

## Taste of Aether

```rust
model Todo {
  id: String
  title: String where len(title) >= 1
  done: Bool = false
}

service Todos {
  fn create(title: String) -> Result<Todo, String>
    uses [db.write, net]
    requires len(title.trim()) > 0
  {
    let todo = Todo(id: uid(), title: title.trim(), done: false)
    db.insert("Todo", todo)
    ok(todo)
  }
}

view TodoApp() uses [ui, net] {
  state items: List<Todo> = []
  state draft: String = ""

  fn add() uses [net] {
    match Todos.create(draft) {
      Ok(todo) => { items.push(todo); draft = "" }
      Err(_)   => {}
    }
  }

  render {
    Page(title: "Aether Todo") {
      Column(gap: 16) {
        Heading("Aether Todo")
        Row(gap: 8) {
          Input(value: bind draft, placeholder: "New task...", on_submit: add)
          Button(label: "+ Add", on_click: add)
        }
        for todo in items {
          Card(variant: "item") { Text(todo.title, strike: todo.done) }
        }
      }
    }
  }
}

route "/" -> TodoApp
```

---

## CLI Reference

| Command | Purpose | Speed |
|---|---|---|
| `aether spec` | Prints the compact ~1,000-token 1-page AI-agent reference | `<1ms` |
| `aether context <file> [--json]` | Single-call ~400-token project snapshot (files, errors, models, routes, views) | `~1ms` |
| `aether check <file> [--json]` | Checks syntax, types, effects, and boundaries with `suggested_fixes` | `~1ms` |
| `aether fix <file> [--json]` | Deterministically applies compiler auto-fixes in-place | `~2ms` |
| `aether fmt <file> [--write\|--check]` | Canonical 2-space comment-preserving formatter | `<1ms` |
| `aether outline <file> [--json]` | Emits a token-compact map of models, RPC paths, views, and effects | `~1ms` |
| `aether openapi <file> [--out ...]` | Generates OpenAPI 3.1.0 JSON schema for all REST & RPC endpoints | `~1ms` |
| `aether migrate <file> [--out ...]` | Generates topologically ordered SQLite DDL migration + SHA-256 hash | `~1ms` |
| `aether test <file> [--json]` | Runs inline `test` blocks with isolated DB per test | `~1ms` |
| `aether build <file> --target all\|server\|web\|mobile\|edge --out dist [--minify]` | Compiles tree-shaken Backend, Web, Expo Mobile, or Web-Standard Edge bundles | `~2ms` |
| `aether dev <file> --port 3123` | Live-reloading full-stack dev server (watcher + `.env` + SSE HMR) | `<50ms` |
| `aether new <name> [--template fullstack\|api\|minimal\|package]` | Scaffolds a new app or capability-sandboxed package | `<10ms` |
| `aether add <pkg> --path\|--git ...` | Installs a package & pins SHA-256 / commit in `aether.json` + `aether.lock` | `<50ms` |
| `aether install [dir]` | Restores all dependencies deterministically from `aether.json` | `<50ms` |
| `aether pkg audit\|pack [dir]` | Audits dependency capability permissions (`E0309`) or packs `.tar.gz` | `~5ms` |
| `aether doctor [--json]` | Verifies local Node/Bun/SQLite/Expo toolchain & workspace health | `~20ms` |
| `aether lsp` | Zero-dep LSP over stdio (diagnostics, hover, definition, completion, outline, format) | `<2ms` |
| `aether mcp` | Zero-dep Model Context Protocol stdio server (**12 structured AI-agent tools**) | `<2ms` |

---

## Quick Start

```bash
# 1. Build the compiler (pure Rust stdlib — builds in ~1s)
cargo build --release

# 2. Run the compiler test suite (97 Rust tests)
cargo test

# 3. Check, test, and run the included full-stack apps (Todo + Store)
./target/release/aether check apps/shop.ae --json
./target/release/aether test apps/shop.ae --json
./target/release/aether dev apps/shop.ae --port 3124
```

---

## Blind AI-Agent Experiment Result

To validate AI-agent ergonomics objectively, a fresh agent with **zero knowledge of Aether's source code** was given only `aether spec` and asked to build a 283-line full-stack Todo App ([apps/todo.ae](apps/todo.ae)):

- **Attempt 1:** 0 syntax errors, 0 type errors, 4 missing `uses [net]` annotations.
- **`aether fix --json`:** Auto-fixed all 4 errors in one deterministic shot → **0 errors, 0 warnings**.
- **Verification:** **5/5 inline tests passing (~1ms)**, all 3 targets compiled in **2ms**.

---

## Ecosystem Repositories

- **[bujosa/aether](https://github.com/bujosa/aether)** — Core compiler, effect checker, auto-fixer, and multi-target codegen (this repo).
- **[bujosa/aether-todo](https://github.com/bujosa/aether-todo)** — Standalone full-stack Todo App showcase built in Aether (Backend + Web + Mobile).
- **[bujosa/aether-docs](https://github.com/bujosa/aether-docs)** — Official documentation guides, `llms.txt`, and interactive docs portal **built 100% in Aether (`docs.ae`)**.
