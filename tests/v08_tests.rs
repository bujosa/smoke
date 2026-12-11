use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use aether::analyze;
use aether::codegen::{build_program, BuildTarget};
use aether::json_parse::parse_json;
use aether::mcp::McpServer;
use aether::openapi::build_openapi_json;

struct LiveServer {
    child: Child,
    port: u16,
}

impl LiveServer {
    fn start(server_mjs: &std::path::Path) -> Self {
        let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| {
            if Command::new("bun").arg("--version").output().is_ok() {
                "bun".to_string()
            } else {
                "node".to_string()
            }
        });
        let mut child = Command::new(&runtime)
            .arg(server_mjs)
            .env("PORT", "0")
            .env("AETHER_DB_MEMORY", "1")
            .env("AETHER_AUTH_SECRET", "v08-test-secret-32-chars-minimum!")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn server.mjs");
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
fn v08_rate_limit_and_cache_compile_diagnostics() {
    let bad = r#"
service BadPolicy {
  @rate_limit 0
  fn rl_zero() -> String { "x" }

  @rate_limit -5
  fn rl_neg() -> String { "x" }

  @cache 0
  fn cache_zero() -> String { "x" }

  @post "/api/write"
  @cache 30
  fn cache_on_post() -> String { "x" }

  @cache 30
  fn cache_fs_write() -> Result<Bool, String> uses [fs.write] {
    fs.write_text("a.txt", "hi")
  }
}
"#;
    let res = analyze("bad_v08.ae", bad);
    let e0139 = res.diagnostics.iter().filter(|d| d.code == "E0139").count();
    assert!(e0139 >= 5, "Expected 5 E0139 policy errors, got: {:#?}", res.diagnostics);
}

#[test]
fn v08_openapi_3_1_generation_and_mcp_tool() {
    let res = aether::analyze_file("apps/shop.ae").expect("analyze apps/shop.ae failed");
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let oa_str = build_openapi_json(&res.program);
    let oa = parse_json(&oa_str).expect("OpenAPI output must be valid JSON");
    assert_eq!(oa.get("openapi").and_then(|v| v.as_str()), Some("3.1.0"));

    let schemas = oa.get("components").unwrap().get("schemas").unwrap();
    assert!(schemas.get("Product").is_some());
    assert!(schemas.get("Review").is_some());
    assert!(schemas.get("OrderStatus").unwrap().get("oneOf").is_some());
    assert!(oa_str.contains("\"x-aether-ref\": \"Product (cascade)\""), "{}", oa_str);

    let paths = oa.get("paths").unwrap();
    let get_products = paths.get("/api/products").unwrap().get("get").unwrap();
    assert_eq!(
        get_products.get("x-aether-cache-ttl").and_then(|v| v.as_i64()),
        Some(30)
    );
    assert_eq!(
        get_products.get("x-aether-rate-limit-rpm").and_then(|v| v.as_i64()),
        Some(120)
    );
    assert!(paths.get("/api/products/{id}").is_some());
    assert!(paths.get("/_aether/rpc/Store/checkout").is_some());

    // MCP aether_openapi tool works end-to-end
    let mut mcp = McpServer::new();
    let list_req = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let list_resp = mcp.handle_message(&list_req).unwrap();
    assert!(list_resp.contains("aether_openapi"), "{}", list_resp);

    let call_req = parse_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aether_openapi","arguments":{"file":"apps/shop.ae"}}}"#,
    )
    .unwrap();
    let call_resp = mcp.handle_message(&call_req).unwrap();
    assert!(call_resp.contains("3.1.0") && call_resp.contains("\"isError\":false"), "{}", call_resp);
}

