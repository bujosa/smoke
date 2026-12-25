use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use aether::codegen::{build_program_with_options, BuildOptions, BuildTarget};
use aether::{analyze, analyze_file};

fn temp_dir(prefix: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "orkalio-mw-{prefix}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wait_for_port(port: u16) {
    for _ in 0..400 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("server did not start listening on 127.0.0.1:{port}");
}

#[test]
fn folder_barrel_imports_resolve_index_mod_lib_aliases_and_package_subpaths() {
    let dir = temp_dir("barrels");
    fs::create_dir_all(dir.join("models")).unwrap();
    fs::create_dir_all(dir.join("guards")).unwrap();
    fs::create_dir_all(dir.join("helpers")).unwrap();
    fs::create_dir_all(dir.join("kit/src/auth")).unwrap();

    fs::write(
        dir.join("orkalio.json"),
        r#"{
  "name": "barrel-app",
  "version": "0.1.0",
  "entry": "app.oki",
  "dependencies": {
    "kit": { "path": "./kit" }
  }
}"#,
    )
    .unwrap();

    fs::write(
        dir.join("kit/orkalio.json"),
        r#"{ "name": "kit", "version": "0.1.0", "entry": "src/lib.oki" }"#,
    )
    .unwrap();
    fs::write(
        dir.join("kit/src/lib.oki"),
        "fn kit_version() -> String { \"1.0\" }\n",
    )
    .unwrap();
    fs::write(
        dir.join("kit/src/auth/index.oki"),
        r#"
@middleware
fn kit_guard() -> Result<Bool, String> {
  http.set_ctx("kit", "ok")
  ok(true)
}
"#,
    )
    .unwrap();

    fs::write(
        dir.join("models/index.oki"),
        "model Greeting { text: String }\n",
    )
    .unwrap();
    fs::write(
        dir.join("guards/mod.oki"),
        r#"
@middleware
fn require_key() -> Result<Bool, String> {
  match http.header("x-api-key") {
    some(k) => if k == "ok" { ok(true) } else { err("401: Bad key") }
    none => err("401: Missing key")
  }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("helpers/lib.oki"),
        "fn exclaim(s: String) -> String { \"{s}!\" }\n",
    )
    .unwrap();

    fs::write(
        dir.join("app.oki"),
        r#"
import "./models"
import "./guards" as g
import { require_key as aliased_key } from "./guards"
import "./helpers"
import "kit"
import "kit/auth" as kauth

@use(g.require_key, kauth.kit_guard)
service GreetApi {
  @get "/api/greet"
  fn hello() -> Greeting {
    Greeting(text: exclaim(kit_version()))
  }

  @use(aliased_key)
  @get "/api/aliased"
  fn aliased() -> String {
    http.ctx("kit").unwrap_or("none")
  }
}
"#,
    )
    .unwrap();

    let res = analyze_file(dir.join("app.oki")).unwrap();
    assert!(
        !res.has_errors(),
        "expected folder barrel & package subpath imports to succeed: {:#?}",
        res.diagnostics
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn middleware_and_hook_diagnostics_catch_invalid_usage() {
    let cases = [
        (
            "unknown middleware in @use",
            r#"
@middleware
fn require_key() -> Result<Bool, String> { ok(true) }

@use(require_ky)
service S {
  @get "/api/a"
  fn a() -> String { "a" }
}
"#,
            "E0144",
            Some("require_key"),
        ),
        (
            "non-middleware fn referenced in @use",
            r#"
fn helper() -> Result<Bool, String> { ok(true) }

service S {
  @use(helper)
  @get "/api/a"
  fn a() -> String { "a" }
}
"#,
            "E0144",
            Some("@middleware"),
        ),
        (
            "invalid @before pattern without leading slash",
            r#"
@before "api/*"
fn bad_pat() {}
"#,
            "E0144",
            None,
        ),
        (
            "@before taking parameters",
            r#"
@before "/api/*"
fn bad_sig(x: Int) {}
"#,
            "E0144",
            None,
        ),
        (
            "@after taking non-Int parameter",
            r#"
@after "/api/*"
fn bad_after(s: String) {}
"#,
            "E0144",
            None,
        ),
        (
            "@on_error with wrong arity",
            r#"
@on_error
fn bad_err(status: Int) -> String { "{status}" }
"#,
            "E0144",
            None,
        ),
        (
            "duplicate @on_error handler",
            r#"
@on_error
fn err_one(status: Int, message: String) -> String { "{status}:{message}" }

@on_error
fn err_two(status: Int, message: String) -> String { "{status}:{message}" }
"#,
            "E0144",
            None,
        ),
        (
            "client-only effect inside @middleware",
            r#"
@middleware
fn bad_effect() -> Result<Bool, String> uses [ui] {
  ok(true)
}
"#,
            "E0301",
            None,
        ),
    ];

    for (label, src, expected_code, expected_hint_substr) in cases {
        let res = analyze("check.oki", src);
        assert!(
            res.diagnostics.iter().any(|d| d.code == expected_code),
            "case '{label}' expected {expected_code}, got: {:#?}",
            res.diagnostics
        );
        if let Some(substr) = expected_hint_substr {
            assert!(
                res.diagnostics.iter().any(|d| {
                    d.code == expected_code
                        && (d.message.contains(substr)
                            || d.hint.as_deref().unwrap_or("").contains(substr))
                }),
                "case '{label}' expected message/hint mentioning '{substr}', got: {:#?}",
                res.diagnostics
            );
        }
    }
}

#[test]
fn http_hooks_work_end_to_end_on_node_server_edge_and_c11() {
    let src = r#"
model Info {
  tenant: String
  actor: String
  method: String
  path: String
}

model ErrorBody {
  code: Int
  reason: String
  path: String
}

@before "/api/*"
fn tenant_filter() -> Result<Bool, String> {
  if http.header("x-block").unwrap_or("") == "1" {
    return err("403: Blocked by filter")
  }
  let tenant = http.header("x-tenant").unwrap_or("guest")
  http.set_ctx("tenant", tenant)
  http.set_response_header("X-Hook-Before", "yes")
  ok(true)
}

@middleware
fn require_key() -> Result<Bool, String> {
  match http.header("x-api-key") {
    some(k) => if k == "secret-123" {
      http.set_ctx("actor", "bot")
      http.set_cookie("sid", "ok123")
      ok(true)
    } else {
      err("401: Invalid key")
    }
    none => err("401: Missing key")
  }
}

@after "/api/*"
fn tag_after(status: Int) {
  http.set_response_header("X-Hook-After", "{status}")
}

@on_error
fn format_err(status: Int, message: String, path: String) -> ErrorBody {
  ErrorBody(code: status, reason: message, path: path)
}

service Api {
  @get "/public/ping"
  fn ping() -> String {
    "pong"
  }

  @get "/api/open"
  fn open() -> Info {
    Info(
      tenant: http.ctx("tenant").unwrap_or("none"),
      actor: http.ctx("actor").unwrap_or("anon"),
      method: http.method(),
      path: http.path()
    )
  }

  @use(require_key)
  @get "/api/protected"
  fn protected() -> Info {
    Info(
      tenant: http.ctx("tenant").unwrap_or("none"),
      actor: http.ctx("actor").unwrap_or("anon"),
      method: http.method(),
      path: http.path()
    )
  }

  @get "/api/missing"
  fn missing() -> Option<String> {
    none
  }
}

@use(require_key)
service AdminApi {
  @get "/api/admin/whoami"
  fn whoami() -> String {
    "{http.ctx(\"tenant\").unwrap_or(\"none\")}:{http.ctx(\"actor\").unwrap_or(\"none\")}"
  }
}
"#;

    let res = analyze("hooks.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = temp_dir("e2e");
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Server,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Edge,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::C,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();

    // Shared assertion suite run against a live HTTP base URL (used for Node Server AND C11)
    let verify_http_script = dir.join("verify_http.mjs");
    fs::write(
        &verify_http_script,
        r#"
import assert from "node:assert/strict";
const base = process.argv[2];

async function req(path, headers = {}) {
  const r = await fetch(`${base}${path}`, { headers });
  const body = await r.json();
  return { status: r.status, headers: r.headers, body };
}

// 1. /public/ping does NOT match /api/* filters
{
  const r = await req("/public/ping", { "x-block": "1" });
  assert.equal(r.status, 200);
  assert.equal(r.body, "pong");
  assert.equal(r.headers.get("x-hook-before"), null);
  assert.equal(r.headers.get("x-hook-after"), null);
}

// 2. /api/open runs @before + @after and passes http.ctx("tenant")
{
  const r = await req("/api/open", { "x-tenant": "acme" });
  assert.equal(r.status, 200);
  assert.equal(r.body.tenant, "acme");
  assert.equal(r.body.actor, "anon");
  assert.equal(r.body.method, "GET");
  assert.equal(r.body.path, "/api/open");
  assert.equal(r.headers.get("x-hook-before"), "yes");
  assert.equal(r.headers.get("x-hook-after"), "200");
}

// 3. @before can short-circuit with 403 and formats via @on_error + runs @after
{
  const r = await req("/api/open", { "x-block": "1" });
  assert.equal(r.status, 403);
  assert.deepEqual(r.body, { code: 403, reason: "Blocked by filter", path: "/api/open" });
  assert.equal(r.headers.get("x-hook-after"), "403");
}

// 4. Method-level @use(require_key) rejects missing key with 401 via @on_error
{
  const r = await req("/api/protected");
  assert.equal(r.status, 401);
  assert.deepEqual(r.body, { code: 401, reason: "Missing key", path: "/api/protected" });
  assert.equal(r.headers.get("x-hook-before"), "yes");
  assert.equal(r.headers.get("x-hook-after"), "401");
}

// 5. Method-level @use(require_key) succeeds, sets ctx + Set-Cookie
{
  const r = await req("/api/protected", { "x-tenant": "nova", "x-api-key": "secret-123" });
  assert.equal(r.status, 200);
  assert.equal(r.body.tenant, "nova");
  assert.equal(r.body.actor, "bot");
  assert.equal(r.headers.get("x-hook-before"), "yes");
  assert.equal(r.headers.get("x-hook-after"), "200");
  assert.ok((r.headers.get("set-cookie") || "").includes("sid=ok123"), `missing sid cookie: ${r.headers.get("set-cookie")}`);
}

// 6. Option none -> 404 formatted via @on_error + @after(404)
{
  const r = await req("/api/missing");
  assert.equal(r.status, 404);
  assert.deepEqual(r.body, { code: 404, reason: "Not found", path: "/api/missing" });
  assert.equal(r.headers.get("x-hook-after"), "404");
}

// 7. Service-level @use(require_key) on AdminApi
{
  const denied = await req("/api/admin/whoami", { "x-api-key": "wrong" });
  assert.equal(denied.status, 401);
  assert.deepEqual(denied.body, { code: 401, reason: "Invalid key", path: "/api/admin/whoami" });

  const ok = await req("/api/admin/whoami", { "x-tenant": "hq", "x-api-key": "secret-123" });
  assert.equal(ok.status, 200);
  assert.equal(ok.body, "hq:bot");
  assert.equal(ok.headers.get("x-hook-after"), "200");
}

console.log("HTTP_HOOKS_OK");
"#,
    )
    .unwrap();

    // A) Test Node Server live
    let node_port = free_port();
    let mut node_srv = Command::new("node")
        .arg(dir.join("server/server.mjs"))
        .env("PORT", node_port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("AETHER_DB_MEMORY", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for_port(node_port);
    let node_check = Command::new("node")
        .arg(&verify_http_script)
        .arg(format!("http://127.0.0.1:{node_port}"))
        .output()
        .unwrap();
    let _ = node_srv.kill();
    let _ = node_srv.wait();
    assert!(
        node_check.status.success(),
        "Node Server hooks E2E failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&node_check.stdout),
        String::from_utf8_lossy(&node_check.stderr)
    );

    // B) Test Edge Worker directly via standard Fetch API
    let verify_edge_script = dir.join("verify_edge.mjs");
    fs::write(
        &verify_edge_script,
        r#"
import assert from "node:assert/strict";
import worker from "./edge/worker.mjs";

async function req(path, headers = {}) {
  const r = await worker.fetch(new Request(`https://edge.test${path}`, { headers }), {});
  const body = await r.json();
  return { status: r.status, headers: r.headers, body };
}

{
  const r = await req("/public/ping", { "x-block": "1" });
  assert.equal(r.status, 200);
  assert.equal(r.body, "pong");
  assert.equal(r.headers.get("x-hook-before"), null);
}
{
  const r = await req("/api/open", { "x-tenant": "edge-co" });
  assert.equal(r.status, 200);
  assert.equal(r.body.tenant, "edge-co");
  assert.equal(r.headers.get("x-hook-before"), "yes");
  assert.equal(r.headers.get("x-hook-after"), "200");
}
{
  const r = await req("/api/open", { "x-block": "1" });
  assert.equal(r.status, 403);
  assert.deepEqual(r.body, { code: 403, reason: "Blocked by filter", path: "/api/open" });
  assert.equal(r.headers.get("x-hook-after"), "403");
}
{
  const r = await req("/api/protected");
  assert.equal(r.status, 401);
  assert.deepEqual(r.body, { code: 401, reason: "Missing key", path: "/api/protected" });
}
{
  const r = await req("/api/protected", { "x-tenant": "edge-co", "x-api-key": "secret-123" });
  assert.equal(r.status, 200);
  assert.equal(r.body.actor, "bot");
  assert.ok((r.headers.get("set-cookie") || "").includes("sid=ok123"));
}
{
  const r = await req("/api/missing");
  assert.equal(r.status, 404);
  assert.deepEqual(r.body, { code: 404, reason: "Not found", path: "/api/missing" });
}
{
  const r = await req("/api/admin/whoami", { "x-tenant": "edge-hq", "x-api-key": "secret-123" });
  assert.equal(r.status, 200);
  assert.equal(r.body, "edge-hq:bot");
}
console.log("EDGE_HOOKS_OK");
"#,
    )
    .unwrap();
    let edge_check = Command::new("node")
        .arg(&verify_edge_script)
        .output()
        .unwrap();
    assert!(
        edge_check.status.success(),
        "Edge Worker hooks E2E failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&edge_check.stdout),
        String::from_utf8_lossy(&edge_check.stderr)
    );

    // C) Test Native C11 Binary live (if compiler produced binary)
    let c_bin = dir.join(format!("c/main{}", std::env::consts::EXE_SUFFIX));
    if c_bin.is_file() {
        let c_port = free_port();
        let mut c_srv = Command::new(&c_bin)
            .env("PORT", c_port.to_string())
            .env("ORKALIO_HOST", "127.0.0.1")
            .env("ORKALIO_WORKERS", "2")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        wait_for_port(c_port);
        let c_check = Command::new("node")
            .arg(&verify_http_script)
            .arg(format!("http://127.0.0.1:{c_port}"))
            .output()
            .unwrap();
        let _ = c_srv.kill();
        let _ = c_srv.wait();
        assert!(
            c_check.status.success(),
            "Native C11 hooks E2E failed:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&c_check.stdout),
            String::from_utf8_lossy(&c_check.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn zero_bloat_preserved_when_no_hooks_are_used() {
    let hello = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/hello.smoke");
    let res = analyze_file(&hello).unwrap();
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = temp_dir("zero-bloat");
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Server,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Edge,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::C,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();

    let server_js = fs::read_to_string(dir.join("server/server.mjs")).unwrap();
    let edge_js = fs::read_to_string(dir.join("edge/worker.mjs")).unwrap();
    let c_src = fs::read_to_string(dir.join("c/main.c")).unwrap();

    assert!(!server_js.contains("__aetherBeforeHooks"));
    assert!(server_js.contains("const __aeHasHooks = false;"));
    assert!(!edge_js.contains("__aetherBeforeHooks"));
    assert!(c_src.contains("#define AE_HAS_HTTP_CTX 0"));
    assert!(!c_src.contains("ae_run_global_before"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn context_surfaces_http_hooks_and_use_middlewares() {
    let modular = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/modular/app.smoke");
    let res = analyze_file(&modular).unwrap();
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let md = aether::context::build_context_markdown(&res.program, &res.files, &res.diagnostics);
    let json = aether::context::build_context_json(&res.program, &res.files, &res.diagnostics);

    assert!(md.contains("## HTTP Hooks & Middleware"), "{md}");
    assert!(md.contains("@before \"/api/*\""), "{md}");
    assert!(md.contains("@middleware fn require_api_key"), "{md}");
    assert!(md.contains("@after \"/api/*\""), "{md}");
    assert!(md.contains("@on_error fn format_error"), "{md}");
    assert!(md.contains("@use(require_api_key)"), "{md}");
    assert!(json.contains("\"http_hooks\": 4"), "{json}");
}

#[test]
fn sibling_dynamic_routes_preserve_distinct_param_names_on_server_and_edge() {
    let src = r#"
service Catalog {
  @get "/api/titles/:id"
  fn by_id(id: String) -> String { "title:{id}" }

  @get "/api/titles/:title_id/reviews"
  fn reviews(title_id: String) -> String { "reviews:{title_id}" }

  @post "/api/titles/:title_id/reviews"
  fn add_review(title_id: String, comment: String) -> String { "added:{title_id}:{comment}" }
}
"#;
    let res = analyze("routes.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = temp_dir("sibling-params");
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Server,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Edge,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();

    let port = free_port();
    let mut srv = Command::new("node")
        .arg(dir.join("server/server.mjs"))
        .env("PORT", port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("AETHER_DB_MEMORY", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for_port(port);

    let script = dir.join("check.mjs");
    fs::write(
        &script,
        r#"
import assert from "node:assert/strict";
import worker from "./edge/worker.mjs";
const base = process.argv[2];

const r1 = await (await fetch(`${base}/api/titles/t-nebula`)).json();
assert.equal(r1, "title:t-nebula");
const r2 = await (await fetch(`${base}/api/titles/t-nebula/reviews`)).json();
assert.equal(r2, "reviews:t-nebula");
const r3 = await (await fetch(`${base}/api/titles/t-nebula/reviews`, {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify({ comment: "great" }),
})).json();
assert.equal(r3, "added:t-nebula:great");

const e1 = await (await worker.fetch(new Request("https://t.test/api/titles/t-nebula"), {})).json();
assert.equal(e1, "title:t-nebula");
const e2 = await (await worker.fetch(new Request("https://t.test/api/titles/t-nebula/reviews"), {})).json();
assert.equal(e2, "reviews:t-nebula");
console.log("SIBLING_PARAMS_OK");
"#,
    )
    .unwrap();

    let out = Command::new("node")
        .arg(&script)
        .arg(format!("http://127.0.0.1:{port}"))
        .output()
        .unwrap();
    let _ = srv.kill();
    let _ = srv.wait();
    assert!(
        out.status.success(),
        "sibling dynamic param names failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn multiple_modals_render_lazily_and_preserve_escape_handler() {
    let src = r#"
view DualModals() uses [ui] {
  state a_open: Bool = true
  state b_open: Bool = false

  fn close_a() uses [ui] { a_open = false }
  fn close_b() uses [ui] { b_open = false }

  render {
    Page(title: "Modals", lang: "en") {
      Modal(open: a_open, title: "First", on_close: close_a) {
        Text("First body")
      }
      Modal(open: b_open, title: "Second", on_close: close_b) {
        Text("Second body")
      }
    }
  }
}
route "/" -> DualModals
"#;
    let res = analyze("modals.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = temp_dir("modals");
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Web,
        &dir,
        BuildOptions { minify: false },
    )
    .unwrap();

    let app_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    assert!(app_js.contains("\"aria-label\": \"Close\""), "{app_js}");
    assert!(!app_js.contains("\"aria-label\": \"Cerrar\""), "{app_js}");
    assert!(
        !app_js.contains("} else {\n      __aeModalClose = null;"),
        "closed Modal #2 must not wipe open Modal #1's Escape handler"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ui_prop_common_aliases_produce_autofix_suggestions() {
    let src = r#"
view V() uses [ui] {
  fn go() uses [ui] {}
  render {
    Page(title: "Test") {
      EmptyState(title: "Nothing here", description: "Try again")
      Button(text: "Go", onClick: go)
    }
  }
}
route "/" -> V
"#;
    let res = analyze("aliases.oki", src);
    let fixes: Vec<(&str, &str)> = res
        .diagnostics
        .iter()
        .filter(|d| d.code == "E0131")
        .flat_map(|d| {
            d.suggested_fixes
                .iter()
                .map(|f| (d.message.as_str(), f.replacement.as_str()))
        })
        .collect();
    assert!(
        fixes
            .iter()
            .any(|(m, r)| m.contains("description") && *r == "subtitle"),
        "expected description -> subtitle fix, got {fixes:#?}"
    );
    assert!(
        fixes
            .iter()
            .any(|(m, r)| m.contains("text") && *r == "label"),
        "expected text -> label fix, got {fixes:#?}"
    );
    assert!(
        fixes
            .iter()
            .any(|(m, r)| m.contains("onClick") && *r == "on_click"),
        "expected onClick -> on_click fix, got {fixes:#?}"
    );
}
