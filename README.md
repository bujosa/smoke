<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/orkalio-noche.svg">
  <img src="brand/orkalio.svg" alt="Orkalio" width="320">
</picture>

# Orkalio · One Language for Full-Stack, Edge, WASM & Native Backends

Write models, services, reactive UI views, animations, and tests in clean **`.oki`** files. Orkalio is a **zero-dependency Rust compiler** (`~3.7 MB` single binary) that verifies types, effects, and client/server boundaries at compile time and emits:

- **Polyglot Multi-Database Backends (`--target server`, `postgres`, `mysql`/`mariadb`, `mongo`)** — Built-in zero-setup **SQLite WAL** (plus isolated per-model `@db("store")` polyglot routing), dedicated pooled **PostgreSQL** (`pg`), **MariaDB / MySQL 8+** (`mysql2/promise`), and **MongoDB 6/7/8** (`mongodb`) server targets with ACID transactions, durable queues, full DDL/`$jsonSchema` + incremental delta migrations (`orkalio migrate --dialect sqlite|postgres|mysql|mariadb|mongo`), and strong model contracts (`@db`, `@table`/`@collection`, `@timestamps`, `@soft_delete`, `@secret`, `@immutable`, `@check`).
- **Modular Folder Barrels & Declarative HTTP Middleware** — Split large apps cleanly into `models/`, `middleware/`, `services/`, and `views/` folders (`import "./models"`, `import "./middleware" as mw`, `import "pkg/sub"` auto-resolve `index.oki` / `mod.oki` / `lib.oki`) and compose zero-`next()`-bug filters (`@before "/api/*"`, `@after "/api/*"`, `@middleware` + `@use(...)`, `@on_error`, `http.ctx`/`set_ctx`/`set_response_header`/`set_cookie`) across **Node/Bun Server, Edge Workers, and Native C11** with zero bytes emitted when unused (see [`examples/modular/`](examples/modular/app.oki)).
- **Built-in Observability & DNS** — Every HTTP response emits `X-Request-Id` and `Server-Timing`; enable structured JSON access logs with `ORKALIO_LOG=json` (JS and C11), resolve DNS with `net.dns(host)` (`uses [net]`), and run live database ping + DNS diagnostics via `/_aether/health?deep=1&dns=localhost`.
- **True SSR + Data Prefetching + In-Place Hydration & Source Map v3** — Node (`dist/server/ssr.mjs`) and Edge (`worker.mjs`) render route views server-side (`X-Aether-Render: server`), prefetching statically safe public/GET `on_mount` service calls directly into the initial HTML + `<script id="__ae_ssr_state">`, then hydrate existing DOM nodes in place with zero flash or lost input. Pure-Rust VLQ **Source Map v3** (`app.js.map`, `server.mjs.map`) maps exact `.oki` files, lines, and columns even through `--minify`.
- **Typed Raw SQL & First-Class `node:*` / `npm:*` Interop** — Escape to parameterized SQL whenever you need CTEs or custom joins via `db.sql("Model", query, [params]) -> List<Model>` (`db.read`, statically blocks mutating SQL with `E0305`) and `db.exec(query, [params]) -> Int` (`db.write`, auto `? -> $N` on PostgreSQL), and import Node built-ins or npm packages directly without wrapper files (`extern fn randomUUID() -> String from "node:crypto"`, `from "npm:stripe"`, `from "@scope/pkg"`).
- **Zero-Toolchain Direct Native Binary (`--target bin`)** — Pure-Rust machine-code compiler emitting signed **macOS ARM64 Mach-O**, static **Linux x86_64/ARM64 ELF64**, and **Windows x86_64 PE32+** executables with zero-frame leaf functions, shrink-wrapped recursion, callee-saved call temps, magic-number strength reduction, and fused bit-test/compare branches. Compiles in **~5–7 ms** into a **`~16 KB` standalone executable** with **zero `clang`, zero `rustc`, zero linker, and zero `codesign`**—outperforming Go 1.26 on CPU compute (`252.5 ms` vs `261.9 ms`).
- **Smart Auto-Native (`--target auto`)** — Automatically picks `--target bin` (pure compute), `--target c` (REST, RPC, SQLite WAL / pooled `libpq` Postgres, native SSE `on_live`, and full-stack Web SPA + API single binary), or falls back seamlessly to `--target server` / `--target all` for WebSockets/AI apps.
- **Full-Stack Native C11 + LLVM (`--target c`)** — Compiles APIs **and full multi-module Web + RPC + Middleware + DB apps** (including the 11-file **OrkaFlix** Netflix clone into **one `246 KB` binary running in `3.2 MB` RSS**, a 16-vehicle cross-faceted automotive catalog into **`181 KB`**, `orkalio-todo` into **`116 KB`**, and `hello.oki` into **`68 KB`** serving **308k+ req/s** at **`2.17 MB` RSS**) with a multi-core 256-batch `kqueue`/`epoll` + Linux `SO_REUSEPORT` reactor, lock-free per-thread `SQLITE_OPEN_NOMUTEX` WAL readers, O(1) `PRAGMA user_version` warm boot (`6.9 ms` to HTTP 200), 64-shard zero-churn `@cache`, native `List.sorted`/`take`/`skip`/`reverse`, RFC-compliant `HEAD` responses, native `on_live` SSE streaming (`/_aether/events`), enums, `@before`/`@after`/`@middleware`/`@use`/`@on_error`, zero-header `dlopen` **SQLite WAL** + pooled **`libpq` PostgreSQL** (`ORKALIO_PG_POOL`), pre-gzipped embedded static SPA & OpenAPI assets, HMAC-SHA256 `@auth`, `@rate_limit`, and `orkalio deploy --native` (~10 MB Alpine container).
- **Memory-Safe Native Rust (`--target native`)** — `#![forbid(unsafe_code)]` Rust/LLVM standalone binaries for compute CLIs and multi-threaded typed JSON HTTP services.
- **Zero-Dependency WebAssembly (`--target wasm`)** — Direct WASM 1.0 binary emission (`module.wasm` + ESM loader + `.d.ts`) with zero-copy linear-memory vector kernels (`sumF64`, `dotF64`, `sumI64`).
- **Native Zig (`--target zig`)** — Zig 0.13+ `main.zig` + `build.zig` with `ArenaAllocator`, `@Vector(4, f64)`/`@Vector(4, i64)` SIMD, and multi-threaded HTTP.
- **Edge, Web, Mobile, HTML & macOS Desktop** — `--target edge` (Web-Standard Fetch, zero `node:*` imports), `--target web` (fixpoint dead-helper & CSS pruning — as small as **7.0 KB / 2.5 KB gzip** `app.js`), `--target mobile` (React Native / Expo), `--target html` (single-file export), and `--target desktop`.

