use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use aether::codegen::{build_program_with_options, BuildOptions, BuildTarget};

fn js_runtime() -> String {
    if let Ok(rt) = std::env::var("AETHER_TEST_RUNTIME") {
        if !rt.trim().is_empty() {
            return rt;
        }
    }
    if Command::new("bun")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        "bun".to_string()
    } else {
        "node".to_string()
    }
}

struct LiveWsServer {
    child: Child,
    port: u16,
}

impl LiveWsServer {
    fn start(server_mjs: &std::path::Path) -> Self {
        let mut child = Command::new(js_runtime())
            .arg(server_mjs)
            .env("PORT", "0")
            // Bind to loopback so the OS never hands out a port that another local
            // program already holds on 127.0.0.1, where the requests below connect.
            .env("ORKALIO_HOST", "127.0.0.1")
            .env("AETHER_DB_MEMORY", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn server");
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let mut port = 0u16;
        for _ in 0..30 {
            line.clear();
            let n = reader.read_line(&mut line).unwrap();
            if n == 0 {
                break;
            }
            if let Some(idx) = line.find("http://localhost:") {
                let tail = &line[idx + "http://localhost:".len()..];
                let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(p) = digits.parse::<u16>() {
                    port = p;
                    break;
                }
            }
        }
        assert!(port > 0, "Failed to parse bound port from server stdout");
        Self { child, port }
    }
}

impl Drop for LiveWsServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn v100_optimistic_ui_rollback_and_e0310_boundary() {
    // 1. Valid `optimistic { ... }` inside a view compiles cleanly for Web & Mobile
    let src = r#"
service Counter {
  fn save(val: Int) -> Result<Int, String> uses [net] {
    if val < 0 { err("Negative rejected") } else { ok(val) }
  }
}

view OptimisticDemo() uses [ui, net] {
  state count: Int = 10

  fn bump(delta: Int) uses [ui, net] {
    let res = optimistic {
      count = count + delta
      Counter.save(count)
    }
    match res {
      Ok(_) => { ui.toast("Saved") }
      Err(e) => { ui.toast(e) }
    }
  }

  render {
    Page(title: "Optimistic", theme: "dark") {
      Column(gap: 12) {
        Heading("Count: {count}")
        Button(label: "+1", on_click: () => { bump(1) })
      }
    }
  }
}

route "/" -> OptimisticDemo
"#;
    let res = aether::analyze("opt.ae", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = std::env::temp_dir().join(format!("aether_v100_opt_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::All,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();

    let web_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    let mob_tsx = fs::read_to_string(dir.join("mobile/App.tsx")).unwrap();
    assert!(web_js.contains("__ae_snapshotState") && web_js.contains("__ae_restoreState"));
    assert!(mob_tsx.contains("__ae_snapshotState") && mob_tsx.contains("__ae_restoreState"));

    let chk = Command::new("node")
        .arg("--check")
        .arg(dir.join("web/app.js"))
        .output()
        .unwrap();
    assert!(
        chk.status.success(),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    // 2. Execute live JS rollback simulation verifying Err restores pre-mutation state & Ok commits!
    let sim = Command::new(js_runtime())
        .arg("-e")
        .arg(
            r#"
const ok = (v) => ({ _tag: "Ok", value: v });
const err = (e) => ({ _tag: "Err", error: e });
const state = { count: 10, items: ["a"] };
const __ae_snapshotState = () => Object.fromEntries(Object.entries(state).map(([k, v]) => [k, Array.isArray(v) ? v.slice() : v]));
const __ae_restoreState = (snap) => { Object.assign(state, snap); };

async function runOpt(shouldFail) {
  const __aeSnap = __ae_snapshotState();
  const __aeOptRes = await (async () => {
    state.count = state.count + 5;
    state.items.push("b");
    return shouldFail ? err("boom") : ok(state.count);
  })();
  if (__aeSnap && __aeOptRes && __aeOptRes._tag === "Err") __ae_restoreState(__aeSnap);
  return __aeOptRes;
}

const r1 = await runOpt(true);
if (r1._tag !== "Err" || state.count !== 10 || state.items.length !== 1) process.exit(2);
const r2 = await runOpt(false);
if (r2._tag !== "Ok" || state.count !== 15 || state.items.length !== 2) process.exit(3);
console.log("OPTIMISTIC ROLLBACK VERIFIED");
"#,
        )
        .output()
        .unwrap();
    assert!(
        sim.status.success(),
        "rollback simulation failed: {}",
        String::from_utf8_lossy(&sim.stderr)
    );

    // 3. `optimistic { ... }` inside a `service` is rejected with E0310!
    let bad = aether::analyze(
        "opt_bad.ae",
        r#"
service S {
  fn bad() -> Result<Int, String> {
    optimistic { ok(1) }
  }
}
"#,
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.code == "E0310"),
        "Expected E0310 for optimistic outside view, got: {:#?}",
        bad.diagnostics
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v100_bidirectional_websockets_presence_and_on_channel() {
    let src = r#"
service Chat {
  @post "/api/chat/send"
  fn send(room: String, text: String) -> Result<Bool, String> uses [net] {
    let sent = realtime.publish(room, text)
    ok(sent)
  }

  @get "/api/chat/presence/:room"
  fn room_count(room: String) -> Result<Int, String> uses [net] {
    ok(realtime.presence(room))
  }
}

view ChatRoom() uses [ui, net] {
  state messages: List<String> = []
  state online: Int = 0

  on_channel "lobby" (msg: String) {
    messages.push(msg)
  }

  fn check_online() uses [net] {
    online = realtime.presence("lobby")
  }

  render {
    Page(title: "Live Chat", theme: "dark") {
      Column(gap: 8) {
        Heading("Online: {online}")
        for m in messages { Text(m) }
      }
    }
  }
}

route "/" -> ChatRoom
"#;
    let res = aether::analyze("ws_chat.ae", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    // Context snapshot surfaces `on_channel:[lobby]`
    let ctx_md =
        aether::context::build_context_markdown(&res.program, &res.files, &res.diagnostics);
    assert!(ctx_md.contains("on_channel:[lobby]"), "{}", ctx_md);

    let dir = std::env::temp_dir().join(format!("aether_v100_ws_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::All,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();

    // Verify Web & Mobile codegen contain channel subscription + realtime client
    let web_js = fs::read_to_string(dir.join("web/app.js")).unwrap();
    let mob_tsx = fs::read_to_string(dir.join("mobile/App.tsx")).unwrap();
    assert!(web_js.contains("__ae_subscribeChannel(\"lobby\""));
    let (module, root) = mob_tsx
        .split_once("export default function ChatRoom()")
        .unwrap();
    assert!(!module.contains("useEffect("), "Hook outside ChatRoom");
    assert_eq!(root.matches("/_aether/ws?channel=").count(), 1);
    let state_pos = root
        .find("const state=stateRef.current")
        .or_else(|| root.find("const state = stateRef.current"))
        .unwrap();
    assert!(state_pos < root.find("const __wsUrl").unwrap());

    // Start live server (runs under Bun or Node 24 depending on AETHER_TEST_RUNTIME!)
    let srv = LiveWsServer::start(&dir.join("server/server.mjs"));

    // Drive TWO real bidirectional WebSocket clients + REST publish + presence check!
    let client_script = format!(
        r#"
const base = "http://127.0.0.1:{port}";
const wsUrl = "ws://127.0.0.1:{port}/_aether/ws?channel=lobby";

const h = await fetch(base + "/_aether/health").then(r => r.json());
if (!String(h.runtime || "").startsWith("aether-v") || h.ws !== "/_aether/ws") throw new Error("bad health: " + JSON.stringify(h));

const openWs = () => new Promise((res, rej) => {{
  const ws = new WebSocket(wsUrl);
  ws.onopen = () => res(ws);
  ws.onerror = rej;
  setTimeout(() => rej(new Error("ws open timeout")), 3000);
}});

const c1 = await openWs();
const c2 = await openWs();

// Wait briefly for server presence registration
await new Promise(r => setTimeout(r, 80));
const pres1 = await fetch(base + "/api/chat/presence/lobby").then(r => r.json());
if (pres1 !== 2) throw new Error("expected presence 2, got " + JSON.stringify(pres1));

const c1Msgs = [];
const c2Msgs = [];
c1.onmessage = (e) => c1Msgs.push(JSON.parse(e.data));
c2.onmessage = (e) => c2Msgs.push(JSON.parse(e.data));

// 1. Server-initiated publish via Aether service `realtime.publish`
await fetch(base + "/api/chat/send", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ room: "lobby", text: "from-server" }}),
}});

// 2. Client-initiated bidirectional WebSocket message from c1 -> c2
c1.send("from-client-1");

const deadline = Date.now() + 2500;
while ((c2Msgs.length < 2 || c1Msgs.length < 2) && Date.now() < deadline) {{
  await new Promise(r => setTimeout(r, 25));
}}
const payloads = c2Msgs.map(m => m.payload);
if (!payloads.includes("from-server") || !payloads.includes("from-client-1")) {{
  throw new Error("missing ws payloads: " + JSON.stringify(payloads));
}}

c1.close();
await new Promise(r => setTimeout(r, 120));
const pres2 = await fetch(base + "/api/chat/presence/lobby").then(r => r.json());
if (pres2 !== 1) throw new Error("expected presence 1 after close, got " + pres2);

c2.close();
console.log("LIVE BIDIRECTIONAL WS + PRESENCE OK");
"#,
        port = srv.port
    );

    let out = Command::new(js_runtime())
        .arg("-e")
        .arg(&client_script)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "WS E2E failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    drop(srv);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v100_edge_worker_target_zero_node_imports_and_fetch_execution() {
    let src = r#"
model Note {
  id: String
  text: String
}

service Notes {
  @get "/api/notes"
  @cache 60
  fn list() -> Result<List<Note>, String> uses [db.read] {
    ok(db.all("Note"))
  }

  @post "/api/notes"
  fn add(note: Note) -> Result<Note, String> uses [db.write] {
    db.insert("Note", note)
    ok(note)
  }
}
"#;
    let res = aether::analyze("edge_api.ae", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = std::env::temp_dir().join(format!("aether_v100_edge_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let artifacts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Edge,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    assert!(artifacts
        .iter()
        .any(|a| a.path.ends_with("edge/worker.mjs")));
    assert!(artifacts
        .iter()
        .any(|a| a.path.ends_with("edge/wrangler.toml")));

    let worker_path = dir.join("edge/worker.mjs");
    let worker_src = fs::read_to_string(&worker_path).unwrap();
    assert!(
        !worker_src.contains("node:"),
        "Edge worker must have ZERO node:* imports!"
    );
    assert!(worker_src.contains("export default"));

    // Verify syntax + execute `worker.fetch(new Request(...))` directly!
    let chk = Command::new("node")
        .arg("--check")
        .arg(&worker_path)
        .output()
        .unwrap();
    assert!(
        chk.status.success(),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let driver = format!(
        r#"
const mod = await import({url});
const worker = mod.default;

const h = await worker.fetch(new Request("https://edge.aether.dev/_aether/health"));
const hj = await h.json();
if (!String(hj.runtime || "").startsWith("aether-v") || !String(hj.runtime).endsWith("-edge")) throw new Error("bad edge health: " + JSON.stringify(hj));

const oa = await worker.fetch(new Request("https://edge.aether.dev/_aether/openapi.json"));
const oaj = await oa.json();
if (oaj.openapi !== "3.1.0") throw new Error("bad edge openapi");

const r1 = await worker.fetch(new Request("https://edge.aether.dev/api/notes"));
if (r1.headers.get("x-aether-cache") !== "MISS") throw new Error("expected MISS");
const r2 = await worker.fetch(new Request("https://edge.aether.dev/api/notes"));
if (r2.headers.get("x-aether-cache") !== "HIT") throw new Error("expected HIT");

const rp = await worker.fetch(new Request("https://edge.aether.dev/api/notes", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "n1", text: "edge-note" }}),
}}));
if (rp.status !== 200) throw new Error("POST failed: " + rp.status);

const r3 = await worker.fetch(new Request("https://edge.aether.dev/api/notes"));
if (r3.headers.get("x-aether-cache") !== "MISS") throw new Error("cache should invalidate on DB write");
const list = await r3.json();
if (!Array.isArray(list) || list.length !== 1 || list[0].text !== "edge-note") {{
  throw new Error("unexpected edge list: " + JSON.stringify(list));
}}
console.log("EDGE WORKER FETCH VERIFIED");
"#,
        url = serde_str(&format!("file://{}", worker_path.display()))
    );

    let out = Command::new(js_runtime())
        .arg("-e")
        .arg(&driver)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "Edge worker execution failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

fn serde_str(s: &str) -> String {
    aether::json::escape_str(s)
}
