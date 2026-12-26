//! Compact 1-page language reference designed to fit cleanly in an AI agent's context window.

pub const AETHER_AGENT_SPEC: &str = r##"# Aether (.ae) v1.10.2 — AI-Agent Quick Reference

Compiles modular `.smoke` files & capability-sandboxed packages into Backend (Node/Bun HTTP REST/Webhooks + True SSR with safe `on_mount` data prefetching & in-place hydration + Source Map v3 `.js.map` + Typed Raw SQL `db.sql`/`db.exec` + `node:*`/`npm:*` `extern` interop + Native AI/LLM `ai.*` & streaming + Local SQLite Job Queues `@worker`/`queue.*` + Email `email.*` + AES-256-GCM `crypto.*` + Turso/LibSQL Cloud Sync + Binary Uploads `/_smoke/upload` + RFC 6455 WebSockets + Prometheus `/_smoke/metrics` + OpenAPI 3.1 + Cache/RateLimit + Cron + Live SSE + SQLite FKs + Auth), Full-Stack Native C11 (`--target c` with `kqueue`/`epoll`, lock-free `SQLITE_OPEN_NOMUTEX` WAL readers, 64-shard `@cache`, O(1) warm boot, `HEAD` support, `List.sorted`/`take`/`skip`/`reverse`, pooled `libpq` Postgres, enums, `trait` & `impl` static dispatch, middleware, native SSE `on_live`, RFC 6455 WebSockets `on_channel`/`realtime.*`, 5-field `@cron`, and native `ai.complete`/`ai.extract`/`ai.stream`/`ai.cosine`), Zero-Toolchain Direct Native (`--target bin`), WASM (`--target wasm`), Reactive Web, Mobile (Expo), Edge Workers (`--target edge`), Typed TS/Python SDKs (`aether sdk`), and Deploy Bundles (`aether deploy`).

## Start here
Save as `hello.ae` and run `aether run hello.ae`. Run its tests with `aether test hello.ae`.
```aether
model Item { name: String price: Float }
enum Size { Small, Large(Int) }
let TAX = 0.21   // a fixed top-level value is visible in every function

fn total(items: List<Item>) -> Float {
  items.map((item) => item.price).sum() * (1 + TAX)
}

fn half(n: Int) -> Result<Int, String> {
  if n % 2 != 0 { return err("{n} is odd") }
  ok(floor(n / 2))
}

let cart = [Item(name: "Tea", price: 4.5), Item(name: "Cup", price: 9.0)]
for item in cart { print("{item.name}: {item.price}") }
print("Total: {total(cart)}")

match cart.find((item) => item.name == "Tea") {
  some(item) => print("Found {item.name}")
  none => print("Not found")
}

let mut count = 0
while count < 3 { count += 1 }
if count == 3 { print("three") } else { print("other") }

match Size.Large(42) {
  Size.Small => print("small")
  Size.Large(n) => print("large {n}")
}
print(half(10), half(3))   // ok(5) err("3 is odd")
let five = half(10)?       // here '?' would stop the program with "error: ..." on a failure
print(five)

test "total adds prices and tax" {
  assert total([Item(name: "A", price: 100.0), Item(name: "B", price: 100.0)]) == 242.0
}
```

