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
            // Bind to loopback so the OS never hands out a port that another local
            // program already holds on 127.0.0.1, where the requests below connect.
            .env("ORKALIO_HOST", "127.0.0.1")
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
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let split_at = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .unwrap_or(raw.len());
        let head = String::from_utf8_lossy(&raw[..split_at]).to_string();
        let body_bytes = if split_at + 4 <= raw.len() {
            &raw[split_at + 4..]
        } else {
            &[]
        };
        let resp_body = String::from_utf8_lossy(body_bytes).to_string();
        let status: u16 = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, head, resp_body)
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
    assert!(
        e0139 >= 5,
        "Expected 5 E0139 policy errors, got: {:#?}",
        res.diagnostics
    );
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
    assert!(
        oa_str.contains("\"x-aether-ref\": \"Product (cascade)\""),
        "{}",
        oa_str
    );

    let paths = oa.get("paths").unwrap();
    let get_products = paths.get("/api/products").unwrap().get("get").unwrap();
    assert_eq!(
        get_products
            .get("x-aether-cache-ttl")
            .and_then(|v| v.as_i64()),
        Some(30)
    );
    assert_eq!(
        get_products
            .get("x-aether-rate-limit-rpm")
            .and_then(|v| v.as_i64()),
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
    assert!(
        call_resp.contains("3.1.0") && call_resp.contains("\"isError\":false"),
        "{}",
        call_resp
    );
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
    assert!(hbody.contains("\"runtime\":\"aether-v"), "{}", hbody);
    assert!(
        hbody.contains("\"openapi\":\"/_aether/openapi.json\""),
        "{}",
        hbody
    );
    assert!(hbody.contains("\"docs\":\"/_aether/docs\""), "{}", hbody);
    assert!(
        hhead
            .to_lowercase()
            .contains("x-content-type-options: nosniff"),
        "{}",
        hhead
    );
    assert!(
        hhead.to_lowercase().contains("x-frame-options: deny"),
        "{}",
        hhead
    );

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
    assert!(
        h1.to_lowercase().contains("x-ratelimit-remaining: 2"),
        "{}",
        h1
    );

    let (s2, h2, b2) = srv.request("GET", "/api/notes", "", &[]);
    assert_eq!(s2, 200);
    assert_eq!(b2.trim(), "[]");
    assert!(h2.to_lowercase().contains("x-aether-cache: hit"), "{}", h2);
    assert!(
        h2.to_lowercase().contains("x-ratelimit-remaining: 1"),
        "{}",
        h2
    );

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
    assert!(
        h3.to_lowercase().contains("x-ratelimit-remaining: 0"),
        "{}",
        h3
    );

    // 4th GET within 60s hits @rate_limit 3 -> 429 Too Many Requests!
    let (s4, h4, b4) = srv.request("GET", "/api/notes", "", &[]);
    assert_eq!(s4, 429, "Expected 429 on 4th request, got {} ({})", s4, b4);
    assert!(h4.to_lowercase().contains("retry-after:"), "{}", h4);
    assert!(b4.contains("Too Many Requests"), "{}", b4);

    drop(srv);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v081_tree_shaking_dedup_views_minify_gzip_and_etag_304() {
    // 1. Verify apps/shop.ae tree-shakes server-only helpers out of client bundles & deduplicates route views
    let res = aether::analyze_file("apps/shop.ae").expect("analyze apps/shop.ae");
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir_raw = std::env::temp_dir().join(format!("aether_v081_raw_{}", std::process::id()));
    let dir_min = std::env::temp_dir().join(format!("aether_v081_min_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir_raw);
    let _ = fs::remove_dir_all(&dir_min);

    aether::codegen::build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::All,
        &dir_raw,
        aether::codegen::BuildOptions { minify: false },
    )
    .unwrap();
    aether::codegen::build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::All,
        &dir_min,
        aether::codegen::BuildOptions { minify: true },
    )
    .unwrap();

    let web_raw = fs::read_to_string(dir_raw.join("web/app.js")).unwrap();
    let mob_raw = fs::read_to_string(dir_raw.join("mobile/App.tsx")).unwrap();
    let srv_raw = fs::read_to_string(dir_raw.join("server/server.mjs")).unwrap();
    let css_raw = fs::read_to_string(dir_raw.join("web/styles.css")).unwrap();

    // No duplicate __view_ShopApp / __view_ProductPage in Web bundle!
    assert!(!web_raw.contains("function __view_ShopApp("));
    assert!(!web_raw.contains("function __view_ProductPage("));
    assert!(web_raw.contains("function mount_ShopApp("));
    assert!(web_raw.contains("function mount_ProductPage("));
    // Child component views ARE kept
    assert!(web_raw.contains("function __view_ProductCard("));

    // Server seed helpers (default_products, product_svg, default_reviews) tree-shaken from Web & Mobile!
    assert!(!web_raw.contains("function default_products("));
    assert!(!web_raw.contains("function product_svg("));
    assert!(!mob_raw.contains("function default_products("));
    assert!(!mob_raw.contains("function product_svg("));
    assert!(srv_raw.contains("function default_products("));
    // Client-only pure helpers (e.g. badge_tone) tree-shaken from Server!
    assert!(!srv_raw.contains("function badge_tone("));
    assert!(web_raw.contains("function badge_tone("));

    // --minify shrinks JS & CSS and preserves valid JS syntax
    let web_min = fs::read_to_string(dir_min.join("web/app.js")).unwrap();
    let css_min = fs::read_to_string(dir_min.join("web/styles.css")).unwrap();
    let srv_min = fs::read_to_string(dir_min.join("server/server.mjs")).unwrap();
    assert!(
        web_min.len() < web_raw.len(),
        "minified web JS should be smaller"
    );
    assert!(
        css_min.len() < css_raw.len() * 9 / 10,
        "minified CSS should shrink >= 10% (raw={}, min={})",
        css_raw.len(),
        css_min.len()
    );
    assert!(
        srv_min.len() < srv_raw.len(),
        "minified server JS should be smaller"
    );

    for path in [
        dir_min.join("web/app.js"),
        dir_min.join("server/server.mjs"),
    ] {
        let chk = Command::new("node")
            .arg("--check")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            chk.status.success(),
            "node --check failed on minified {:?}: {}",
            path,
            String::from_utf8_lossy(&chk.stderr)
        );
    }

    // 2. Live server ETag/304 & Gzip compression on /_aether/openapi.json and /app.js!
    let srv = LiveServer::start(&dir_min.join("server/server.mjs"));
    let (s_oa, h_oa, _) = srv.request(
        "GET",
        "/_aether/openapi.json",
        "",
        &[("Accept-Encoding", "gzip")],
    );
    assert_eq!(s_oa, 200);
    assert!(
        h_oa.to_lowercase().contains("content-encoding: gzip"),
        "{}",
        h_oa
    );
    let etag = h_oa
        .lines()
        .find(|l| l.to_lowercase().starts_with("etag:"))
        .map(|l| l.split_once(':').unwrap().1.trim().to_string())
        .expect("missing ETag on /_aether/openapi.json");
    let (s_304, _, b_304) = srv.request(
        "GET",
        "/_aether/openapi.json",
        "",
        &[("If-None-Match", &etag)],
    );
    assert_eq!(s_304, 304);
    assert!(b_304.is_empty());

    let (s_js, h_js, _) = srv.request("GET", "/app.js", "", &[("Accept-Encoding", "gzip")]);
    assert_eq!(s_js, 200);
    assert!(
        h_js.to_lowercase().contains("content-encoding: gzip"),
        "{}",
        h_js
    );
    let js_etag = h_js
        .lines()
        .find(|l| l.to_lowercase().starts_with("etag:"))
        .map(|l| l.split_once(':').unwrap().1.trim().to_string())
        .expect("missing ETag on /app.js");
    let (s_js_304, _, _) = srv.request("GET", "/app.js", "", &[("If-None-Match", &js_etag)]);
    assert_eq!(s_js_304, 304);

    drop(srv);
    let _ = fs::remove_dir_all(&dir_raw);
    let _ = fs::remove_dir_all(&dir_min);
}

