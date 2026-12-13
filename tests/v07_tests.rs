use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use aether::analyze;
use aether::codegen::{build_program, BuildTarget};
use aether::json_parse::parse_json;
use aether::outline::build_outline_json;

struct LiveServer {
    child: Child,
    port: u16,
}

impl LiveServer {
    fn start(server_mjs: &std::path::Path, extra_env: &[(&str, &str)]) -> Self {
        let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| {
            if Command::new("bun").arg("--version").output().is_ok() {
                "bun".to_string()
            } else {
                "node".to_string()
            }
        });
        let mut cmd = Command::new(&runtime);
        cmd.arg(server_mjs)
            .env("PORT", "0")
            // Bind to loopback so the OS never hands out a port that another local
            // program already holds on 127.0.0.1, where the requests below connect.
            .env("ORKALIO_HOST", "127.0.0.1")
            .env("AETHER_DB_MEMORY", "1")
            .env("AETHER_AUTH_SECRET", "v07-test-secret-32-chars-minimum!")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("failed to spawn server.mjs");
        let stdout = child.stdout.take().unwrap();
        let mut reader = std::io::BufReader::new(stdout);
        let mut line = String::new();
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut port = 0u16;
        while Instant::now() < deadline {
            line.clear();
            let n = std::io::BufRead::read_line(&mut reader, &mut line).unwrap_or(0);
            if n == 0 {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            if let Some(idx) = line.find("http://localhost:") {
                let rest = &line[idx + "http://localhost:".len()..];
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(p) = digits.parse::<u16>() {
                    port = p;
                    break;
                }
            }
        }
        assert!(port > 0, "server did not report bound port");
        Self { child, port }
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: &str,
        headers: &[(&str, &str)],
    ) -> (u16, String, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect failed");
        stream.set_read_timeout(Some(Duration::from_secs(4))).ok();
        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\nContent-Length: {}\r\n",
            method,
            path,
            self.port,
            body.len()
        );
        for (k, v) in headers {
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        req.push_str("\r\n");
        req.push_str(body);
        stream.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        let (head, resp_body) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
        let status: u16 = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, head.to_string(), resp_body.to_string())
    }
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn v07_http_route_and_schedule_compile_diagnostics() {
    let bad = r#"
model Item {
  id: String
  name: String
}

service BadApi {
  @get "api/no-slash"
  fn no_slash() -> String { "x" }

  @get "/_aether/hijack"
  fn hijack() -> String { "x" }

  @get "/api/items/:id"
  fn missing_param() -> String { "x" }

  @get "/api/items/:id"
  fn first_route(id: String) -> String { id }

  @get "/api/bad-query"
  fn bad_query(item: Item) -> String { item.id }

  @every 0
  fn zero_interval() {}

  @every -5
  fn neg_interval() {}

  @cron "*/0 * * * *"
  fn bad_cron_step() {}

  @cron "65 * * * *"
  fn bad_cron_bound() {}

  @cron "* * *"
  fn bad_cron_fields() {}

  @every 10
  fn job_with_param(x: Int) -> Int { x }

  @every 10
  fn job_with_auth() uses [auth.user] {
    let _u = auth.user
  }
}

service OtherApi {
  @get "/api/items/:slug"
  fn colliding_route(slug: String) -> String { slug }
}
"#;
    let res = analyze("bad_v07.ae", bad);
    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(
        codes.contains(&"E0138"),
        "Expected E0138 (bad route path/query): {:#?}",
        res.diagnostics
    );
    assert!(
        codes.contains(&"E0132"),
        "Expected E0132 (missing :id param): {:#?}",
        res.diagnostics
    );
    assert!(
        codes.contains(&"E0100"),
        "Expected E0100 (duplicate normalized route): {:#?}",
        res.diagnostics
    );
    assert!(
        codes.contains(&"E0139"),
        "Expected E0139 (invalid @every/@cron): {:#?}",
        res.diagnostics
    );
    assert!(
        codes.contains(&"E0102"),
        "Expected E0102 (job with params): {:#?}",
        res.diagnostics
    );
    assert!(
        codes.contains(&"E0301"),
        "Expected E0301 (job with auth.user): {:#?}",
        res.diagnostics
    );
    assert!(
        codes.iter().filter(|&&c| c == "E0139").count() >= 5,
        "Expected 5 E0139 schedule errors, got: {:#?}",
        res.diagnostics
    );
}