## Core Rules
1. A file holds declarations (`fn`, `model`, `enum`, `service`, `view`, `test`...) and, for programs, statements at the top level that run in order. Write either top-level statements or `fn main() { ... }`, not both. A top-level `let` with a fixed value (number, text, list, map, model, enum value, or arithmetic on other such values) is a constant: every function, test and importing file can read it, in any order, and nothing can change it. A top-level value that changes (`let mut`) or is computed while running (`let started = time.now()`) is visible only to the top-level statements, so pass it to functions as an argument. So is a top-level `let` named like a built-in (`email`, `max`, `time`): rename it to share it. Another file is read with `import "./config"`, which makes its declarations and constants visible, or with `import "./config" as cfg` to write `cfg.LIMIT`.
2. `let` (immutable) / `let mut` (mutable) — NEVER `const`/`var`. `fn` — NEVER `function`/`def`. Every parameter has a type: `fn add(a: Int, b: Int) -> Int { a + b }`. The last expression is the result. `return` exits early. Leave out `-> Type` when a function returns nothing. A `let` may state its type: `let total: Float = 0.0`. Changing a value in place (`xs.push(4)`, `xs[0] = 9`, `item.price = 2.5`, `m["k"] = 1`, `.remove`) needs `let mut`. Two names can point to the same list, map or model, so a change shows under both: `xs.map((x) => x)` makes a copy. A name of yours wins over a built-in module with the same name (`log`, `time`, `queue`).
3. Equality `==`/`!=` (NEVER `===`). Logic `&&`, `||`, `!` (NEVER `and`/`or`/`not`). Compound ops `+=`, `-=`, `*=`, `/=`, `%=` (NEVER `i++`). `/` always gives a Float, so use `floor(a / b)` for an Int. A remainder by 0, a missing item (`xs[9]`) and a missing key (`m["x"]`) stop the program: ask first with `.get(k)` or `.len()`. Loops: `for x in xs {}`, `for i in 0..n {}`, `while cond {}`, `break`, `continue`. Branches: `if a {} else if b {} else {}`.
4. NO `null`/`undefined` — use `Option<T>` (`some(x)`/`none`) & `Result<T, E>` (`ok(x)`/`err(e)`). Unwrap safely via `match` (exhaustive `E0120`), `if let some(x) = opt`, `.unwrap_or(def)`, or `?` + `.ok_or("msg")`. A `Result` must be used (`E0123`): handle it with `match`, pass it on with `?`, or drop it on purpose with `let _ = save(x)`. In a test write `save(x).unwrap()`. `?` passes a failure to the caller, so that function returns `Result` (or `Option`). In the starting point (top-level statements or `fn main`) `?` stops the program: it prints `error: <reason>` and exits with code 1, as a failed `unwrap()` or `assert` does.
5. Strings interpolate `{expr}` and show the value as `print` does. Escapes: `\n`, `\t`, `\r`, `\"`, `\\`, `\{` and `\u{1F600}`; any other letter after a backslash is `E0004`. A quote inside the braces is written `\"`: `"{greet(\"Ana\")}"`. Use raw strings `r"..."` or `r#"{"a":1}"#` for JSON/regex without escaping `{`. `print(a, b)` shows `ok(5)`, `some("x")`, `none`, `["a", "b"]`, and `{name: "Tea"}` for a model or a map. A whole Float prints without decimals (`9.0` shows `9`) and any other Float in full (`0.1 + 0.2` shows `0.30000000000000004`), so round for display with `price.to_fixed(2)`.
6. Data with named fields is a `model`, built with `Item(name: "Tea", price: 4.5)` and read with `item.name`. Declare type aliases with `type UserId = String` or generic `type ApiResult<T> = Result<T, String>`. Default parameter values work on functions and HTTP endpoints (`fn list(limit: Int = 20, offset: Int = 0)`). Group service routes with `@prefix "/api/v1/items"`. Maps `Map<T>` (or `Map<String, T>`) have string keys: `{ "key": val }` and empty `{}` (index `m["k"]`, `.get(k)->Option`, `.has(k)`, `.set(k, v)`, `.remove(k)->Bool`, `.keys()`, `.values()`). Ranges: `0..n` & `0..=n`. An `enum` variant carries no value or one (`Large(Int)`); for several, carry a model: `Rect(Size)` and `Shape.Rect(s) => s.width * s.height`.
7. NO `async`/`await` — calls wait for their result automatically (`E0304`/`E0305` reject async inside `derived`/`render`/synchronous list callbacks).
8. Effects: a function that touches the outside world lists what it uses, `fn load() -> List<Task> uses [db.read] { ... }`, and so does every function that calls it. The compiler names the missing effect (`E0201`). The starting point of a program (top-level statements or `fn main`) needs no `uses`.
   - Server-only: `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `ai`, `auth.user`, `auth.admin`, `server.tasks`
   - Client-only: `ui`, `storage.local` | macOS desktop: `desktop.menubar`, `clipboard.read`, `clipboard.write` | Mobile-only: `device.camera|gps|haptics|push|biometrics` | Universal: `net`, `time`, `rand`, `log`
9. Unified `snake_case` stdlib:
   - `String`: `.len()`, `.is_empty()`, `.trim()`, `.to_lower()`, `.to_upper()`, `.contains(s)`, `.starts_with(s)`, `.ends_with(s)`, `.index_of(s)`, `.char_at(i)`, `.pad_start(n, fill?)`, `.pad_end(n, fill?)`, `.split(sep)`, `.chars()`, `.repeat(n)`, `.replace(a, b)` / `.replace_all(a, b)`, `.slice(a, b)`, `.parse_int()->Option<Int>`, `.parse_float()->Option<Float>`
   - `List<T>`: `.len()`, `.is_empty()`, `.first()->Option`, `.last()->Option`, `.find(f)->Option`, `.find_index(f)->Int`, `.index_of(x)->Int`, `.contains(x)`, `.push(x)` (in-place on `let mut`), `.appended(x)` (returns new list), `.for_each(f)`, `.filter(f)`, `.map(f)`, `.flat_map(f)`, `.flat()` (one level), `.concat(other)`, `.reduce(init, f)`, `.sum()`, `.unique()`, `.any(f)`, `.all(f)`, `.sorted()` (ascending numbers, strings or booleans), `.sorted((a, b) => a.price - b.price)` (a negative number puts `a` first), `.take(n)`, `.skip(n)`, `.reverse()`, `.join(sep)`
   - `Int`/`Float`/`Bool`: `.to_string()`, `.to_fixed(digits)` | `Option`/`Result`: `.is_some()`, `.is_none()`, `.is_ok()`, `.is_err()`, `.unwrap()`, `.unwrap_or(def)`, `.ok_or(msg)`
   - Named synchronous functions and immutable aliases keep their signatures as list callbacks. `let f = double` then `xs.filter(even).map(f).reduce(0, add)`. Use one parameter for map/filter, two for reduce/sorted. Use `parallel.map` for bounded concurrent work or `for` to run sequentially.
   - Numeric `.to_fixed(digits)` (alias `.toFixed`) accepts 0 through 100 decimal places and `.toString(radix)` accepts bases 2 through 36. Both arguments are optional. E0145 flags an out-of-range integer literal. Check computed values before calling.
   - `match` and `if let` accept both `Some(n)` and `some(n)`, likewise `Ok`, `Err` and `None`. Match user enums by their qualified name. Keep `unwrap_or` defaults and propagated `?` errors type-compatible.
   - Pure numeric functions accept Int and Float without `uses`. `math.pi()`, `math.sin(radians)`, `math.cos(radians)`, `math.atan2(y, x)`, `math.sqrt(value)`, `math.lerp(start, end, fraction)` and `physics.fall(y, velocity, gravity, seconds)` return Float. `physics.bounce(y, velocity, gravity, floor, restitution, seconds)` returns Float with restitution from 0 (stop) to 1 (elastic). `physics.hit(x1, y1, radius1, x2, y2, radius2)` tests contact between two circles and returns Bool.

## Lambdas and generics
- Local lambdas capture their scope. `let double = (n) => n * 2` then `double(21)`, or `((n) => n * 2)(21)`. One parameter needs no parentheses: `n => n * 2`. Use immutable `let` for async functions. Storing them in lists, maps or other contexts that erase the await contract is E0305. A local async lambda must stay in known direct calls or concurrent groups. Local `?` returns a failure from that lambda only.
- Generic top-level functions infer types from arguments. `fn identity<T>(x: T) -> T { x }` works with strings, models and collections. Declare each type parameter in a value parameter. Methods and externs use concrete signatures. Both models and enums support type parameters: `model Page<T> { items: List<T>, total: Int }` and `enum Remote<T> { Loading, Ready(T), Failed(String) }`. Type aliases can be generic too: `type ApiResult<T> = Result<T, String>`. Use `fn twice<T: Number>(x: T) -> T { x+x }` for Int and Float, or `fn show<T: Printable>(x: T)` for traits. Persist concrete models with an id.

## Concurrency (console and server)
```aether
fn price(id: Int) -> Int uses [time] { time.wait(10) id * 100 }

