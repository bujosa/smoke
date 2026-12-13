use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use aether::analyze;
use aether::codegen::{build_program, BuildTarget};

fn orkalio_bin() -> &'static str {
    env!("CARGO_BIN_EXE_orkalio")
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn http_request(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let req = if let Some(b) = body {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
            b.len()
        )
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
    };
    stream.write_all(req.as_bytes()).expect("write");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read");
    let (head, body_part) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    (status, body_part.to_string())
}

#[test]
fn rest_option_serialization_and_unit_enum_query_params_work_end_to_end() {
    let src = r#"
enum Severity {
  Low,
  High,
  Critical
}

model Incident {
  id: String
  title: String
  severity: Severity
  assignee: Option<String> = none
}

service Incidents {
  @get "/api/incidents"
  fn list(severity: Option<Severity>) -> List<Incident> uses [db.read] {
    let rows = db.all("Incident")
    match severity {
      some(sev) => rows.filter((r) => r.severity == sev)
      none => rows
    }
  }

  @get "/api/incidents/by/:severity"
  fn by_severity(severity: Severity) -> List<Incident> uses [db.read] {
    db.all("Incident").filter((r) => r.severity == severity)
  }

  @post "/api/incidents"
  fn create(title: String, severity: Severity) -> Result<Incident, String> uses [db.write] {
    ok(db.insert("Incident", Incident(id: crypto.uuid(), title: title, severity: severity)))
  }

  @patch "/api/incidents/:id/assign"
  fn assign(id: String, assignee: String) -> Result<Incident, String> uses [db.read, db.write] {
    let existing = db.find("Incident", id).ok_or("Incident not found")?
    ok(db.update("Incident", id, existing.with(assignee: some(assignee))))
  }
}

test "unit enum parse and to_string work cleanly" {
  assert Severity.High.to_string() == "High"
  assert Severity.parse("Critical") == some(Severity.Critical)
  assert Severity.parse("Unknown").is_none()
  let created = Incidents.create("DB down", Severity.Critical).unwrap()
  assert Incidents.list(some(Severity.Critical)).len() == 1
  assert Incidents.list(some(Severity.Low)).is_empty()
  assert Incidents.by_severity(Severity.Critical).len() == 1
  let assigned = Incidents.assign(created.id, "alice").unwrap()
  assert assigned.assignee == some("alice")
}
"#;

    let res = analyze("incidents.oki", src);
    assert!(
        res.diagnostics.is_empty(),
        "expected 0 diagnostics, got: {:#?}",
        res.diagnostics
    );

    let tmp = std::env::temp_dir().join(format!("orkalio_erg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let app_path = tmp.join("incidents.oki");
    std::fs::write(&app_path, src).unwrap();

    // Run inline tests via CLI
    let test_out = Command::new(orkalio_bin())
        .args(["test", app_path.to_str().unwrap()])
        .output()
        .expect("orkalio test");
    assert!(
        test_out.status.success(),
        "orkalio test failed:\n{}\n{}",
        String::from_utf8_lossy(&test_out.stdout),
        String::from_utf8_lossy(&test_out.stderr)
    );

    // Build server and test live REST + RPC wire formats on Node
    let out_dir = tmp.join("dist");
    let build = build_program(&res.program, BuildTarget::Server, &out_dir).expect("build server");
    let server_js = build
        .iter()
        .find(|a| a.path.ends_with("server.mjs"))
        .expect("server.mjs")
        .path
        .clone();

    let port = free_port();
    let mut child = Command::new("node")
        .arg(&server_js)
        .env("PORT", port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("AETHER_DB_PATH", tmp.join("test.db"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn node server");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }

    // 1. POST creates incident and REST returns plain `"assignee":null` (matching OpenAPI!)
    let (st, created_body) = http_request(
        port,
        "POST",
        "/api/incidents",
        Some(r#"{"title":"Pool full","severity":"Critical"}"#),
    );
    assert_eq!(st, 200, "POST body: {created_body}");
    assert!(
        created_body.contains(r#""assignee":null"#),
        "REST Option::None must serialize as JSON null, got: {created_body}"
    );
    assert!(
        !created_body.contains(r#""_tag""#),
        "REST response must not leak Option _tag wrapper: {created_body}"
    );

    let id = created_body
        .split(r#""id":""#)
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("extract id")
        .to_string();

    // 2. PATCH assigns and REST returns plain `"assignee":"alice"`
    let (st, assigned_body) = http_request(
        port,
        "PATCH",
        &format!("/api/incidents/{id}/assign"),
        Some(r#"{"assignee":"alice"}"#),
    );
    assert_eq!(st, 200, "PATCH body: {assigned_body}");
    assert!(
        assigned_body.contains(r#""assignee":"alice""#),
        "REST Option::Some must serialize as plain value, got: {assigned_body}"
    );
    assert!(!assigned_body.contains(r#""_tag""#), "{assigned_body}");

    // 3. GET with valid unit enum query param
    let (st, list_crit) = http_request(port, "GET", "/api/incidents?severity=Critical", None);
    assert_eq!(st, 200, "{list_crit}");
    assert!(list_crit.contains("Pool full"), "{list_crit}");
    assert!(list_crit.contains(r#""assignee":"alice""#), "{list_crit}");

    let (st, list_low) = http_request(port, "GET", "/api/incidents?severity=Low", None);
    assert_eq!(st, 200, "{list_low}");
    assert_eq!(list_low.trim(), "[]");

    // 4. GET with invalid unit enum query param -> 400
    let (st, bad_body) = http_request(port, "GET", "/api/incidents?severity=Bogus", None);
    assert_eq!(st, 400, "expected 400 for invalid enum variant: {bad_body}");

    // 5. GET with unit enum path param
    let (st, by_sev) = http_request(port, "GET", "/api/incidents/by/Critical", None);
    assert_eq!(st, 200, "{by_sev}");
    assert!(by_sev.contains("Pool full"), "{by_sev}");

    // 6. Internal RPC keeps tagged Option format for compiled web/mobile clients
    let (st, rpc_body) = http_request(
        port,
        "POST",
        "/_orkalio/rpc/Incidents/list",
        Some(r#"{"args":[{"_tag":"None"}]}"#),
    );
    assert_eq!(st, 200, "{rpc_body}");
    assert!(
        rpc_body.contains(r#""assignee":{"_tag":"Some","value":"alice"}"#),
        "RPC must preserve tagged Option format: {rpc_body}"
    );

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn payload_enum_rejected_in_get_query_and_parse_with_clear_hints() {
    let src = r#"
enum Event {
  Ping,
  Data(Int)
}

service Events {
  @get "/api/events"
  fn list(kind: Option<Event>) -> Int {
    match kind {
      some(_) => 1
      none => 0
    }
  }
}

fn bad_parse() -> Option<Event> {
  Event.parse("Ping")
}
"#;
    let res = analyze("events.oki", src);
    let e0138 = res
        .diagnostics
        .iter()
        .find(|d| d.code == "E0138")
        .expect("expected E0138 for payload enum in @get query");
    assert!(
        e0138
            .hint
            .as_deref()
            .unwrap_or("")
            .contains("Payload enums"),
        "expected payload enum hint, got: {e0138:#?}"
    );
    assert!(
        res.diagnostics.iter().any(|d| d.code == "E0122"),
        "expected E0122 for Event.parse on payload enum: {:#?}",
        res.diagnostics
    );
}

#[test]
fn ui_prop_validation_select_on_change_and_page_lang() {
    let valid_src = r#"
view Board uses [ui] {
  state choice: String = "All"
  state last: String = ""

  fn on_pick(v: String) { last = v }

  render {
    Page(title: "Bonjour", lang: "fr", theme: "focus") {
      Column(gap: 12, width: "md") {
        Banner(text: "Alert", tone: "danger")
        Badge(text: "Info", tone: "info")
        Row(align: "end", justify: "between") {
          Select(value: bind choice, options: ["All", "Open"], on_change: (v) => on_pick(v))
          Button(label: "Save", variant: "primary", size: "sm", on_click: () => on_pick(choice))
        }
      }
    }
  }
}
route "/" -> Board
"#;
    let res = analyze("board.oki", valid_src);
    assert!(
        res.diagnostics.is_empty(),
        "expected 0 diagnostics, got: {:#?}",
        res.diagnostics
    );

    let tmp = std::env::temp_dir().join(format!("orkalio_ui_erg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    build_program(&res.program, BuildTarget::All, &tmp).expect("build all");

    let html = std::fs::read_to_string(tmp.join("web/index.html")).unwrap();
    assert!(
        html.contains(r#"<html lang="fr""#),
        "expected lang=\"fr\" in HTML: {html}"
    );
    let app_js = std::fs::read_to_string(tmp.join("web/app.js")).unwrap();
    assert!(
        app_js.contains("document.documentElement.lang"),
        "expected runtime lang update in app.js"
    );
    assert!(
        app_js.contains("on_pick"),
        "expected Select on_change handler in app.js"
    );
    let css = std::fs::read_to_string(tmp.join("web/styles.css")).unwrap();
    assert!(
        css.contains(".ae-badge-info"),
        "expected .ae-badge-info CSS"
    );
    assert!(
        css.contains(".ae-banner-danger"),
        "expected .ae-banner-danger CSS"
    );
    let mobile_tsx = std::fs::read_to_string(tmp.join("mobile/App.tsx")).unwrap();
    assert!(
        mobile_tsx.contains("on_pick"),
        "expected Select on_change handler in mobile App.tsx"
    );
    let _ = std::fs::remove_dir_all(&tmp);

    // Default lang without `lang:` prop should be "en"
    let default_src = r#"
view Home uses [ui] {
  render { Page(title: "Hello") { Heading("Hi") } }
}
route "/" -> Home
"#;
    let default_res = analyze("default.oki", default_src);
    assert!(default_res.diagnostics.is_empty());
    let tmp_def = std::env::temp_dir().join(format!("orkalio_ui_def_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_def);
    build_program(&default_res.program, BuildTarget::Web, &tmp_def).expect("build web");
    let def_html = std::fs::read_to_string(tmp_def.join("web/index.html")).unwrap();
    assert!(
        def_html.contains(r#"<html lang="en""#),
        "expected default lang=\"en\": {def_html}"
    );
    let _ = std::fs::remove_dir_all(&tmp_def);

    // Invalid literal tokens should fail with E0137 and list allowed values
    let invalid_src = r#"
view Bad uses [ui] {
  render {
    Page(title: "Bad") {
      Row(align: "diagonal") {
        Badge(text: "X", tone: "purple")
        Banner(text: "Y", tone: "magenta")
        Button(label: "Z", variant: "neon", size: "giant")
      }
    }
  }
}
route "/" -> Bad
"#;
    let bad_res = analyze("bad.oki", invalid_src);
    let e0137_count = bad_res
        .diagnostics
        .iter()
        .filter(|d| d.code == "E0137")
        .count();
    assert_eq!(
        e0137_count, 5,
        "expected 5 E0137 diagnostics, got: {:#?}",
        bad_res.diagnostics
    );
}

#[test]
fn help_ui_and_modular_spec_cli_and_mcp_work() {
    let run = |args: &[&str]| -> String {
        let out = Command::new(orkalio_bin())
            .args(args)
            .output()
            .expect("run orkalio");
        assert!(
            out.status.success(),
            "orkalio {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };

    // help ui JSON includes prop_details with types and allowed values
    let btn_json = run(&["help", "ui", "Button", "--json"]);
    assert!(btn_json.contains(r#""prop_details""#), "{btn_json}");
    assert!(btn_json.contains(r#""primary""#), "{btn_json}");
    assert!(btn_json.contains(r#""secondary""#), "{btn_json}");

    let select_text = run(&["help", "ui", "Select"]);
    assert!(
        select_text.contains("on_change: Action<String>"),
        "{select_text}"
    );
    let page_text = run(&["help", "ui", "Page"]);
    assert!(page_text.contains("lang: String"), "{page_text}");

    // Modular spec slices
    let full = run(&["spec"]);
    let fullstack = run(&["spec", "--fullstack"]);
    let service = run(&["spec", "--service"]);
    let ui = run(&["spec", "--ui"]);

    assert!(fullstack.contains("## Core Rules"));
    assert!(fullstack.contains("## Backend APIs"));
    assert!(fullstack.contains("view Board uses [ui, net]"));
    assert!(!fullstack.contains("aether video") && !fullstack.contains("orkalio video"));
    assert!(
        fullstack.len() < full.len(),
        "fullstack ({}) must be smaller than full ({})",
        fullstack.len(),
        full.len()
    );

    assert!(service.contains("## Backend APIs"));
    assert!(!service.contains("## UI Primitives"));
    assert!(service.len() < fullstack.len());

    assert!(ui.contains("## UI Primitives"));
    assert!(ui.contains("view Board uses [ui, net]"));
    assert!(!ui.contains("## Backend APIs"));
    assert!(ui.len() < full.len() / 2);

    // MCP aether_spec section + aether_ui prop_details
    let mcp_input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"orkalio_spec","arguments":{"section":"fullstack"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"orkalio_ui","arguments":{"component":"Banner"}}}"#,
        "\n"
    );
    let mut mcp = Command::new(orkalio_bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn mcp");
    mcp.stdin
        .take()
        .unwrap()
        .write_all(mcp_input.as_bytes())
        .unwrap();
    let mcp_out = mcp.wait_with_output().unwrap();
    let stdout = String::from_utf8(mcp_out.stdout).unwrap();
    assert!(stdout.contains("view Board uses [ui, net]"), "{stdout}");
    assert!(stdout.contains("prop_details"), "{stdout}");
    assert!(stdout.contains("danger"), "{stdout}");
}