#[test]
fn v08_live_server_openapi_docs_cache_invalidation_rate_limit_and_security_headers() {
    let src = r#"
model Note {
  id: String
  text: String
}

service Notes {
  @get "/api/notes"
  @cache 60
  @rate_limit 3
  fn list() -> List<Note> uses [db.read] {
    db.all("Note")
  }

  @post "/api/notes"
  fn add(note: Note) -> Result<Note, String> uses [db.write] {
    db.insert("Note", note)
    ok(note)
  }
}
"#;
    let res = analyze("v08_api.ae", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = std::env::temp_dir().join(format!("aether_v08_srv_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::Server, &dir).unwrap();

    let srv = LiveServer::start(&dir.join("server/server.mjs"));

    // 1. Health + security headers
    let (hs, hhead, hbody) = srv.request("GET", "/_aether/health", "", &[]);
    assert_eq!(hs, 200);
    assert!(hbody.contains("\"runtime\":\"aether-v0.8\""), "{}", hbody);
    assert!(hbody.contains("\"openapi\":\"/_aether/openapi.json\""), "{}", hbody);
    assert!(hbody.contains("\"docs\":\"/_aether/docs\""), "{}", hbody);
    assert!(hhead.to_lowercase().contains("x-content-type-options: nosniff"), "{}", hhead);
    assert!(hhead.to_lowercase().contains("x-frame-options: deny"), "{}", hhead);

    // 2. Live /_aether/openapi.json and /_aether/docs
    let (oas, _, oabody) = srv.request("GET", "/_aether/openapi.json", "", &[]);
    assert_eq!(oas, 200);
    let oa = parse_json(&oabody).unwrap();
    assert_eq!(oa.get("openapi").and_then(|v| v.as_str()), Some("3.1.0"));
    assert!(oa.get("paths").unwrap().get("/api/notes").is_some());

    let (ds, dhead, dbody) = srv.request("GET", "/_aether/docs", "", &[]);
    assert_eq!(ds, 200);
    assert!(dhead.to_lowercase().contains("text/html"), "{}", dhead);
    assert!(dbody.contains("Aether API Explorer") && dbody.contains("/_aether/openapi.json"));

    // 3. @cache MISS -> HIT -> DB write invalidates -> MISS with fresh data -> @rate_limit 429!
    let (s1, h1, b1) = srv.request("GET", "/api/notes", "", &[]);
    assert_eq!(s1, 200);
    assert_eq!(b1.trim(), "[]");
    assert!(h1.to_lowercase().contains("x-aether-cache: miss"), "{}", h1);
    assert!(h1.to_lowercase().contains("x-ratelimit-limit: 3"), "{}", h1);
    assert!(h1.to_lowercase().contains("x-ratelimit-remaining: 2"), "{}", h1);

    let (s2, h2, b2) = srv.request("GET", "/api/notes", "", &[]);
    assert_eq!(s2, 200);
    assert_eq!(b2.trim(), "[]");
    assert!(h2.to_lowercase().contains("x-aether-cache: hit"), "{}", h2);
    assert!(h2.to_lowercase().contains("x-ratelimit-remaining: 1"), "{}", h2);

    // Insert a note -> db.__onChange immediately invalidates cache!
    let (sp, _, bp) = srv.request(
        "POST",
        "/api/notes",
        r#"{"id":"n1","text":"fresh after write"}"#,
        &[("Content-Type", "application/json")],
    );
    assert_eq!(sp, 200, "{}", bp);

    let (s3, h3, b3) = srv.request("GET", "/api/notes", "", &[]);
    assert_eq!(s3, 200);
    assert!(h3.to_lowercase().contains("x-aether-cache: miss"), "{}", h3);
    assert!(b3.contains("fresh after write"), "{}", b3);
    assert!(h3.to_lowercase().contains("x-ratelimit-remaining: 0"), "{}", h3);

    // 4th GET within 60s hits @rate_limit 3 -> 429 Too Many Requests!
    let (s4, h4, b4) = srv.request("GET", "/api/notes", "", &[]);
    assert_eq!(s4, 429, "Expected 429 on 4th request, got {} ({})", s4, b4);
    assert!(h4.to_lowercase().contains("retry-after:"), "{}", h4);
    assert!(b4.contains("Too Many Requests"), "{}", b4);

    drop(srv);
    let _ = fs::remove_dir_all(&dir);
}