print(parallel.map([1, 2, 3], price))          // ok([100, 200, 300])
print(parallel.all([price(1), price(2)]))      // ok([100, 200])

let inbox = channel<String>()
let sender = spawn { inbox.send("hello") }
print(inbox.receive())                         // ok("hello")
print(sender.join())                           // ok(true)
```
- `parallel.map(items, work)` runs up to 8 jobs at once with 30000 ms for the entire group and returns ordered `Result<List<T>,String>`. To choose both write `parallel.map(items, 2, 1000, work)` (limit 1..32, timeout 1..2147483647 ms). `work` is a named function, an immutable local lambda or `(n) => ...`. `parallel.settle` has the same shapes and keeps per-item errors in `Result<List<Result<T,String>>,String>`. Empty input succeeds.
- A job returns a plain value when it cannot fail, or `Result<T,String>` when it can. `err(reason)` fails the group. A job without a value yields `true`. A job that ends in `if` needs an `else` with the other value.
- `parallel.all([task1(), () => task2()])` takes a literal list of 1..32 calls or zero-argument functions (named or anonymous) and an optional timeout, `parallel.all([...], 1000)`. `all` and `map` stop on the first observed error. `race` returns the first result, `any` the first success or the first input error if all fail. Cancellation interrupts cooperative waits and HTTP requests and joins started work. Side effects are not undone. A direct task call and its arguments obey the same rules as `() => call()`, including `?`. Assertions and invalid unwraps fail the caller even in `any` and `settle`.
- `channel<String>()` waits for a reader. `channel<String>(16)` buffers 1..65536 messages FIFO. `send` returns `Result<Bool,String>` and `receive` returns `Result<T,String>`. Their optional final timeout is in ms, default 30000. `inbox.close()` rejects writers, then readers drain buffered values. `parallel.select([a, b])` receives just one message from 1..32 channels of the same type, breaks ties in input order and takes an optional timeout.
- `spawn { ... }` is a statement or a direct let initializer. Up to 32 children run per lexical block. Use `handle.cancel()` to request cooperative cancellation, `handle.join()` to get its result as `Result<T,String>`. On block exit unfinished children are cancelled and joined. Use a queue for durable work.
- Outside the starting point, a function that uses `parallel.*`, `spawn` or channels declares `uses [server.tasks]` plus the effects of its jobs.

## Programs, servers and builds
- Console: `aether run hello.ae` runs the file. `aether build --target console` creates `dist/console/main.mjs`.
- First endpoint: `aether new endpoint greeting` creates a tested API. To write one by hand use `service Greetings { @get "/hello" fn hello() -> String { "Hello, world!" } }`. Save as hello.ae, run `aether dev hello.ae` and GET http://localhost:3000/hello. JSON strings include quotes. Path parameters may be `String` or `Int`; a non-numeric value for an `Int` gets a 400.
- On Node/Bun servers `SMOKE_HOST=127.0.0.1` binds to loopback. `SMOKE_ORIGINS` accepts a comma-separated list of HTTP(S) origins. Use explicit authorization for private data.
- Built-in routes answer at `/_smoke/...` (as well as `/_aether/...`), and runtime settings use `SMOKE_X`. A POST, PUT, PATCH or DELETE to an unknown path gets a 404 whose JSON lists the declared routes.
- Multi-database backends: `aether build --target postgres`, `--target mysql` (or `mariadb`), and `--target mongo` (or `mongodb`) emit dedicated server bundles (`server.mjs`, `schema.sql`/`schema.mongosh.js`, `package.json`) with connection pooling, ACID transactions, durable queues, and `SMOKE_POSTGRES_URL` / `SMOKE_MARIADB_URL` / `SMOKE_MONGO_URL`. In `--target server`, annotate models with `@db("store")`, `@table("name")`/`@collection("name")`, `@timestamps`, `@soft_delete`, and fields with `@secret`/`@hidden`, `@immutable`/`@readonly`, or `@check(expr)` for zero-setup isolated polyglot stores, automatic timestamping, soft deletion, immutable-field protection, and automatic HTTP/RPC secret redaction. In `--target c`, setting `SMOKE_POSTGRES_URL` enables a configurable thread-safe `libpq` connection pool (`SMOKE_PG_POOL`, default 8) with auto-reconnect (default SQLite WAL in `.smoke-data`), plus native `db.sql`/`db.exec`, `@worker`/`@every`/`@cron`/`queue.*`/`/_smoke/queues`, RFC 6455 WebSockets (`on_channel`/`realtime.publish`/`realtime.presence`/`/_smoke/ws`), `net.get`/`net.post` (`dlopen` libcurl), `ai.complete`/`ai.extract`/`ai.stream`/`ai.cosine`, binary & multipart file uploads (`/_smoke/upload` + `/_smoke/files/:key`, supporting `SMOKE_UPLOAD_ACCESS=private`), and native SSE `on_live` (`/_smoke/events`).
- True SSR, hydration & source maps: `--target server` (`dist/server/ssr.mjs`) and `--target edge` render routes server-side (`X-Smoke-Render: server`), prefetching statically safe public/GET `on_mount` service calls into `<script id="__ae_ssr_state">` and hydrating DOM nodes in place (set `SMOKE_SSR=0` to disable). Builds emit pure-Rust Source Map v3 files (`dist/web/app.js.map`, `dist/server/server.mjs.map`) mapping generated JS back to `.smoke` lines even under `--minify`.
- Observability & DNS: every HTTP response includes `X-Request-Id` and `Server-Timing`; set `SMOKE_LOG=json` for structured JSON request logs (both JS and native C11). Call `net.dns(host)` (`uses [net]`) to resolve DNS addresses as `Result<List<String>, String>`, and query `/_smoke/health?deep=1&dns=localhost` for live DB ping + DNS health checks.
- Compiled targets: `--target c` (C11 compiler, console programs and services), `--target native` (`rustc`, console programs) and `--target bin` (no tools, functions with Int, Float and Bool). `aether run app.ae --target c` tries one. A program prints the same on every target, or the build stops and names the line and the reason. The console and server targets support the whole language. In C and Rust an Int has 64 bits and the program stops when a result does not fit.

## Shared list in one file
Start with `aether new simple tasks` or ask `aether_examples` for template `simple`. This is a public shared list with writable REST and RPC routes. Use explicit services for per-user authorization.
```aether
model Task { title: String done: Bool = false }
api Task { crud }
page Home {
  title "My tasks"
  input "New task" -> Task.create
  for task in Task.all {
    checkbox task.done
    text task.title
  }
}
```
Place model, api and page together. CRUD assigns id: String and creates TaskApi.list/by_id/create/update/remove and set_done for the flag. POST takes required fields. PUT replaces editable fields. PATCH /api/tasks/:id/done takes the desired Boolean. Page owns /, reads live data and supports one list. Optional input needs one required String. Optional checkbox needs a Bool. Use view for custom layouts.

## Internal tools with Smokestack
For an app where people sign in and manage records, declare the models and one `app` block instead of writing accounts, CRUD services, lists and forms by hand. Start with `aether new smokestack studio`.
```aether
enum Stage { Open, InProgress, Done }
model Client { id: String name: String @unique email: Option<String> = None }
@timestamps
model Job { id: String title: String @ref(Client) @index client: String stage: Stage = Stage.Open hours: Float where hours >= 0.0 = 0.0 due: String = "" }

