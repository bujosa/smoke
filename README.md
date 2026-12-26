<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/smoke-dark.svg">
  <img src="brand/smoke.svg" alt="Smoke" width="320">
</picture>

**See it before it burns.** One language for the server, the page and the phone, checked before it runs.

Write models, services, reactive UI views, animations, and tests in clean **`.smoke`** files. **Smoke** is a **zero-dependency Rust compiler** (one file of about 6 MB) that verifies types, effects, and client/server boundaries at compile time and emits:

- **Polyglot Multi-Database Backends (`--target server`, `postgres`, `mysql`/`mariadb`, `mongo`)** — Built-in zero-setup **SQLite WAL** (plus isolated per-model `@db("store")` polyglot routing), dedicated pooled **PostgreSQL** (`pg`), **MariaDB / MySQL 8+** (`mysql2/promise`), and **MongoDB 6/7/8** (`mongodb`) server targets with ACID transactions, durable queues, full DDL/`$jsonSchema` + incremental delta migrations (`smoke migrate --dialect sqlite|postgres|mysql|mariadb|mongo`), and strong model contracts (`@db`, `@table`/`@collection`, `@timestamps`, `@soft_delete`, `@secret`, `@immutable`, `@check`).
- **Modular Folder Barrels & Declarative HTTP Middleware** — Split large apps cleanly into `models/`, `middleware/`, `services/`, and `views/` folders (`import "./models"`, `import "./middleware" as mw`, `import "pkg/sub"` auto-resolve `index.smoke` / `mod.smoke` / `lib.smoke`) and compose zero-`next()`-bug filters (`@before "/api/*"`, `@after "/api/*"`, `@middleware` + `@use(...)`, `@on_error`, `http.ctx`/`set_ctx`/`set_response_header`/`set_cookie`) across **Node/Bun Server, Edge Workers, and Native C11** with zero bytes emitted when unused (see [`examples/middleware/`](examples/middleware/app.smoke)).
- **Built-in Observability & DNS** — Every HTTP response emits `X-Request-Id` and `Server-Timing`; enable structured JSON access logs with `SMOKE_LOG=json` (JS and C11), resolve DNS with `net.dns(host)` (`uses [net]`), and run live database ping + DNS diagnostics via `/_smoke/health?deep=1&dns=localhost`.
- **True SSR + Data Prefetching + In-Place Hydration & Source Map v3** — Node (`dist/server/ssr.mjs`) and Edge (`worker.mjs`) render route views server-side (`X-Smoke-Render: server`), prefetching statically safe public/GET `on_mount` service calls directly into the initial HTML + `<script id="__ae_ssr_state">`, then hydrate existing DOM nodes in place with zero flash or lost input. Pure-Rust VLQ **Source Map v3** (`app.js.map`, `server.mjs.map`) maps exact `.smoke` lines and columns even through `--minify`.
- **First-Class `trait`, `impl` Methods, Interactive REPL & Pro LSP** — Declare reusable traits with optional default method bodies (`trait Printable { fn label(self) -> String  fn badge(self) -> String { "[{self.label()}]" } }`), implement them (`impl Printable for User`), constrain generics (`fn render<T: Printable + Billable>(item: T)`) with zero-overhead compile-time monomorphization across every backend including C11, attach inherent methods (`impl Rect`), explore interactively with `smoke repl`, iterate rapidly with `smoke test --filter <pattern> --watch`, and refactor across files with built-in LSP **Find All References**, **Workspace Rename**, **Inlay Type Hints**, and receiver dot-completion in VS Code & Cursor.
- **Capability-Audited Package Registry & Official Ecosystem Packages** — Search and inspect local or HTTP/HTTPS registries (`smoke pkg search`, `smoke pkg info`), install SHA-256 verified packages with zero postinstall scripts (`smoke add smoke-money --registry https://... --version 1.0.0`), audit lockfiles (`smoke pkg audit --locked`), use 6 official pure/UI packages in [`packages/`](packages/README.md) (`smoke-validate`, `smoke-money`, `smoke-datetime`, `smoke-http`, `smoke-auth`, `smoke-ui`), or host your own registry, which is a folder with [Smokehouse](apps/smokehouse/README.md) as its page.
- **Typed Raw SQL & First-Class `node:*` / `npm:*` Interop** — Escape to parameterized SQL whenever you need CTEs or custom joins via `db.sql("Model", query, [params]) -> List<Model>` (`db.read`, statically blocks mutating SQL with `E0305`) and `db.exec(query, [params]) -> Int` (`db.write`, auto `? -> $N` on PostgreSQL), and import Node built-ins or npm packages directly without wrapper files (`extern fn randomUUID() -> String from "node:crypto"`, `from "npm:stripe"`, `from "@scope/pkg"`).
- **Zero-Toolchain Direct Native Binary (`--target bin`)** — Pure-Rust machine-code compiler emitting signed **macOS ARM64 Mach-O**, static **Linux x86_64/ARM64 ELF64**, and **Windows x86_64 PE32+** executables with zero-frame leaf functions, shrink-wrapped recursion, callee-saved call temps, magic-number strength reduction, and fused bit-test/compare branches. Compiles in **~5–7 ms** into a **`~16 KB` standalone executable** with **zero `clang`, zero `rustc`, zero linker, and zero `codesign`**. It takes programs of numbers and refuses the rest, with the line and the reason.
- **Smart Auto-Native (`--target auto`)** — Automatically picks `--target bin` (pure compute), `--target c` (REST, RPC, SQLite WAL / pooled `libpq` Postgres, native SSE `on_live`, and full-stack Web SPA + API single binary), or falls back seamlessly to `--target server` / `--target all` for WebSockets/AI apps.
- **Full-Stack Native C11 + LLVM (`--target c`)** — Compiles APIs **and full multi-module Web + RPC + Middleware + DB apps** (the [streaming app](https://github.com/bujosa/smoke-flix) is one file of about 300 KB) with a multi-core 256-batch `kqueue`/`epoll` + Linux `SO_REUSEPORT` reactor, lock-free per-thread `SQLITE_OPEN_NOMUTEX` WAL readers, O(1) `PRAGMA user_version` warm boot (`6.9 ms` to HTTP 200), 64-shard zero-churn `@cache` (`X-Smoke-Cache`), native `db.sql`/`db.exec`, native `@worker` + `@every` + 5-field `@cron` + `queue.*` + `/_smoke/queues` background thread, **native RFC 6455 bidirectional WebSockets** (`on_channel` / `realtime.publish` / `realtime.presence` / `/_smoke/ws`), native `net.get`/`net.post` (`dlopen` `libcurl`), **native `ai.complete`/`ai.extract`/`ai.stream`/`ai.cosine`**, native binary & multipart file uploads (`/_smoke/upload` + `/_smoke/files/:key`, `SMOKE_UPLOAD_ACCESS=private`), native `List.sorted`/`take`/`skip`/`reverse`, RFC-compliant `HEAD` responses, native `on_live` SSE streaming (`/_smoke/events`), enums, `trait` & `impl` methods, `@before`/`@after`/`@middleware`/`@use`/`@on_error`, zero-header `dlopen` **SQLite WAL** (`.smoke-data`) + pooled **`libpq` PostgreSQL** (`SMOKE_PG_POOL`), pre-gzipped embedded static SPA & OpenAPI assets, HMAC-SHA256 `@auth`, `@rate_limit`, and `smoke deploy --native` (~10 MB Alpine container).
- **Memory-Safe Native Rust (`--target native`)** — `#![forbid(unsafe_code)]` Rust/LLVM standalone binaries for compute CLIs and multi-threaded typed JSON HTTP services.
- **Zero-Dependency WebAssembly (`--target wasm`)** — Direct WASM 1.0 binary emission (`module.wasm` + ESM loader + `.d.ts`) with zero-copy linear-memory vector kernels (`sumF64`, `dotF64`, `sumI64`).
- **Native Zig (`--target zig`)** — Zig 0.13+ `main.zig` + `build.zig` with `ArenaAllocator`, `@Vector(4, f64)`/`@Vector(4, i64)` SIMD, and multi-threaded HTTP.
- **[Native macOS apps](docs/appkit.md)** — Build windows and menu bar apps from Smoke views with `--target appkit`. Run pure tests with Swift 6 and ship a native SwiftUI and AppKit executable. [Clip Shelf](examples/clip-shelf/app.smoke) uses only Smoke source.
- **Edge, Web, Mobile, HTML & macOS Desktop** — `--target edge` (Web-Standard Fetch, zero `node:*` imports), `--target web` (fixpoint dead-helper & CSS pruning — as small as **7.0 KB / 2.5 KB gzip** `app.js`), `--target mobile` (React Native / Expo), `--target html` (single-file export), and [macOS windows and menu bar apps](docs/desktop.md) (`--target desktop`).

[Documentation](https://bujosa.github.io/smoke-docs/) ([source](https://github.com/bujosa/smoke-docs)) · [Website](https://bujosa.github.io/smoke/), [written in Smoke](site/README.md) · [Official Packages](packages/README.md) · [Smokehouse, a registry for your packages](apps/smokehouse/README.md) · [Streaming app (`bujosa/smoke-flix`)](https://github.com/bujosa/smoke-flix) · [Full-Stack Todo (`bujosa/smoke-todo`)](https://github.com/bujosa/smoke-todo) · [VS Code & Cursor (`bujosa/smoke-vscode`)](https://github.com/bujosa/smoke-vscode) · [Contributing](CONTRIBUTING.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

Smoke was called Onza until version 1.9.0. Links to the earlier repository names still work, and [your `.oz` projects keep working](docs/SMOKE.md#compatibilidad).

---

## Quick Install & Hello, World

Install prebuilt binaries in ~1 second (automatically falls back to `cargo build --release` when no release tarball matches your platform):

```sh
curl -fsSL https://raw.githubusercontent.com/bujosa/smoke/main/install.sh | bash
smoke doctor
```

Or build directly from source (requires Rust 1.80+; zero external crates):

```sh
git clone https://github.com/bujosa/smoke.git
cd smoke
cargo build --release --bin smoke
export PATH="$PWD/target/release:$PATH"
smoke doctor
```

Save this single line as `hello.smoke` and run `smoke run hello.smoke`:

```smoke
print("Hello, world!")
```

Top-level statements execute in order without boilerplate:

```smoke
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
smoke new simple tasks
cd tasks
smoke dev
```

Open `http://localhost:3000`, add and toggle tasks, and reload to verify SQLite persistence. Press **Ctrl+C**, then run:

```sh
smoke verify --minify
```

`smoke verify` type-checks, runs inline tests, and builds production bundles in `dist/`.

---

## Build an Internal Tool with Smokestack

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/smokestack-dark.svg">
  <img src="brand/smokestack.svg" alt="Smokestack" width="320">
</picture>

**Smokestack** is Smoke's application framework: the chimney over the full stack. Name the models people work with and get accounts, permissions, an HTTP API, lists and forms:

```smoke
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
smoke new smokestack workshop
cd workshop
smoke dev
```

It writes ordinary Smoke source before the program is checked, so the same app runs on Node, Bun or as a single native binary, and `smoke eject` hands you the source whenever you want to change it by hand. Read the [guide](docs/smokestack.md) or open the [example](examples/taller.smoke).

---

## Choose a Target

One `.smoke` program builds for all of these. Node.js is the reference, and **a target gives the same result or stops the build with the line and the reason**. CI compares them with [fixed and random programs](tests/same_everywhere.mjs) and with [random services](tests/same_services.mjs).

| `--target` | What it makes | Status |
| --- | --- | --- |
| `server` | Web, API and jobs for Node.js or Bun, with SQLite | Stable |
| `web`, `html` | The pages alone, as files or as one file | Stable |
| `postgres` | The same server with PostgreSQL | Stable |
| `console` | A program for the terminal | Stable |
| `c` | One binary with the pages, the API and SQLite or PostgreSQL. Needs a C compiler | Beta. It refuses some code |
| `bin` | A program of numbers as machine code, with no other tool | Beta. It refuses most code |
| `edge` | A worker for Cloudflare or Deno | Beta |
| `mobile`, `desktop`, `appkit` | An Expo project, or a macOS app | Beta |
| `mysql`, `mongo` | The server with MariaDB, MySQL or MongoDB | Beta |
| `native` | A console program in Rust. Needs `rustc` | Beta. Its HTTP server is experimental |
| `wasm`, `zig` | Functions for WebAssembly, and Zig source | Experimental. They are not compared yet |

```sh
smoke build app.smoke --minify                   # the server and the pages
smoke run math.smoke --target c                  # try a program with another target
smoke build app.smoke --target c --minify        # one binary
smoke deploy app.smoke --native --out deploy     # a small container with that binary
smoke build app.smoke --target auto --minify     # the smallest one that accepts the program
```

---

## Benchmarks

`node scripts/bench-runtime.mjs` measures the Smoke rows again on your machine.

Recursive `fib(40)` and the primes below 500,000, on an Apple M5 Max. The best of 20 runs, with the time to start:

| Program | Time | Size |
| --- | ---: | ---: |
| Smoke, `--target native` | 432 ms | 323 KB |
| Smoke, `--target c` | 435 ms | 33 KB |
| Smoke, `--target bin` | 496 ms | 16 KB |
| Smoke, `--target console` on Bun 1.3 | 638 ms | 15 KB |
| Smoke, `--target console` on Node.js 24 | 1,012 ms | 15 KB |
| Rust 1.80 with overflow checks | 428 ms | |
| Go 1.26 | 405 ms | 2.4 MB |
| Clang 21 `-O3` and Rust without checks | 280 ms | |

A whole number that does not fit stops a compiled Smoke program, as in Rust with overflow checks. Go, Clang and Rust without checks would give a wrong number.

`GET /hello`, which answers JSON, from a client on the same machine:

| Server | 32 connections | 16 connections, 8 requests in line |
| --- | ---: | ---: |
| Smoke, `--target c` | 43,187 req/s | 218,973 req/s |
| Smoke, `--target server` on Bun 1.3 | 28,582 req/s | |
| Smoke, `--target server` on Node.js 24 | 20,997 req/s | 24,811 req/s |

The client is one Node.js process, so the first column measures the client too.

---

## Starter Templates & CLI Commands

| Goal | Command |
|---|---|
| Create an internal tool with accounts, lists and forms | `smoke new smokestack workshop` |
| Create a GET endpoint with tests | `smoke new endpoint hello` |
| Create a SQLite REST API | `smoke new api shop` |
| Scaffold a CRUD resource | `smoke generate crud Product --dry-run` |
| Create a Web or Expo Mobile app | `smoke new web landing` or `smoke new mobile app` |
| Create a background SQLite worker | `smoke new worker articles` |
| Create an interactive HTML animation | `smoke new animation moon` |
| List all 14 starter templates | `smoke new --list` |
| Inspect a UI component's props | `smoke help ui Button` |
| Export a Canvas animation to MP4 | `smoke video --out moon.mp4` |
| Start an interactive Smoke REPL | `smoke repl` |
| Run filtered tests in watch mode | `smoke test --filter auth --watch` |
| Switch CLI help or starters to Spanish | Pass `--es` (e.g. `smoke help --es`) |

---

## Built for AI Agents & MCP

Smoke ships a built-in zero-dependency **Model Context Protocol (MCP)** server with 23 tools and structured JSON compiler outputs:

- `smoke spec` — Compact language reference designed for LLM context windows.
- `smoke context --json` — Single-call project map (~400 tokens) of models, routes, views, and effects.
- `smoke check --json` — Deterministic compiler diagnostics with auto-fixable patches (`smoke fix`).
- `smoke schema <file> --model <Model>` — JSON Schema contract for any model.
- `smoke migrate <after> --from <before> --json` — Incremental SQL migration plan.
- `smoke mcp` — Launch the stdio MCP server (`smoke_plan`, `smoke_new`, `smoke_generate`, `smoke_verify`, `smoke_check`, `smoke_test`, `smoke_build`, and more).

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
- Run `bash scripts/pack-smoke.sh` to assemble the local distribution kit and `.vsix` extension in `target/`.
- Modular middleware example: see [`examples/middleware/`](examples/middleware/app.smoke) for a complete `.smoke` project with folder barrels, `@before`, `@after`, `@middleware`, `@use`, `@on_error`, typed `http.ctx`, and native C11 support.
