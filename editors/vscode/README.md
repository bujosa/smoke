# Smoke for VS Code, Cursor & Antigravity

Zero-dependency language support and native LSP client for **Smoke** (`.smoke`).

Open any `.smoke` file to get:
- **Live LSP diagnostics & quick fixes** powered directly by `smoke lsp`
- **Hover types, go-to-definition, autocompletion, document outline & formatting**
- **Editor toolbar buttons** (`Run Current File`, `Run Tests`, `Verify Project`)
- **Status Bar menu** (`$(check) Smoke`) with quick actions and live LSP health
- **Rich TextMate syntax highlighting & snippets** (`model`, `get`, `view`, `fn`, `test`, `spawn`, `canvas`, `field`, `shader`, `particles`, `landscape`, `theme`, `simple`)
- **Two color themes**, `Smoke Dark` and `Smoke Light`: the code is grey and what is wrong is orange, so a mistake is the only color on the screen
- **Automatic compiler discovery** on `PATH`, `~/.local/bin/smoke`, `/opt/homebrew/bin/smoke`, `/usr/local/bin/smoke`, and `~/.cargo/bin/smoke` (works seamlessly even when launching VS Code or Cursor from Dock/Spotlight)

## Install

### From VSIX
```bash
code --install-extension smoke-vscode-1.10.0.vsix --force
# Cursor
cursor --install-extension smoke-vscode-1.10.0.vsix --force
# Antigravity
agy --install-extension smoke-vscode-1.10.0.vsix --force
```

Or in the editor: **Extensions → `...` → Install from VSIX…**

### Color theme
Run **Preferences: Color Theme** and choose `Smoke Dark` or `Smoke Light`.

### Compiler binary
Make sure `smoke` is installed in `~/.local/bin/smoke` (or on `PATH`), or configure **Settings → Smoke › Binary Path** (`smoke.binaryPath`).

## Commands

Open the Command Palette (`Cmd+Shift+P` / `Ctrl+Shift+P`) or click **`Smoke`** in the status bar:

| Command | Description |
| --- | --- |
| **Smoke: Run Current File** | Runs the active `.smoke` (or `.oz`, `.oki`, `.toco`, `.ae`) file in the integrated terminal |
| **Smoke: Start Dev Server** | Launches `smoke dev` with live reload |
| **Smoke: Run Tests** | Runs inline tests in the active file or workspace and links each failure to its line |
| **Smoke: Verify Project** | Runs `check` + `test` + `build` on the project |
| **Smoke: Auto-Fix Current File** | Applies deterministic compiler fixes (`smoke fix`) |
| **Smoke: Generate Module** | Previews and creates a `model`, `service`, `view`, or `crud` module |
| **Smoke: New Project** | Creates a project from one of the built-in starters |
| **Smoke: Check Runtimes (Doctor)** | Checks Node, Bun, and SQLite availability |
| **Smoke: Restart Language Server** | Restarts `smoke lsp` without reloading the editor |

## Packaging from source (0 npm dependencies)
```bash
bash scripts/pack-vsix.sh
```
