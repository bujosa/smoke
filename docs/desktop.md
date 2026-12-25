# macOS apps in Smoke

This guide covers the `desktop` target with WebKit. For native SwiftUI controls and pure Smoke tests on macOS, see [the AppKit target](appkit.md).

Build a single local view as a resizable window or a menu bar app. The compiler emits the interface, a Swift host and a build script. The script uses AppKit and WebKit from the macOS SDK and signs the app locally. You need Xcode with Swift 6 to build the app bundle.

## Try Clip Shelf

Run these commands from the Smoke repository root on a Mac.

```sh
cargo build --release --bin smoke
target/release/smoke build examples/clip-shelf/app.smoke --target desktop
bash dist/desktop/build.sh
open dist/desktop/ClipShelf.app
```

Click **ClipShelf** in the menu bar. Choose **Add current** to read the current text, or **Add next** and copy text in another app within a minute. Click a saved row to copy it back. Right-click the menu bar title to quit. [The example](../examples/clip-shelf/app.smoke) keeps ten distinct entries in memory and drops them on quit.

The root view chooses the app’s presentation and native permissions.

```oz
view CopyNote() uses [ui, desktop.menubar, clipboard.write] {
  state status: String = "Ready"

  fn copy() uses [ui, clipboard.write] {
    match clipboard.write_text("Made with Smoke") {
      ok(_) => { status = "Copied" }
      err(message) => { status = message }
    }
  }

  render {
    Page(title: "Copy Note") {
      Text(status)
      Button("Copy note", on_click: () => copy())
    }
  }
}
```

Omit `desktop.menubar` for a standard window. The menu bar host loads its WebKit view on the first click and keeps it while the app is running. Choose `"target": "desktop"` in [smoke.json](../examples/clip-shelf/smoke.json) to build with `smoke build` from the project directory. An explicit `--target auto` also selects desktop when the program declares a native desktop capability.

## Clipboard operations

| Call | Required effect | Result |
| --- | --- | --- |
| `clipboard.read_text()` | `clipboard.read` | `Result<String, String>` containing the current text |
| `clipboard.next_text()` | `clipboard.read` | `Result<String, String>` for the next clipboard change |
| `clipboard.write_text(text)` | `clipboard.write` | `Result<Bool, String>` with `ok(true)` on success |

Declare each permission on the root view and the functions that need it. Calls run asynchronously in actions or `on_mount`. Store their results in state before rendering. Ask the user before reading or waiting for a copy.

- Only one wait can be active. The native timer checks for changes about every 200 ms during a wait and stops after a change or 60 seconds. It ignores writes made through this app’s `clipboard.write_text`. Rapid copies can collapse into one change.
- Clipboard operations accept up to 256 KiB of UTF-8 text. A denied or unavailable read, an unsupported format, an oversized value, or a timed-out wait produces `err(message)`. Handle that outcome before waiting again.
- Reads reject items marked concealed, transient or automatically generated. Some apps leave sensitive text unmarked. Avoid logging clipboard content or persisting it by default.

## Local modules and storage

`storage.get`, `storage.set` and `storage.remove` use WebKit local storage with `uses [storage.local]`. The standard storage helper falls back to memory when storage is unavailable. `time` is also supported.

For a trusted JavaScript helper, declare a local module such as `extern fn label() -> String from "./helpers/label.mjs" uses [client.labels]`. Use a self-contained `.js` or `.mjs` file inside the entry directory. Path segments may use ASCII letters, digits, underscores, hyphens and periods, with no leading period. The compiler packages explicitly declared modules under `extern/`. Modules share the page and its native permissions.

The host serves only its bundled interface and declared modules. It provides the clipboard operations above. A project that calls its own native WebKit message handlers still needs its own host. Use a different build target for server services, Node or npm imports, remote requests or multiple routes. The single-file HTML target remains UI-only.
