# Native macOS apps

The `appkit` target turns checked Smoke views into SwiftUI and AppKit code. Swift 6 compiles that code into a macOS 14+ app. Users can run the resulting app without Smoke, Xcode, Node.js, a local server or a web view.

## Build Clip Shelf

[Clip Shelf](../examples/clip-shelf/app.smoke) is written entirely in Smoke. It keeps up to ten distinct text clips in memory. On a Mac with Xcode and Rust installed, run these commands from the repository root.

```sh
cargo build --release --bin smoke
target/release/smoke build examples/clip-shelf/app.smoke --target appkit
bash dist/appkit/build.sh test
bash dist/appkit/build.sh
open dist/appkit/ClipShelf.app
```

Choose **Add current** in the menu bar or choose **Add next** and copy text within a minute. Type in the search field to filter clips and turn on **Match case** for a case-sensitive search. Click an entry to copy it. **Quit** clears the list.

Use `"target": "appkit"` in `smoke.json` to set the project default. An explicit `--target appkit` also works for a single file. The `auto` target recognizes local Swift bindings. Existing [desktop projects](desktop.md) with CSS and JavaScript can keep using `desktop`. AppKit rejects CSS imports, web themes, remote modules and server capabilities.

## Views and data

Start with a root view that takes no parameters. Add `desktop.menubar` for a menu bar panel or omit it for a window. A single `route "/"` can select the root. Declare each capability used by the view tree on the root.

- Compose `Page`, `Row`, `Column`, `Heading`, `Subheading`, `Text`, `Button`, `Input`, `Textarea`, `Checkbox`, `Select`, `Image`, `CodeBlock`, child views and `Slot`. Use `if` and `for` for conditional and repeated controls. Give repeated rows a unique string `key` when reordering or filtering them.
- Use `state`, `derived`, `bind`, `on_mount` and actions. Actions run on the main actor. `ui.focus` accepts a `control_id`. Declare field labels for accessibility.
- Use plain concrete models, pure functions, unconstrained generic helpers, `List`, `Option` and `Result`. Common operations include `map`, `filter`, `concat`, `slice`, `first`, `last`, `unwrap_or` and matching `ok` and `err`. The target supports a subset of Smoke. Unsupported expressions or signatures can surface during emission or Swift compilation.
- Native `class` tokens include `scroll`, `stretch`, `fill`, `card`, `inset`, `primary`, `danger` and `symbol:bookmark`. A `swipe` row can reveal a button label with `reveal`. A drag alone never invokes that button. `Textarea` with `source smoke` uses a plain-text editor with line numbers and highlighting for shorter snippets. Unrecognized styling tokens have no effect.
- `Image` resolves a file name in the app bundle. Copy resources into `Contents/Resources` before signing when using a custom build. A custom host can supply an asynchronous `OzUI.image` resolver for local identifiers.

## Native forms

The following view needs only the `ui` capability. The checkbox updates its bound state directly. The picker also calls an action with the selected string.

```oz
view Filters() uses [ui] {
  state query: String = ""
  state exact: Bool = false
  state scope: String = "All"

  render {
    Column {
      Input(value: bind query, kind: "search", label: "Search", placeholder: "Find a note…")
      Checkbox(checked: bind exact, label: "Match case", class: "switch")
      Select(value: bind scope, options: ["All", "Saved"], label: "Scope",
        on_change: (value) => { query = "" })
    }
  }
}
```

- Use `bind` for editable state. For a parent-owned setting, pass its current value and an `on_change` action. The parent decides whether to accept the edit. A checkbox sends a Boolean and a selector sends a string. With both `bind` and a callback, the binding updates first. Rendering a new parent value never invokes the callback.
- A plain `Checkbox` uses a macOS checkbox. Use `class: "switch"` for a switch. Add `label-hidden` when the row already displays a title. Always supply a meaningful accessibility label. Both controls accept `control_id` for `ui.focus` and honor `disabled`. A focused `Select` can handle Escape with `on_cancel`.
- `Input` supports `kind: "search"` and `kind: "password"`. The latter masks the text on screen. The bound string still lives in application state. Use `class: "field"` for a bordered text entry and `"title-input"` for a larger heading. An `"embedded"` input or selector fits inside an existing field container.
- Custom Swift hosts can set the `ozFormStyle` environment value to control compact sizing, secondary color and an optional keyboard hint for search fields marked `class: "find"`. The host must implement the shortcut it advertises. The generated controls remain in `Controls.swift`.

## Platform capabilities

`clipboard.read` enables `clipboard.read_text()` and `clipboard.next_text()`. The latter waits for one new copy for up to 60 seconds and accepts one pending request. Reads skip known confidential, transient and automatically generated types. Unmarked sensitive text can still appear. `clipboard.write` enables `clipboard.write_text(value)`. Both directions limit text to 256 KiB. Handle each result explicitly.

`storage.local` enables `storage.get(key)`, `storage.set(key, value)` and `storage.remove(key)`. Values are strings under the `smoke.local.` prefix in the app's UserDefaults. Missing keys return an empty string. Use this for preferences, never for secrets.

## Custom macOS integrations

For APIs beyond these built-ins, declare a trusted local source with a `client.*` capability. Keep the file inside the entry directory and declare the same capability on the root view.

```oz
extern fn greet(name: String) -> String from "./HostAPI.swift" uses [client.local]

view Welcome() uses [ui, client.local] {
  state greeting: String = ""
  on_mount { greeting = greet("Smoke") }
  render { Text(greeting) }
}
```

Implement the function in `HostAPI.swift`. Swift checks the generated call against the implementation when compiling the app.

```swift
@MainActor enum OzBindings {
  static func greet(_ name: String) async -> String { "Hello " + name }
}
```

Smoke checks declared capabilities. Swift code runs with the process's privileges. Review all local bindings before building and running an app. The generated build script uses an ad hoc signature for local testing. Distribution requires separate signing and packaging.

## Native tests

For an AppKit project, `smoke test` runs pure Smoke tests with Swift, and `smoke verify` runs them before emitting the app sources. For a single file use `smoke test app.smoke --target appkit`. The CLI supports `--filter` and `--json`. It excludes views and external bindings from the test executable, so tests can exercise domain logic without opening a window or using a live pasteboard.

Run `bash dist/appkit/build.sh test` to compile the generated views and bindings alongside the tests. Run the normal build script to compile and sign the app itself. A custom host should supply its own equivalent build and integration tests.

## Native console programs

Use a specific target to require native execution. Unsupported code stops with an error. The direct `bin` target emits machine code for supported scalar programs without invoking a compiler. The `c` target uses a POSIX C toolchain. The `native` target uses the Rust compiler at build time and also works on Windows.

```sh
target/release/smoke run examples/genericos.smoke --target c
target/release/smoke run examples/genericos.smoke --target native
```

Both commands print `Luna` and `42` on separate lines. The compiler specializes supported generic calls for concrete scalar types, including nested helpers over lists. The direct machine-code target still has a smaller feature set. Without an explicit target, `smoke run` may still use a JavaScript runtime for other programs.