#[test]
fn v09_context_cli_and_mcp_tool() {
    let res = aether::analyze_file("apps/shop.ae").expect("analyze apps/shop.ae");
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    // 1. Compact Markdown project snapshot for AI agents
    let md = aether::context::build_context_markdown(&res.program, &res.files, &res.diagnostics);
    assert!(md.contains("# Aether Context:"), "{}", md);
    assert!(md.contains("Status: OK (0 errors)"), "{}", md);
    assert!(md.contains("@ref(Product,cascade)"), "{}", md);
    assert!(md.contains("GET /api/products"), "{}", md);
    assert!(md.contains("@cache 30"), "{}", md);
    assert!(md.contains("@rate_limit 120"), "{}", md);
    assert!(md.contains("on_live:[Product,Review]"), "{}", md);
    assert!(
        md.len() < 4096,
        "Agent context snapshot must stay ultra-compact (<4KB), got {} bytes",
        md.len()
    );

    // 2. Structured JSON snapshot
    let js = aether::context::build_context_json(&res.program, &res.files, &res.diagnostics);
    let parsed = parse_json(&js).expect("valid context json");
    assert_eq!(parsed.get("ok").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(parsed.get("error_count").and_then(|v| v.as_i64()), Some(0));
    assert!(
        parsed
            .get("http_routes")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            >= 3
    );
    assert!(parsed.get("tests").and_then(|v| v.as_i64()).unwrap_or(0) >= 1);

    // 3. MCP server exposes 10 tools including `aether_context`, and invokes it cleanly
    let mut mcp = aether::mcp::McpServer::new();
    let list_req = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let list_raw = mcp.handle_message(&list_req).expect("tools/list response");
    let list_json = parse_json(&list_raw).unwrap();
    let tools = list_json
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(|t| t.as_arr())
        .expect("tools array");
    assert!(
        tools.len() >= 10,
        "expected >= 10 MCP tools, got {}",
        tools.len()
    );
    assert!(
        tools
            .iter()
            .any(|t| t.get("name").and_then(|n| n.as_str()) == Some("aether_context")),
        "missing aether_context tool"
    );

    let call_req = parse_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aether_context","arguments":{"file":"apps/shop.ae"}}}"#,
    )
    .unwrap();
    let call_raw = mcp
        .handle_message(&call_req)
        .expect("aether_context response");
    assert!(call_raw.contains("GET /api/products"), "{}", call_raw);
    assert!(call_raw.contains("@ref(Product,cascade)"), "{}", call_raw);
}