app Studio {
  title "North Studio"
  lang "en"              // or "es"
  accent "#0F766E"
  link "Reports" -> "/reports"
  resource Job { columns client, stage, due }
  resource Client { write "admin" }
}
```
- It adds accounts (the first one is the administrator), sign-in, a team page, `JobApi.list/by_id/create/update/remove` at `/api/jobs`, lists with search, filter and pages, forms with validation, and a test that every operation needs a session. `resource` options: `title "Jobs"` (plural, sets the address), `one "Job"`, `named_by title`, `columns a, b`, `label due "Due date"` (field or enum value), `write "members"|"admin"`. Fields with a computed default (`now()`, `uid()`) or `@secret` with a default stay out of forms. `@ref(StackAccount, set_null)` points at a person.
- In your own services start with `let me = stack_member()?` or `stack_admin()?` (`uses [auth.user, db.read]`). Wrap your own pages in `StackShell(section: "/reports", title: "Reports") { ... }` (`uses [ui, net, storage.local]`). A `route` of yours replaces the page Smokestack would put there.
- `aether eject app.ae` prints the generated source. `--write` replaces the `app` block with it. Errors in the block are `E0054`.

## Declarations
- `import "./m.ae"` | `import "./dir"` (resolves `dir/index.ae`, `mod.ae`, or `lib.ae`) | `import "pkg"` | `import "pkg/sub"` | `import "pkg" as p` | `import { A, B as C } from "pkg"` — bare imports resolve via `aether.json` dependencies with compile-time capability sandboxing (`E0309` enforces package `permissions`).
- `enum E { Unit, Pay(Type) }` — use `.` (`E.Unit`, `E.values()`), NEVER `::`. Unit enums (no payload variants) also provide `E.parse(text: String) -> Option<E>`, `val.to_string() -> String`, and work directly as `@get`/`@delete` path or query parameters (`Option<E>` for optional query params).
- `model M { id: String; @ref(Parent, cascade) @index @unique f: Type [where expr] [= def] }` — `db.*` requires `id: String` (`E0116`); `@ref(Target[, restrict|cascade|set_null])` enforces SQLite & JSON FKs; `rec.with(f: v)` updates immutably.
- `impl M { fn make(...) -> M { ... } fn area(self) -> Float { ... } }` — attach static methods (`M.make(...)`) and instance methods (`value.area()`, with `self` as first parameter) to any declared `model` or `enum` (`E0150` unknown type, `E0151` duplicate/collision); supports chaining, named arguments, `uses [...]`, cross-file imports, and all targets including `--target c`.
- `trait Printable { fn label(self) -> String  fn badge(self) -> String { "[{self.label()}]" } }` and `impl Printable for User { fn label(self) -> String { self.name } }` — declare reusable behavioral contracts with required methods and optional default method bodies, and constrain generic functions with `<T: Printable>` or `<T: Printable + Billable>` (`E0152` unknown trait, `E0153` missing method, `E0154` signature mismatch, `E0155` unsatisfied bound/duplicate impl). Monomorphized statically at compile time with zero dispatch overhead across JS, WASM, Rust, Zig, and C11.
- Package registries: `aether pkg search [query] [--registry dir|url]`, `aether pkg info <pkg> [--registry dir|url]`, `aether pkg publish <dir> --registry ./registry` (generates `index.json`), `aether add <pkg> --registry https://... --version x.y.z` (writes `"pkg": {"registry": "https://...", "version": "x.y.z"}`; `aether install` restores it with its dependencies and refuses content that differs from the lockfile), and `aether pkg audit --locked`.
- `fn f(a: T) -> R [uses [...]] [requires expr] { ... }` | `extern fn f(...) -> R from "./mod.mjs" | "node:crypto" | "npm:pkg" | "@scope/pkg" uses [...]` (first-class Node/Bun built-ins and npm packages with ESM + CommonJS default fallback; `node:*` requires `server.*` effects)
- `service S { @get "/api/x/:id" @cache 30 @rate_limit 120 fn get_x(id: String) -> Result<X, String> ...; @post "/webhooks/hook" fn hook(body: String) ...; @every 60 fn tick() ...; @cron "0 9 * * *" fn daily() ... }` -> exposes typed RPC (`POST /_aether/rpc/S/m`), declarative HTTP REST/Webhook routes (`@get|@post|@put|@patch|@delete`), auto OpenAPI 3.1 (`/_aether/openapi.json` + `/_aether/docs`), a JSON body that fills the parameters by name (`{"title": "Tea"}` for `fn add(title: String)`; a lone `body: String` parameter receives the raw body), sliding-window `@rate_limit N` (429), DB-write-invalidated `@cache N` (X-Smoke-Cache), and background jobs (`@every`/`@cron`).
- HTTP filters, middleware & error handler (Server, Edge & native C11): `@before ["/api/*"] fn f() [-> Result<Bool, String>]`, `@after ["/api/*"] fn f([status: Int])`, `@middleware fn guard() [-> Result<Bool, String>]` attached with `@use(guard, mw.other)` on a `service` or individual method, and `@on_error fn fmt(status: Int, message: String [, path: String]) -> ErrorModel`. Return `err("401: msg")` (or any `4xx:`/`5xx:` prefix) to reject with that HTTP status — no manual `next()` chain.
- `view V(p: T) uses [ui, net] { state x: T = init; derived d = expr; on_mount {} on_live [M1, M2] {} on_channel "room" (msg: String) {} fn act() uses [net] { optimistic { ... } } render { ... Slot() ... } }` (`E0310` restricts `optimistic` to views; auto-rolls back state on `Err`).
- `route "/path/:id" -> V` (`E0132` param check) | `test "name" { assert cond }` (isolated `:memory:` SQLite, auth, env, fs & `net.mock`). Call a service method as `S.method(args)`, in tests too. A failed `assert a == b` reports both values.

