# Changelog

All notable changes to **Onza (`.oz`)** are documented in this file.

## [1.8.0] - 2026-12-16

### Language & Type System
- **First-class `trait` & `impl Trait for Type`**: Declare reusable behavioral contracts with required signatures and optional default method bodies (`trait Printable { fn label(self) -> String  fn banner(self) -> String { ... } }`).
- **Generic Trait Bounds**: Support single and multiple bounds (`fn invoice<T: Printable + Billable>(item: T)`) with static compile-time monomorphization across JS, WASM, Rust, Zig, and C11 (zero runtime dispatch overhead).
- **Structured Trait Diagnostics**: Added `E0152` (unknown trait), `E0153` (missing required method), `E0154` (signature mismatch), and `E0155` (duplicate impl or unsatisfied trait bound).

### Native C11 Runtime (`--target c`)
- **Native RFC 6455 Bidirectional WebSockets**: Full `on_channel`, `realtime.publish`, `realtime.presence`, `/_onza/ws`, `/_onza/ws/stats`, and `/_onza/ws/publish` running inside the multi-worker `kqueue`/`epoll` reactor via a lock-safe ring buffer.
- **Native 5-field `@cron` Scheduler**: Zero-dependency POSIX cron expression matcher (`*`, `*/N`, `A-B`, `A,B,C`) on the native background pthread.
- **Native `ai.complete`, `ai.extract`, `ai.stream`, `ai.cosine`**: Zero-header `dlopen` `libcurl` integration with OpenAI-compatible endpoints (OpenAI, Groq, OpenRouter, Ollama) and typed model JSON decoding.

### Ecosystem, Registry & Community
- **HTTP/HTTPS Package Registry Support**: `onza add <pkg> --registry https://... --version x.y.z` downloads, verifies SHA-256 integrity before unpacking, and caches packages locally.
- **New CLI Discovery Commands**: `onza pkg search [query]` and `onza pkg info <name>` for local and remote HTTP/HTTPS registries, plus automatic `index.json` generation on `onza pkg publish`.
- **6 Official Capability-Audited Packages (`packages/onza-*`)**: `onza-validate`, `onza-money`, `onza-datetime`, `onza-http`, `onza-ui`, and `onza-auth`.
- **Self-Hostable Onza Package Registry (`apps/onza-registry/`)**: Full-stack package catalog Web SPA + REST API written 100% in `.oz` (compiles to Web + Server + Native C11).
- **Open-Source Community & Packaging**: Added `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `ROADMAP.md`, GitHub Issue/PR templates, Homebrew formula (`packaging/homebrew/onza.rb`), VS Code v1.8.0 (`onza.openRepl`, `onza.pkgAudit`, trait syntax/snippets, automated VSIX/Marketplace release workflow), 6 new runnable examples, and 5 new comprehensive docs guides.

## [1.7.0] - 2026-12-15

- Added inherent `impl TypeName { fn method(self, ...) }` methods on `model` and `enum` types across all backends (including C11 static dispatch).
- Added interactive `onza repl` and `onza test --filter` / `--watch`.
- Added native C11 parity for `db.sql`, `db.exec`, `@worker`, `@every`, `queue.*`, `net.get`/`net.post`, and binary/multipart uploads.
- Upgraded built-in LSP with Find All References, Safe Rename, Inlay Type Hints, and `impl` receiver dot-completion.
- Completed runtime naming sweep (`X-Onza-Render`, `X-Onza-Cache`, `onza-runtime.js`, `.onza-data` with `.aether-data` fallback).

## [1.6.0] - 2026-12-14

- Unified `onza` CLI branding, multi-database support (SQLite WAL, PostgreSQL, MySQL, MariaDB, MongoDB), HTTP middleware pipeline (`@before`, `@after`, `@middleware`, `@use`, `@on_error`), built-in MCP server (`23` tools), and `onza-docs` portal written in `.oz`.
