# Onza Roadmap

This roadmap tracks Onza's evolution from `v1.8.0` toward `v2.0.0`.

## Shipped (`v1.7.0` – `v1.8.0`)

- [x] Inherent `impl` methods on models and enums across JS, WASM, Rust, Zig, and C11
- [x] First-class `trait`, default trait methods, `impl Trait for Type`, and static monomorphized `<T: Trait>` generic bounds
- [x] Full native C11 SaaS runtime (`--target c`): multi-core `kqueue`/`epoll`, SQLite WAL + pooled PostgreSQL, `db.sql`/`db.exec`, `@worker`/`@every`/`@cron`, RFC 6455 WebSockets (`on_channel`/`realtime.*`), `net.*`, `ai.*`, and binary/multipart uploads
- [x] Pro LSP (Diagnostics, Hover, Go-to-Definition, References, Safe Rename, Inlay Type Hints, Completion, Formatting)
- [x] Built-in MCP server (`23` structured agent tools) + `onza repl` + `onza test --filter` / `--watch`
- [x] Local & HTTP/HTTPS SHA-256 verified package registry (`onza pkg search`, `onza pkg info`, `onza add --registry https://...`), 6 official audited `packages/onza-*` packages, and self-hostable `apps/onza-registry/`

## Next (`v1.9.0`)

- [x] **Zarpa**: application framework for internal tools (`app` block, `onza new zarpa`, `onza eject`).
- [ ] **Public VS Code Marketplace & Open VSX Launch**: Automated publish pipeline (workflow ready in `onza-vscode`).
- [ ] **Hosted Public Registry (`registry.onza.dev`)**: Public deployment of `apps/onza-registry` with Ed25519 publisher signing & verified pure-package badges.
- [ ] **Step-Through Debugger (DAP)**: Debug Adapter Protocol integration in `onza` & `onza-vscode` for breakpoints and variable inspection.
- [ ] **Incremental Compilation Cache**: Module-level AST/type cache for instant sub-millisecond rebuilds in 500+ file workspaces.
- [ ] **Native C11 TLS (`HTTPS` / `WSS`) & HTTP/2**: Optional zero-header `dlopen` TLS termination for standalone edge deployments without a reverse proxy.

## Vision (`v2.0.0`)

- [ ] Associated types in traits (`trait Iterator { type Item ... }`)
- [ ] Stable v2 standard library & package ecosystem
- [ ] Native desktop & iOS/Android GPU canvas parity
- [ ] Multi-region distributed `@worker` queues on PostgreSQL `LISTEN/NOTIFY`