#[test]
fn v091_codeblock_ui_copy_and_docs_theme() {
    let src = r##"
view DocsDemo() uses [ui] {
  state copied: Bool = false

  fn copy_snippet() uses [ui] {
    ui.copy("aether context app.ae")
    ui.toast("Copied!")
    copied = true
  }

  render {
    Page(title: "Aether Docs", theme: "docs") {
      Split(gap: 24) {
        Card(variant: "sidebar", padding: 14) {
          Button(label: "Copy CLI", variant: "nav", active: copied, on_click: copy_snippet)
          Link(to: "./llms.txt", label: "llms.txt", variant: "button")
        }
        Column(gap: 14) {
          Heading("Aether v0.9")
          CodeBlock(title: "app.ae", lang: "ae", code: r"model Task { id: String }")
        }
      }
    }
  }
}

route "/" -> DocsDemo
"##;
    let res = analyze("docs_demo.ae", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = std::env::temp_dir().join(format!("aether_v091_docs_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    aether::codegen::build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::All,
        &dir,
        aether::codegen::BuildOptions { minify: true },
    )
    .unwrap();

    let html = fs::read_to_string(dir.join("web/index.html")).unwrap();
    let web_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    let css = fs::read_to_string(dir.join("web/styles.css")).unwrap();
    let mob = fs::read_to_string(dir.join("mobile/App.tsx")).unwrap();

    // Single-route apps use relative ./styles.css & ./app.js for static subpath hosting (GitHub Pages)
    assert!(
        html.contains("./styles.css") && html.contains("./app.js"),
        "{}",
        html
    );
    assert!(web_js.contains("__ae_hlCode") && web_js.contains("ae-codeblock"));
    assert!(css.contains("ae-page-docs") && css.contains("ae-tok-kw"));
    assert!(mob.contains("styles.codeBlock") && mob.contains("ui.copy"));
    assert!(mob.contains("require(\"expo-clipboard\")"));
    assert!(mob.contains("await clipboard?.setStringAsync"));
    let pkg = fs::read_to_string(dir.join("mobile/package.json")).unwrap();
    assert!(pkg.contains("\"expo-clipboard\""));

    let chk = Command::new("node")
        .arg("--check")
        .arg(dir.join("web/app.js"))
        .output()
        .unwrap();
    assert!(
        chk.status.success(),
        "node --check failed on v0.9.1 web/app.js: {}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
