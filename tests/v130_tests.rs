mod support;

use std::fs;
use std::net::TcpListener;
use std::process::{Command, Stdio};

use aether::codegen::{build_program, mobile, test_runner, web, BuildTarget};
use aether::json_parse::parse_json;
use aether::mcp::McpServer;
use aether::sdk::{emit_sdk, SdkLang};
use aether::{analyze, analyze_file};

fn pick_runtime() -> &'static str {
    if let Ok(forced) = std::env::var("AETHER_TEST_RUNTIME") {
        if forced == "node" {
            return "node";
        }
        if forced == "bun" {
            return "bun";
        }
    }
    if Command::new("bun").arg("--version").output().is_ok() {
        "bun"
    } else {
        "node"
    }
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().unwrap().port()
}

#[test]
fn v130_queues_workers_retries_dead_letters_email_crypto_and_cookies() {
    let src = r#"
service Ops {
  fn enqueue_welcome(addr: String) -> String uses [db.write] {
    return queue.enqueue("welcome", addr)
  }

  fn enqueue_flaky(payload: String) -> String uses [db.write] {
    return queue.enqueue("always-fail", payload)
  }

  @worker "welcome"
  @retries 2
  fn welcome_worker(addr: String) -> Result<String, String> uses [net] {
    return email.send(to: addr, subject: "Welcome to Aether", body: "Hello!")
  }

  @worker "always-fail"
  @retries 2
  fn fail_worker(payload: String) -> Result<String, String> {
    return err("permanent failure for {payload}")
  }

  fn roundtrip_secret(msg: String) -> Result<String, String> uses [secrets] {
    let ct = crypto.encrypt(msg)?
    return crypto.decrypt(ct)
  }

  fn read_session_cookie() -> Option<String> {
    return http.cookie("ae_sid")
  }
}

test "durable queue + @worker + retries + dead_letters + email + crypto + http.cookie" {
  // 1. Successful queued email worker
  let jid = Ops.enqueue_welcome("dev@aether.dev")
  assert jid.starts_with("job-")
  assert queue.pending("welcome") == 1

  // 2. Failing worker moves to dead-letter queue after 2 retries
  let _ = Ops.enqueue_flaky("bad-job")
  let processed = queue.drain()
  assert processed == 2
  assert queue.pending("welcome") == 0
  assert queue.dead_letters("always-fail") == 1
  assert email.sent() == 1
  assert email.last_to().unwrap_or("") == "dev@aether.dev"
  assert email.last_subject().unwrap_or("") == "Welcome to Aether"

  // 3. Universal crypto + server AES-256-GCM encrypt/decrypt
  let digest = crypto.sha256("aether")
  assert digest.len() == 64
  let b64 = crypto.base64_encode("hello aether")
  assert crypto.base64_decode(b64).unwrap() == "hello aether"
  assert crypto.uuid().len() == 36
  let decrypted = Ops.roundtrip_secret("top-secret-token-42").unwrap()
  assert decrypted == "top-secret-token-42"
  assert crypto.decrypt("v1.tampered.tag.data").is_err()

  // 4. http.cookie parsing
  http.set_header("Cookie", "theme=dark; ae_sid=sess_987; lang=es")
  assert Ops.read_session_cookie().unwrap_or("") == "sess_987"
}
"#;
    let res = analyze("v13_ops.ae", src);
    assert!(!res.has_errors(), "v13 ops diags: {:?}", res.diagnostics);

    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("run v13 ops tests");
    assert!(ok, "v13 ops inline tests failed:\n{}", output);

    // Ensure crypto.encrypt is blocked inside client view via E0301 (server-only 'secrets')
    let leak = r#"
view BadView uses [ui] {
  fn leak() { let _ = crypto.encrypt("x") }
  render { Text("no") }
}
"#;
    let leak_res = analyze("leak_crypto.ae", leak);
    assert!(
        leak_res.diagnostics.iter().any(|d| d.code == "E0301"),
        "expected E0301 when view calls crypto.encrypt, got: {:?}",
        leak_res.diagnostics
    );
}

