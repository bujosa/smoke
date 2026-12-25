# Contributing to Smoke

Thank you for your interest in contributing to **Smoke (`.smoke`)** — the zero-dependency, full-stack, capability-checked programming language for humans and AI agents.

## Core Design Principles

1. **Zero external Rust crates**: `Cargo.toml` intentionally keeps `[dependencies]` empty. Every compiler stage (lexer, parser, type checker, effect checker, LSP, MCP, package hashing, SQLite/libpq/libcurl bindings, C11/JS/WASM/Rust/Zig codegen) uses only the Rust standard library.
2. **One truth per concept**: A model, enum, trait, or service declared once drives type checking, database schemas, REST + OpenAPI 3.1, client RPCs, and native C11 codegen.
3. **Explicit capabilities (`uses [...]`)**: Every side effect is checked statically at compile time. Third-party packages declare `permissions` and never run postinstall scripts.
4. **Fast feedback**: Keep `cargo test` fast, zero compiler warnings (`cargo clippy --all-targets -- -D warnings`), and zero C11 warnings (`-std=c11 -Wall -Wextra -Werror`).

## Compiler Architecture Map

| Module | Responsibility |
| --- | --- |
| `src/lexer.rs` | Zero-copy tokenizer with exact byte spans |
| `src/parser.rs` & `src/ast.rs` | Recursive-descent parser & AST (`model`, `enum`, `trait`, `impl`, `service`, `view`, `route`, `test`) |
| `src/loader.rs` & `src/resolve.rs` | Multi-file module graph, `import ... as` / selective imports, package boundary tracking |
| `src/typeck.rs` | Full type inference, generics, trait bounds, `impl` method resolution, inlay hint annotations |
| `src/traits.rs` | Default trait method synthesis & static monomorphization for `<T: Trait>` |
| `src/checker.rs` | Static capability/effect checker (`uses [...]`), client/server boundary verification, UI prop checking |
| `src/codegen/c_backend.rs` | Native C11 single-binary backend (kqueue/epoll reactor, SQLite WAL + PostgreSQL pool, RFC 6455 WebSockets, `@worker`, `@every`, `@cron`, `net.*`, `ai.*`, uploads) |
| `src/codegen/backend.rs` & `web.rs` & `mobile.rs` | Node/Bun server, zero-dependency reactive Web SPA, React Native/Expo mobile targets |
| `src/package.rs` & `src/package/registry.rs` | Capability-gated package manager, SHA-256 lockfiles, local & HTTP/HTTPS registries |
| `src/lsp.rs` & `src/mcp.rs` | Built-in Language Server Protocol & Model Context Protocol (`23` tools for AI agents) |

## Local Development Setup

```sh
# 1. Format & lint
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# 2. Run the full Rust test suite
cargo test

# 3. Run Node/editor integration tests
node --test tests/editor_commands.cjs

# 4. Verify all official standard library packages
for p in packages/smoke-*; do
  cargo run --bin smoke -- check "$p/src/lib.smoke"
  cargo run --bin smoke -- test "$p/src/lib.smoke"
done
```

## Pull Request Checklist

- [ ] No external crates added to `Cargo.toml`
- [ ] `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass cleanly
- [ ] New compiler features include unit & integration tests (covering JS and, when applicable, native C11)
- [ ] New diagnostics use a structured error code (`E0xxx`) with an actionable hint
- [ ] Documentation / examples updated when adding syntax, CLI commands, or runtime capabilities

## Good First Issues

- Add examples in `examples/` or recipes in `bujosa/smoke-docs`
- Expand capability-audited pure packages in `packages/`
- Improve error messages, fuzzy suggestions, and quick fixes in `src/typeck.rs` / `src/checker.rs`
- Add editor snippets and LSP improvements in `src/lsp.rs` and `editors/vscode/`
