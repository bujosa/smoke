# {{NAME}} — Aether

Run these commands from the folder containing `aether.json`.
Aether reads the entry file from the manifest. An explicit file takes precedence.

1. Read the language reference with `aether spec`.
2. Inspect the project with `aether context --json`.
3. Check types, effects and server/client boundaries with `aether check --json`.
4. Review suggested fixes before using `aether fix --json`, which edits files in place.
5. Use `aether verify --json` to check types, run inline tests and build on success. Run tests only in a trusted workspace.
6. For console programs use `aether run`. For web apps, use `aether dev` to preview and `aether build` to compile for the project target. For packages, use `aether pkg audit` and `aether pkg pack`.

Use `aether generate crud Product --dry-run` to inspect an optional resource before adding it. Check for existing routes first.

Use `aether help build` for options or `aether help --es` for help in Spanish.