#[test]
fn v07_rest_endpoints_webhooks_auth_and_error_mapping_live_http() {
    let src = r#"
model Item {
  id: String
  @index
  tag: String
  qty: Int
}

service Auth {
  @post "/api/login"
  fn login(role: String) -> String uses [secrets] {
    auth.issue_token("u-1", role)
  }
}

service Items {
  @get "/api/items"
  fn list(tag: Option<String>, min_qty: Option<Int>) -> List<Item> uses [db.read] {
    let all = db.all("Item")
    let mut out: List<Item> = []
    for it in all {
      let tag_ok = match tag {
        Some(t) => it.tag == t
        None => true
      }
      let qty_ok = match min_qty {
        Some(q) => it.qty >= q
        None => true
      }
      if tag_ok && qty_ok {
        out.push(it)
      }
    }
    out
  }

  @get "/api/items/:id"
  fn get_one(id: String) -> Result<Item, String> uses [db.read] {
    db.find("Item", id).ok_or("Item not found: {id}")
  }

  @post "/api/items"
  fn create(item: Item) -> Result<Item, String> uses [db.write] {
    if item.qty < 0 {
      return err("Quantity must be non-negative")
    }
    db.insert("Item", item)
    ok(item)
  }

  @put "/api/items/:id"
  fn set_qty(id: String, qty: Int) -> Result<Item, String> uses [db.read, db.write] {
    let cur = db.find("Item", id).ok_or("Item not found")?
    let updated = cur.with(qty: qty)
    db.update("Item", id, updated)
    ok(updated)
  }

  @delete "/api/items/:id"
  fn remove(id: String) -> Result<Bool, String> uses [db.write, auth.admin] {
    let deleted = db.delete("Item", id)
    if !deleted {
      return err("Item not found")
    }
    ok(true)
  }

  @post "/webhooks/stripe"
  fn stripe_webhook(body: String) -> Result<String, String> {
    if body.contains("payment_intent.succeeded") {
      return ok("accepted:{body.len()}")
    }
    err("Unsupported webhook event")
  }
}
"#;
    let res = analyze("rest_api.ae", src);
    assert!(
        !res.has_errors(),
        "Unexpected errors: {:#?}",
        res.diagnostics
    );

    // Check outline JSON exposes HTTP routes
    let outline = build_outline_json(&res.program, &res.file);
    assert!(
        outline.contains("\"http\": \"GET /api/items/:id\""),
        "{}",
        outline
    );
    assert!(
        outline.contains("\"http\": \"POST /webhooks/stripe\""),
        "{}",
        outline
    );

    let dir = std::env::temp_dir().join(format!("aether_v07_rest_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::Server, &dir).unwrap();

    let srv = LiveServer::start(&dir.join("server/server.mjs"), &[]);

    // 1. Health reports v0.7 and 7 HTTP routes
    let (hs, _, hbody) = srv.request("GET", "/_aether/health", "", &[]);
    assert_eq!(hs, 200);
    assert!(hbody.contains("\"runtime\":\"aether-v"), "{}", hbody);
    assert!(hbody.contains("\"http_routes\":7"), "{}", hbody);

    // 2. POST /api/items with decoded JSON Model
    let (s, _, b) = srv.request(
        "POST",
        "/api/items",
        r#"{"id":"i1","tag":"audio","qty":5}"#,
        &[("Content-Type", "application/json")],
    );
    assert_eq!(s, 200, "body: {}", b);
    assert!(b.contains("\"id\":\"i1\""), "{}", b);

    let (s2, _, _) = srv.request(
        "POST",
        "/api/items",
        r#"{"id":"i2","tag":"desk","qty":12}"#,
        &[("Content-Type", "application/json")],
    );
    assert_eq!(s2, 200);

    // 3. POST validation Err -> 400
    let (s_bad, _, b_bad) = srv.request(
        "POST",
        "/api/items",
        r#"{"id":"i3","tag":"desk","qty":-1}"#,
        &[("Content-Type", "application/json")],
    );
    assert_eq!(s_bad, 400, "body: {}", b_bad);
    assert!(b_bad.contains("non-negative"), "{}", b_bad);

    // 4. GET /api/items with query filters
    let (s_q, _, b_q) = srv.request("GET", "/api/items?tag=desk&min_qty=10", "", &[]);
    assert_eq!(s_q, 200);
    let arr = parse_json(&b_q).unwrap();
    assert_eq!(arr.as_arr().unwrap().len(), 1);
    assert!(b_q.contains("\"i2\""), "{}", b_q);

    // 5. GET /api/items/:id -> 200 found, 404 not found
    let (s_one, _, b_one) = srv.request("GET", "/api/items/i1", "", &[]);
    assert_eq!(s_one, 200);
    assert!(b_one.contains("\"audio\""), "{}", b_one);

    let (s_404, _, b_404) = srv.request("GET", "/api/items/missing", "", &[]);
    assert_eq!(s_404, 404, "body: {}", b_404);
    assert!(b_404.contains("not found"), "{}", b_404);

    // 6. PUT /api/items/:id -> path param + JSON field
    let (s_put, _, b_put) = srv.request(
        "PUT",
        "/api/items/i1",
        r#"{"qty":99}"#,
        &[("Content-Type", "application/json")],
    );
    assert_eq!(s_put, 200, "body: {}", b_put);
    assert!(b_put.contains("\"qty\":99"), "{}", b_put);

    // 7. 405 Method Not Allowed with Allow header
    let (s_405, h_405, _) = srv.request("PATCH", "/api/items", "{}", &[]);
    assert_eq!(s_405, 405);
    assert!(h_405.to_lowercase().contains("allow:"), "{}", h_405);

    // 8. Raw webhook body (even plain text / raw payload!)
    let (s_wh, _, b_wh) = srv.request(
        "POST",
        "/webhooks/stripe",
        "evt=payment_intent.succeeded&sig=abc",
        &[("Content-Type", "text/plain")],
    );
    assert_eq!(s_wh, 200, "body: {}", b_wh);
    assert!(b_wh.contains("accepted:36"), "{}", b_wh);

    // 9. Auth enforcement on DELETE /api/items/:id (401 -> 403 -> 200)
    let (s_noauth, _, _) = srv.request("DELETE", "/api/items/i1", "", &[]);
    assert_eq!(s_noauth, 401);

    let (_, _, user_tok_json) = srv.request(
        "POST",
        "/api/login",
        r#"{"role":"user"}"#,
        &[("Content-Type", "application/json")],
    );
    let user_tok = parse_json(&user_tok_json)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let auth_user = format!("Bearer {}", user_tok);
    let (s_403, _, _) = srv.request(
        "DELETE",
        "/api/items/i1",
        "",
        &[("Authorization", &auth_user)],
    );
    assert_eq!(s_403, 403);

    let (_, _, admin_tok_json) = srv.request(
        "POST",
        "/api/login",
        r#"{"role":"admin"}"#,
        &[("Content-Type", "application/json")],
    );
    let admin_tok = parse_json(&admin_tok_json)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let auth_admin = format!("Bearer {}", admin_tok);
    let (s_del, _, b_del) = srv.request(
        "DELETE",
        "/api/items/i1",
        "",
        &[("Authorization", &auth_admin)],
    );
    assert_eq!(s_del, 200, "body: {}", b_del);
    assert_eq!(b_del.trim(), "true");

    drop(srv);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v07_background_every_and_cron_jobs_execute_and_respect_disable_flag() {
    let src = r#"
model Heartbeat {
  id: String
  ts: Int
}

service Scheduler {
  @every 1
  fn pulse() uses [db.write] {
    db.insert("Heartbeat", Heartbeat(id: uid(), ts: now()))
  }

  @cron "*/5 * * * *"
  fn five_min_rollup() uses [db.read] {
    let _n = db.count("Heartbeat")
  }

  @get "/api/ticks"
  fn tick_count() -> Int uses [db.read] {
    db.count("Heartbeat")
  }
}
"#;
    let res = analyze("jobs.ae", src);
    assert!(
        !res.has_errors(),
        "Unexpected errors: {:#?}",
        res.diagnostics
    );

    let outline = build_outline_json(&res.program, &res.file);
    assert!(
        outline.contains("\"schedule\": \"every 1s\""),
        "{}",
        outline
    );
    assert!(
        outline.contains("\"schedule\": \"cron */5 * * * *\""),
        "{}",
        outline
    );

    let dir = std::env::temp_dir().join(format!("aether_v07_jobs_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::Server, &dir).unwrap();

    // 1. With jobs enabled, @every 1 fires within ~1.4s
    let srv = LiveServer::start(&dir.join("server/server.mjs"), &[]);
    let (hs, _, hbody) = srv.request("GET", "/_aether/health", "", &[]);
    assert_eq!(hs, 200);
    assert!(hbody.contains("\"jobs\":2"), "{}", hbody);

    std::thread::sleep(Duration::from_millis(1350));
    let (ts, _, tbody) = srv.request("GET", "/api/ticks", "", &[]);
    assert_eq!(ts, 200);
    let count: i64 = tbody.trim().parse().expect("expected int count");
    assert!(
        count >= 1,
        "Expected @every 1 job to fire >= 1 time, got {}",
        count
    );
    drop(srv);

    // 2. With AETHER_DISABLE_JOBS=1, @every 1 does not run
    let srv2 = LiveServer::start(
        &dir.join("server/server.mjs"),
        &[("AETHER_DISABLE_JOBS", "1")],
    );
    std::thread::sleep(Duration::from_millis(1200));
    let (ts2, _, tbody2) = srv2.request("GET", "/api/ticks", "", &[]);
    assert_eq!(ts2, 200);
    assert_eq!(
        tbody2.trim(),
        "0",
        "Expected 0 ticks when AETHER_DISABLE_JOBS=1"
    );
    drop(srv2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v071_runtime_stdlib_ranges_rand_time_log_and_webhook_hmac_headers() {
    // 1. Boundary check: client view cannot call http.header()
    let bad_view = r#"
view BadClient uses [ui] {
  fn leak() {
    let _h = http.header("x-secret")
  }
  render {
    Page(title: "Bad") { Text("nope") }
  }
}
"#;
    let bad_res = analyze("bad_http_client.ae", bad_view);
    assert!(
        bad_res.diagnostics.iter().any(|d| d.code == "E0301"),
        "Expected E0301 for http.header in client view: {:#?}",
        bad_res.diagnostics
    );

    // 2. Full runtime test: ranges (.. and ..=), rand, time, log, stdlib, map.set/remove, HMAC webhook with http.header
    let src = r##"
fn stdlib_demo() -> Int {
  let r1 = 1..5
  let r2 = 1..=5
  let s1 = r1.sum()
  let s2 = r2.sum()
  let doubled = r2.flat_map((x) => [x, x])
  let uniq = doubled.unique()
  let found = uniq.find((x) => x > 3).unwrap_or(0)
  let missing = uniq.find((x) => x > 99).unwrap_or(-1)
  let reduced = uniq.reduce(0, (acc, x) => acc + x)
  let parsed = "42".parse_int().unwrap_or(0)
  let bad_int = "abc".parse_int().unwrap_or(-5)
  let parsed_f = "3.5".parse_float().unwrap_or(0.0)
  let chars_len = "hola".chars().len()
  let str_check = 99.to_string() == "99" && true.to_string() == "true"
  let mut m = { "a": 10 }
  m.set("b", 20)
  let had_a = m.remove("a")
  let has_a_after = m.has("a")
  let b_val = m.get("b").unwrap_or(0)
  if str_check && had_a && !has_a_after && parsed_f > 3.0 {
    s1 + s2 + found + missing + reduced + parsed + bad_int + chars_len + b_val
  } else {
    -1
  }
}

service WebhookSvc {
  @post "/webhooks/signed"
  fn signed_webhook(body: String) -> Result<String, String> uses [secrets, time, log] {
    let sig = http.header("x-signature").ok_or("Missing signature")?
    let expected = auth.hmac_sha256("whsec_demo", body)
    if !auth.timing_safe_eq(sig, expected) {
      return err("Unauthorized: invalid signature")
    }
    log.info("Verified webhook at {time.iso()} on {http.method()} {http.path()}")
    ok("verified:{http.path()}")
  }

  fn sign_for_test(payload: String) -> String uses [secrets] {
    auth.hmac_sha256("whsec_demo", payload)
  }

  fn random_sample() -> Bool uses [rand, time, log] {
    let n = rand.int(1, 10)
    let f = rand.float()
    let id = rand.uuid()
    let picked = rand.pick(["alpha", "beta", "gamma"]).unwrap_or("")
    let ts = time.now()
    let iso = time.iso()
    log.warn("sample {n} {picked}")
    n >= 1 && n <= 10 && f >= 0.0 && f < 1.0 && id.len() == 36 && picked.len() > 0 && ts > 0 && iso.contains("T")
  }
}

view LogRandView uses [ui, log, rand, time] {
  state msg: String = ""
  fn ping() uses [log, rand, time] {
    let n = rand.int(1, 5)
    log.info("client ping {n} at {time.iso()}")
    msg = n.to_string()
  }
  render {
    Page(title: "Client Runtime") {
      Button(label: "Ping", on_click: ping)
      Text(msg)
    }
  }
}

test "v0.7.1 stdlib, ranges, map mutations, rand, time, log, and HMAC webhook" {
  // s1=10, s2=15, found=4, missing=-1, reduced=15, parsed=42, bad_int=-5, chars_len=4, b_val=20 => 104
  assert stdlib_demo() == 104
  assert WebhookSvc.random_sample()

  let payload = r#"{"event":"paid","amount":500}"#
  let good_sig = WebhookSvc.sign_for_test(payload)
  assert WebhookSvc.signed_webhook(payload).is_err()

  http.set_header("X-Signature", "wrong-sig")
  assert WebhookSvc.signed_webhook(payload).is_err()

  http.set_header("X-Signature", good_sig)
  assert WebhookSvc.signed_webhook(payload).unwrap_or("") == "verified:"
}
"##;
    let res = analyze("v071_demo.ae", src);
    assert!(
        !res.has_errors(),
        "Unexpected errors: {:#?}",
        res.diagnostics
    );

    let (ok, out) = aether::codegen::test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok, "v0.7.1 inline tests failed:\n{}", out);

    // Build all targets & verify live HTTP webhook header verification over TCP!
    let dir = std::env::temp_dir().join(format!("aether_v071_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::All, &dir).unwrap();

    // Verify Web & Mobile bundles now include universal `log`, `rand`, and `time.iso`
    let web_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    assert!(web_js.contains("const log = {"));
    assert!(web_js.contains("const rand = {"));
    let mob_tsx = fs::read_to_string(dir.join("mobile/App.tsx")).unwrap();
    assert!(mob_tsx.contains("from \"./aether-runtime.js\""));
    let runtime = fs::read_to_string(dir.join("mobile/aether-runtime.js")).unwrap();
    assert!(runtime.contains("const log = {"));
    assert!(runtime.contains("const rand = {"));

    let srv = LiveServer::start(&dir.join("server/server.mjs"), &[]);
    let payload = r#"{"event":"paid","amount":500}"#;

    // Ask RPC helper for HMAC signature
    let (s_sig, _, b_sig) = srv.request(
        "POST",
        "/_aether/rpc/WebhookSvc/sign_for_test",
        &format!(r#"{{"args":[{}]}}"#, aether::json::escape_str(payload)),
        &[("Content-Type", "application/json")],
    );
    assert_eq!(s_sig, 200, "{}", b_sig);
    let sig = parse_json(&b_sig)
        .unwrap()
        .get("result")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();

    // Missing header -> 400
    let (s_miss, _, _) = srv.request("POST", "/webhooks/signed", payload, &[]);
    assert_eq!(s_miss, 400);

    // Wrong signature -> 401
    let (s_bad, _, _) = srv.request(
        "POST",
        "/webhooks/signed",
        payload,
        &[("X-Signature", "deadbeef")],
    );
    assert_eq!(s_bad, 401);

    // Valid HMAC-SHA256 signature header -> 200!
    let (s_ok, _, b_ok) = srv.request(
        "POST",
        "/webhooks/signed",
        payload,
        &[("X-Signature", &sig)],
    );
    assert_eq!(s_ok, 200, "{}", b_ok);
    assert!(b_ok.contains("verified:/webhooks/signed"), "{}", b_ok);

    drop(srv);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v072_foreign_keys_and_db_exists_patch_delete_where() {
    // 1. Static diagnostics for invalid @ref, db.patch, db.delete_where
    let bad = r#"
model ValueOnly {
  label: String
}

model Parent {
  id: String
  name: String
}

model Child {
  id: String
  @ref(GhostModel)
  a: String
  @ref(ValueOnly)
  b: String
  @ref(Parent)
  c: Int
  @ref(Parent, set_null)
  d: String
}

service BadDb {
  fn oops() uses [db.write] {
    let _p1 = db.patch("Parent", "1", id: "2")
    let _p2 = db.patch("Parent", "1", nam: "typo")
    let _d = db.delete_where("Parent", name: "x", limit: 5)
  }
}
"#;
    let bad_res = analyze("bad_v072.ae", bad);
    let codes: Vec<&str> = bad_res
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert!(
        codes.iter().filter(|&&c| c == "E0116").count() >= 2,
        "{:#?}",
        bad_res.diagnostics
    );
    assert!(
        codes.iter().filter(|&&c| c == "E0117").count() >= 4,
        "{:#?}",
        bad_res.diagnostics
    );
    assert!(codes.contains(&"E0102"), "{:#?}", bad_res.diagnostics);

    // 2. Full relational FK (restrict, cascade, set_null) + db.exists / db.patch / db.delete_where
    let src = r#"
model Org {
  id: String
  name: String
}

model User {
  id: String
  name: String
}

model Project {
  id: String
  @ref(Org, restrict)
  org_id: String
  title: String
  budget: Int = 100
}

model Task {
  id: String
  @ref(Project, cascade)
  project_id: String
  @ref(User, set_null)
  assignee_id: Option<String> = None
  priority: Int = 1
}

test "v0.7.2 FK cascade, set_null, exists, patch, delete_where" {
  db.insert("Org", Org(id: "o1", name: "Acme"))
  db.insert("User", User(id: "u1", name: "Ada"))
  db.insert("Project", Project(id: "p1", org_id: "o1", title: "Apollo", budget: 500))
  db.insert("Task", Task(id: "t1", project_id: "p1", assignee_id: some("u1"), priority: 1))
  db.insert("Task", Task(id: "t2", project_id: "p1", assignee_id: some("u1"), priority: 2))
  db.insert("Task", Task(id: "t3", project_id: "p1", assignee_id: some("u1"), priority: 5))

  // db.exists
  assert db.exists("Project", "p1")
  assert !db.exists("Project", "missing")

  // db.patch partial update
  let patched = db.patch("Project", "p1", title: "Apollo II", budget: 900).unwrap()
  assert patched.title == "Apollo II"
  assert patched.budget == 900
  assert patched.org_id == "o1"
  assert db.patch("Project", "nope", title: "X").is_none()

  // @ref(User, set_null): deleting u1 nulls assignee_id on all tasks
  assert db.delete("User", "u1")
  assert db.find("Task", "t3").unwrap().assignee_id.is_none()

  // db.delete_where bulk filtered delete (priority <= 2 removes t1 & t2)
  let removed = db.delete_where("Task", priority_lte: 2)
  assert removed == 2
  assert db.count("Task") == 1
  assert db.exists("Task", "t3")

  // @ref(Project, cascade): deleting p1 auto-deletes remaining task t3
  assert db.delete("Project", "p1")
  assert db.count("Task") == 0

  // Now Org o1 has no child projects so deleting o1 succeeds
  assert db.delete("Org", "o1")
  assert !db.exists("Org", "o1")
}
"#;
    let res = analyze("v072_fk.ae", src);
    assert!(
        !res.has_errors(),
        "Unexpected errors: {:#?}",
        res.diagnostics
    );

    // Outline JSON exposes foreign keys
    let outline = build_outline_json(&res.program, &res.file);
    assert!(
        outline.contains("\"ref\": \"Org (restrict)\""),
        "{}",
        outline
    );
    assert!(
        outline.contains("\"ref\": \"Project (cascade)\""),
        "{}",
        outline
    );
    assert!(
        outline.contains("\"ref\": \"User (set_null)\""),
        "{}",
        outline
    );

    // Run on BOTH SQLite and JSON fallback!
    let (ok_sql, out_sql) = aether::codegen::test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok_sql, "SQLite FK test failed:\n{}", out_sql);

    let (ok_json, out_json) = aether::codegen::test_runner::run_inline_tests_with_env(
        &res.program,
        &[("AETHER_DB_DRIVER", "json")],
    )
    .unwrap();
    assert!(ok_json, "JSON fallback FK test failed:\n{}", out_json);

    // 3. Verify dangling FK insert & RESTRICT delete actually fail on BOTH SQLite and JSON!
    let violation_src = r#"
model Org {
  id: String
  name: String
}

model Project {
  id: String
  @ref(Org, restrict)
  org_id: String
}

test "dangling insert fails" {
  db.insert("Project", Project(id: "p1", org_id: "missing-org"))
}

test "restrict delete fails while child exists" {
  db.insert("Org", Org(id: "o1", name: "Acme"))
  db.insert("Project", Project(id: "p1", org_id: "o1"))
  db.delete("Org", "o1")
}
"#;
    let vres = analyze("fk_viol.ae", violation_src);
    assert!(!vres.has_errors(), "{:#?}", vres.diagnostics);
    for driver in ["sqlite", "json"] {
        let (ok, out) = aether::codegen::test_runner::run_inline_tests_with_env(
            &vres.program,
            &[("AETHER_DB_DRIVER", driver)],
        )
        .unwrap();
        assert!(
            !ok,
            "Expected FK violations to fail on driver={}: {}",
            driver, out
        );
        assert!(
            out.contains("\"failed\": 2") && out.to_lowercase().contains("foreign key"),
            "Expected 2 FOREIGN KEY failures on driver={}:\n{}",
            driver,
            out
        );
    }
}

#[test]
fn scaffold_api_exposes_crud_and_openapi_over_http() {
    let dir = std::env::temp_dir().join(format!("aether_api_starter_{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_aether"))
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    run(&["new", "api", "."]);
    run(&["build", "--minify"]);
    let server = LiveServer::start(&dir.join("dist/server/server.mjs"), &[]);
    let request = |method: &str, path: &str, json: &str, expected: u16| {
        let (status, _, body) =
            server.request(method, path, json, &[("Content-Type", "application/json")]);
        assert_eq!(status, expected, "{method} {path}: {body}");
        parse_json(&body).expect("JSON response")
    };
    let schema = request("GET", "/_aether/openapi.json", "", 200);
    let paths = schema.get("paths").unwrap();
    for (path, methods) in [
        ("/api/items", &["get", "post"][..]),
        ("/api/items/{id}", &["get", "patch", "delete"][..]),
    ] {
        for method in methods {
            assert!(paths.get(path).unwrap().get(method).is_some());
        }
    }
    let list = "/api/items";
    request("POST", list, r#"{"name":"  "}"#, 400);
    let item = request("POST", list, r#"{"name":"Notebook"}"#, 200);
    let path = format!("{list}/{}", item.get("id").unwrap().as_str().unwrap());
    assert_eq!(request("GET", list, "", 200).as_arr().unwrap().len(), 1);
    request("PATCH", &path, r#"{"name":"Journal"}"#, 200);
    assert_eq!(
        request("GET", &path, "", 200).get("name").unwrap().as_str(),
        Some("Journal")
    );
    request("DELETE", &path, "", 200);
    request("GET", &path, "", 404);
    assert!(request("GET", list, "", 200).as_arr().unwrap().is_empty());
    drop(server);
    fs::remove_dir_all(dir).unwrap();
}