- Literal route segments win over parameters. Avoid equivalent paths such as `/items/:id` and `/items/:slug`. `@get`/`@delete` query parameters accept scalars (`String`, `Id`, `Int`, `Float`, `Bool`), unit enums, or `Option<...>` of those; use `@post`/`@put`/`@patch` for models, lists, or payload enums.
- `test --json` puts output in each case's optional `logs`; `test --filter <pattern>` runs matching tests; `test --watch` re-runs tests on file save; `aether repl` starts an interactive session. `verify --json` checks, tests, then builds. Check the exit status and parse stdout once.

## Backend APIs
- `db` (`db.read`/`db.write`): `db.all("M")`, `db.find("M", id)->Option<M>`, `db.exists("M", id)->Bool`, `db.search("M", query [, limit, offset])->List<M>`, `db.children("Child", "fk", parent_id)->List<Child>`, `db.parent("Parent", fk_id)->Option<Parent>`, `db.where("M", f: v, f_gt|gte|lt|lte|ne|contains|in: ..., order_by: "col"|"-col", limit: Int, offset: Int)->List<M>`, `db.first(...)`, `db.count(...)`, `db.sql("M", query [, params])->List<M>` (read-only parameterized SQL, blocks mutations with `E0305`), `db.exec(query [, params])->Int` (`db.write`, heterogeneous `[arg1, arg2]` bind params, auto `? -> $N` on Postgres), `db.insert("M", r)->M` (strict), `db.upsert("M", r)->M`, `db.update("M", id, r)->M`, `db.patch("M", id, f: v, ...)->Option<M>`, `db.delete("M", id)->Bool`, `db.delete_where("M", f: v, ...)->Int`, `db.transaction(() => { ... ok(v) })`; optional zero-dep Turso/LibSQL HTTP cloud sync via `AETHER_DB_URL` + `AETHER_DB_TOKEN`.
- `auth`: `auth.issue_token(id, role)`, `auth.verify_token(tok)`, `auth.hash_password(pwd)`, `auth.verify_password(pwd, hash)`, `auth.hmac_sha256(secret, payload)`, `auth.timing_safe_eq(a, b)` (`uses [secrets]`); `auth.user`, `auth.admin`; `auth.act_as(id, role)` (test-only).
- REST unwraps outer `Option` (404 for None) and `Result`, and serializes nested `Option<T>` fields as plain JSON values or `null` (matching OpenAPI 3.1). Model constraints apply to copies and writes (400), duplicate unique values return 409. Edge development sessions live for up to 24h on a single isolate and require a fresh sign-in after restarts.
- `http` (server-only, no `uses` required): `http.header(name)->Option<String>`, `http.cookie(name)->Option<String>`, `http.method()`, `http.path()`, `http.ip()`, `http.ctx(key)->Option<String>`, `http.set_ctx(key, val)`, `http.set_response_header(name, val)`, `http.set_cookie(name, val [, opts])`; `http.mock_header(k, v)` / `http.mock_clear()` (test-only; `http.set_header`/`http.clear` also work in tests).
- `queue` (`db.read`/`db.write`) & `@worker "topic" @retries 3`: `queue.enqueue(topic, payload)->String`, `queue.pending(topic)->Int`, `queue.dead_letters(topic)->Int`, `queue.drain()->Int`, `queue.retry(jobId)->Bool`. Reads need db.read. Other operations need db.write. Use one worker per topic taking zero arguments or one String. @retries sets the total attempt limit (default 3). E0143 invalid topic/signature, E0144 duplicate topic.
- Enqueue a record ID in the same db.transaction as the record. On a file-backed server, SQLite keeps pending jobs, dead letters and completed counts across restarts. Delivery may repeat. Make effects idempotent. After exhaustion, retry a dead job once per replay by its job ID. GET /_aether/queues reports counts, storage and topics. JSON, :memory: and edge queues are volatile. In tests and edge call queue.drain() explicitly outside transactions.
- `email` (`uses [net]`): `email.send(to:, subject:, body:, html?:, from?:)->Result<String,String>` (Resend/SendGrid/Postmark/dev mailbox `GET /_aether/mailbox`), `email.sent()`/`last_to()`/`last_subject()` (test-only).
- `crypto`: `crypto.sha256(s)`, `crypto.base64_encode(s)`, `crypto.base64_decode(s)->Result`, `crypto.uuid()` (pure universal); `crypto.encrypt(s)`/`decrypt(s)->Result` (AES-256-GCM, `uses [secrets]`).
- `fs` (`fs.read`/`fs.write`, sandboxed): `fs.read_text(p)->Result<String,String>`, `fs.write_text(p, s)->Result<Bool,String>`, `fs.exists(p)->Bool`, `fs.delete(p)->Result<Bool,String>`.
- `env` (`env`): `env.get(k)->Option<String>`, `env.require(k)->Result<String,String>`, `env.set(k, v)` (test-only).
- `net` (`net`): `net.get(url [, headers, auth, timeout_ms])`, `net.post(url, body [, headers, auth, timeout_ms])`, `net.mock(pat, status, body)` (test-only).
- `json`: `json.encode(x)`, `json.decode("M", text)->Result<M, String>`.
- `realtime` (`uses [net]`, Server/Web/Mobile): `realtime.publish(channel, payload)->Bool`, `realtime.presence(channel)->Int`; WebSocket endpoint `GET /_aether/ws?channel=<name>` + `on_channel "room" (msg: String) {}`.
- `ai` (`uses [ai]`, Server/Edge): `ai.complete(prompt [, system, model, temperature, max_tokens])->Result<String,String>`, `ai.stream(prompt [, channel, on_token, system, model])->Result<String,String>` (live SSE/WS token streaming), `ai.extract("Model", prompt [, system, model, temperature])->Result<Model,String>` (input JSON Schema via `aether_schema`, runtime `where` validation), `ai.embed(text [, model])->Result<List<Float>,String>`, `ai.cosine(a, b)->Float` (pure universal), `ai.mock(pattern, response)` (test-only).
- Media & Observability: `POST /_aether/upload` (raw/JSON/multipart) + `GET /_aether/files/:key` (immutable ETag); automatic `X-Request-Id`, `Server-Timing: app;dur=...`, and `GET /_aether/metrics` (Prometheus text or `?format=json`).
- Pure universal built-ins (no `uses`): `len`, `uid()`, `now()`, `print`, `floor`, `ceil`, `round`, `min`, `max`, `abs`, `crypto.uuid()`, `crypto.sha256`, `crypto.base64_encode/decode`, `ai.cosine`. Effectful universal namespaces: `time.wait(ms)`/`time.now()`/`time.iso()` (`uses [time]`), `rand.int(a, b)`/`rand.float()`/`rand.bool()`/`rand.uuid()`/`rand.pick(xs)` (`uses [rand]`), `log.info/warn/error` (`uses [log]`).

