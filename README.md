<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/onza-dark.svg">
  <img src="brand/onza.svg" alt="Onza" width="320">
</picture>

# Onza · One Language for Full-Stack, Edge, WASM & Native Backends

Write models, services, reactive UI views, animations, and tests in clean **`.oz`** (or `.onza`) files. **Onza** is a **zero-dependency Rust compiler** (`~3.7 MB` single binary) that verifies types, effects, and client/server boundaries at compile time and emits:

- **Polyglot Multi-Database Backends (`--target server`, `postgres`, `mysql`/`mariadb`, `mongo`)** — Built-in zero-setup **SQLite WAL** (plus isolated per-model `@db("store")` polyglot routing), dedicated pooled **PostgreSQL** (`pg`), **MariaDB / MySQL 8+** (`mysql2/promise`), and **MongoDB 6/7/8** (`mongodb`) server targets with ACID transactions, durable queues, full DDL/`$jsonSchema` + incremental delta migrations (`onza migrate --dialect sqlite|postgres|mysql|mariadb|mongo`), and strong model contracts (`@db`, `@table`/`@collection`, `@timestamps`, `@soft_delete`, `@secret`, `@immutable`, `@check`).
- **Modular Folder Barrels & Declarative HTTP Middleware** — Split large apps cleanly into `models/`, `middleware/`, `services/`, and `views/` folders (`import "./models"`, `import "./middleware" as mw`, `import "pkg/sub"` auto-resolve `index.oz` / `mod.oz` / `lib.oz`) and compose zero-`next()`-bug filters (`@before "/api/*"`, `@after "/api/*"`, `@middleware` + `@use(...)`, `@on_error`, `http.ctx`/`set_ctx`/`set_response_header`/`set_cookie`) across **Node/Bun Server, Edge Workers, and Native C11** with zero bytes emitted when unused (see [`examples/middleware/`](examples/middleware/app.oz)).
- **Built-in Observability & DNS** — Every HTTP response emits `X-Request-Id` and `Server-Timing`; enable structured JSON access logs with `ONZA_LOG=json` (JS and C11), resolve DNS with `net.dns(host)` (`uses [net]`), and run live database ping + DNS diagnostics via `/_onza/health?deep=1&dns=localhost`.
- **True SSR + Data Prefetching + In-Place Hydration & Source Map v3** — Node (`dist/server/ssr.mjs`) and Edge (`worker.mjs`) render route views server-side (`X-Onza-Render: server`), prefetching statically safe public/GET `on_mount` service calls directly into the initial HTML + `<script id="__ae_ssr_state">`, then hydrate existing DOM nodes in place with zero flash or lost input. Pure-Rust VLQ **Source Map v3** (`app.js.map`, `server.mjs.map`) maps exact `.oz` lines and columns even through `--minify`.
- **First-Class `trait`, `impl` Methods, Interactive REPL & Pro LSP** — Declare reusable traits with optional default method bodies (`trait Printable { fn label(self) -> String  fn badge(self) -> String { "[{self.label()}]" } }`), implement them (`impl Printable for User`), constrain generics (`fn render<T: Printable + Billable>(item: T)`) with zero-overhead compile-time monomorphization across every backend including C11, attach inherent methods (`impl Rect`), explore interactively with `onza repl`, iterate rapidly with `onza test --filter <pattern> --watch`, and refactor across files with built-in LSP **Find All References**, **Workspace Rename**, **Inlay Type Hints**, and receiver dot-completion in VS Code & Cursor.
- **Capability-Audited Package Registry & Official Ecosystem Packages** — Search and inspect local or HTTP/HTTPS registries (`onza pkg search`, `onza pkg info`), install SHA-256 verified packages with zero postinstall scripts (`onza add onza-money --registry https://... --version 1.0.0`), audit lockfiles (`onza pkg audit --locked`), use 6 official pure/UI packages in [`packages/`](packages/README.md) (`onza-validate`, `onza-money`, `onza-datetime`, `onza-http`, `onza-auth`, `onza-ui`), or self-host the full-stack Onza Package Registry ([`apps/onza-registry/`](apps/onza-registry/app.oz)) written 100% in `.oz`.
- **Typed Raw SQL & First-Class `node:*` / `npm:*` Interop** — Escape to parameterized SQL whenever you need CTEs or custom joins via `db.sql("Model", query, [params]) -> List<Model>` (`db.read`, statically blocks mutating SQL with `E0305`) and `db.exec(query, [params]) -> Int` (`db.write`, auto `? -> $N` on PostgreSQL), and import Node built-ins or npm packages directly without wrapper files (`extern fn randomUUID() -> String from "node:crypto"`, `from "npm:stripe"`, `from "@scope/pkg"`).
- **Zero-Toolchain Direct Native Binary (`--target bin`)** — Pure-Rust machine-code compiler emitting signed **macOS ARM64 Mach-O**, static **Linux x86_64/ARM64 ELF64**, and **Windows x86_64 PE32+** executables with zero-frame leaf functions, shrink-wrapped recursion, callee-saved call temps, magic-number strength reduction, and fused bit-test/compare branches. Compiles in **~5–7 ms** into a **`~16 KB` standalone executable** with **zero `clang`, zero `rustc`, zero linker, and zero `codesign`**—outperforming Go 1.26 on CPU compute (`252.5 ms` vs `261.9 ms`).
- **Smart Auto-Native (`--target auto`)** — Automatically picks `--target bin` (pure compute), `--target c` (REST, RPC, SQLite WAL / pooled `libpq` Postgres, native SSE `on_live`, and full-stack Web SPA + API single binary), or falls back seamlessly to `--target server` / `--target all` for WebSockets/AI apps.
- **Full-Stack Native C11 + LLVM (`--target c`)** — Compiles APIs **and full multi-module Web + RPC + Middleware + DB apps** (including an 11-file Netflix clone into **one `246 KB` binary running in `3.2 MB` RSS**, a 16-vehicle cross-faceted automotive catalog into **`181 KB`**, full-stack todo into **`116 KB`**, and `hello` into **`68 KB`** serving **308k+ req/s** at **`2.17 MB` RSS**) with a multi-core 256-batch `kqueue`/`epoll` + Linux `SO_REUSEPORT` reactor, lock-free per-thread `SQLITE_OPEN_NOMUTEX` WAL readers, O(1) `PRAGMA user_version` warm boot (`6.9 ms` to HTTP 200), 64-shard zero-churn `@cache` (`X-Onza-Cache`), native `db.sql`/`db.exec`, native `@worker` + `@every` + 5-field `@cron` + `queue.*` + `/_onza/queues` background thread, **native RFC 6455 bidirectional WebSockets** (`on_channel` / `realtime.publish` / `realtime.presence` / `/_onza/ws`), native `net.get`/`net.post` (`dlopen` `libcurl`), **native `ai.complete`/`ai.extract`/`ai.stream`/`ai.cosine`**, native binary & multipart file uploads (`/_onza/upload` + `/_onza/files/:key`, `ONZA_UPLOAD_ACCESS=private`), native `List.sorted`/`take`/`skip`/`reverse`, RFC-compliant `HEAD` responses, native `on_live` SSE streaming (`/_onza/events`), enums, `trait` & `impl` methods, `@before`/`@after`/`@middleware`/`@use`/`@on_error`, zero-header `dlopen` **SQLite WAL** (`.onza-data`) + pooled **`libpq` PostgreSQL** (`ONZA_PG_POOL`), pre-gzipped embedded static SPA & OpenAPI assets, HMAC-SHA256 `@auth`, `@rate_limit`, and `onza deploy --native` (~10 MB Alpine container).
- **Memory-Safe Native Rust (`--target native`)** — `#![forbid(unsafe_code)]` Rust/LLVM standalone binaries for compute CLIs and multi-threaded typed JSON HTTP services.
- **Zero-Dependency WebAssembly (`--target wasm`)** — Direct WASM 1.0 binary emission (`module.wasm` + ESM loader + `.d.ts`) with zero-copy linear-memory vector kernels (`sumF64`, `dotF64`, `sumI64`).
- **Native Zig (`--target zig`)** — Zig 0.13+ `main.zig` + `build.zig` with `ArenaAllocator`, `@Vector(4, f64)`/`@Vector(4, i64)` SIMD, and multi-threaded HTTP.
- **[Native macOS apps](docs/appkit.md)** — Build windows and menu bar apps from Onza views with `--target appkit`. Run pure tests with Swift 6 and ship a native SwiftUI and AppKit executable. [Clip Shelf](examples/clip-shelf/app.oz) uses only Onza source.
- **Edge, Web, Mobile, HTML & macOS Desktop** — `--target edge` (Web-Standard Fetch, zero `node:*` imports), `--target web` (fixpoint dead-helper & CSS pruning — as small as **7.0 KB / 2.5 KB gzip** `app.js`), `--target mobile` (React Native / Expo), `--target html` (single-file export), and [macOS windows and menu bar apps](docs/desktop.md) (`--target desktop`).

