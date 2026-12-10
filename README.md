# Aether (`.ae`) — v0.2

**Aether** es un lenguaje de programación full-stack (**Backend + Web + Mobile**) diseñado desde el primer día para **agentes de IA** y desarrollo web/móvil ultrarrápido.

Un solo archivo `.ae` define:
- `model` — datos tipados con constraints `where` y defaults compartidos en todas las plataformas.
- `service` — backend HTTP + RPC automático (`POST /_aether/rpc/<Service>/<method>`) con efectos explícitos (`db.read`, `db.write`, `auth.*`) y contratos `requires`.
- `view` — UI reactiva declarativa (`state`, `derived`, `bind`, `render`) compilada a **Web (DOM reactivo)** y **Mobile (React Native / Expo)**.
- `route` — enrutamiento declarativo.
- `test` — tests inline ejecutados con DB aislada en milisegundos.

## Inicio rápido

```bash
# Compilar el compilador de Aether (Rust, cero dependencias externas)
cargo build --release

# Imprimir la referencia de 1 página optimizada para agentes de IA
./target/release/aether spec

# Verificar tipos, efectos y fronteras server/client (humano o JSON para agentes)
./target/release/aether check apps/todo.ae --json

# Auto-aplicar correcciones deterministas del compilador
./target/release/aether fix apps/todo.ae --json

# Obtener mapa semántico compacto del archivo (~80% menos tokens para agentes)
./target/release/aether outline apps/todo.ae --json

# Ejecutar tests inline
./target/release/aether test apps/todo.ae --json

# Compilar a Backend (Node/Bun) + Web (DOM reactivo) + Mobile (React Native/Expo)
./target/release/aether build apps/todo.ae --target all --out dist

# Levantar el servidor full-stack (Backend RPC + Web UI) en vivo
./target/release/aether dev apps/todo.ae --port 3123
```

## Estructura
- `src/` — Compilador de Aether en Rust (lexer, parser, checker de efectos/fronteras, auto-fixer, spec, outline y codegen multi-target).
- `apps/todo.ae` — App Todo full-stack generada a ciegas por un agente usando únicamente `aether spec` + `aether check`/`fix`/`test`.
- `examples/` — Ejemplos de referencia y demo de diagnósticos AI-first (`broken_boundary.ae`).
- `docs/LANGUAGE_SPEC.md` — Especificación completa y roadmap.
- `tests/` — Suite de pruebas del compilador (`cargo test`).
