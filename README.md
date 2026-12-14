<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/orkalio-noche.svg">
  <img src="brand/orkalio.svg" alt="Orkalio" width="320">
</picture>

# Orkalio · One Language for Full-Stack, Edge, WASM & Native Backends

Write models, services, reactive UI views, animations, and tests in clean **`.oki`** files. Orkalio is a **zero-dependency Rust compiler** (`~3.7 MB` single binary) that verifies types, effects, and client/server boundaries at compile time and emits:

- **Polyglot Multi-Database Backends (`--target server`, `postgres`, `mysql`/`mariadb`, `mongo`)** — Built-in zero-setup **SQLite WAL** (plus isolated per-model `@db("store")` polyglot routing), dedicated pooled **PostgreSQL** (`pg`), **MariaDB / MySQL 8+** (`mysql2/promise`), and **MongoDB 6/7/8** (`mongodb`) server targets with ACID transactions, durable queues, full DDL/`$jsonSchema` + incremental delta migrations (`orkalio migrate --dialect sqlite|postgres|mysql|mariadb|mongo`), and strong model contracts (`@db`, `@table`/`@collection`, `@timestamps`, `@soft_delete`, `@secret`, `@immutable`, `@check`).
- **Modular Folder Barrels & Declarative HTTP Middleware** — Split large apps cleanly into `models/`, `middleware/`, `services/`, and `views/` folders (`import "./models"`, `import "./middleware" as mw`, `import "pkg/sub"` auto-resolve `index.oki` / `mod.oki` / `lib.oki`) and compose zero-`next()`-bug filters (`@before "/api/*"`, `@after "/api/*"`, `@middleware` + `@use(...)`, `@on_error`, `http.ctx`/`set_ctx`/`set_response_header`/`set_cookie`) across **Node/Bun Server, Edge Workers, and Native C11** with zero bytes emitted when unused (see [`examples/modular/`](examples/modular/app.oki)).
- **Built-in Observability & DNS** — Every HTTP response emits `X-Request-Id` and `Server-Timing`; enable structured JSON access logs with `ORKALIO_LOG=json` (JS and C11), resolve DNS with `net.dns(host)` (`uses [net]`), and run live database ping + DNS diagnostics via `/_aether/health?deep=1&dns=localhost`.
- **Zero-Toolchain Direct Native Binary (`--target bin`)** — Pure-Rust machine-code compiler emitting signed **macOS ARM64 Mach-O**, static **Linux x86_64/ARM64 ELF64**, and **Windows x86_64 PE32+** executables with `Int`, `Float`, `math.sqrt`, magic-number strength reduction, and fused branches. Compiles in **~2–3 ms** into a **`~16 KB` standalone executable** with **zero `clang`, zero `rustc`, zero linker, and zero `codesign`**, and powers instant **~3.8 ms** `orkalio run`.
- **Smart Auto-Native (`--target auto`)** — Automatically picks `--target bin` (pure compute), `--target c` (REST, RPC, SQLite WAL / `libpq` Postgres, and full-stack Web SPA + API single binary), or falls back seamlessly to `--target server` / `--target all` for WebSockets/AI apps.
- **Full-Stack Native C11 + LLVM (`--target c`)** — Compiles APIs **and complete full-stack Web + RPC + DB apps** (e.g. a 1,167-line Todo app into **one ~116 KB stripped binary**, `hello.oki` into **~68 KB** serving **340k–460k+ req/s**) with a multi-core `kqueue`/`epoll` + Linux `SO_REUSEPORT` reactor, single-pass zero-copy HTTP header parser, zero-`snprintf` hot-path headers, non-blocking async write queues (`EVFILT_WRITE`/`EPOLLOUT`), idle/slowloris reaping, zero-header `dlopen` **SQLite WAL** + runtime **`libpq` PostgreSQL** (`ORKALIO_POSTGRES_URL`), POSIX `getaddrinfo` DNS, `X-Request-Id` + `ORKALIO_LOG=json`, **pre-gzipped** embedded static SPA & OpenAPI assets (zero-CPU gzip fast path + pure-C11 inflate fallback, `ETag`/`304`), conditional HMAC-SHA256 `@auth`, `@rate_limit`, `@cache`, and `orkalio deploy --native` (~10 MB Alpine container).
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
