<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/orkalio-noche.svg">
  <img src="brand/orkalio.svg" alt="Orkalio" width="320">
</picture>

# Orkalio · One Language for Full-Stack, Edge, WASM & Native Backends

Write models, services, reactive UI views, animations, and tests in clean **`.oki`** files. Orkalio is a **zero-dependency Rust compiler** (`~3.7 MB` single binary) that verifies types, effects, and client/server boundaries at compile time and emits:

- **Full-Stack Server (`--target server`)** — Zero-npm-dependency `server.mjs` running on **Node.js** or **Bun** with SQLite/PostgreSQL, typed RPC, REST, OpenAPI 3.1, WebSockets, SSE, cron jobs, queues, uploads, and AI streaming.
- **Zero-Toolchain Direct Native Binary (`--target bin`)** — Orkalio's own pure-Rust ARM64 Mach-O (with built-in SHA-256 ad-hoc code signing) and Linux x86_64/ARM64 ELF64 machine-code emitter. Compiles in **~2.3 ms** into a **`~16 KB` standalone executable** with **zero `clang`, zero `rustc`, zero linker, and zero `codesign`**.
- **Smart Auto-Native (`--target auto`)** — Automatically picks `--target bin` (pure compute), `--target c` (REST + SQLite WAL + `@auth` + `@rate_limit` + `@cache`), or falls back seamlessly to `--target server` / `--target all` for full-stack UI/WebSockets/AI apps.
- **Native C11 + LLVM (`--target c`)** — Standalone `~35–68 KB` native binaries with a multi-core `kqueue`/`epoll` reactor, 1-cycle Bump Arena (`AeArena`), lock-free per-thread `mmap` SQLite WAL readers, pure-C11 HMAC-SHA256 `@auth`, `@rate_limit`, DB-invalidated `@cache`, and `/_aether/metrics`.
- **Memory-Safe Native Rust (`--target native`)** — `#![forbid(unsafe_code)]` Rust/LLVM standalone binaries for compute CLIs and multi-threaded typed JSON HTTP services.
- **Zero-Dependency WebAssembly (`--target wasm`)** — Direct WASM 1.0 binary emission (`module.wasm` + ESM loader + `.d.ts`) with zero-copy linear-memory vector kernels (`sumF64`, `dotF64`, `sumI64`).
- **Native Zig (`--target zig`)** — Zig 0.13+ `main.zig` + `build.zig` with `ArenaAllocator`, `@Vector(4, f64)`/`@Vector(4, i64)` SIMD, and multi-threaded HTTP.
- **Edge, Web, Mobile, HTML & macOS Desktop** — `--target edge` (Web-Standard Fetch, zero `node:*` imports), `--target web`, `--target mobile` (React Native / Expo), `--target html` (single-file export), and `--target desktop`.

[Documentation (`bujosa/orkalio-docs`)](https://github.com/bujosa/orkalio-docs) · [Full-Stack Todo Example (`bujosa/orkalio-todo`)](https://github.com/bujosa/orkalio-todo) · [VS Code & Cursor Extension (`bujosa/orkalio-vscode`)](https://github.com/bujosa/orkalio-vscode) · [Language Spec](docs/LANGUAGE_SPEC.md)

---

## Quick Install & Hello, World

Requires Rust 1.80+ to build the compiler (and Node.js 22+ or Bun for `--target server` / tests; `clang` or `cc` for `--target c`; `rustc` for `--target native`).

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
orkalio build api.oki --target auto --minify     # Auto-picks direct bin, C11 native reactor, or JS server
orkalio build math.oki --target bin --minify     # Direct ARM64 Mach-O / x86_64 ELF64 (~2.3ms, zero tools!)
orkalio build api.oki --target c --minify        # Native C11 kqueue/epoll + mmap SQLite + @auth/@cache
orkalio build api.oki --target native --minify   # Native Rust/LLVM (#![forbid(unsafe_code)])
orkalio build math.oki --target wasm --minify    # Zero-dep binary .wasm + ESM loader + .d.ts
orkalio build api.oki --target zig --minify      # Native Zig 0.13+ (ArenaAllocator + @Vector SIMD)
orkalio build api.oki --target server --minify   # Full-stack Node.js / Bun server (SQLite, WS, AI, queues)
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
- Run `node scripts/check-mcp.mjs` and `node scripts/check-examples.mjs` after `cargo build --release --bins` to verify all 23 MCP tools and 26 reference projects.
- If the documentation repository is checked out at `repos/orkalio-docs`, run `bash scripts/build-docs.sh` to validate references, run embedded docs tests, and build the portal.
- Run `bash scripts/pack-orkalio.sh` to assemble the local distribution kit and `.vsix` extension in `target/`.
- Legacy `.toco` and `.ae` files, `AETHER_*` environment variables, and `/_aether/` routes remain supported without migration.
