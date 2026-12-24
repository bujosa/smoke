use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use aether::analyze;
use aether::codegen::c_backend::emit_c;
use aether::codegen::mobile::emit_mobile;
use aether::codegen::test_runner::emit_test_harness;
use aether::codegen::web::emit_web;
use aether::openapi::build_openapi_compact_json;

fn run_node_tests(src: &str) {
    let out = analyze("test.smoke", src);
    assert!(
        !out.has_errors(),
        "Expected 0 errors, got: {:#?}",
        out.diagnostics
    );
    let js = emit_test_harness(&out.program);
    let dir = std::env::temp_dir().join(format!(
        "smoke_v190_node_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("runner.mjs");
    std::fs::write(&script, js).unwrap();
    let res = Command::new("node")
        .arg(&script)
        .current_dir(&dir)
        .output()
        .expect("node must be installed");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        res.status.success(),
        "node test runner failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

#[test]
fn v190_type_aliases_default_params_stdlib_and_mocks_in_node() {
    let src = r#"
type UserId = String
type ApiResult<T> = Result<T, String>
type MetaMap = Map<String, List<Option<Int>>>

model Page<T> {
  items: List<T>
  total: Int
}

type UserPage = Page<User>

model User {
  id: UserId
  name: String
}

enum ApiEvent {
  Created(User)
  Batch(List<Int>)
  Ping
}

impl User {
  fn greet(self, prefix: String = "Hello", punct: String = "!") -> String {
    "{prefix}, {self.name}{punct}"
  }
}

fn format_line(label: String, width: Int = 6, fill: String = "0") -> String {
  let clean = label.replace_all("-", "_")
  clean.pad_start(width, fill)
}

@middleware
fn read_tenant() -> Result<Bool, String> uses [net] {
  let t = http.header("x-tenant").unwrap_or("none")
  http.set_ctx("tenant", t)
  ok(true)
}

@prefix "/api/v1/items"
@use(read_tenant)
service ItemsApi {
  @get "/"
  fn list(limit: Int = 20, offset: Int = 0) -> String uses [net] {
    let t = http.ctx("tenant").unwrap_or("public")
    "{t}:{limit}:{offset}"
  }

  @get "/:id"
  fn by_id(id: UserId) -> ApiResult<User> {
    ok(User(id: id, name: "Ada"))
  }
}

fn describe_event(ev: ApiEvent) -> String {
  match ev {
    ApiEvent.Created(u) => "user:{u.name}",
    ApiEvent.Batch(xs) => "batch:{xs.len()}",
    ApiEvent.Ping => "ping",
  }
}

test "v1.9 type aliases, default params, snake_case stdlib, append, and http.mock_header" {
  // Type aliases & generic model nesting
  let u = User(id: "u1", name: "Ada")
  let page: UserPage = Page(items: [u], total: 1)
  assert(page.total == 1 && page.items[0].id == "u1")

  let mut nested: MetaMap = { "scores": [some(10), none] }
  assert(nested["scores"].len() == 2)

  // Payload enums
  assert(describe_event(ApiEvent.Created(u)) == "user:Ada")
  assert(describe_event(ApiEvent.Batch([1, 2, 3])) == "batch:3")
  assert(describe_event(ApiEvent.Ping) == "ping")

  // Default params: positional, partial, and named skip
  assert(u.greet() == "Hello, Ada!")
  assert(u.greet("Hi") == "Hi, Ada!")
  assert(u.greet(punct: "?") == "Hello, Ada?")
  assert(format_line("a-b") == "000a_b")
  assert(format_line("a-b", fill: ".") == "...a_b")

  // snake_case stdlib + immutable append
  let s = "hello-world-smoke"
  assert(s.replace_all("-", " ") == "hello world smoke")
  assert(s.index_of("world") == 6)
  assert(s.char_at(0) == "h")
  assert("42".pad_start(5, "0") == "00042")
  assert("42".pad_end(5, "_") == "42___")
  assert((3.14159).to_fixed(2) == "3.14")

  let nums = [10, 20, 30]
  let extended = nums.appended(40)
  assert(nums.len() == 3)
  assert(extended.len() == 4 && extended[3] == 40)
  assert(extended.find_index((n) => n == 30) == 2)
  assert(extended.index_of(20) == 1)

  let mut sum = 0
  extended.for_each((n) => { sum += n })
  assert(sum == 100)

  // HTTP mock_header / mock_clear
  http.mock_header("X-Tenant", "acme")
  let _ = read_tenant()
  assert(ItemsApi.list() == "acme:20:0")
  assert(ItemsApi.list(5) == "acme:5:0")
  assert(ItemsApi.list(offset: 10) == "acme:20:10")
  http.mock_clear()
  let _ = read_tenant()
  assert(ItemsApi.list() == "none:20:0")
}
"#;
    run_node_tests(src);

    // Also verify OpenAPI reflects @prefix AND optional default params!
    let out = analyze("test.smoke", src);
    let openapi = build_openapi_compact_json(&out.program);
    assert!(
        openapi.contains("\"/api/v1/items\"") && openapi.contains("\"/api/v1/items/{id}\""),
        "OpenAPI should contain @prefix-joined routes, got: {openapi}"
    );
    assert!(
        openapi.contains("\"name\":\"limit\",\"in\":\"query\",\"required\":false"),
        "OpenAPI should mark defaulted query param as required:false, got: {openapi}"
    );
}

#[test]
fn v190_readonly_db_sql_projection_without_id_in_node() {
    let src = r#"
model Order {
  id: String
  region: String
  amount: Int
}

model RegionSummary {
  region: String
  order_count: Int
  total_amount: Int
}

service Analytics {
  @post "/api/orders"
  fn seed() -> Int uses [db.write] {
    db.insert("Order", Order(id: "o1", region: "us", amount: 100))
    db.insert("Order", Order(id: "o2", region: "us", amount: 250))
    db.insert("Order", Order(id: "o3", region: "eu", amount: 400))
    3
  }

  @get "/api/analytics/regions"
  fn by_region() -> List<RegionSummary> uses [db.read] {
    db.sql(
      "RegionSummary",
      "SELECT region, COUNT(*) AS order_count, SUM(amount) AS total_amount FROM \"Order\" GROUP BY region ORDER BY region ASC",
      []
    )
  }
}

test "db.sql hydrates read-only projection model without id field" {
  db.reset()
  assert(Analytics.seed() == 3)
  let rows = Analytics.by_region()
  assert(rows.len() == 2)
  assert(rows[0].region == "eu" && rows[0].order_count == 1 && rows[0].total_amount == 400)
  assert(rows[1].region == "us" && rows[1].order_count == 2 && rows[1].total_amount == 350)
}
"#;
    run_node_tests(src);
}

#[test]
fn v190_ui_column_align_justify_and_bind_parens() {
    let src = r#"
view SearchCard uses [ui] {
  state query: String = ""
  state note: String = ""

  render {
    Page(title: "Clean UI") {
      Column(gap: 12, align: "center", justify: "between") {
        Input(value: bind(query), placeholder: "Parenthesized bind")
        Input(value: bind note, placeholder: "Space bind")
      }
    }
  }
}

route "/" -> SearchCard
"#;
    let out = analyze("ui_clean.smoke", src);
    assert!(
        !out.has_errors(),
        "Expected 0 errors for Column(align, justify) and bind(query), got: {:#?}",
        out.diagnostics
    );
    let web = emit_web(&out.program);
    assert!(web.js.contains("align-items:"));
    assert!(web.js.contains("justify-content:"));
    assert!(web.js.contains("state.query"));
    assert!(web.js.contains("state.note"));

    let mobile = emit_mobile(&out.program);
    assert!(mobile.contains("alignItems:"));
    assert!(mobile.contains("justifyContent:"));
}

#[test]
fn v190_diagnostics_for_type_alias_cycles_default_order_and_http_hint() {
    let cyclic = r#"
type A = B
type B = A
fn f(x: A) -> Int { 1 }
"#;
    let out = analyze("cyclic.smoke", cyclic);
    assert!(
        out.diagnostics.iter().any(|d| d.code == "E0156"),
        "Expected E0156 for cyclic type alias, got: {:#?}",
        out.diagnostics
    );

    let bad_arity = r#"
type Boxed<T> = Option<T>
fn f(x: Boxed<Int, String>) -> Int { 1 }
"#;
    let out2 = analyze("arity.smoke", bad_arity);
    assert!(
        out2.diagnostics.iter().any(|d| d.code == "E0157"),
        "Expected E0157 for wrong type alias arity, got: {:#?}",
        out2.diagnostics
    );

    let bad_default_order = r#"
fn f(a: Int = 1, b: Int) -> Int { a + b }
"#;
    let out3 = analyze("order.smoke", bad_default_order);
    assert!(
        out3.diagnostics.iter().any(|d| d.code == "E0023"),
        "Expected E0023 when required param follows defaulted param, got: {:#?}",
        out3.diagnostics
    );

    let http_footgun = r#"
@before "/api/*"
fn hdr() -> Result<Bool, String> uses [net] {
  http.set_header("X-Test", "1")
  ok(true)
}
"#;
    let out4 = analyze("http_hint.smoke", http_footgun);
    let e = out4
        .diagnostics
        .iter()
        .find(|d| d.code == "E0114")
        .expect("Expected E0114 for http.set_header outside test");
    assert!(
        e.hint
            .as_deref()
            .unwrap_or("")
            .contains("set_response_header"),
        "E0114 hint should point to set_response_header, got: {:?}",
        e.hint
    );

    // Backwards compatibility check: legacy .oki and .ae file names still analyze cleanly
    let oki = analyze("legacy.oki", "fn add(a: Int, b: Int = 1) -> Int { a + b }");
    assert!(!oki.has_errors());
    let ae = analyze(
        "legacy.ae",
        "type IdStr = String\nfn id(x: IdStr) -> IdStr { x }",
    );
    assert!(!ae.has_errors());
}

#[cfg(unix)]
#[test]
fn v190_c11_native_prefix_defaults_readonly_db_sql_and_stdlib() {
    let src = r#"
type TenantId = String
type ApiResult<T> = Result<T, String>

model Task {
  id: String
  tenant_id: TenantId
  title: String
}

model TenantCount {
  tenant_id: TenantId
  total: Int
}

@prefix "/api/v1/tasks"
service TasksApi {
  @post "/"
  fn create(tenant_id: TenantId, title: String = "Untitled") -> ApiResult<Task> uses [db.write] {
    let clean = title.replace_all("-", " ").trim()
    let t = Task(id: uid(), tenant_id: tenant_id, title: clean)
    db.insert("Task", t)
    ok(t)
  }

  @get "/"
  fn summary(prefix: String = "TAG", digits: Int = 2) -> String uses [db.read] {
    let rows = db.sql(
      "TenantCount",
      "SELECT tenant_id, COUNT(*) AS total FROM \"Task\" GROUP BY tenant_id ORDER BY tenant_id ASC",
      []
    )
    let base = [10, 20]
    let next = base.appended(30)
    let price = (12.5).to_fixed(digits)
    let code = "7".pad_start(3, "0")
    if rows.len() > 0 {
      "{prefix}:{rows[0].tenant_id}={rows[0].total}:{next.len()}:{price}:{code}"
    } else {
      "{prefix}:empty:{next.len()}:{price}:{code}"
    }
  }
}
"#;
    let out = analyze("v190_c11.smoke", src);
    assert!(
        !out.has_errors(),
        "Expected 0 errors, got: {:#?}",
        out.diagnostics
    );
    let c_code = emit_c(&out.program).expect("C11 codegen must succeed");

    let dir = std::env::temp_dir().join(format!(
        "smoke_v190_c11_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let c_path = dir.join("app.c");
    let bin_path = dir.join("app_bin");
    std::fs::write(&c_path, &c_code).unwrap();

    let cc = Command::new("cc")
        .args([
            "-O2",
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-o",
            bin_path.to_str().unwrap(),
            c_path.to_str().unwrap(),
            "-lpthread",
            "-ldl",
            "-lm",
        ])
        .output()
        .expect("cc must be available");
    assert!(
        cc.status.success(),
        "C11 compile failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let db_file = dir.join("v190.db");
    let mut child = Command::new(&bin_path)
        .current_dir(&dir)
        .env("PORT", port.to_string())
        .env("AETHER_DB", db_file.to_str().unwrap())
        .env("SMOKE_DB", db_file.to_str().unwrap())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn C11 binary");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    let http_req = |raw: &str| -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect to C11 server");
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        buf
    };

    // 1. POST /api/v1/tasks omitting `title` -> uses default "Untitled"
    let body1 = r#"{"tenant_id":"acme"}"#;
    let r1 = http_req(&format!(
        "POST /api/v1/tasks HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body1.len(),
        body1
    ));
    assert!(r1.contains("200 OK"), "POST 1 failed: {r1}");
    assert!(
        r1.contains("\"title\":\"Untitled\""),
        "Default title missing: {r1}"
    );

    // 2. POST /api/v1/tasks supplying `title` -> tests replace_all
    let body2 = r#"{"tenant_id":"acme","title":"ship-v19"}"#;
    let r2 = http_req(&format!(
        "POST /api/v1/tasks HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body2.len(),
        body2
    ));
    assert!(
        r2.contains("200 OK") && r2.contains("\"title\":\"ship v19\""),
        "POST 2 failed: {r2}"
    );

    // 3. GET /api/v1/tasks omitting query params -> defaults prefix="TAG", digits=2 + read-only TenantCount db.sql
    let r3 = http_req("GET /api/v1/tasks HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(
        r3.contains("200 OK") && r3.contains("TAG:acme=2:3:12.50:007"),
        "GET default params / db.sql projection failed: {r3}"
    );

    // 4. GET /api/v1/tasks?prefix=PRO&digits=1 -> overrides defaults!
    let r4 = http_req(
        "GET /api/v1/tasks?prefix=PRO&digits=1 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        r4.contains("200 OK") && r4.contains("PRO:acme=2:3:12.5:007"),
        "GET override params failed: {r4}"
    );

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v190_generic_enums_in_node_and_diagnostics() {
    let src = r#"
enum Remote<T> {
  Loading
  Ready(T)
  Failed(String)
}

enum Either<L, R> {
  Left(L)
  Right(R)
}

model Profile {
  name: String
  score: Int
}

type ProfileState = Remote<Profile>

fn describe_state(s: ProfileState) -> String {
  match s {
    Remote.Loading => "loading",
    Remote.Ready(p) => "ready:{p.name}:{p.score}",
    Remote.Failed(msg) => "failed:{msg}",
  }
}

fn pick_state(ready: Bool) -> Remote<Int> {
  if ready {
    Remote.Ready(99)
  } else {
    Remote.Loading
  }
}

fn unwrap_either(e: Either<String, Int>) -> String {
  match e {
    Either.Left(l) => "L:{l}",
    Either.Right(r) => "R:{r}",
  }
}

service StateApi {
  @get "/api/profile"
  fn load() -> ProfileState {
    Remote.Ready(Profile(name: "Ada", score: 100))
  }
}

test "generic enums work with type aliases, if-joins, and exhaustive match" {
  let s1: ProfileState = Remote.Loading
  let s2: ProfileState = Remote.Ready(Profile(name: "Ada", score: 100))
  let s3: ProfileState = Remote.Failed("timeout")
  assert(describe_state(s1) == "loading")
  assert(describe_state(s2) == "ready:Ada:100")
  assert(describe_state(s3) == "failed:timeout")

  let r1 = pick_state(true)
  let r2 = pick_state(false)
  let v1 = match r1 {
    Remote.Ready(n) => n,
    Remote.Loading => 0,
    Remote.Failed(_) => -1,
  }
  let v2 = match r2 {
    Remote.Ready(n) => n,
    Remote.Loading => 0,
    Remote.Failed(_) => -1,
  }
  assert(v1 == 99 && v2 == 0)

  let e1: Either<String, Int> = Either.Left("oops")
  let e2: Either<String, Int> = Either.Right(42)
  assert(unwrap_either(e1) == "L:oops")
  assert(unwrap_either(e2) == "R:42")
}
"#;
    run_node_tests(src);

    // Verify OpenAPI specializes generic enums cleanly!
    let out = analyze("gen_enum.smoke", src);
    let oa = build_openapi_compact_json(&out.program);
    assert!(
        oa.contains("Remote.1.Profile"),
        "OpenAPI should include specialized Remote<Profile>, got: {oa}"
    );

    // Verify diagnostics: wrong type arg arity (E0101), non-exhaustive match (E0120), type mismatch (E0111)
    let bad_arity = analyze(
        "bad_enum_arity.smoke",
        "enum Boxed<T> { One(T) }\nfn f(x: Boxed<Int, String>) -> Int { 1 }",
    );
    assert!(
        bad_arity.diagnostics.iter().any(|d| d.code == "E0101"),
        "Expected E0101 for wrong generic enum arity, got: {:#?}",
        bad_arity.diagnostics
    );

    let non_exhaustive = analyze(
        "bad_enum_match.smoke",
        "enum Remote<T> { Loading, Ready(T) }\nfn f(r: Remote<Int>) -> Int { match r { Remote.Ready(n) => n } }",
    );
    assert!(
        non_exhaustive.diagnostics.iter().any(|d| d.code == "E0120"),
        "Expected E0120 for non-exhaustive generic enum match, got: {:#?}",
        non_exhaustive.diagnostics
    );

    let bad_payload = analyze(
        "bad_enum_payload.smoke",
        "enum Remote<T> { Loading, Ready(T) }\nfn f() -> Remote<Int> { Remote.Ready(\"wrong\") }",
    );
    assert!(
        bad_payload.diagnostics.iter().any(|d| d.code == "E0111"),
        "Expected E0111 for mismatched generic enum payload, got: {:#?}",
        bad_payload.diagnostics
    );
}

#[cfg(unix)]
#[test]
fn v190_c11_native_maps_nested_lists_generic_models_generic_enums_and_custom_result() {
    let src = r#"
model User {
  id: String
  name: String
}

model Page<T> {
  items: List<T>
  total: Int
}

enum Remote<T> {
  Loading
  Ready(T)
  Failed(String)
}

model ApiError {
  code: Int
  detail: String
}

type UserPage = Page<User>
type UserRemote = Remote<User>

fn check_user(name: String) -> Result<User, ApiError> {
  if name.trim() == "" {
    return err(ApiError(code: 422, detail: "name required"))
  }
  ok(User(id: "u-1", name: name))
}

fn describe_remote(r: UserRemote) -> String {
  match r {
    Remote.Loading => "loading",
    Remote.Ready(u) => "ready:{u.name}",
    Remote.Failed(m) => "err:{m}",
  }
}

@prefix "/api/complex"
service ComplexApi {
  @get "/page"
  fn get_page() -> UserPage {
    let u1 = User(id: "1", name: "Ada")
    let u2 = User(id: "2", name: "Grace")
    Page(items: [u1, u2], total: 2)
  }

  @get "/remote"
  fn get_remote(mode: String = "ready") -> UserRemote {
    if mode == "loading" {
      return Remote.Loading
    }
    if mode == "fail" {
      return Remote.Failed("offline")
    }
    Remote.Ready(User(id: "1", name: "Ada"))
  }

  @get "/remote-text"
  fn get_remote_text() -> String {
    let a = describe_remote(Remote.Ready(User(id: "1", name: "Linus")))
    let b = describe_remote(Remote.Loading)
    "{a}|{b}"
  }

  @post "/map"
  fn update_map(scores: Map<Int>) -> Map<Int> {
    let mut m: Map<Int> = {:}
    for k in scores.keys() {
      m.set(k, scores[k])
    }
    let prev = m.get("ada").unwrap_or(0)
    m.set("ada", prev + 10)
    let had_drop = m.remove("drop")
    if had_drop {
      m.set("dropped", 1)
    }
    m.set("count", m.len())
    m
  }

  @get "/matrix"
  fn matrix() -> List<List<Int>> {
    let base: List<List<Int>> = [[1, 2], [3, 4]]
    let row = [base[1][0] + 2, base[1][1] + 2]
    base.appended(row)
  }

  @get "/opts"
  fn opts() -> List<Option<Int>> {
    [some(10), none, some(30)]
  }

  @get "/result"
  fn result_demo(name: String = "") -> Result<User, ApiError> {
    let u = check_user(name)?
    ok(u)
  }
}
"#;

    let out = analyze("v190_complex_c11.smoke", src);
    assert!(
        !out.has_errors(),
        "Expected 0 errors, got: {:#?}",
        out.diagnostics
    );
    let c_code = emit_c(&out.program).expect("C11 codegen for complex types must succeed");

    let dir = std::env::temp_dir().join(format!(
        "smoke_v190_complex_c11_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let c_path = dir.join("app.c");
    let bin_path = dir.join("app_bin");
    std::fs::write(&c_path, &c_code).unwrap();

    let cc = Command::new("cc")
        .args([
            "-O2",
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-o",
            bin_path.to_str().unwrap(),
            c_path.to_str().unwrap(),
            "-lpthread",
            "-ldl",
            "-lm",
        ])
        .output()
        .expect("cc must be available");
    assert!(
        cc.status.success(),
        "C11 compile failed:\n{}\n--- C CODE SNIPPET ---",
        String::from_utf8_lossy(&cc.stderr)
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let mut child = Command::new(&bin_path)
        .current_dir(&dir)
        .env("PORT", port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn C11 binary");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    let http_req = |raw: &str| -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect to C11 server");
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        buf
    };

    // 1. Generic model Page<User>
    let r_page =
        http_req("GET /api/complex/page HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(
        r_page.contains("200 OK")
            && r_page.contains("\"total\":2")
            && r_page.contains("\"name\":\"Ada\"")
            && r_page.contains("\"name\":\"Grace\""),
        "Generic model Page<User> failed: {r_page}"
    );

    // 2. Generic enum Remote<User> (Ready + Loading + Failed + match)
    let r_ready = http_req(
        "GET /api/complex/remote HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        r_ready.contains("200 OK")
            && r_ready.contains("\"_tag\":\"Ready\"")
            && r_ready.contains("\"name\":\"Ada\""),
        "Generic enum Remote.Ready failed: {r_ready}"
    );
    let r_load = http_req(
        "GET /api/complex/remote?mode=loading HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        r_load.contains("200 OK") && r_load.contains("\"Loading\""),
        "Generic enum Remote.Loading failed: {r_load}"
    );
    let r_text = http_req(
        "GET /api/complex/remote-text HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        r_text.contains("200 OK") && r_text.contains("\"ready:Linus|loading\""),
        "Generic enum match failed: {r_text}"
    );

    // 3. Native C11 Map<Int> JSON decode -> get/set/remove/len -> JSON encode
    let map_body = r#"{"scores":{"ada":5,"drop":99,"bob":7}}"#;
    let r_map = http_req(&format!(
        "POST /api/complex/map HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        map_body.len(),
        map_body
    ));
    assert!(
        r_map.contains("200 OK")
            && r_map.contains("\"ada\":15")
            && r_map.contains("\"bob\":7")
            && r_map.contains("\"dropped\":1")
            && r_map.contains("\"count\":3")
            && !r_map.contains("\"drop\""),
        "Native C11 Map<Int> failed: {r_map}"
    );

    // 4. Native C11 Nested List<List<Int>> + appended + indexing
    let r_mat = http_req(
        "GET /api/complex/matrix HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        r_mat.contains("200 OK") && r_mat.contains("[[1,2],[3,4],[5,6]]"),
        "Native C11 List<List<Int>> failed: {r_mat}"
    );

    // 5. Native C11 List<Option<Int>>
    let r_opts =
        http_req("GET /api/complex/opts HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(
        r_opts.contains("200 OK") && r_opts.contains("[10,null,30]"),
        "Native C11 List<Option<Int>> failed: {r_opts}"
    );

    // 6. Native C11 Custom Error Result<User, ApiError> (Err 400 JSON + Ok 200 JSON + ? propagation)
    let r_err = http_req(
        "GET /api/complex/result HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        r_err.contains("400 Bad Request")
            && r_err.contains("\"code\":422")
            && r_err.contains("\"detail\":\"name required\""),
        "Native C11 Result<User, ApiError> Err failed: {r_err}"
    );
    let r_ok = http_req(
        "GET /api/complex/result?name=Alan HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        r_ok.contains("200 OK") && r_ok.contains("\"name\":\"Alan\""),
        "Native C11 Result<User, ApiError> Ok failed: {r_ok}"
    );

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}