[Documentation (`bujosa/orkalio-docs`)](https://github.com/bujosa/orkalio-docs) · [OrkaFlix Streaming Example (`bujosa/orkalio-flix`)](https://github.com/bujosa/orkalio-flix) · [Full-Stack Todo Example (`bujosa/orkalio-todo`)](https://github.com/bujosa/orkalio-todo) · [VS Code & Cursor Extension (`bujosa/orkalio-vscode`)](https://github.com/bujosa/orkalio-vscode) · [Language Spec](docs/LANGUAGE_SPEC.md)

---

## Quick Install & Hello, World

Install prebuilt binaries in ~1 second (automatically falls back to `cargo build --release` when no release tarball matches your platform):

```sh
curl -fsSL https://raw.githubusercontent.com/bujosa/orkalio/main/install.sh | bash
orkalio doctor
```

Or build directly from source (requires Rust 1.80+; zero external crates):

```sh
git clone https://github.com/bujosa/orkalio.git
cd orkalio
cargo build --release --bins
export PATH="$PWD/target/release:$PATH"
orkalio doctor
```

Save this single line as `hello.oki` and run `orkalio run hello.oki`:

```oki
print("Hello, world!")
```

Top-level statements execute in order without boilerplate:

```oki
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
orkalio new simple tasks
cd tasks
orkalio dev
```

Open `http://localhost:3000`, add and toggle tasks, and reload to verify SQLite persistence. Press **Ctrl+C**, then run:

```sh
orkalio verify --minify
```

`orkalio verify` type-checks, runs inline tests, and builds production bundles in `dist/`.

---

## Choose a Backend Target

Write one `.oki` service and target the runtime that fits your workload:

```sh
orkalio build app.oki --target auto --minify     # Auto-picks direct bin, full-stack C11 binary, or JS server
orkalio build math.oki --target bin --minify     # Direct Mach-O / ELF64 / PE32+ (~2.3ms, zero external tools!)
orkalio build app.oki --target c --minify        # Single-binary C11 kqueue/epoll + Web SPA + RPC + mmap SQLite
orkalio deploy app.oki --native --out deploy     # ~10 MB multi-stage Alpine native C11 container
orkalio build api.oki --target native --minify   # Native Rust/LLVM (#![forbid(unsafe_code)])
orkalio build math.oki --target wasm --minify    # Zero-dep binary .wasm + ESM loader + .d.ts
orkalio build api.oki --target zig --minify      # Native Zig 0.13+ (ArenaAllocator + @Vector SIMD)
orkalio build api.oki --target server --minify   # Full-stack Node.js / Bun server (SQLite WAL + polyglot @db)
orkalio build api.oki --target postgres --minify # Dedicated pooled PostgreSQL server + schema.sql
orkalio build api.oki --target mariadb --minify  # Dedicated pooled MariaDB/MySQL server + schema.sql
orkalio build api.oki --target mongo --minify    # Dedicated MongoDB server + $jsonSchema mongosh script
orkalio build api.oki --target edge --minify     # Cloudflare Workers / Deno / Web-Standard Fetch
```

---

## Measured Benchmarks (v1.5.1 · Apple M5 Max)

| Workload / Metric | Orkalio | Mainstream Baseline |
| --- | --- | --- |
| **CPU Compute** (`fib(40) + primes(500k)`) | **161.8 ms** (`--target wasm`, `0.5 KB`) · **181.8 ms** (`--target c`, `33 KB`) · **252.5 ms** (`--target bin`, `16.2 KB`, zero toolchain) | Rust `-O3` `176.4 ms` · Clang `-O3` `177.2 ms` · Go 1.26 `261.9 ms` (`2.4 MB`) · Bun JS `394.3 ms` · Node 24 JS `638.9 ms` |
| **Real-World Catalog API** (`11.2 KB` cached / `4.5 KB` live SQLite WAL cross-faceted query, `181 KB` C11 binary) | **37,708 req/s** cached (`1.33 ms` p99) · **35,718 req/s** uncached live SQLite (`1.45 ms` p99) · **6.91 ms** warm boot (`3.14 MB` idle / `10.1 MB` peak RSS) | Go 1.26 + 16-conn WAL SQLite (`5.47 MB` binary): `18,439 req/s` cached · `24,234 req/s` uncached (`3.04 ms` p99) · `15.52 ms` warm boot (`36.4 MB` peak RSS) · Go pure RAM (no DB): `8.50 ms` warm boot |
| **HTTP JSON API** (pipelined 16×8) | **308,695 req/s**, **p50 50 µs**, **2.17 MB RSS** (`67.5 KB` C11 binary) | Go 1.26 `net/http` `69,177 req/s`, p50 `228 µs`, `21.8 MB` RSS (`8.0 MB` binary) |
| **Full-Stack Netflix App** (`bujosa/orkalio-flix`) | **246 KB** C11 binary, **3.20 MB** idle / **3.75 MB** load RSS · **52.2 KB gz** client (`33 MB` browser heap, `436` DOM nodes) | Node 24 full-stack: `57.5 MB` idle / `83.5 MB` load RSS (**18× heavier**) |
| **Edge Worker & Live True SSR** (`--target edge` / Bun 1.3) | **106,292 req/s** cached API (`7 µs` p50) · **6,320 req/s** live `39.6 KB` SSR HTML (`0.147 ms` p50, `38.1 KB gz` zero-Node worker) · **3,091 req/s** HTTP live SSR on Bun | Web-standard Fetch API (Cloudflare Workers / Deno / Bun) |

---

## Starter Templates & CLI Commands

| Goal | Command |
|---|---|
| Create a GET endpoint with tests | `orkalio new endpoint hello` |
| Create a SQLite REST API | `orkalio new api shop` |
| Scaffold a CRUD resource | `orkalio generate crud Product --dry-run` |
| Create a Web or Expo Mobile app | `orkalio new web landing` or `orkalio new mobile app` |
| Create a background SQLite worker | `orkalio new worker articles` |
| Create an interactive HTML animation | `orkalio new animation moon` |
| List all 13 starter templates | `orkalio new --list` |
| Inspect a UI component's props | `orkalio help ui Button` |
| Export a Canvas animation to MP4 | `orkalio video --out moon.mp4` |
| Switch CLI help or starters to Spanish | Pass `--es` (e.g. `orkalio help --es`) |

---

## Built for AI Agents & MCP

Orkalio ships a built-in zero-dependency **Model Context Protocol (MCP)** server with 23 tools and structured JSON compiler outputs:

- `orkalio spec` — Compact language reference designed for LLM context windows.
- `orkalio context --json` — Single-call project map (~400 tokens) of models, routes, views, and effects.
- `orkalio check --json` — Deterministic compiler diagnostics with auto-fixable patches (`orkalio fix`).
- `orkalio schema <file> --model <Model>` — JSON Schema contract for any model.
- `orkalio migrate <after> --from <before> --json` — Incremental SQL migration plan.
- `orkalio mcp` — Launch the stdio MCP server (`orkalio_plan`, `orkalio_new`, `orkalio_generate`, `orkalio_verify`, `orkalio_check`, `orkalio_test`, `orkalio_build`, and more).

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
- If the documentation repository is checked out at `repos/orkalio-docs`, run `bash scripts/build-docs.sh` to validate references, run embedded docs tests, and build the portal.
- Run `bash scripts/pack-orkalio.sh` to assemble the local distribution kit and `.vsix` extension in `target/`.
- Legacy `.toco` and `.ae` files, `AETHER_*` environment variables, and `/_aether/` routes remain supported without migration.