## UI Primitives & Tokens
Complete `view` + `render` pattern (methods declare their own `uses [...]`; `state` updates directly; `for`/`if`/`else` work inside `render`; `Heading`/`Subheading`/`Text` accept positional text, while `Badge`/`Banner` take `text:`):
```aether
view Board uses [ui, net] {
  state items: List<Item> = []
  state filter: String = "All"
  state title: String = ""
  state error: String = ""
  derived count = items.len()

  fn reload() uses [net] { items = Items.list(filter) }
  fn add() uses [net] {
    match Items.create(title) {
      Ok(_) => { title = "" error = "" reload() }
      Err(msg) => { error = msg }
    }
  }
  on_mount { reload() }
  on_live [Item] { reload() }

  render {
    Page(title: "Board", lang: "en", theme: "focus") {
      Column(gap: 16, width: "md") {
        Heading("Board ({count})")
        if error != "" { Banner(text: error, tone: "error") }
        Row(gap: 8, align: "end") {
          Input(value: bind title, label: "Title", placeholder: "New item", grow: true, on_submit: add)
          Select(value: bind filter, label: "Filter", options: ["All", "Open", "Done"], on_change: (_) => reload())
          Button(label: "Add", variant: "primary", on_click: add)
        }
        for item in items {
          Card(key: item.id, padding: 12) {
            Row(justify: "between", align: "center") {
              Text(item.name)
              Badge(text: "Active", tone: "success")
            }
          }
        }
      }
    }
  }
}
route "/" -> Board
```
- Shared themes use `theme Aurora { primary: "#55368A" background: "#F8F6FC" font: "serif" spacing: 18 radius: 16 motion: "rise" duration: 520 }`. Apply with `Page(theme: "Aurora")` or `page Home(theme: "Aurora")`. Other optional fields are `on_primary`, `text`, `muted`, `surface`, `border`, `font_size` and `title_size`. Colors are #RRGGBB. Wrap the elements to animate in `Motion()`. Explicit component options win. See `context --json` for theme names.
- For web and desktop use a local bare CSS import, e.g. `import "./theme.css"`, and `Heading("Hello", class: "hero")`. Built-in elements except Slot accept `class: String`, including conditional strings. Compact lists accept `page Home(class: "tasks") { ... }`. CSS is global in first-import order after the base styles. Use local UTF-8 files under the entry directory. No CSS preprocessing or asset copying. Native mobile uses themes and component props.
- Layout (`width: "auto|full|sm|md|lg"`, `grow: Bool`, `radius: "none|sm|md|lg|full"`, `tone: "default|muted|accent|success|warning|danger"`, `hide_on: "mobile|desktop"`): `Page(title, lang?: "en", theme: "focus|store|dark|docs|ocean", width?: "full|wide|lg|md|sm")`, `Column`, `Row(align: "start|center|end|stretch|baseline", justify: "start|center|end|between|around|evenly", compact: "wrap|stack|keep")`, `Grid`, `Split`, `Card(variant: "default|elevated|list|item|product|sidebar")`, `Divider`, `Slot`
- Display (20): `CodeBlock(code, lang?, title?, copyable?)`, `Chart(kind: "bar|line|area", title?, labels, values, tone?)`, `Accordion(title, open?) { ... }`, `Link(to, label, variant: "default|muted|button", current?: Bool)`, `Spinner(label, size: "sm|md|lg")`, `Avatar(name, src?, size: "sm|md|lg", tone?)`, `Table(columns: List<String>, rows: List<List<String>>, empty_text?)`, `Image`, `Price(cents, size: "sm|md|lg")`, `SpecRow`, `Heading(text, level?: 1-6, control_id?)` (`Link(to: "#id", ...)` jumps to a heading with that `control_id`), `Subheading`, `Text`, `Badge(text, tone: "neutral|info|accent|success|warning|danger")`, `Stat(label, value, tone: "neutral|info|accent|success|warning|danger")`, `ProgressBar`, `Banner(text, tone: "info|success|warning|error|danger")`, `EmptyState`, `Splash`, `Modal`
- Controls (7): `Input(value: bind s, kind: "text|password|email|number|search|tel|url|date", placeholder, label, autocomplete?, on_change?: (text) => ..., on_submit)`, `Textarea`, `Select(value: bind s, options: List<String>, labels?: List<String>, label?, on_change?: (v) => ...)`, `Button(label, variant: "primary|secondary|ghost|danger|nav", size: "sm|md|lg", accessibility_label?, on_click, on_long_press?)`, `Checkbox(checked: bind b, label, on_change?: (b) => ...)`, `Tabs(items: List<String>, active: String, on_change: (tab) => ...)`, `FileUpload(label?, accept?, on_upload: (url) => ..., on_error: (message) => ...)`
- Animated drawing: `aether new animation orbit` then `aether verify`. Inside `Canvas(width: 960, height: 540, fps: 30, duration: 8000) { Circle(x: 60 + 840 * progress, y: 270, radius: 40) }` each frame binds `progress` (0..1), `seconds` (Float) and `frame_ms` (Int). Use Rect, Circle, Line, Shape, Shader(kind: "aurora"|"plasma"|"ocean") and Particles(kind: "snow"|"rain"|"stars"|"sparks"). Put buttons outside Canvas. Set `paused` or seek with `time` in ms.
- Inside Canvas, `Shader(field: 0.5 + 0.5 * math.sin(6 * u + seconds), color: "#161642", accent: "#59F6CE")` mixes two colors. Normalized pixel coordinates u and v start at the top left. Supports numeric variables, + - * /, abs, min, max, math.pi(), math.sin, math.cos, math.sqrt, math.lerp and math.atan2. Preset props kind, speed and intensity cannot be combined with field.
- `aether video app.ae --out clip.mp4` runs trusted local code with one unconditional Canvas or Landscape in the root view. Renders initial state without controls. Optional `--audio track.mp3` uses a local audio track, trimmed or padded with silence to match the drawing and encoded as AAC. Silent by default. Requires Node, FFmpeg with libx264, and `npm install --prefix target/render --no-save @napi-rs/canvas@0.1.100`. Never overwrites existing files.
- Animation and drawing (11). Wrap UI in `Motion(effect: "rise", duration: 520, delay: 0, paused: false) { ... }`. Entries are `fade`, `rise`, `slide`, `pop`, `flip`, `bounce` and `spring`. Cycles are `float`, `drift`, `sway`, `spin`, `breathe` and `twinkle`. Use milliseconds and change `key` to replay. `amount` controls distance, angle or scale percentage. System reduced motion takes priority.
- `Landscape(sky: "aurora", terrain: "fjord", wind: 42, paused: false, alt: "Northern lights")` is an animated 16:9 scene. Pick sky aurora/night/dawn, terrain fjord/islands/open, wind and intensity 0..100, speed 0..300 percent, seed 0..65535, village Bool. Optional time 0..20000 pins a frame in ms. Omit time for playback. Web and macOS use Canvas, Expo uses a local WebView. No child nodes.
- `Solid(kind: "crystal", speed: 18, particles: 72, paused: false, alt: "Crystal")` projects a draggable 3D solid with inertia. Choose `crystal`, `cube`, `diamond` or `torus`. Speed is -180 to 180 degrees per second. Particles range from 0 to 160. Use `Motion(effect: "flip", key: screen)` for keyed screen transitions.
- `Scene(width: 100, height: 100, alt: "Triangle") { Shape(path: "M50 5L95 95H5Z", fill: "#65F6D2") }`. Layers paint in order. Group paths in a Motion inside a Scene to animate them together. Shape accepts a vertical gradient via `end`, `stroke`, `weight` and `opacity` from 0 to 100. Use #RRGGBB or none for colors.
- Client helpers: `ui.navigate`, `ui.back`, `ui.copy`, `ui.set_token`, `ui.clear_token`, `ui.get_token`, `ui.toast`, `ui.focus`, `ui.celebrate`, `ui.pulse`, `ui.burst`, `storage.get/set/remove`, `device.haptics.impact`, `device.camera.capture`, `device.gps.current`, `device.biometrics.authenticate`, `device.push.request_permission`.

