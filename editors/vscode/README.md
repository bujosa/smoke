# Onza for VS Code, Cursor & Antigravity

Zero-dependency language support and native LSP client for **Onza** (`.oz`, `.onza`).

Open any `.oz` or `.onza` file to get:
- **Live LSP diagnostics & quick fixes** powered directly by `onza lsp`
- **Hover types, go-to-definition, autocompletion, document outline & formatting**
- **Editor toolbar buttons** (`Run Current File`, `Run Tests`, `Verify Project`)
- **Status Bar menu** (`$(check) Onza`) with quick actions and live LSP health
- **Rich TextMate syntax highlighting & snippets** (`model`, `get`, `view`, `fn`, `test`, `spawn`, `canvas`, `field`, `shader`, `particles`, `landscape`, `theme`, `simple`)
- **Automatic compiler discovery** on `PATH`, `~/.local/bin/onza`, `/opt/homebrew/bin/onza`, `/usr/local/bin/onza`, and `~/.cargo/bin/onza` (works seamlessly even when launching VS Code or Cursor from Dock/Spotlight)

## Install

### From VSIX
```bash
code --install-extension onza-vscode-1.6.0.vsix --force
# Cursor
cursor --install-extension onza-vscode-1.6.0.vsix --force
# Antigravity
agy --install-extension onza-vscode-1.6.0.vsix --force
```

Or in the editor: **Extensions → `...` → Install from VSIX…**

### Compiler binary
Make sure `onza` is installed in `~/.local/bin/onza` (or on `PATH`), or configure **Settings → Onza › Binary Path** (`onza.binaryPath`).

## Commands

Open the Command Palette (`Cmd+Shift+P` / `Ctrl+Shift+P`) or click **`Onza`** in the status bar:

| Command | Description |
| --- | --- |
| **Onza: Run Current File** | Runs the active `.oz`/`.onza`/`.oki`/`.toco`/`.ae` file in the integrated terminal |
| **Onza: Start Dev Server** | Launches `onza dev` with live reload |
| **Onza: Run Tests** | Runs inline tests in the active file or workspace |
| **Onza: Verify Project** | Runs `check` + `test` + `build` on the project |
| **Onza: Auto-Fix Current File** | Applies deterministic compiler fixes (`onza fix`) |
| **Onza: Generate Module** | Previews and creates a `model`, `service`, `view`, or `crud` module |
| **Onza: New Project** | Scaffolds a project from the 13 built-in starters |
| **Onza: Check Runtimes (Doctor)** | Checks Node, Bun, and SQLite availability |
| **Onza: Restart Language Server** | Restarts `onza lsp` without reloading the editor |

## Packaging from source (0 npm dependencies)
```bash
bash scripts/pack-vsix.sh
```
