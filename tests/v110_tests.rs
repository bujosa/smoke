mod support;

use std::fs;
use std::net::TcpListener;
use std::process::{Command, Stdio};

use aether::analyze;
use aether::bench::{format_bench_human, format_bench_json, run_benchmark};
use aether::codegen::{build_program, test_runner, web, BuildTarget};
use aether::json_parse::parse_json;
use aether::mcp::McpServer;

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
fn v110_ai_stdlib_extract_embed_cosine_mock_and_boundaries() {
    // 1. E0301: ai.* is server-only and blocked inside client views
    let bad_view = r#"
view LeakView uses [ui] {
  fn bad() {
    let _ = ai.complete("hi")
  }
  render { Text("no") }
}
"#;
    let res_view = analyze("leak.ae", bad_view);
    assert!(
        res_view.diagnostics.iter().any(|d| d.code == "E0301"),
        "expected E0301 when view calls ai.complete, got: {:?}",
        res_view.diagnostics
    );

    // 2. E0201: missing `uses [ai]` on server function (with deterministic auto-fix!)
    let missing_eff = r#"
service Bot {
  fn ask(q: String) -> Result<String, String> {
    return ai.complete(q)
  }
}
"#;
    let res_eff = analyze("missing_ai.ae", missing_eff);
    assert!(
        res_eff.diagnostics.iter().any(|d| d.code == "E0201"
            && d.suggested_fixes
                .iter()
                .any(|f| f.replacement.contains("uses [ai]"))),
        "expected E0201 with uses [ai] auto-fix, got: {:?}",
        res_eff.diagnostics
    );

    // 3. E0115: unknown model in ai.extract
    let bad_model = r#"
model Ticket { id: String; title: String }
service Bot {
  fn parse(q: String) -> Result<Ticket, String> uses [ai] {
    return ai.extract("Tiket", q)
  }
}
"#;
    let res_model = analyze("bad_model.ae", bad_model);
    assert!(
        res_model.diagnostics.iter().any(|d| d.code == "E0115"),
        "expected E0115 for unknown model in ai.extract, got: {:?}",
        res_model.diagnostics
    );

    // 4. E0307: ai.mock is test-only
    let bad_mock = r#"
service Bot {
  fn hack() uses [ai] {
    ai.mock("x", "y")
  }
}
"#;
    let res_mock = analyze("bad_mock.ae", bad_mock);
    assert!(
        res_mock.diagnostics.iter().any(|d| d.code == "E0307"),
        "expected E0307 for ai.mock in production service, got: {:?}",
        res_mock.diagnostics
    );

    // 5. Full end-to-end execution: complete, extract (with markdown fence stripping + where validation),
    //    embed, pure universal cosine similarity, and test-isolated ai.mock
    let src = r##"
model Ticket {
  id: String
  title: String
  severity: Int where severity >= 1 && severity <= 5
  urgent: Bool = false
}

service SupportAI {
  fn summarize(text: String) -> Result<String, String> uses [ai] {
    return ai.complete(text, system: "Be concise", model: "gpt-4o-mini", temperature: 0.2)
  }

  fn triage(raw: String) -> Result<Ticket, String> uses [ai] {
    return ai.extract("Ticket", raw, system: "Extract ticket JSON", temperature: 0.0)
  }

  fn similarity(a: String, b: String) -> Result<Float, String> uses [ai] {
    let va = ai.embed(a)?
    let vb = ai.embed(b)?
    return ok(ai.cosine(va, vb))
  }
}

test "ai.complete + ai.extract + where validation + embed + cosine" {
  ai.mock("outage", "Database primary failover completed in 4s.")
  let summary = SupportAI.summarize("Describe the outage").unwrap()
  assert summary.contains("failover")

  // Fenced JSON response from LLM should be stripped and decoded into Ticket with default urgent=false
  ai.mock("checkout broken", r#"```json
{"id":"t-1","title":"Checkout 500","severity":5}
```"#)
  let ticket = SupportAI.triage("User reports checkout broken").unwrap()
  assert ticket.id == "t-1"
  assert ticket.title == "Checkout 500"
  assert ticket.severity == 5
  assert ticket.urgent == false

  // Violating `where severity >= 1 && severity <= 5` MUST fail extraction cleanly with Err
  ai.mock("bad severity", r#"{"id":"t-2","title":"Invalid","severity":99}"#)
  let bad = SupportAI.triage("Trigger bad severity")
  assert bad.is_err()

  // Embeddings + pure cosine similarity
  ai.mock("alpha", "[1.0, 0.0, 0.0]")
  ai.mock("alpha_copy", "[0.99, 0.01, 0.0]")
  ai.mock("ortho", "[0.0, 1.0, 0.0]")
  let same_sim = SupportAI.similarity("alpha", "alpha_copy").unwrap()
  let diff_sim = SupportAI.similarity("alpha", "ortho").unwrap()
  assert same_sim > 0.99
  assert diff_sim == 0.0
}

test "unmocked ai call fails cleanly in test mode" {
  let r = SupportAI.summarize("no mock registered here")
  assert r.is_err()
}
"##;
    let res = analyze("ai_e2e.ae", src);
    assert!(
        !res.has_errors(),
        "ai e2e failed check: {:?}",
        res.diagnostics
    );
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("run ai tests");
    assert!(ok, "ai inline tests failed:\n{}", output);
}

#[test]
fn v110_observability_metrics_prometheus_json_and_server_timing() {
    let src = r#"
model Item {
  id: String
  name: String
}

service Catalog {
  @get "/api/items"
  @cache 30
  @rate_limit 10
  fn list() -> List<Item> uses [db.read] {
    return db.all("Item")
  }

  @post "/api/items"
  fn add(name: String) -> Result<Item, String> uses [db.write] {
    let it = Item(id: uid(), name: name)
    db.insert("Item", it)
    return ok(it)
  }
}

view CatalogView uses [ui] {
  render {
    Page(title: "Catalog") {
      Heading("Catalog")
      Text("Browse live catalog items.")
    }
  }
}
"#;
    let res = analyze("metrics_app.ae", src);
    assert!(!res.has_errors(), "diags: {:?}", res.diagnostics);

    let out_dir = std::env::temp_dir().join(format!("aether_v110_metrics_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);
    build_program(&res.program, BuildTarget::All, &out_dir).expect("build metrics app");

    let port = free_port();
    let rt = pick_runtime();
    let mut child = Command::new(rt)
        .arg(out_dir.join("server/server.mjs"))
        .env("PORT", port.to_string())
        .env("AETHER_DB_MEMORY", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn server");

    support::wait_for_server(&mut child, port);

    let script = format!(
        r#"
const base = "http://127.0.0.1:{port}";

// 1. Health advertises /_aether/metrics + includes X-Request-Id & Server-Timing
const hRes = await fetch(base + "/_aether/health", {{ headers: {{ "X-Request-Id": "trace-custom-42" }} }});
if (hRes.headers.get("x-request-id") !== "trace-custom-42") throw new Error("req-id not echoed");
const st = hRes.headers.get("server-timing") || "";
if (!st.startsWith("app;dur=")) throw new Error("missing Server-Timing: " + st);
const hj = await hRes.json();
if (hj.metrics !== "/_aether/metrics") throw new Error("health missing metrics link: " + JSON.stringify(hj));

// 2. Drive REST cache MISS -> HIT, DB write invalidation, and RPC call
const r1 = await fetch(base + "/api/items");
if (r1.headers.get("x-aether-cache") !== "MISS") throw new Error("expected MISS");
if (!r1.headers.get("x-request-id")) throw new Error("missing auto X-Request-Id");
const r2 = await fetch(base + "/api/items");
if (r2.headers.get("x-aether-cache") !== "HIT") throw new Error("expected HIT");
await fetch(base + "/api/items", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ name: "Widget" }})
}});
await fetch(base + "/_aether/rpc/Catalog/list", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ args: [] }})
}});

// 3. Prometheus text exposition format
const pRes = await fetch(base + "/_aether/metrics");
const pText = await pRes.text();
if (!pRes.headers.get("content-type").includes("text/plain")) throw new Error("bad prom content-type");
if (!pText.includes("aether_http_requests_total") || !pText.includes("aether_cache_hits_total 1")) {{
  throw new Error("unexpected prometheus output:\n" + pText);
}}

// 4. Structured JSON telemetry
const jRes = await fetch(base + "/_aether/metrics?format=json");
const mj = await jRes.json();
if (mj.cache_hits_total < 1 || mj.cache_misses_total < 1 || mj.rpc_calls_total < 1 || mj.rest_calls_total < 3 || mj.db_writes_total < 1) {{
  throw new Error("unexpected metrics json: " + JSON.stringify(mj));
}}
console.log("METRICS_OK", mj.http_requests_total, mj.http_duration_ms_p95);
"#,
        port = port
    );

    let out = Command::new(rt)
        .arg("-e")
        .arg(&script)
        .output()
        .expect("run metrics probe");
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&out_dir);

    assert!(
        out.status.success(),
        "Observability E2E failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn v110_edge_metrics_server_timing_and_ai_cosine() {
    let src = r#"
service EdgeAI {
  @get "/api/score"
  fn score() -> Float {
    return ai.cosine([1.0, 0.0], [1.0, 0.0])
  }
}
"#;
    let res = analyze("edge_obs.ae", src);
    assert!(!res.has_errors(), "diags: {:?}", res.diagnostics);

    let out_dir = std::env::temp_dir().join(format!("aether_v110_edge_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);
    build_program(&res.program, BuildTarget::Edge, &out_dir).expect("build edge");

    let worker_path = out_dir.join("edge/worker.mjs");
    let worker_src = fs::read_to_string(&worker_path).expect("read worker.mjs");
    assert!(
        !worker_src.contains("\"node:") && !worker_src.contains("'node:"),
        "edge worker must have 0 node:* imports"
    );

    let rt = pick_runtime();
    let script = format!(
        r#"
const mod = await import("file://{}");
const worker = mod.default;

const r1 = await worker.fetch(new Request("https://edge.aether.dev/api/score", {{ headers: {{ "X-Request-Id": "edge-req-1" }} }}), {{ AI_MODEL: "gpt-4o-mini" }});
if (r1.headers.get("x-request-id") !== "edge-req-1") throw new Error("edge req id mismatch");
if (!(r1.headers.get("server-timing") || "").startsWith("app;dur=")) throw new Error("edge missing Server-Timing");
const val = await r1.json();
if (val !== 1) throw new Error("expected cosine 1, got " + val);

const m = await worker.fetch(new Request("https://edge.aether.dev/_aether/metrics?format=json"));
const mj = await m.json();
if (mj.rest_calls_total !== 1 || mj.http_requests_total < 1) throw new Error("bad edge metrics: " + JSON.stringify(mj));

const prom = await worker.fetch(new Request("https://edge.aether.dev/_aether/metrics"));
const pt = await prom.text();
if (!pt.includes("aether_rest_calls_total 1")) throw new Error("bad edge prom: " + pt);
console.log("EDGE_OBS_OK");
"#,
        worker_path.display()
    );

    let out = Command::new(rt)
        .arg("-e")
        .arg(&script)
        .output()
        .expect("exec edge worker");
    let _ = fs::remove_dir_all(&out_dir);
    assert!(
        out.status.success(),
        "Edge observability test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn v110_web_seo_opengraph_favicon_and_ssr_shell() {
    let src = r#"
view PortalView uses [ui] {
  render {
    Page(title: "Aether Portal", theme: "docs") {
      Heading("Build Full-Stack Apps Faster")
      Text("Zero-dependency compiler with AI-native primitives and instant reactivity.")
    }
  }
}
"#;
    let res = analyze("seo_app.ae", src);
    assert!(!res.has_errors(), "diags: {:?}", res.diagnostics);

    let bundle = web::emit_web(&res.program);
    assert!(bundle.html.contains("<title>Aether Portal</title>"));
    assert!(bundle.html.contains("data-theme=\"docs\""));
    assert!(bundle
        .html
        .contains("name=\"theme-color\" content=\"#090b10\""));
    assert!(bundle
        .html
        .contains("property=\"og:title\" content=\"Aether Portal\""));
    assert!(bundle
        .html
        .contains("Zero-dependency compiler with AI-native primitives"));
    assert!(bundle.html.contains("data:image/svg+xml"));
    assert!(bundle.html.contains("data-ae-ssr=\"1\""));
    assert!(bundle
        .html
        .contains("<h1>Build Full-Stack Apps Faster</h1>"));
    assert!(bundle.html.contains("<noscript>"));
    assert!(bundle.js.contains("data-ae-ssr"));
}

#[test]
fn v110_bench_engine_and_mcp_13th_tool() {
    let report = run_benchmark("apps/shop.ae", 3).expect("benchmark apps/shop.ae");
    assert!(report.source_lines > 100);
    assert!(report.throughput_kloc_s > 0.0);
    assert!(report.web_js_min_bytes < report.web_js_bytes);
    assert!(report.edge_bytes > 0);
    assert!(report.context_bytes > 0);

    let human = format_bench_human(&report);
    assert!(human.contains("Aether Compiler Benchmark"));
    assert!(human.contains("KLOC/s"));
    let json = format_bench_json(&report);
    assert!(json.contains("\"throughput_kloc_per_sec\""));

    let mut srv = McpServer::new();
    let list_req = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let list_resp = srv.handle_message(&list_req).unwrap();
    assert!(
        list_resp.contains("aether_bench"),
        "MCP tools/list missing aether_bench: {}",
        list_resp
    );

    let call_req = parse_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aether_bench","arguments":{"file":"apps/shop.ae","iterations":2}}}"#,
    )
    .unwrap();
    let call_resp = srv.handle_message(&call_req).unwrap();
    assert!(
        call_resp.contains("throughput_kloc_per_sec"),
        "aether_bench MCP call failed: {}",
        call_resp
    );
    assert!(!call_resp.contains("\"isError\":true"));
}