FileUpload picks one document and posts multipart data to `/_aether/upload`. The callback receives a relative server path like `/_aether/files/...`. Both handlers take String. Cancellation calls neither handler. The sample endpoint is public. Use test files up to 5 MiB.

## CLI & MCP
Prefer relative imports such as `import "./src/models"`. Import resolution tries the source file’s own extension first.
From the project root, use `aether help --json` for commands, options and examples. Inspect allowed UI properties with `aether help ui Button --json`. Project commands take an optional `[file.ae]`. Explicit files override `aether.json` and the local `app.ae` fallback. Use `aether help build --es` for Spanish help.
- Create and run with `aether new hello`, `cd hello`, `aether dev` for apps, `aether run` for console projects. One name creates a fullstack app. Choose a template with `aether new api catalog` or `aether new catalog --template api`.
- Templates: fullstack (notes), smokestack (internal tool with accounts), simple (shared list), endpoint (GET /hello and a test), api (REST + SQLite), web (static), mobile (Expo), edge (Fetch handler), worker (local SQLite queue), minimal (one UI file), animation (Canvas to HTML), console (terminal), routines (bounded tasks, try `aether new routines demo`), package (library). Use `aether new --list --json` for examples and `aether new web demo --dry-run --json` to preview files.
- `aether build` uses the optional app manifest `target` (fallback all = server, web and mobile). An explicit file skips manifest defaults. Use `--target` to override the destination. For libraries run `aether pkg pack`.
- Export a single local UI page to a portable `dist/html/index.html` with `aether build --target html --minify`. Scripts and CSS are embedded. Use only local drawing or data URLs for images.
- For one local macOS page use `aether build --target desktop` then `bash dist/desktop/build.sh` (Swift 6). Add `desktop.menubar` to the root view for a menu bar popover. Storage, time and local client.* JS externs are supported. Services, npm and additional routes require another target.
- Declare native permissions on the root view and the calling action. `clipboard.read_text()` and `clipboard.next_text()` require `clipboard.read` and return `Result<String, String>`. The latter waits for one new copy for up to 60 seconds. `clipboard.write_text(text)` requires `clipboard.write` and returns `Result<Bool, String>`. Handle results in actions, never during render.
- Offline library registry: `aether pkg publish utils --registry registry` and `aether add utils --registry registry --version 0.1.0`. Dependencies must come from the same registry and are pinned by version and integrity. Verify the entire graph with `aether pkg audit --locked` before building.
- For Expo, build, then run `npm install`, `npm run typecheck` and `npm start` in `dist/mobile`. Use Expo Go for SDK 52. Set `EXPO_PUBLIC_SMOKE_API_URL` before starting Expo for a physical device or a custom server port. Never put secrets in public variables.
- Every check is always on: numeric narrowing (an `Int` never takes a `Float`), list and map literals of one type, and callback parameter types. Division of two numbers yields Float. Use floor, ceil or round to choose an Int deliberately. `--strict` (MCP `strict: true`) is still accepted and changes nothing.
- Modular references: `aether spec --core` (language only), `--fullstack` (rules + services + DB + UI views without animation/video/CLI), `--service` (rules + services + backend APIs), or `--ui` (views + UI primitives + themes + animation). MCP `aether_spec` accepts `section: "core"|"fullstack"|"service"|"ui"|"full"` (or `core: true`). Inspect exact prop types & allowed tokens with `aether help ui Button --json` or MCP `aether_ui`.
- Inspect with `aether context [--json]`, `outline --json` and `check --json`. Review diagnostics before `fix --json` or `fmt --write`, which edit files. Verify with `test --json` and `build --target all|web|server|mobile|edge|console|desktop [--minify]`.
- Use `aether schema --model Note` (MCP `aether_schema`), `openapi`, `migrate [--from old.ae] [--dialect sqlite|postgres|mysql|mariadb|mongo] [--out path] [--json]` or `aether sdk --lang ts|python`.
- Extend a project with `aether generate crud Product --dry-run` (also model, service, view). Run again without --dry-run to add a new file and its import. Check, test, then build with `aether verify --minify`.
- For MCP clients start `aether mcp` in a workspace. Use aether_examples, aether_ui, aether_plan, aether_new, aether_generate and aether_verify. Pass es: true to aether_examples, aether_plan and aether_new for Spanish guides and localized mobile and fullstack screens. Pass dir for an existing project, file for single-file tools. Review suggested fixes before calling aether_fix.
- Packages support `add <pkg> --path dir` or `--git url`, `install` and `pkg audit|pack`. Use `aether pkg audit --locked --json` or `aether_pkg_audit` with `locked: true` to check installed direct dependencies against aether.lock without rewriting it. Other tools include `doctor`, `bench`, `deploy` (local files), `lsp` and `mcp` (23 tools). Preview package contents without writing with `aether pkg pack --dry-run --json` or `aether_pkg_preview`.
"##;