#[test]
fn v130_live_queues_mailbox_and_sdk_ts_python_e2e() {
    let res = analyze_file("apps/ai-studio.ae").expect("analyze ai-studio");
    assert!(!res.has_errors(), "diags: {:?}", res.diagnostics);

    // 1. Generate TypeScript & Python SDKs and validate syntax
    let ts_sdk = emit_sdk(&res.program, SdkLang::TypeScript);
    let py_sdk = emit_sdk(&res.program, SdkLang::Python);
    assert!(ts_sdk.contains("export interface KnowledgeDoc"));
    assert!(ts_sdk.contains("readonly StudioApi ="));
    assert!(ts_sdk.contains("notify_digest:"));
    assert!(py_sdk.contains("class KnowledgeDoc:"));
    assert!(py_sdk.contains("class AetherClient:"));
    assert!(py_sdk.contains("def notify_digest("));

    // Verify Python syntax compiles cleanly via python3 -m py_compile if available
    let out_dir = std::env::temp_dir().join(format!("aether_v130_live_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);
    build_program(&res.program, BuildTarget::Server, &out_dir).expect("build server");
    let py_path = out_dir.join("aether_client.py");
    fs::write(&py_path, &py_sdk).unwrap();
    if Command::new("python3").arg("--version").output().is_ok() {
        let py_chk = Command::new("python3")
            .args(["-m", "py_compile", py_path.to_str().unwrap()])
            .output()
            .expect("py_compile");
        assert!(
            py_chk.status.success(),
            "Python SDK syntax invalid: {}",
            String::from_utf8_lossy(&py_chk.stderr)
        );
    }

    // 2. Boot live server and hit /_aether/queues, /_aether/mailbox, and notify worker!
    let port = free_port();
    let rt = pick_runtime();
    let mut child = Command::new(rt)
        .arg(out_dir.join("server/server.mjs"))
        .env("PORT", port.to_string())
        .env("AETHER_DB_MEMORY", "1")
        .env_remove("RESEND_API_KEY")
        .env_remove("SENDGRID_API_KEY")
        .env_remove("POSTMARK_TOKEN")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn server");

    support::wait_for_server(&mut child, port);

    let script = format!(
        r#"
const base = "http://127.0.0.1:{port}";
const h = await fetch(base + "/_aether/health").then(r => r.json());
if (h.queues !== "/_aether/queues" || h.mailbox !== "/_aether/mailbox" || h.workers < 1) {{
  throw new Error("bad v1.3 health: " + JSON.stringify(h));
}}

// Enqueue notification job via REST endpoint
const enq = await fetch(base + "/api/studio/notify", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ recipient: "ceo@aether.dev" }}),
}}).then(r => r.json());
if (!String(enq).startsWith("job-")) throw new Error("expected job id, got: " + JSON.stringify(enq));

// Wait for background @worker poller (250ms interval) to drain it into dev mailbox
await new Promise(r => setTimeout(r, 550));

const q = await fetch(base + "/_aether/queues").then(r => r.json());
if (q.completed < 1) throw new Error("worker did not complete job: " + JSON.stringify(q));

const mb = await fetch(base + "/_aether/mailbox").then(r => r.json());
if (mb.count < 1 || mb.messages[0].to !== "ceo@aether.dev") {{
  throw new Error("mailbox missing delivered email: " + JSON.stringify(mb));
}}
console.log("V13_LIVE_OK", q.completed, mb.count);
"#,
        port = port
    );

    let out = Command::new(rt)
        .arg("-e")
        .arg(&script)
        .output()
        .expect("run v13 live check");
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&out_dir);

    assert!(
        out.status.success(),
        "v1.3 live queue/mailbox check failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn v130_chart_svg_accordion_ui_and_sdk_tool() {
    let res = analyze_file("apps/ai-studio.ae").expect("analyze ai-studio");
    assert!(!res.has_errors(), "diags: {:?}", res.diagnostics);

    let web_bundle = web::emit_web(&res.program);
    assert!(web_bundle.js.contains("__ae_renderChart("));
    assert!(web_bundle.js.contains("ae-accordion"));
    assert!(web_bundle.js.contains("createElementNS"));
    assert!(web_bundle.css.contains(".ae-chart-svg"));

    let mobile_tsx = mobile::emit_mobile(&res.program);
    assert!(mobile_tsx.contains("styles.chartBox"));
    assert!(mobile_tsx.contains("styles.accordion"));

    let mut mcp = McpServer::new();
    let list_req = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let list_json = parse_json(&mcp.handle_message(&list_req).unwrap()).unwrap();
    let tools = list_json
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(|t| t.as_arr())
        .unwrap();
    assert_eq!(
        tools.len(),
        23,
        "expected 23 MCP tools, got {}",
        tools.len()
    );
    assert!(tools
        .iter()
        .any(|t| t.get("name").and_then(|n| n.as_str()) == Some("aether_sdk")));

    let sdk_req = parse_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aether_sdk","arguments":{"file":"apps/ai-studio.ae","lang":"ts"}}}"#,
    )
    .unwrap();
    let sdk_resp = mcp.handle_message(&sdk_req).unwrap();
    assert!(
        sdk_resp.contains("export class AetherClient") && !sdk_resp.contains("\"isError\":true")
    );
}
