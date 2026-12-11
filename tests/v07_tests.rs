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
        let mut stream =
            TcpStream::connect(("127.0.0.1", self.port)).expect("connect failed");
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
    assert!(codes.contains(&"E0138"), "Expected E0138 (bad route path/query): {:#?}", res.diagnostics);
    assert!(codes.contains(&"E0132"), "Expected E0132 (missing :id param): {:#?}", res.diagnostics);
    assert!(codes.contains(&"E0100"), "Expected E0100 (duplicate normalized route): {:#?}", res.diagnostics);
    assert!(codes.contains(&"E0139"), "Expected E0139 (invalid @every/@cron): {:#?}", res.diagnostics);
    assert!(codes.contains(&"E0102"), "Expected E0102 (job with params): {:#?}", res.diagnostics);
    assert!(codes.contains(&"E0301"), "Expected E0301 (job with auth.user): {:#?}", res.diagnostics);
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
    assert!(!res.has_errors(), "Unexpected errors: {:#?}", res.diagnostics);

    // Check outline JSON exposes HTTP routes
    let outline = build_outline_json(&res.program, &res.file);
    assert!(outline.contains("\"http\": \"GET /api/items/:id\""), "{}", outline);
    assert!(outline.contains("\"http\": \"POST /webhooks/stripe\""), "{}", outline);

    let dir = std::env::temp_dir().join(format!("aether_v07_rest_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::Server, &dir).unwrap();

    let srv = LiveServer::start(&dir.join("server/server.mjs"), &[]);

    // 1. Health reports v0.7 and 7 HTTP routes
    let (hs, _, hbody) = srv.request("GET", "/_aether/health", "", &[]);
    assert_eq!(hs, 200);
    assert!(hbody.contains("\"runtime\":\"aether-v0.7\""), "{}", hbody);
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
    let user_tok = parse_json(&user_tok_json).unwrap().as_str().unwrap().to_string();
    let auth_user = format!("Bearer {}", user_tok);
    let (s_403, _, _) = srv.request("DELETE", "/api/items/i1", "", &[("Authorization", &auth_user)]);
    assert_eq!(s_403, 403);

    let (_, _, admin_tok_json) = srv.request(
        "POST",
        "/api/login",
        r#"{"role":"admin"}"#,
        &[("Content-Type", "application/json")],
    );
    let admin_tok = parse_json(&admin_tok_json).unwrap().as_str().unwrap().to_string();
    let auth_admin = format!("Bearer {}", admin_tok);
    let (s_del, _, b_del) = srv.request("DELETE", "/api/items/i1", "", &[("Authorization", &auth_admin)]);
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
    assert!(!res.has_errors(), "Unexpected errors: {:#?}", res.diagnostics);

    let outline = build_outline_json(&res.program, &res.file);
    assert!(outline.contains("\"schedule\": \"every 1s\""), "{}", outline);
    assert!(outline.contains("\"schedule\": \"cron */5 * * * *\""), "{}", outline);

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
    assert!(count >= 1, "Expected @every 1 job to fire >= 1 time, got {}", count);
    drop(srv);

    // 2. With AETHER_DISABLE_JOBS=1, @every 1 does not run
    let srv2 = LiveServer::start(
        &dir.join("server/server.mjs"),
        &[("AETHER_DISABLE_JOBS", "1")],
    );
    std::thread::sleep(Duration::from_millis(1200));
    let (ts2, _, tbody2) = srv2.request("GET", "/api/ticks", "", &[]);
    assert_eq!(ts2, 200);
    assert_eq!(tbody2.trim(), "0", "Expected 0 ticks when AETHER_DISABLE_JOBS=1");
    drop(srv2);

    let _ = fs::remove_dir_all(&dir);
}