/// The language alone: syntax, rules, lambdas and concurrency, without the UI, backend
/// and tooling catalogues. For a first read or a small context window.
pub fn core() -> String {
    let language = AETHER_AGENT_SPEC
        .split("\n## Shared list in one file")
        .next()
        .unwrap_or(AETHER_AGENT_SPEC);
    // The second paragraph lists every build target, which the full reference covers.
    let mut parts = language.splitn(3, "\n\n");
    let (title, rest) = (parts.next().unwrap_or(""), parts.nth(1).unwrap_or(""));
    format!(
        "{title}\n\nThe language only. For UI components, backend APIs, the CLI and MCP tools read the full reference with `aether spec`.\n\n{rest}\n"
    )
}

fn spec_title() -> &'static str {
    AETHER_AGENT_SPEC
        .lines()
        .next()
        .unwrap_or("# Aether (.ae) — AI-Agent Quick Reference")
}

fn spec_section(heading: &str) -> &'static str {
    let marker = format!("\n## {heading}\n");
    let Some(start) = AETHER_AGENT_SPEC.find(&marker) else {
        return "";
    };
    let slice = &AETHER_AGENT_SPEC[start + 1..];
    match slice[3..].find("\n## ") {
        Some(end) => &slice[..end + 3],
        None => slice,
    }
}

/// Backend/API slice: core rules, declarations, and backend APIs (without UI, animation, or CLI).
pub fn service() -> String {
    format!(
        "{}\n\nBackend & service reference (core rules + declarations + backend APIs). Use `aether spec` for UI, animation and CLI.\n\n{}\n\n{}\n\n{}\n",
        spec_title(),
        spec_section("Core Rules"),
        spec_section("Declarations"),
        spec_section("Backend APIs"),
    )
}

/// UI slice: reactive views, themes, CSS, layout/display/control primitives, and animation/3D.
pub fn ui() -> String {
    format!(
        "{}\n\nUI & view reference (reactive views, primitives, tokens, themes and animation). Use `aether spec --core` for language syntax.\n\n{}\n",
        spec_title(),
        spec_section("UI Primitives & Tokens"),
    )
}

/// Full-stack slice: core rules, declarations, backend APIs, and core UI views/layout/controls
/// (omitting Canvas/Shaders/MP4/3D/Landscape and CLI/MCP catalogues for smaller agent prompts).
pub fn fullstack() -> String {
    let ui_all = spec_section("UI Primitives & Tokens");
    let ui_core = ui_all
        .split("\n- Animated drawing:")
        .next()
        .unwrap_or(ui_all);
    format!(
        "{}\n\nFull-stack reference (core rules + Smokestack + services + backend APIs + reactive views & UI controls). Use `aether spec --ui` for animation/3D or `aether spec` for the full reference.\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n",
        spec_title(),
        spec_section("Core Rules"),
        spec_section("Internal tools with Smokestack"),
        spec_section("Declarations"),
        spec_section("Backend APIs"),
        ui_core,
    )
}
