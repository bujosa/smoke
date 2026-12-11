# Aether (`.ae`) Extension for VS Code & Cursor

Zero-dependency extension providing:
- Full TextMate syntax highlighting for `.ae` files (including string interpolations, UI components, effects, and contracts)
- Built-in LSP client connected directly to `aether lsp` (live multi-file diagnostics, hover types & RPC paths, go-to-definition, and 1-click quick fixes!)

## Quick Install / Development Launch
```bash
# Make sure `aether` is on your PATH (or configure `aether.binaryPath` in VS Code settings)
cargo build --release

# Launch VS Code / Cursor with this extension loaded (no npm install required!)
code --extensionDevelopmentPath=/path/to/aether/editors/vscode
```