[Documentation (`bujosa/onza-docs`)](https://github.com/bujosa/onza-docs) · [Official Packages](packages/README.md) · [Self-Hostable Registry](apps/onza-registry/app.oz) · [OnzaFlix (`bujosa/onza-flix`)](https://github.com/bujosa/onza-flix) · [Full-Stack Todo (`bujosa/onza-todo`)](https://github.com/bujosa/onza-todo) · [VS Code & Cursor (`bujosa/onza-vscode`)](https://github.com/bujosa/onza-vscode) · [Contributing](CONTRIBUTING.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

---

## Quick Install & Hello, World

Install prebuilt binaries in ~1 second (automatically falls back to `cargo build --release` when no release tarball matches your platform):

```sh
curl -fsSL https://raw.githubusercontent.com/bujosa/onza/main/install.sh | bash
onza doctor
```

Or build directly from source (requires Rust 1.80+; zero external crates):

```sh
git clone https://github.com/bujosa/onza.git
cd onza
cargo build --release --bin onza
export PATH="$PWD/target/release:$PATH"
onza doctor
```

Save this single line as `hello.oz` and run `onza run hello.oz`:

```onza
print("Hello, world!")
```

Top-level statements execute in order without boilerplate:

```onza
fn double(n: Int) -> Int { n * 2 }

let numbers = [1, 2, 3]
for n in numbers {
  print("{n} -> {double(n)}")
}
print(parallel.map(numbers, double))
```

---

## Build Your First Full-Stack App

```sh
onza new simple tasks
cd tasks
onza dev
```

Open `http://localhost:3000`, add and toggle tasks, and reload to verify SQLite persistence. Press **Ctrl+C**, then run:

```sh
onza verify --minify
```

`onza verify` type-checks, runs inline tests, and builds production bundles in `dist/`.

---

## Build an Internal Tool with Zarpa

**Zarpa** is Onza's application framework. Name the models people work with and get accounts, permissions, an HTTP API, lists and forms:

```onza
enum Status { Open, InProgress, Done }
model Client { id: String name: String phone: String = "" }

@timestamps
model Job {
  id: String
  title: String
  @ref(Client) @index client: String
  status: Status = Status.Open
  due: String = ""
}

app Workshop {
  title "North Workshop"
  accent "#0F766E"
  resource Job { columns client, status, due }
  resource Client
}
```

```sh
onza new zarpa workshop
cd workshop
onza dev
```

It writes ordinary Onza source before the program is checked, so the same app runs on Node, Bun or as a single native binary, and `onza eject` hands you the source whenever you want to change it by hand. Read the [guide](docs/zarpa.md) or open the [example](examples/taller.oz).

---

## Choose a Backend Target

Write one `.oz` service and target the runtime that fits your workload:

```sh
onza build app.oz --target auto --minify     # Auto-picks direct bin, full-stack C11 binary, or JS server
onza build math.oz --target bin --minify     # Direct Mach-O / ELF64 / PE32+ (~5ms, zero external tools!)
onza build app.oz --target c --minify        # Single-binary C11 kqueue/epoll + Web SPA + RPC + mmap SQLite
onza deploy app.oz --native --out deploy     # ~10 MB multi-stage Alpine native C11 container
onza build api.oz --target native --minify   # Native Rust/LLVM (#![forbid(unsafe_code)])
onza build math.oz --target wasm --minify    # Zero-dep binary .wasm + ESM loader + .d.ts
onza build api.oz --target zig --minify      # Native Zig 0.13+ (ArenaAllocator + @Vector SIMD)
onza build api.oz --target server --minify   # Full-stack Node.js / Bun server (SQLite WAL + polyglot @db)
onza build api.oz --target postgres --minify # Dedicated pooled PostgreSQL server + schema.sql
onza build api.oz --target mariadb --minify  # Dedicated pooled MariaDB/MySQL server + schema.sql
onza build api.oz --target mongo --minify    # Dedicated MongoDB server + $jsonSchema mongosh script
onza build api.oz --target edge --minify     # Cloudflare Workers / Deno / Web-Standard Fetch
```

---

## Measured Benchmarks (Apple M5 Max)

| Workload / Metric | Onza | Mainstream Baseline |
| --- | --- | --- |
| **CPU Compute** (`fib(40) + primes(500k)`) | **161.8 ms** (`--target wasm`, `0.5 KB`) · **181.8 ms** (`--target c`, `33 KB`) · **252.5 ms** (`--target bin`, `16.2 KB`, zero toolchain) | Rust `-O3` `176.4 ms` · Clang `-O3` `177.2 ms` · Go 1.26 `261.9 ms` (`2.4 MB`) · Bun JS `394.3 ms` · Node 24 JS `638.9 ms` |
| **Real-World Catalog API** (`11.2 KB` cached / `4.5 KB` live SQLite WAL cross-faceted query, `181 KB` C11 binary) | **37,708 req/s** cached (`1.33 ms` p99) · **35,718 req/s** uncached live SQLite (`1.45 ms` p99) · **6.91 ms** warm boot (`3.14 MB` idle / `10.1 MB` peak RSS) | Go 1.26 + 16-conn WAL SQLite (`5.47 MB` binary): `18,439 req/s` cached · `24,234 req/s` uncached (`3.04 ms` p99) · `15.52 ms` warm boot (`36.4 MB` peak RSS) · Go pure RAM (no DB): `8.50 ms` warm boot |
| **HTTP JSON API** (pipelined 16×8) | **308,695 req/s**, **p50 50 µs**, **2.17 MB RSS** (`67.5 KB` C11 binary) | Go 1.26 `net/http` `69,177 req/s`, p50 `228 µs`, `21.8 MB` RSS (`8.0 MB` binary) |
| **Full-Stack Streaming App** (`bujosa/onza-flix`) | **246 KB** C11 binary, **3.20 MB** idle / **3.75 MB** load RSS · **52.2 KB gz** client (`33 MB` browser heap, `436` DOM nodes) | Node 24 full-stack: `57.5 MB` idle / `83.5 MB` load RSS (**18× heavier**) |
| **Edge Worker & Live True SSR** (`--target edge` / Bun 1.3) | **106,292 req/s** cached API (`7 µs` p50) · **6,320 req/s** live `39.6 KB` SSR HTML (`0.147 ms` p50, `38.1 KB gz` zero-Node worker) · **3,091 req/s** HTTP live SSR on Bun | Web-standard Fetch API (Cloudflare Workers / Deno / Bun) |

---

## Starter Templates & CLI Commands

| Goal | Command |
|---|---|
| Create an internal tool with accounts, lists and forms | `onza new zarpa workshop` |
| Create a GET endpoint with tests | `onza new endpoint hello` |
| Create a SQLite REST API | `onza new api shop` |
| Scaffold a CRUD resource | `onza generate crud Product --dry-run` |
| Create a Web or Expo Mobile app | `onza new web landing` or `onza new mobile app` |
| Create a background SQLite worker | `onza new worker articles` |
| Create an interactive HTML animation | `onza new animation moon` |
| List all 14 starter templates | `onza new --list` |
| Inspect a UI component's props | `onza help ui Button` |
| Export a Canvas animation to MP4 | `onza video --out moon.mp4` |
| Start an interactive Onza REPL | `onza repl` |
| Run filtered tests in watch mode | `onza test --filter auth --watch` |
| Switch CLI help or starters to Spanish | Pass `--es` (e.g. `onza help --es`) |

---

## Built for AI Agents & MCP

Onza ships a built-in zero-dependency **Model Context Protocol (MCP)** server with 23 tools and structured JSON compiler outputs:

- `onza spec` — Compact language reference designed for LLM context windows.
- `onza context --json` — Single-call project map (~400 tokens) of models, routes, views, and effects.
- `onza check --json` — Deterministic compiler diagnostics with auto-fixable patches (`onza fix`).
- `onza schema <file> --model <Model>` — JSON Schema contract for any model.
- `onza migrate <after> --from <before> --json` — Incremental SQL migration plan.
- `onza mcp` — Launch the stdio MCP server (`onza_plan`, `onza_new`, `onza_generate`, `onza_verify`, `onza_check`, `onza_test`, `onza_build`, and more).

---

## Testing & Compiler Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
node --test tests/editor_commands.cjs
```

- Set `AETHER_TEST_RUNTIME=node` or `AETHER_TEST_RUNTIME=bun` to switch the JS runtime during tests.
- Run `node scripts/check-mcp.mjs`, `node scripts/check-examples.mjs`, and `node scripts/bench-runtime.mjs` after `cargo build --release --bins` to verify all 23 MCP tools, 26 reference projects, bundle/binary sizes, and live HTTP keep-alive throughput.
- If the documentation repository is checked out at `repos/onza-docs`, run `bash scripts/build-docs.sh` to validate references, run embedded docs tests, and build the portal.
- Run `bash scripts/pack-onza.sh` to assemble the local distribution kit and `.vsix` extension in `target/`.
- Modular middleware example: see [`examples/middleware/`](examples/middleware/app.oz) for a complete `.oz` project with folder barrels, `@before`, `@after`, `@middleware`, `@use`, `@on_error`, typed `http.ctx`, and native C11 support.
