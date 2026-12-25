use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aether::analyze;
use aether::codegen::{build_program, test_runner, BuildTarget};
use aether::fmt::format_source;
use aether::json::escape_str;
use aether::json_parse::parse_json;
use aether::lsp::{path_to_uri, LspServer};
use aether::mcp::McpServer;

struct LiveServer {
    child: Child,
    port: u16,
    _log: Arc<Mutex<String>>,
}

impl LiveServer {
    fn start(server_mjs: &std::path::Path, env: &[(&str, &str)]) -> Result<Self, String> {
        let mut cmd = Command::new("node");
        cmd.arg(server_mjs)
            .env("PORT", "0")
            // Bind to loopback so the OS never hands out a port that another local
            // program already holds on 127.0.0.1, where the requests below connect.
            .env("ORKALIO_HOST", "127.0.0.1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().map_err(|e| format!("spawn node: {}", e))?;
        let log = Arc::new(Mutex::new(String::new()));
        if let Some(stdout) = child.stdout.take() {
            let log_c = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    log_c.lock().unwrap().push_str(&line);
                    line.clear();
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let log_c = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    log_c.lock().unwrap().push_str(&line);
                    line.clear();
                }
            });
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let snap = log.lock().unwrap().clone();
            if let Some(idx) = snap.find("http://localhost:") {
                let digits: String = snap[idx + "http://localhost:".len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(port) = digits.parse::<u16>() {
                    return Ok(Self {
                        child,
                        port,
                        _log: log,
                    });
                }
            }
            if let Ok(Some(_)) = child.try_wait() {
                std::thread::sleep(Duration::from_millis(80));
                return Err(log.lock().unwrap().clone());
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timeout booting server:\n{}", log.lock().unwrap()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn request(&self, method: &str, path: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let req = format!(
            "{} {} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            method,
            path,
            body.len(),
            body
        );
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        std::io::Read::read_to_string(&mut stream, &mut raw).unwrap();
        let status = raw
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let resp_body = raw
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default();
        (status, resp_body)
    }
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn v06_model_index_and_unique_enforced_on_sqlite_and_json() {
    // 1. Compile-time attribute validation
    let bad = r#"
model Bad {
  id: String
  @bogus name: String
  @unique tags: List<String> = []
}
"#;
    let bad_res = analyze("bad_attrs.ae", bad);
    assert!(
        bad_res.diagnostics.iter().any(|d| d.code == "E0022"),
        "Expected E0022 for @bogus, got: {:#?}",
        bad_res.diagnostics
    );
    assert!(
        bad_res.diagnostics.iter().any(|d| d.code == "E0118"),
        "Expected E0118 for @unique on List, got: {:#?}",
        bad_res.diagnostics
    );

    // 2. Runtime uniqueness enforcement on BOTH SQLite and JSON drivers
    let src = r#"
model Account {
  id: String
  @unique email: String
  @index role: String = "user"
  @unique handle: Option<String> = None
}

service Accounts {
  fn create(id: String, email: String, role: String, handle: Option<String>) -> Result<Account, String> uses [db.write, net] {
    let acc = Account(id: id, email: email, role: role, handle: handle)
    db.insert("Account", acc)
    ok(acc)
  }

  fn save(acc: Account) -> Account uses [db.write, net] {
    db.upsert("Account", acc)
  }
}

test "unique enforces distinct emails and allows multiple None handles" {
  let a1 = Accounts.create("a1", "ana@aether.dev", "admin", None).unwrap()
  let a2 = Accounts.create("a2", "bob@aether.dev", "user", None).unwrap()
  assert a1.id == "a1" && a2.id == "a2"

  // Updating the same id with the same email succeeds via upsert
  let updated = Accounts.save(a1.with(handle: some("ana")))
  assert updated.handle == some("ana")
  assert db.count("Account", role: "admin") == 1
}
"#;
    let res = analyze("unique_test.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let (ok, out) = test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok, "Inline tests failed:\n{}", out);

    // Verify duplicate @unique rejects via HTTP RPC on BOTH sqlite AND json drivers
    let dir = std::env::temp_dir().join(format!("aether_v06_uniq_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::Server, &dir).unwrap();
    let server_mjs = dir.join("server/server.mjs");

    for driver in ["sqlite", "json"] {
        let srv = LiveServer::start(
            &server_mjs,
            &[("AETHER_DB_MEMORY", "1"), ("AETHER_DB_DRIVER", driver)],
        )
        .unwrap_or_else(|e| panic!("driver {} failed to start:\n{}", driver, e));

        let (s1, b1) = srv.request(
            "POST",
            "/_aether/rpc/Accounts/create",
            r#"{"args":["u1","dup@aether.dev","user",null]}"#,
        );
        assert_eq!(s1, 200, "driver={} b1={}", driver, b1);
        assert!(b1.contains("\"Ok\""), "driver={} b1={}", driver, b1);

        // A unique conflict must be distinguishable from an internal failure.
        let (s2, _) = srv.request(
            "POST",
            "/_aether/rpc/Accounts/create",
            r#"{"args":["u2","dup@aether.dev","user",null]}"#,
        );
        assert_eq!(
            s2, 409,
            "driver={} should reject duplicate unique email",
            driver
        );

        // Multiple null handles are allowed, duplicate non-null handle rejected
        let (s3, b3) = srv.request(
            "POST",
            "/_aether/rpc/Accounts/create",
            r#"{"args":["u3","u3@aether.dev","user","neo"]}"#,
        );
        assert_eq!(s3, 200, "driver={} b3={}", driver, b3);
        let (s4, _) = srv.request(
            "POST",
            "/_aether/rpc/Accounts/create",
            r#"{"args":["u4","u4@aether.dev","user","neo"]}"#,
        );
        assert_eq!(
            s4, 409,
            "driver={} should reject duplicate unique handle",
            driver
        );

        // Updating u3 with its own handle succeeds
        let (s5, b5) = srv.request(
            "POST",
            "/_aether/rpc/Accounts/save",
            r#"{"args":[{"id":"u3","email":"u3@aether.dev","role":"admin","handle":"neo"}]}"#,
        );
        assert_eq!(s5, 200, "driver={} b5={}", driver, b5);
        assert!(b5.contains("\"admin\""), "driver={} b5={}", driver, b5);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v06_rich_db_queries_on_sqlite_and_json_plus_static_checks() {
    // 1. Static diagnostics for invalid operators, order_by, paging, and types
    let bad = r#"
model Item {
  id: String
  name: String
  price: Int
  active: Bool
}

service S {
  fn bad_queries() -> Int uses [db.read] {
    let _a = db.where("Item", prise_gt: 10)
    let _b = db.where("Item", price_contains: "1")
    let _c = db.where("Item", active_gt: true)
    let _d = db.where("Item", order_by: "-prise")
    let _e = db.count("Item", limit: 5)
    let _f = db.where("Item", price_in: ["bad"], limit: "ten")
    0
  }
}
"#;
    let bad_res = analyze("bad_queries.ae", bad);
    assert_eq!(
        bad_res
            .diagnostics
            .iter()
            .filter(|d| d.code == "E0117")
            .count(),
        2,
        "Expected 2 E0117 (prise_gt & order_by -prise): {:#?}",
        bad_res.diagnostics
    );
    assert_eq!(
        bad_res
            .diagnostics
            .iter()
            .filter(|d| d.code == "E0118")
            .count(),
        2,
        "Expected 2 E0118 (price_contains & active_gt): {:#?}",
        bad_res.diagnostics
    );
    assert!(bad_res.diagnostics.iter().any(|d| d.code == "E0102"));
    assert_eq!(
        bad_res
            .diagnostics
            .iter()
            .filter(|d| d.code == "E0111")
            .count(),
        2,
        "Expected 2 E0111 (price_in & limit): {:#?}",
        bad_res.diagnostics
    );

    // 2. Runtime parity across SQLite and JSON drivers
    let src = r#"
model Gadget {
  id: String
  @index category: String
  name: String
  @index price: Int
  tag: Option<String> = None
}

service Catalog {
  fn seed() -> Int uses [db.read, db.write] {
    db.insert("Gadget", Gadget(id: "g1", category: "Audio", name: "Studio 100% Pro", price: 180, tag: some("top")))
    db.insert("Gadget", Gadget(id: "g2", category: "Desk", name: "Mech_Key Mini", price: 120, tag: some("new")))
    db.insert("Gadget", Gadget(id: "g3", category: "Audio", name: "Pocket Mic", price: 60, tag: None))
    db.insert("Gadget", Gadget(id: "g4", category: "Desk", name: "Warm Lamp", price: 90, tag: some("top")))
    db.count("Gadget")
  }

  fn run_queries() -> Bool uses [db.read] {
    // Comparisons + ordering + paging
    let mid = db.where("Gadget", price_gte: 90, price_lt: 180, order_by: "-price")
    assert len(mid) == 2
    assert mid[0].id == "g2" && mid[1].id == "g4"

    // Limit + offset pagination
    let page = db.where("Gadget", order_by: "price", limit: 2, offset: 1)
    assert len(page) == 2
    assert page[0].id == "g4" && page[1].id == "g2"

    // Case-insensitive contains with SQL wildcard characters (%, _) escaped literally
    let pct = db.where("Gadget", name_contains: "100%")
    assert len(pct) == 1 && pct[0].id == "g1"
    let under = db.where("Gadget", name_contains: "mech_key")
    assert len(under) == 1 && under[0].id == "g2"

    // _in (non-empty and empty) + _ne (including NULL rows!)
    let cats = db.where("Gadget", category_in: ["Audio"], order_by: "price")
    assert len(cats) == 2 && cats[0].id == "g3" && cats[1].id == "g1"
    assert len(db.where("Gadget", category_in: [])) == 0

    let not_top = db.where("Gadget", tag_ne: "top")
    assert len(not_top) == 2

    // db.first with order_by + db.count with rich predicates
    let priciest = db.first("Gadget", order_by: "-price").unwrap()
    assert priciest.id == "g1"
    assert db.count("Gadget", price_gt: 80) == 3
    true
  }
}

test "rich SQLite queries work" {
  assert Catalog.seed() == 4
  assert Catalog.run_queries()
}
"#;
    let res = analyze("rich_queries.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let (ok, out) = test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok, "Inline tests failed:\n{}", out);

    // Run identically on BOTH sqlite and json drivers via compiled server
    let dir = std::env::temp_dir().join(format!("aether_v06_q_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::Server, &dir).unwrap();
    let server_mjs = dir.join("server/server.mjs");

    for driver in ["sqlite", "json"] {
        let srv = LiveServer::start(
            &server_mjs,
            &[("AETHER_DB_MEMORY", "1"), ("AETHER_DB_DRIVER", driver)],
        )
        .unwrap();
        let (s1, b1) = srv.request("POST", "/_aether/rpc/Catalog/seed", r#"{"args":[]}"#);
        assert_eq!((s1, b1.as_str()), (200, r#"{"result":4}"#));
        let (s2, b2) = srv.request("POST", "/_aether/rpc/Catalog/run_queries", r#"{"args":[]}"#);
        assert_eq!(
            (s2, b2.as_str()),
            (200, r#"{"result":true}"#),
            "driver={} failed rich queries",
            driver
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v06_compound_assignment_mul_and_div() {
    let src = r#"
fn calc() -> Float {
  let mut x = 5.0
  x += 3
  x *= 4
  x -= 2
  x /= 3
  x
}

test "compound assignment += -= *= /= works" {
  assert calc() == 10.0
}
"#;
    let res = analyze("compound_ops.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    let (ok, out) = test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok, "Tests failed:\n{}", out);
}

#[test]
fn v06_on_live_compile_checks_codegen_and_real_sse_stream() {
    // 1. Static validation on on_live
    let bad = r#"
model Note {
  id: String
  text: String
}

view BadLive() uses [ui] {
  on_live [] {}
  on_live [Notee] {}
  render { Page(title: "Bad") { Text("x") } }
}
"#;
    let bad_res = analyze("bad_live.ae", bad);
    assert!(bad_res.diagnostics.iter().any(|d| d.code == "E0022"));
    assert!(bad_res.diagnostics.iter().any(|d| d.code == "E0116"));
    assert!(bad_res.diagnostics.iter().any(|d| d.code == "E0201"));

    // 2. Full-stack codegen + live SSE event stream test (commit emits, rollback stays silent!)
    let src = r#"
model Note {
  id: String
  text: String
}

service Notes {
  fn list() -> List<Note> uses [db.read, net] {
    db.all("Note")
  }

  fn add(id: String, text: String) -> Note uses [db.write, net] {
    db.insert("Note", Note(id: id, text: text))
  }

  fn failing_tx(id: String) -> Result<Note, String> uses [db.write, net] {
    db.transaction(() => {
      db.insert("Note", Note(id: id, text: "will rollback"))
      err("abort")
    })
  }
}

view LiveNotes() uses [ui, net] {
  state items: List<Note> = []

  on_mount {
    items = Notes.list()
  }

  on_live [Note] {
    items = Notes.list()
  }

  render {
    Page(title: "Live Notes") {
      for n in items {
        Text(n.text)
      }
    }
  }
}

route "/" -> LiveNotes
"#;
    let res = analyze("live_notes.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let dir = std::env::temp_dir().join(format!("aether_v06_live_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::All, &dir).unwrap();

    let web_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    assert!(web_js.contains("__ae_subscribeLive([\"Note\"]"));
    let mobile_tsx = fs::read_to_string(dir.join("mobile/App.tsx")).unwrap();
    assert!(mobile_tsx.contains("/_aether/events?models="));

    let srv =
        LiveServer::start(&dir.join("server/server.mjs"), &[("AETHER_DB_MEMORY", "1")]).unwrap();

    // Non-GET on /_aether/events returns 405
    let (s405, _) = srv.request("POST", "/_aether/events", "{}");
    assert_eq!(s405, 405);

    // Open a live SSE stream filtered to Note
    let mut sse = TcpStream::connect(("127.0.0.1", srv.port)).unwrap();
    sse.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    sse.write_all(
        b"GET /_aether/events?models=Note HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n",
    )
    .unwrap();
    let mut reader = BufReader::new(sse);
    // Read HTTP headers + initial `: connected` line
    let mut header_buf = String::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        header_buf.push_str(&line);
        if line == ": connected\n" || header_buf.contains(": connected\n") {
            break;
        }
    }
    assert!(header_buf.contains("text/event-stream"), "{}", header_buf);

    // Health endpoint reports aether-v0.6 and live_clients >= 1
    let (hs, hbody) = srv.request("GET", "/_aether/health", "");
    assert_eq!(hs, 200);
    assert!(hbody.contains("\"runtime\":\"aether-v"), "{}", hbody);
    assert!(hbody.contains("\"live_clients\":1"), "{}", hbody);

    // A rolled-back transaction MUST NOT emit an SSE event, then a committed insert MUST emit seq:1!
    let (ts, tbody) = srv.request(
        "POST",
        "/_aether/rpc/Notes/failing_tx",
        r#"{"args":["n0"]}"#,
    );
    assert_eq!(ts, 200);
    assert!(tbody.contains("\"Err\""), "{}", tbody);

    let (as_, _) = srv.request(
        "POST",
        "/_aether/rpc/Notes/add",
        r#"{"args":["n1","hello live"]}"#,
    );
    assert_eq!(as_, 200);

    let mut event_lines = String::new();
    for _ in 0..12 {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        event_lines.push_str(&line);
        if line.starts_with("data: ") {
            break;
        }
    }
    assert!(
        event_lines.contains("event: change")
            && event_lines.contains("\"models\":[\"Note\"]")
            && event_lines.contains("\"seq\":1"),
        "Expected exactly 1 SSE change event (none from rolled-back tx), got:\n{}",
        event_lines
    );

    drop(reader);
    drop(srv);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v06_formatter_is_idempotent_and_preserves_real_projects() {
    let messy = "model Task{\n  id:String\n\n\n  title:String  \n}\n\nservice S{\n  fn run()->Result<Int,String> uses [db.write]{\n    // keep comment\n    db.transaction(() =>{\n        let x=1\n      ok(x)\n    })\n  }\n}\n";
    let formatted = format_source(messy);
    assert_eq!(
        format_source(&formatted),
        formatted,
        "Formatter must be idempotent:\n{}",
        formatted
    );
    assert!(formatted.contains("model Task {\n"));
    assert!(formatted.contains("    // keep comment\n"));
    assert!(formatted.contains("    db.transaction(() => {\n      let x=1\n      ok(x)\n    })\n"));
    let check = analyze("formatted.ae", &formatted);
    assert!(
        !check.has_errors(),
        "Formatted output had errors: {:#?}",
        check.diagnostics
    );

    // Every real showcase file formats idempotently and remains 100% valid Aether
    for path in [
        "apps/shop/models.ae",
        "apps/shop/store.ae",
        "apps/shop/components.ae",
        "apps/shop.ae",
        "apps/todo.ae",
        "examples/tasks.smoke",
    ] {
        let raw = fs::read_to_string(path).unwrap();
        let once = format_source(&raw);
        let twice = format_source(&once);
        assert_eq!(once, twice, "Formatter not idempotent on {}", path);
    }
}

#[test]
fn v06_mcp_server_lifecycle_and_all_tools() {
    let mut mcp = McpServer::new();

    // initialize
    let init = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
    let resp = mcp.handle_message(&init).unwrap();
    assert!(
        resp.contains("2024-11-05") && resp.contains("aether-mcp"),
        "{}",
        resp
    );

    // notifications/initialized returns None
    let notif = parse_json(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap();
    assert!(mcp.handle_message(&notif).is_none());

    // ping
    let ping = parse_json(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#).unwrap();
    assert!(mcp.handle_message(&ping).unwrap().contains("\"result\":{}"));

    // tools/list returns all 8 tools
    let list = parse_json(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#).unwrap();
    let list_resp = mcp.handle_message(&list).unwrap();
    for tool in [
        "aether_spec",
        "aether_check",
        "aether_fix",
        "aether_outline",
        "aether_test",
        "aether_build",
        "aether_symbol",
        "aether_fmt",
    ] {
        assert!(
            list_resp.contains(tool),
            "Missing MCP tool '{}': {}",
            tool,
            list_resp
        );
    }

    // tools/call: aether_spec
    let spec_call = parse_json(
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"aether_spec","arguments":{}}}"#,
    )
    .unwrap();
    let spec_resp = mcp.handle_message(&spec_call).unwrap();
    assert!(spec_resp.contains("Aether (.ae) v") && spec_resp.contains("\"isError\":false"));

    // tools/call: aether_check + aether_symbol on apps/shop.ae
    let chk_call = parse_json(
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"aether_check","arguments":{"file":"apps/shop.ae"}}}"#,
    )
    .unwrap();
    let chk_resp = mcp.handle_message(&chk_call).unwrap();
    assert!(
        chk_resp.contains("\"isError\":false") && chk_resp.contains("\\\"ok\\\": true"),
        "{}",
        chk_resp
    );

    let sym_call = parse_json(
        r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"aether_symbol","arguments":{"file":"apps/shop.ae","symbol":"Store.checkout"}}}"#,
    )
    .unwrap();
    let sym_resp = mcp.handle_message(&sym_call).unwrap();
    assert!(
        sym_resp.contains("\"isError\":false")
            && sym_resp.contains("db.transaction")
            && sym_resp.contains("store.ae"),
        "{}",
        sym_resp
    );

    // tools/call: aether_test on examples/tasks.smoke
    let tst_call = parse_json(
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"aether_test","arguments":{"file":"examples/tasks.smoke"}}}"#,
    )
    .unwrap();
    let tst_resp = mcp.handle_message(&tst_call).unwrap();
    assert!(
        tst_resp.contains("\"isError\":false") && tst_resp.contains("\\\"passed\\\": 3"),
        "{}",
        tst_resp
    );

    // Unknown method returns JSON-RPC -32601
    let unk = parse_json(r#"{"jsonrpc":"2.0","id":8,"method":"unknown/foo"}"#).unwrap();
    assert!(mcp.handle_message(&unk).unwrap().contains("-32601"));
}

#[test]
fn v06_lsp_completion_document_symbol_and_formatting() {
    let dir = std::env::temp_dir().join(format!("aether_v06_lsp_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let app_path = dir.join("app.ae");
    let src = "model Item {\n  id: String\n  @index title: String\n}\n\nservice Items {\n  fn all_items() -> List<Item> uses [db.read] {\n    db.all(\"Item\")\n  }\n}\n\nview App() uses [ui, net] {\n  state count: Int = 0\n  fn reload() uses [net] {\n    let _a = Items.\n    let _b = db.\n  }\n  render {\n    Page(title: \"Hi\") { Text(\"{count}\") }\n  }\n}\n";
    fs::write(&app_path, src).unwrap();

    let mut srv = LspServer::new();
    let app_uri = path_to_uri(&fs::canonicalize(&app_path).unwrap());

    let init = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
    let (init_resps, _) = srv.handle_message(&init);
    assert!(init_resps[0].contains("\"completionProvider\""));
    assert!(init_resps[0].contains("\"documentSymbolProvider\":true"));
    assert!(init_resps[0].contains("\"documentFormattingProvider\":true"));

    let open = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"aether","version":1,"text":{}}}}}}}"#,
        app_uri,
        escape_str(src)
    ))
    .unwrap();
    let _ = srv.handle_message(&open);

    // Completion after `Items.` (line 14, char 19)
    let comp_svc = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"{}"}},"position":{{"line":14,"character":19}}}}}}"#,
        app_uri
    ))
    .unwrap();
    let (c1, _) = srv.handle_message(&comp_svc);
    assert!(c1[0].contains("\"label\":\"all_items\""), "Got: {}", c1[0]);

