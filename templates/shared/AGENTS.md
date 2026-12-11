# {{NAME}} — AI-Agent Instructions (Aether)

This project is written in **Aether (`.ae`)**.

## Quick Agent Workflow
1. Load the 1-page spec: `aether spec`
2. Inspect project structure cheaply: `aether outline app.ae --json`
3. Verify types, effects, and server/client boundaries: `aether check app.ae --json`
4. Auto-apply deterministic fixes: `aether fix app.ae --json`
5. Run inline tests (isolated SQLite per test): `aether test app.ae --json`
6. Run live full-stack dev server with hot-reload: `aether dev app.ae --port 3000`
