# Changelog

All notable changes to **Smoke (`.smoke`)** are documented in this file. The language was called Onza until 1.9.0, Orkalio until 1.5.1, and Toco and Aether before that.

## [Unreleased]

### The first mistakes say what to write
- **Code written as in another language gets one error that says how Smoke writes it**, and `smoke fix` makes the change in most cases. It knows the usual forms of JavaScript, TypeScript, Python, Rust, Go, Swift, Kotlin, Java and JSX: `a ? b : c`, `??`, `|x| x + 1`, `String?`, `Int[]`, `for (let i = 0; …)`, `items[1:3]`, `[...items]`, `class`, `switch`, `try`, `throw`, `elif`, tags in a view and others. The code is `E0037`. [The table is in the language reference](docs/LANGUAGE_SPEC.md#si-vienes-de-otro-lenguaje).
- About a third of these forms had an error without a hint before, and some hints pointed to the wrong place. A test keeps more than 200 of these programs with the exact answer of the compiler.
- A lambda with one parameter needs no parentheses: `items.map(n => n + 1)`.
- `on_click: save()` says once that the event needs a function, and `smoke fix` writes `save` or `() => save(1)`.
- A type that does not fit says how to convert it: `.to_string()`, `.parse_int()`, `.unwrap_or(…)`, `some(…)` or `ok(…)`.
- **`<`, `<=`, `>` and `>=` check their types.** They compare two numbers or two texts. `1 < n < 5` was accepted and was always true.
- Calling a value that is not a function says what it is, and whether a variable hides the function. Writing into a text (`s[0] = "z"`) is an error, and `none` cannot be the name of a variable.
- **An unknown escape in a text is an error** (`E0004`). `"\d+"` lost its backslash without a word. Write `"\\d+"` or `r"\d+"`. Texts now have `\u{1F600}`, `\u00e9` and `\x1b`.

### The same result on every target
- **A program prints the same on Node.js, in C11, in Rust and as machine code, or the build stops and says why.** The message has the line and the reason. The rules are in the [language reference](docs/LANGUAGE_SPEC.md#números-textos-y-listas). CI compares the targets with more than 400 fixed programs, with random ones, and with random services that get right and wrong requests.
- These gave another result in a compiled target before, without an error: `7 / 2` with fixed numbers, division and remainders of negative numbers, decimals (`print(0.1 + 0.2)`), `round`, `to_fixed`, whole-number keys in maps, `sorted` with equal items, `len()` and order of texts with accents or emoji, `trim`, a list with two names, and variables inside an `if` with a fixed condition.
- **A missing item or key stops the program** with its position or key. In JavaScript `xs[9]` was `undefined` and the program went on. `a % 0` stops too. `take`, `skip` and `repeat` treat a number below zero as 0.
- An Int above `9007199254740991` in the code is an error (`E0005`). JavaScript rounded it. `1e21` is a Float. In C and Rust, a result that does not fit in 64 bits stops the program.
- **C11 and Rust change items and fields in place**: `p.x = 5`, `p.items[1] *= 9`, `grid[0][1] = 7`, `counts["b"] += 1`. They copy lists, so they refuse a function where the change shows under a second name.
- C11 has `split`, `slice`, `repeat`, `chars`, `parse_int`, `parse_float`, `flat`, `flat_map`, `for_each`, `assert`, ranges as lists, functions with several lines in a list method, and named functions such as `items.map(double)`.
- Maps in C11 have an index. Reading and writing 20,000 keys took seconds and now takes milliseconds.
- `smoke run app.smoke --target c` runs a program with another target. `%=` works.

### Names
- **Your names win over the built-in modules.** A variable called `log`, `time`, `queue` or `db` took the place of the module in some lines and not in others, so `queue.push(1)` failed.
- `let total = total(4)` and an inner `let x = x + 1` work. They stopped the program with a JavaScript error.

### Services in C11
- **Wrong values get the same answer as on Node.js**: a missing field, a number in a text field, broken JSON, an unknown value of an enum, `405` with the allowed methods, and `401` without a session. The C11 server accepted several of them and used 0 or an empty text.
- One parameter that is a model, a list or a map is the whole JSON body, as on Node.js. Default values of fields apply. A fixed route wins over one with a parameter. `+` in a path stays a plus sign.
- An RPC call needs `Content-Type: application/json`, so another website cannot send it with a form.
- Large JSON bodies are read once. A request of 429 KB took 596 ms and takes 2.2 ms.
- Binaries no longer use the instructions of the computer that built them. One built on a new computer could stop on an older one.

## [1.10.2] - 2026-12-25

- **A name that a built-in module does not have is an error**, with the closest one as a fix. The checker accepted any member of `auth`, `ui`, `storage` and `device`, and any member of the other modules when it was not called, so `auth.usr` or `ui.tost("Saved")` only failed when the program ran.
- `auth.user` and `auth.admin` are values. Calling them, as in `auth.admin()`, is now an error that says so.
- Use `ui.toast` instead of `ui.alert`, which was never documented and did not exist on mobile.
- Edge workers have `auth.hmac_sha256`, to check the signature of a webhook. `auth.hash_password` and `auth.verify_password` need a server, and an edge build now says which function uses them. All three failed on the first request before.
- The website is at [bujosa.github.io/smoke](https://bujosa.github.io/smoke/) and the documentation at [bujosa.github.io/smoke-docs](https://bujosa.github.io/smoke-docs/).

## [1.10.1] - 2026-12-25

### Install
- **The Linux downloads run on every distribution.** They needed glibc 2.39, so they only started on systems such as Ubuntu 24.04 or newer. They no longer use the C library of the system, and each release is checked on Debian 11 and Alpine. The files are now `smoke-x86_64-unknown-linux-musl.tar.gz` and `smoke-aarch64-unknown-linux-musl.tar.gz`.
- `install.sh` compares the download with its checksum and installs nothing when they differ.
- Each release has `smoke.rb`, a Homebrew formula with the checksums of its files.

## [1.10.0] - 2026-12-25

### The language is now called Smoke
- The command is `smoke`, source files end in `.smoke`, the manifest is `smoke.json` and the lockfile is `smoke.lock`. Official packages are `smoke-money`, `smoke-auth` and so on. [New logo and colors](brand/README.md).
- **Projects written for Onza keep working.** The `onza` command, `.oz` and `.onza` files, `onza.json`, `ONZA_*` settings, `/_onza/` routes and `OnzaClient` in the SDK stay. So do the names before Onza.
- **Stored data keeps its place.** Without a `.smoke-data` directory, servers use an existing `.onza-data`, and open `onza.db` in it. Queue tables are still `onza:jobs` and `onza:queue_totals`, and macOS apps keep their `local.onza.*` identifier.
- What changes in the output of a build: the headers are `X-Smoke-Cache` and `X-Smoke-Render`, the elements are `smoke-canvas` and `smoke-landscape`, and Expo projects import `smoke-runtime.js`. Update stylesheets or monitors that name the earlier ones.
- The repositories are `bujosa/smoke`, `smoke-docs`, `smoke-vscode`, `smoke-todo` and `smoke-flix`. GitHub sends the earlier addresses to them.
- The VS Code extension has a new identifier, `smoke-lang`. Remove the Onza one after installing it. It still reads `onza.binaryPath`.
- New projects ignore their data directory in Git. The `.gitignore` of earlier starters only named `.aether-data`, so check that `.onza-data` is not in your repository.
- C11 binaries store uploads next to the database when the data directory has an earlier name.

### The website
- [`site/`](site/README.md) is the website of Smoke, written in Smoke and built as one HTML file. The mistakes and the failed test on the page are real: a test compiles the code the page shows and compares every message.

### Packages
- **A package from a registry on the web works on every computer.** `smoke add --registry https://…` wrote a path of your own computer in the manifest, so nobody else could build the project. Now `smoke.json` holds the address and the version, and `smoke install` downloads it again with its dependencies. Projects with the earlier paths keep working. Add the package again to change them.
- `smoke install` refuses a version whose content differs from the lockfile, and leaves the lockfile as it was.
- Packages with the same name in two registries no longer share a copy. The second registry got the content of the first one.
- Registry addresses with a user and password are refused, because the manifest would keep them. `~/.netrc` works.
- [**Smokehouse**](apps/smokehouse/README.md) is the page of a registry: search, what each package can do in words, and the command to install it. It is made of static files that sit in the registry folder. It replaces the example `smoke-registry`, which showed sample data and could not serve a package.

### In the terminal and the editor
- `smoke test` ends in white smoke when everything passed and in black smoke when something failed. **A failed test says its file, line and column**, also when the assertion is in a function of another file. `smoke test --json` and the `smoke_test` tool add `file`, `line` and `column` to each failure.
- Errors have color in a terminal: greys, and orange for what is wrong. Pipes and files get plain text. `NO_COLOR` turns it off and `FORCE_COLOR` turns it on.
- `smoke verify` explains errors and failed tests in words. It printed the JSON report before, also without `--json`.
- VS Code: `Smoke Dark` and `Smoke Light`, two themes where the code is grey and a mistake is the only color on the screen.
- VS Code: **Run Tests** and **Verify Project** list failed tests with a link to the line. They showed raw JSON when a test failed. Field names such as `client` are no longer colored as keywords.
- Server logs start with `[smoke]` instead of `[aether]`. Update filters that look for the earlier label.

### Smokestack, the application framework
- An `app` block turns models into an internal tool: accounts with two roles, sign-in, a team page, an HTTP API, lists with search, filter and pages, forms with validation, live updates and dark mode, in English or Spanish. It works on the JavaScript server and in C11 binaries. Read [docs/smokestack.md](docs/smokestack.md).
- `smoke new smokestack <name>` starts a project and `smoke eject [--write]` hands over the source Smokestack writes.
- `CodeBlock` colors `app` and `resource`.
- `app` and `resource` are only special at the start of the block. Existing programs that use them as names keep working.

### macOS apps
- `--target appkit` turns the views of a local app into SwiftUI and AppKit, as a window or a menu bar app, without a web view. Read [docs/appkit.md](docs/appkit.md).
- `--target desktop` makes a menu bar app from a view that uses `desktop.menubar`, and `clipboard.read` and `clipboard.write` give access to the clipboard. Read [docs/desktop.md](docs/desktop.md).

### Views
- `Heading(level: 2)`, from 1 to 6. Every heading was the title of the page before, which left screen readers without an outline.
- `Link(to: "#install")` goes to the `Heading` with that `control_id` and keeps the state of the page.
- `Modal` moves the focus into the dialog, keeps Tab inside it and returns the focus when it closes.
- `Link(current: ...)`, `Input(autocomplete: ..., on_change: ...)` and `Select(labels: ...)`.
- The static page takes its language and theme from a `Page` inside a layout view.
- On mobile, top-level functions that use `ui` no longer fail with an undefined name.

### Security
- **C11 session tokens**: `auth.issue_token(id, role)` copied `id` into the signed JSON without escaping it. When the id came from user input, a value containing quotes could add its own `role` and pass `auth.admin`. Builds made with `--target c` (or `--target auto` when it picks C) by 1.9.0 or earlier are affected; the JavaScript server is not. **Rebuild those binaries.** Tokens they already issued stay valid until they expire, so change `ONZA_AUTH_SECRET` if ids came from users.
- C11 binaries stop at startup when the system has no random source, instead of signing tokens with a built-in secret.

### Native C11 Runtime (`--target c`)
- `db.transaction`, including nested transactions, `return` and `?` inside the callback, on SQLite and PostgreSQL.
- `auth.hash_password`, `auth.verify_password`, `auth.hmac_sha256`, and `auth.timing_safe_eq`. Password hashes are interchangeable with the JavaScript server.
- `min` and `max`; `round` now rounds halves up like the JavaScript server.
- `@ref` rules (`cascade`, `set_null`, `restrict`) are enforced and `@index` creates its index. **Existing SQLite files** keep the tables they have, so they stay without these rules until the table is created again. **Existing PostgreSQL tables** get the rule for new writes; older rows are not checked.
- A background job whose write is rejected counts as a failed attempt instead of stopping the process.
- Control characters in strings are escaped in JSON instead of being dropped.
- **`where` and `@check` rules of a model are enforced** when a record is created, changed with `with` or `db.patch`, or read from a request. C11 binaries built by 1.9.0 or earlier accept any value, so check the data they stored. The JavaScript server always enforced them.
- **`Float` values keep all their digits.** JSON answers, texts and `print` rounded them to six, so `12345.67` left the server as `12345.7`. What the database stored was not rounded.
- `db.delete_where`, lists known only at run time in `field_in:`, and `reduce`, `join`, `concat`, `contains`, `index_of`, `find_index` and `unique` on lists.
- Views of a full-stack binary can read `Option` fields. They stopped with "Non-exhaustive match".
- A `DELETE` or other request without a body takes its parameters from the address, like the JavaScript server.
- When a program cannot be compiled to C, the build names the file, line, and expression.

### MongoDB
- The schema accepts dates in milliseconds and other integers over 32 bits, which it rejected, so `@timestamps` models could not be stored. A `@unique` optional field accepts several records without a value. To update an existing collection, change its validator and create the index again.

### All servers
- The page at `/_smoke/docs` lists your own routes first, each with a form for its parameters and a body that starts with every field. It works on phones and in dark mode. **C11 binaries have it too**, and edge workers have the same page instead of the raw document.
- A write that points at a missing record, or a delete of a record still in use, answers `409` with `A linked record is missing or still in use`. It was a `500`.

## [1.9.0] - 2026-12-16

### Language Cleanliness & Complex Type System
- **First-Class `type` Aliases (Simple & Generic)**: Contextual `type UserId = String`, `type ApiResult<T> = Result<T, String>`, and `type UserPage = Page<User>` with cross-module imports, cycle detection (`E0156`), arity validation (`E0157`), and zero-cost expansion across JS, WASM, C11, Rust, Zig, and OpenAPI.
- **Generic Enums (`enum Remote<T>`, `enum Either<L, R>`)**: Parameterized algebraic enums with variant type inference, exhaustive `match` checking (`E0120`), `if` branch type joining, OpenAPI 3.1 schema specialization, JS runtime decoders, and native C11 monomorphization.
- **Service Route Prefixes (`@prefix "/api/..."`)**: Group related endpoints under a shared service prefix (`@prefix "/api/v1/tasks"` + `@get "/"`, `@get "/:id"`), composing cleanly with `@use(...)`, OpenAPI, Node/Bun, Edge, and C11.
- **Default Parameter Values (`fn list(limit: Int = 20, offset: Int = 0)`)**: Supported on top-level `fn`, `impl` methods, `service` methods, `view` methods, named-argument skipping (`greet("Ada", punct: "?")`), HTTP query/JSON body fallbacks (Node, Edge, and C11), and OpenAPI (`required: false`), with ordering diagnostics (`E0023`).
- **Read-Only `db.sql` Projection Models**: Analytics/aggregate DTO models passed to `db.sql("Summary", ...)` no longer require a fake `id: String` primary key and no longer emit dummy database tables across SQLite, PostgreSQL, MySQL, and Native C11.
- **Unified `snake_case` Stdlib & UI Consistency**: Added `replace_all`, `pad_start`, `pad_end`, `index_of`, `char_at`, `find_index`, `for_each`, `to_fixed`, and immutable `list.appended(x)` across JS, Rust, and C11; added `Column(align, justify)` on Web & Mobile; accepted both `bind state` and `bind(state)`; added `http.mock_header` / `http.mock_clear` with clearer `E0114` hints.
- **Examples Standardized to `.oz`**: Migrated all 35 legacy `.oki`/`.ae` example files in `examples/` to `.oz` while preserving full compiler backwards compatibility.

### Native C11 Complex-Type Parity (`--target c`)
- **Native C11 `Map<V>`**: Arena-allocated insertion-ordered maps (`{ "k": v }`, `{:}`, `m["k"]`, `.get`, `.has`, `.set`, `.remove`, `.len`, `.is_empty`, `.keys`, `.values`) with full JSON serialization and HTTP JSON body decoding.
- **Native C11 Recursive `List<List<T>>` & `List<Option<T>>`**: Demand-driven typed container codegen supporting arbitrary nesting depth (`List<List<Int>>`, `List<Option<Int>>`, `List<Map<V>>`, `Map<List<T>>`).
- **Native C11 Generic `Model<T>` & Generic `Enum<T>` Monomorphization**: Automatic compile-time specialization (`Page<User>` -> `M_Page__G__User`, `Remote<User>` -> `E_Remote__G__User`) with full JSON/HTTP parity.
- **Native C11 Custom `Result<T, E>` Errors**: Structured error models/enums in `Result<T, ApiError>` with `ok`, `err`, `?` propagation, `match`, and HTTP 400 JSON error serialization.

## [1.8.0] - 2026-12-16

### Language & Type System
- **First-class `trait` & `impl Trait for Type`**: Declare reusable behavioral contracts with required signatures and optional default method bodies (`trait Printable { fn label(self) -> String  fn banner(self) -> String { ... } }`).
- **Generic Trait Bounds**: Support single and multiple bounds (`fn invoice<T: Printable + Billable>(item: T)`) with static compile-time monomorphization across JS, WASM, Rust, Zig, and C11 (zero runtime dispatch overhead).
- **Structured Trait Diagnostics**: Added `E0152` (unknown trait), `E0153` (missing required method), `E0154` (signature mismatch), and `E0155` (duplicate impl or unsatisfied trait bound).

### Native C11 Runtime (`--target c`)
- **Native RFC 6455 Bidirectional WebSockets**: Full `on_channel`, `realtime.publish`, `realtime.presence`, `/_onza/ws`, `/_onza/ws/stats`, and `/_onza/ws/publish` running inside the multi-worker `kqueue`/`epoll` reactor via a lock-safe ring buffer.
- **Native 5-field `@cron` Scheduler**: Zero-dependency POSIX cron expression matcher (`*`, `*/N`, `A-B`, `A,B,C`) on the native background pthread.
- **Native `ai.complete`, `ai.extract`, `ai.stream`, `ai.cosine`**: Zero-header `dlopen` `libcurl` integration with OpenAI-compatible endpoints (OpenAI, Groq, OpenRouter, Ollama) and typed model JSON decoding.

### Ecosystem, Registry & Community
- **HTTP/HTTPS Package Registry Support**: `onza add <pkg> --registry https://... --version x.y.z` downloads, verifies SHA-256 integrity before unpacking, and caches packages locally.
- **New CLI Discovery Commands**: `onza pkg search [query]` and `onza pkg info <name>` for local and remote HTTP/HTTPS registries, plus automatic `index.json` generation on `onza pkg publish`.
- **6 Official Capability-Audited Packages (`packages/onza-*`)**: `onza-validate`, `onza-money`, `onza-datetime`, `onza-http`, `onza-ui`, and `onza-auth`.
- **Self-Hostable Onza Package Registry (`apps/onza-registry/`)**: Full-stack package catalog Web SPA + REST API written 100% in `.oz` (compiles to Web + Server + Native C11).
- **Open-Source Community & Packaging**: Added `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `ROADMAP.md`, GitHub Issue/PR templates, Homebrew formula (`packaging/homebrew/onza.rb`), VS Code v1.8.0 (`onza.openRepl`, `onza.pkgAudit`, trait syntax/snippets, automated VSIX/Marketplace release workflow), 6 new runnable examples, and 5 new comprehensive docs guides.

## [1.7.0] - 2026-12-15

- Added inherent `impl TypeName { fn method(self, ...) }` methods on `model` and `enum` types across all backends (including C11 static dispatch).
- Added interactive `onza repl` and `onza test --filter` / `--watch`.
- Added native C11 parity for `db.sql`, `db.exec`, `@worker`, `@every`, `queue.*`, `net.get`/`net.post`, and binary/multipart uploads.
- Upgraded built-in LSP with Find All References, Safe Rename, Inlay Type Hints, and `impl` receiver dot-completion.
- Completed runtime naming sweep (`X-Onza-Render`, `X-Onza-Cache`, `onza-runtime.js`, `.onza-data` with `.aether-data` fallback).

## [1.6.0] - 2026-12-14

- Unified `onza` CLI branding, multi-database support (SQLite WAL, PostgreSQL, MySQL, MariaDB, MongoDB), HTTP middleware pipeline (`@before`, `@after`, `@middleware`, `@use`, `@on_error`), built-in MCP server (`23` tools), and `onza-docs` portal written in `.oz`.
