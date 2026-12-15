# Orkalio for VS Code, Cursor & Antigravity

Zero-dependency language support and native LSP client for **Orkalio** (`.oki`, `.toco`, `.ae`).

Open any `.oki`, `.toco`, or `.ae` file to get:
- **Live LSP diagnostics & quick fixes** powered directly by `orkalio lsp`
- **Hover types, go-to-definition, autocompletion, document outline & formatting**
- **Editor toolbar buttons** (`Run Current File`, `Run Tests`, `Verify Project`)
- **Status Bar menu** (`$(check) Orkalio`) with quick actions and live LSP health
- **Rich TextMate syntax highlighting & snippets** (`model`, `get`, `view`, `fn`, `test`, `spawn`, `canvas`, `field`, `shader`, `particles`, `landscape`, `theme`, `simple`)
- **Automatic compiler discovery** on `PATH`, `~/.local/bin/orkalio`, `/opt/homebrew/bin/orkalio`, `/usr/local/bin/orkalio`, and `~/.cargo/bin/orkalio` (works seamlessly even when launching VS Code or Cursor from Dock/Spotlight)

## Install

### From VSIX
```bash
code --install-extension orkalio-vscode-1.5.1.vsix --force
# Cursor
cursor --install-extension orkalio-vscode-1.5.1.vsix --force
# Antigravity
agy --install-extension orkalio-vscode-1.5.1.vsix --force
```

Or in the editor: **Extensions → `...` → Install from VSIX…**

### Compiler binary
Make sure `orkalio` is installed in `~/.local/bin/orkalio` (or on `PATH`), or configure **Settings → Orkalio › Binary Path** (`orkalio.binaryPath`).

## Commands

Open the Command Palette (`Cmd+Shift+P` / `Ctrl+Shift+P`) or click **`Orkalio`** in the status bar:

| Command | Description |
| --- | --- |
| **Orkalio: Run Current File** | Runs the active `.oki`/`.toco`/`.ae` file in the integrated terminal |
| **Orkalio: Start Dev Server** | Launches `orkalio dev` with live reload |
| **Orkalio: Run Tests** | Runs inline tests in the active file or workspace |
| **Orkalio: Verify Project** | Runs `check` + `test` + `build` on the project |
| **Orkalio: Auto-Fix Current File** | Applies deterministic compiler fixes (`orkalio fix`) |
| **Orkalio: Generate Module** | Previews and creates a `model`, `service`, `view`, or `crud` module |
| **Orkalio: New Project** | Scaffolds a project from the 13 built-in starters |
| **Orkalio: Check Runtimes (Doctor)** | Checks Node, Bun, and SQLite availability |
| **Orkalio: Restart Language Server** | Restarts `orkalio lsp` without reloading the editor |

## Packaging from source (0 npm dependencies)
```bash
bash scripts/pack-vsix.sh
```