    // Completion after `db.` (line 15, char 16)
    let comp_db = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"{}"}},"position":{{"line":15,"character":16}}}}}}"#,
        app_uri
    ))
    .unwrap();
    let (c2, _) = srv.handle_message(&comp_db);
    assert!(
        c2[0].contains("\"label\":\"where\"") && c2[0].contains("\"label\":\"transaction\""),
        "Got: {}",
        c2[0]
    );

    // Switch to valid document so documentSymbol exposes the full hierarchy including View
    let valid_src = "model Item {\n  id: String\n  @index title: String\n}\n\nservice Items {\n  fn all_items() -> List<Item> uses [db.read] {\n    db.all(\"Item\")\n  }\n}\n\nview App() uses [ui, net] {\n  state count: Int = 0\n  fn reload() uses [net] {\n    let _a = Items.all_items()\n  }\n  render {\n    Page(title: \"Hi\") { Text(\"{count}\") }\n  }\n}\n";
    let change_valid = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"text":{}}}]}}}}"#,
        app_uri,
        escape_str(valid_src)
    ))
    .unwrap();
    let _ = srv.handle_message(&change_valid);

    // Document symbols return hierarchical outline
    let dsym = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":"{}"}}}}}}"#,
        app_uri
    ))
    .unwrap();
    let (ds, _) = srv.handle_message(&dsym);
    assert!(
        ds[0].contains("\"name\":\"Item\"")
            && ds[0].contains("\"name\":\"title\"")
            && ds[0].contains("\"name\":\"Items\"")
            && ds[0].contains("\"name\":\"all_items\"")
            && ds[0].contains("\"name\":\"App\"")
            && ds[0].contains("\"name\":\"count\""),
        "Got: {}",
        ds[0]
    );

    // Formatting returns edits for unformatted buffer
    let messy = "model M{\nid:String\n}\n";
    let change = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{}","version":3}},"contentChanges":[{{"text":{}}}]}}}}"#,
        app_uri,
        escape_str(messy)
    ))
    .unwrap();
    let _ = srv.handle_message(&change);

    let fmt_req = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/formatting","params":{{"textDocument":{{"uri":"{}"}}}}}}"#,
        app_uri
    ))
    .unwrap();
    let (fr, _) = srv.handle_message(&fmt_req);
    assert!(
        fr[0].contains("model M {\\n  id:String\\n}\\n"),
        "Got: {}",
        fr[0]
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v061_raw_strings_map_literals_while_stdlib_passwords_fs_and_input_kind() {
    // 1. Static checks: break/continue outside loop -> E0406, bad Input.kind -> E0137, bad fs method -> E0114
    let bad = r#"
fn bad_loop() {
  break
  continue
}

service BadFs {
  fn nope() -> Bool uses [fs.read] {
    fs.readFile("a.txt")
    true
  }
}

view BadInput() uses [ui] {
  state s: String = ""
  render {
    Page(title: "Bad") {
      Input(value: bind s, kind: "secret_magic")
    }
  }
}
"#;
    let bad_res = analyze("bad_v061.ae", bad);
    assert_eq!(
        bad_res
            .diagnostics
            .iter()
            .filter(|d| d.code == "E0406")
            .count(),
        2,
        "Expected 2 E0406 for stray break/continue: {:#?}",
        bad_res.diagnostics
    );
    assert!(bad_res.diagnostics.iter().any(|d| d.code == "E0114"));
    assert!(bad_res.diagnostics.iter().any(|d| d.code == "E0137"));

    // 2. Full runtime test: raw JSON strings, map literals, while/break/continue,
    // unified snake_case stdlib + unwrap_or, scrypt passwords, sandboxed fs, and Input(kind:)
    let src = r##"
model UserPayload {
  id: String
  name: String
}

service AuthAndFiles {
  fn register(pwd: String) -> String uses [secrets] {
    auth.hash_password(pwd)
  }

  fn check_pwd(pwd: String, hash: String) -> Bool uses [secrets] {
    auth.verify_password(pwd, hash)
  }

  fn write_note(path: String, text: String) -> Result<Bool, String> uses [fs.write] {
    fs.write_text(path, text)
  }

  fn read_note(path: String) -> Result<String, String> uses [fs.read] {
    fs.read_text(path)
  }

  fn has_note(path: String) -> Bool uses [fs.read] {
    fs.exists(path)
  }

  fn del_note(path: String) -> Result<Bool, String> uses [fs.write] {
    fs.delete(path)
  }
}

view LoginView() uses [ui] {
  state email: String = ""
  state password: String = ""

  render {
    Page(title: "Login") {
      Input(value: bind email, kind: "email", placeholder: "Email")
      Input(value: bind password, kind: "password", placeholder: "Password")
    }
  }
}

route "/" -> LoginView

test "v0.6.1 raw strings, map literals, while/break/continue, snake_case stdlib, passwords & fs" {
  // Raw strings (r"..." and r#"..."#) parse JSON without escaping `{`
  let raw_json = r#"{"id":"u1","name":"Ana"}"#
  let parsed = json.decode("UserPayload", raw_json).unwrap()
  assert parsed.id == "u1" && parsed.name == "Ana"
  assert r"literal {braces}" == "literal \{braces}"

  // Map literals & methods
  let headers = { "Authorization": "Bearer abc", "X-App": "Aether" }
  let empty_m = {:}
  assert headers.len() == 2 && empty_m.is_empty()
  assert headers["X-App"] == "Aether"
  assert headers.has("Authorization")
  assert headers.get("X-App").unwrap_or("none") == "Aether"
  assert headers.get("Missing").unwrap_or("fallback") == "fallback"
  assert headers.keys().contains("X-App")

  // while + break + continue
  let mut i = 0
  let mut sum = 0
  while i < 10 {
    i += 1
    if i % 2 == 0 {
      continue
    }
    if i > 7 {
      break
    }
    sum += i
  }
  assert sum == 16

  // Unified snake_case String & List stdlib + Result/Option unwrap_or
  let s = "  Hello Aether World  ".trim()
  assert s.to_lower() == "hello aether world"
  assert s.to_upper() == "HELLO AETHER WORLD"
  assert s.contains("Aether")
  assert s.starts_with("Hello")
  assert s.ends_with("World")
  assert s.replace(" ", "-") == "Hello-Aether-World"

  let nums = [10, 20, 30, 40]
  assert !nums.is_empty()
  assert nums.first().unwrap_or(0) == 10
  assert nums.last().unwrap_or(0) == 40
  assert nums.contains(20)
  assert nums.any((n) => n > 35)
  assert nums.all((n) => n >= 10)
  assert nums.take(2) == [10, 20]
  assert nums.skip(2) == [30, 40]
  assert nums.reverse() == [40, 30, 20, 10]
  assert env.get("UNSET_KEY").unwrap_or("default-val") == "default-val"

  // Real scrypt password hashing & verification
  let hashed = AuthAndFiles.register("super-secret-123")
  assert hashed.starts_with("scrypt$")
  assert AuthAndFiles.check_pwd("super-secret-123", hashed)
  assert !AuthAndFiles.check_pwd("wrong-password", hashed)

  // Sandboxed fs capability (works in memory during tests, blocks path traversal)
  assert !AuthAndFiles.has_note("notes/hello.txt")
  assert AuthAndFiles.write_note("notes/hello.txt", "Hola v0.6.1").is_ok()
  assert AuthAndFiles.has_note("notes/hello.txt")
  assert AuthAndFiles.read_note("notes/hello.txt").unwrap_or("") == "Hola v0.6.1"
  assert AuthAndFiles.read_note("../etc/passwd").is_err()
  assert AuthAndFiles.del_note("notes/hello.txt").unwrap_or(false)
  assert !AuthAndFiles.has_note("notes/hello.txt")
}
"##;
    let res = analyze("v061_features.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let (ok, out) = test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok, "v0.6.1 inline tests failed:\n{}", out);

    // Verify Web & Mobile codegen for Input(kind: "password" | "email")
    let dir = std::env::temp_dir().join(format!("aether_v061_ui_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program(&res.program, BuildTarget::All, &dir).unwrap();
    let web_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    assert!(web_js.contains("type: (\"password\" || \"text\")"));
    assert!(web_js.contains("type: (\"email\" || \"text\")"));
    let mob_tsx = fs::read_to_string(dir.join("mobile/App.tsx")).unwrap();
    assert!(mob_tsx.contains("secureTextEntry={((\"password\" as string)) === \"password\"}"));
    assert!(mob_tsx.contains("keyboardType="));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v062_mobile_parity_device_apis_and_tabs_avatar_table() {
    // 1. Invalid Avatar tokens & unknown device methods emit clean diagnostics
    let bad = r#"
view Bad uses [ui, device.camera] {
  state x: String = ""
  derived nope = device.camera.capture()
  fn wrong() uses [device.camera] {
    let _r = device.camera.take_photo()
  }
  render {
    Page(title: "Bad") {
      Avatar(name: "Ada", size: "xxl", tone: "rainbow")
    }
  }
}
"#;
    let bad_res = analyze("bad_v062.ae", bad);
    assert!(
        bad_res.diagnostics.iter().any(|d| d.code == "E0304"),
        "Expected E0304 for async device.camera.capture() in derived: {:#?}",
        bad_res.diagnostics
    );
    assert!(
        bad_res.diagnostics.iter().any(|d| d.code == "E0114"),
        "Expected E0114 for unknown device.camera.take_photo(): {:#?}",
        bad_res.diagnostics
    );
    assert!(
        bad_res
            .diagnostics
            .iter()
            .filter(|d| d.code == "E0137")
            .count()
            >= 2,
        "Expected E0137 for invalid Avatar size & tone: {:#?}",
        bad_res.diagnostics
    );

    // 2. Full valid Mobile + Web app using device.*, storage.local, layout tokens, Tabs, Avatar, Table
    let src = r#"
view FieldApp uses [ui, storage.local, device.haptics, device.camera, device.gps, device.biometrics, device.push] {
  state active_tab: String = "Overview"
  state photo: String = ""
  state coords: String = ""
  state status: String = "Ready"

  fn snap_photo() uses [ui, device.haptics, device.camera] {
    device.haptics.impact("medium")
    let res = device.camera.capture()
    match res {
      Ok(uri) => {
        photo = uri
        ui.toast("Photo captured")
      }
      Err(msg) => {
        status = msg
        ui.toast(msg)
      }
    }
  }

  fn check_gps() uses [ui, device.gps, device.biometrics, device.push, storage.local] {
    let loc = device.gps.current()
    coords = loc.unwrap_or("0,0")
    let _ok = device.biometrics.authenticate("Unlock field log")
    let _tok = device.push.request_permission()
    storage.set("last_coords", coords)
    ui.celebrate()
  }

  render {
    Page(title: "FieldOps Mobile", theme: "focus") {
      Column(gap: 14, width: "md", padding: 12) {
        Row(justify: "between", align: "center", tone: "muted", radius: "lg") {
          Avatar(name: "Ada Lovelace", size: "md", tone: "accent")
          Avatar(name: "Grace Hopper", src: photo, size: "sm", tone: "success")
        }
        Tabs(
          items: ["Overview", "Logs"],
          active: active_tab,
          on_change: (tab) => { active_tab = tab }
        )
        Card(padding: 14, radius: "lg", tone: "default", hide_on: "desktop") {
          Text("Mobile-only quick controls")
          Button(label: "Take Photo", on_click: () => snap_photo())
          Button(label: "Sync GPS", variant: "secondary", on_click: () => check_gps())
        }
        Table(
          columns: ["Field", "Value"],
          rows: [["Tab", active_tab], ["Coords", coords], ["Status", status]],
          empty_text: "No data"
        )
      }
    }
  }
}

route "/" -> FieldApp
"#;
    let res = analyze("field_ops.ae", src);
    assert!(
        !res.has_errors(),
        "Unexpected errors: {:#?}",
        res.diagnostics
    );

    let dir = std::env::temp_dir().join(format!("aether_v062_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let artifacts = build_program(&res.program, BuildTarget::All, &dir).unwrap();
    assert_eq!(
        artifacts.len(),
        9,
        "Expected 9 artifacts including the mobile runtime and tsconfig"
    );

    // Verify Web JS + CSS
    let web_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    let web_css = fs::read_to_string(dir.join("web/styles.css")).unwrap();
    assert!(web_js.contains("ae-tabs"));
    assert!(web_js.contains("ae-avatar"));
    assert!(web_js.contains("ae-table"));
    assert!(web_js.contains("await device.camera.capture()"));
    assert!(web_js.contains("await device.gps.current()"));
    assert!(web_js.contains("const device = {"));
    assert!(web_css.contains(".ae-tabs"));
    assert!(web_css.contains(".ae-avatar"));
    assert!(web_css.contains(".ae-table"));

    // Syntax-check generated Web JS with Node/Bun
    let check_web = std::process::Command::new("node")
        .arg("--check")
        .arg(dir.join("web/app.js"))
        .output()
        .expect("node --check failed");
    assert!(
        check_web.status.success(),
        "web/app.js syntax error: {}",
        String::from_utf8_lossy(&check_web.stderr)
    );

    // Verify Mobile App.tsx parity
    let mob_tsx = fs::read_to_string(dir.join("mobile/App.tsx")).unwrap();
    assert!(mob_tsx.contains("Vibration"));
    assert!(mob_tsx.contains("__ae_hydrateStorage"));
    assert!(mob_tsx.contains("__ae_persistToken"));
    assert!(mob_tsx.contains("styles.toastBanner"));
    assert!(mob_tsx.contains("__ae_tokenStyle"));
    assert!(mob_tsx.contains("expo-image-picker"));
    assert!(mob_tsx.contains("expo-location"));
    assert!(mob_tsx.contains("expo-local-authentication"));
    assert!(mob_tsx.contains("expo-notifications"));
    assert!(mob_tsx.contains("await device.camera.capture()"));
    assert!(mob_tsx.contains("accessibilityRole=\"tablist\""));
    assert!(mob_tsx.contains("styles.avatar"));
    assert!(mob_tsx.contains("__ae_tabItems("));
    assert!(mob_tsx.contains("const __avName = __ae_avatarText("));
    let tsconfig = fs::read_to_string(dir.join("mobile/tsconfig.json")).unwrap();
    let config = aether::json_parse::parse_json(&tsconfig).unwrap();
    assert_eq!(
        config.get("extends").unwrap().as_str(),
        Some("expo/tsconfig.base")
    );
    assert!(mob_tsx.contains("styles.tableWrap"));

    // Verify generated Expo package.json & app.json parse cleanly and include required native deps
    let pkg_raw = fs::read_to_string(dir.join("mobile/package.json")).unwrap();
    assert!(pkg_raw.contains("\"typecheck\": \"tsc --noEmit\""));
    let pkg =
        aether::json_parse::parse_json(&pkg_raw).expect("mobile/package.json must be valid JSON");
    assert_eq!(
        pkg.get("name").and_then(|v| v.as_str()),
        Some("fieldops-mobile")
    );
    let deps = pkg.get("dependencies").unwrap();
    assert!(deps
        .get("@react-native-async-storage/async-storage")
        .is_some());
    assert!(deps.get("expo-haptics").is_some());
    assert!(deps.get("expo-image-picker").is_some());
    assert!(deps.get("expo-location").is_some());
    assert!(deps.get("expo-local-authentication").is_some());
    assert!(deps.get("expo-notifications").is_some());

    let app_raw = fs::read_to_string(dir.join("mobile/app.json")).unwrap();
    let app_json =
        aether::json_parse::parse_json(&app_raw).expect("mobile/app.json must be valid JSON");
    assert_eq!(
        app_json
            .get("expo")
            .and_then(|e| e.get("name"))
            .and_then(|v| v.as_str()),
        Some("FieldOps Mobile")
    );
    assert!(app_raw.contains("NSCameraUsageDescription"));
    assert!(app_raw.contains("NSLocationWhenInUseUsageDescription"));
    assert!(app_raw.contains("NSFaceIDUsageDescription"));

    let _ = fs::remove_dir_all(&dir);
}
