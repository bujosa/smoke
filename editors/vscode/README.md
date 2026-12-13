# Orkalio for VS Code and Cursor

Open a `.oki`, `.toco` or `.ae` file to get syntax highlighting, live diagnostics, symbol navigation, completion, formatting and quick fixes. The extension uses the compiler's language server and the same templates as the terminal.

## Start here

1. Install the VSIX with **Extensions → Install from VSIX**.
2. Put the development build of `orkalio` on your PATH or set **Orkalio › Binary Path** to its absolute path. If you build from source, use `cargo build --release --bin orkalio` and select `target/release/orkalio`.
3. In a trusted window open the command palette and choose **Orkalio: New Project**. Pick the starter, parent folder and a name. Orkalio opens the new folder in a separate window.

## Start a routine

Choose the **routines** starter, then run **Orkalio: Verify Project**. Type `spawn` inside a test to insert a typed channel and a sender. Use `parallel.select` to receive one message from several channels. Functions using these operations declare `server.tasks`.

## Draw an animation

Choose the **animation** starter. Run **Orkalio: Verify Project** and open `dist/html/index.html`. Type `canvas` inside a view to insert a drawing surface. Inside it, use `field` for a color formula, `shader` for a preset or `particles` for a particle layer. Complete `math.` or `physics.` to see function signatures. Type `orkalio help video` in the terminal for MP4 export requirements.

## Edit an app

Open the project root as your workspace. **Orkalio: Generate Module** previews a model, service, view or CRUD module. Review the proposed file and import in the Output panel, then use **Create module** to apply them. Generated HTTP routes are public examples for local use. **Orkalio: Verify Project** checks the project and runs its tests, then builds the app if both steps pass.

Type `model`, `get`, `view`, `fn` or `test` to insert a snippet. The editor keeps the existing `aether` language ID for settings compatibility. An existing user setting for `toco.binaryPath` or `aether.binaryPath` is honored when the new setting is unset.
