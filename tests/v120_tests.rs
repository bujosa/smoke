use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use aether::codegen::{build_program, test_runner, BuildTarget};
use aether::deploy::generate_deploy_bundle;
use aether::json_parse::parse_json;
use aether::mcp::McpServer;
use aether::migrate::{build_migration_with_dialect, SqlDialect};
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

#[test]
fn v120_ai_stream_db_search_and_postgres_migrations() {
    let src = r#"
model Workspace {
  id: String
  @unique slug: String
  name: String
}

model Article {
  id: String
  @ref(Workspace, cascade) @index workspace_id: String
  title: String
  body: String
  views: Int = 0
  score: Float = 0.0
  published: Bool = true
  tags: List<String> = []
}

service Engine {
  fn seed() uses [db.write] {
    db.insert("Workspace", Workspace(id: "w1", slug: "eng", name: "Engineering"))
    db.insert("Article", Article(id: "a1", workspace_id: "w1", title: "Rust Compiler Tricks", body: "Zero external crates"))
    db.insert("Article", Article(id: "a2", workspace_id: "w1", title: "SQLite WAL Tuning", body: "Fast local reads"))
    db.insert("Article", Article(id: "a3", workspace_id: "w1", title: "Edge Workers", body: "Web standard fetch"))
  }

  fn find_text(q: String) -> List<Article> uses [db.read] {
    return db.search("Article", q, limit: 10)
  }

  fn stream_reply(prompt: String) -> Result<String, String> uses [ai] {
    let mut chunks = 0
    let mut joined = ""
    let full = ai.stream(prompt, on_token: (tok) => {
      chunks += 1
      joined = "{joined}{tok}"
    })?
    assert chunks >= 3
    assert joined == full
    return ok(full)
  }
}

test "db.search and ai.stream on_token chunks" {
  Engine.seed()
  let r1 = Engine.find_text("sqlite")
  assert r1.len() == 1
  assert r1[0].id == "a2"

  let r2 = Engine.find_text("crates")
  assert r2.len() == 1
  assert r2[0].id == "a1"

  let paged = db.search("Article", "", limit: 2, offset: 1)
  assert paged.len() == 2

  ai.mock("hello", "Hello streaming world from Aether!")
  let out = Engine.stream_reply("Say hello").unwrap()
  assert out == "Hello streaming world from Aether!"
}
"#;
    let res = analyze("v12_stream_search.ae", src);
    assert!(!res.has_errors(), "diags: {:?}", res.diagnostics);

    // Run on SQLite AND JSON fallback
    let (ok_sq, out_sq) = test_runner::run_inline_tests(&res.program).expect("run sqlite tests");
    assert!(ok_sq, "sqlite test failed:\n{}", out_sq);
    let (ok_js, out_js) =
        test_runner::run_inline_tests_with_env(&res.program, &[("AETHER_DB_DRIVER", "json")])
            .expect("run json tests");
    assert!(ok_js, "json test failed:\n{}", out_js);

    // Verify PostgreSQL DDL migration dialect
    let pg = build_migration_with_dialect(&res.program, SqlDialect::Postgres);
    assert_eq!(pg.dialect, SqlDialect::Postgres);
    assert!(
        !pg.sql.contains("PRAGMA foreign_keys"),
        "Postgres DDL must not emit SQLite PRAGMA"
    );
    assert!(
        pg.sql.contains("BIGINT"),
        "expected BIGINT for Int:\n{}",
        pg.sql
    );
    assert!(
        pg.sql.contains("DOUBLE PRECISION"),
        "expected DOUBLE PRECISION for Float:\n{}",
        pg.sql
    );
    assert!(
        pg.sql.contains("BOOLEAN"),
        "expected BOOLEAN for Bool:\n{}",
        pg.sql
    );
    assert!(
        pg.sql.contains("JSONB"),
        "expected JSONB for List:\n{}",
        pg.sql
    );
    assert!(
        pg.sql.contains("ON DELETE CASCADE"),
        "expected FK CASCADE:\n{}",
        pg.sql
    );
    assert!(pg.fingerprint.starts_with("sha256:"));
}

#[test]
fn v120_binary_uploads_multipart_json_raw_and_file_serving() {
    let src = r#"
service Ping {
  @get "/api/ping"
  fn ping() -> String { "pong" }
}
"#;
    let res = analyze("upload_app.ae", src);
    assert!(!res.has_errors());

    let out_dir = std::env::temp_dir().join(format!("aether_v120_upload_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);
    build_program(&res.program, BuildTarget::Server, &out_dir).expect("build server");

    // Keep the socket bound between port selection and the first request.
    let rt = pick_runtime();
    let mut child = Command::new(rt)
        .arg(out_dir.join("server/server.mjs"))
        .env("PORT", "0")
        // Bind to loopback so the OS never hands out a port that another local
        // program already holds on 127.0.0.1, where the requests below connect.
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("AETHER_DB_MEMORY", "1")
        .env("AETHER_UPLOADS_DIR", out_dir.join("uploads"))
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn upload server");

    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some((_, address)) = line.split_once("server running at http://localhost:") {
                if let Some(port) = address
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u16>().ok())
                {
                    let _ = tx.send(port);
                }
            }
        }
    });
    let port = rx
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap_or_else(|error| {
            let _ = child.kill();
            let _ = child.wait();
            panic!("upload server did not report its port: {error}");
        });

    let script = format!(
        r#"
const base = "http://127.0.0.1:{port}";

// 1. Raw binary upload
const rawBytes = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10, 1, 2, 3, 4]);
const u1 = await fetch(base + "/_aether/upload", {{
  method: "POST",
  headers: {{ "Content-Type": "image/png", "X-Filename": "logo.png" }},
  body: rawBytes,
}});
if (u1.status !== 201) throw new Error("raw upload failed: " + u1.status);
const j1 = await u1.json();
if (!j1.url.startsWith("/_aether/files/") || j1.size !== rawBytes.length) throw new Error("bad u1: " + JSON.stringify(j1));

const f1 = await fetch(base + j1.url);
if (f1.status !== 200 || f1.headers.get("content-type") !== "image/png") throw new Error("bad f1");
const got1 = new Uint8Array(await f1.arrayBuffer());
if (got1.length !== rawBytes.length || got1[0] !== 137) throw new Error("byte mismatch");
const etag = f1.headers.get("etag");
const f1_304 = await fetch(base + j1.url, {{ headers: {{ "If-None-Match": etag }} }});
if (f1_304.status !== 304) throw new Error("expected 304 on ETag");

// 2. JSON base64 upload
const u2 = await fetch(base + "/_aether/upload", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ filename: "hello.txt", content_type: "text/plain", data_base64: Buffer.from("Aether Upload OK").toString("base64") }}),
}});
const j2 = await u2.json();
const t2 = await fetch(base + j2.url).then(r => r.text());
if (t2 !== "Aether Upload OK") throw new Error("bad json upload content: " + t2);

// 3. Multipart/form-data upload
const boundary = "----AetherTestBoundary9876";
const mpBody = [
  `--${{boundary}}`,
  'Content-Disposition: form-data; name="file"; filename="report.md"',
  "Content-Type: text/markdown",
  "",
  '# Aether Multipart',
  `--${{boundary}}--`,
  ""
].join("\r\n");
const u3 = await fetch(base + "/_aether/upload", {{
  method: "POST",
  headers: {{ "Content-Type": `multipart/form-data; boundary=${{boundary}}` }},
  body: mpBody,
}});
const j3 = await u3.json();
const t3 = await fetch(base + j3.url).then(r => r.text());
if (t3 !== '# Aether Multipart') throw new Error("bad multipart content: " + JSON.stringify(t3));

// A file can fill the entire payload budget. Headers are accounted separately.
const limit = 5 * 1024 * 1024;
for (const delta of [0, 1, 32 * 1024]) {{
  const form = new FormData();
  form.append("file", new Blob([new Uint8Array(limit + delta)]), "v1..final.bin");
  const response = await fetch(base + "/_aether/upload", {{ method: "POST", body: form }});
  const body = await response.json();
  if (delta === 0) {{
    if (response.status !== 201 || body.size !== limit) throw new Error("exact upload limit failed");
    const download = await fetch(base + body.url);
    if (!download.ok || (await download.arrayBuffer()).byteLength !== limit) throw new Error("bad download");
  }} else if (response.status !== 413) throw new Error("expected 413 for oversized file");
}}

// 4. Path traversal blocked
const bad = await fetch(base + "/_aether/files/..%2Fserver.mjs");
if (bad.status !== 400) throw new Error("path traversal must return 400, got " + bad.status);

console.log("UPLOADS_OK");
"#,
        port = port
    );

    let out = Command::new(rt)
        .arg("-e")
        .arg(&script)
        .output()
        .expect("run upload test");
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&out_dir);

    assert!(
        out.status.success(),
        "Upload E2E failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn v120_turso_libsql_http_cloud_sync_hydrate_and_push() {
    let src = r#"
model Note {
  id: String
  text: String
}

service Notes {
  @get "/api/notes"
  fn list() -> List<Note> uses [db.read] {
    return db.all("Note")
  }

  @post "/api/notes"
  fn create(text: String) -> Result<Note, String> uses [db.write] {
    let n = Note(id: uid(), text: text)
    db.insert("Note", n)
    return ok(n)
  }
}
"#;
    let res = analyze("cloud_sync_app.ae", src);
    assert!(!res.has_errors());

    let out_dir = std::env::temp_dir().join(format!("aether_v120_sync_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);
    build_program(&res.program, BuildTarget::Server, &out_dir).expect("build server");

    let rt = pick_runtime();

    let driver_script = format!(
        r#"
import http from "node:http";
import {{ spawn }} from "node:child_process";

const pushedSql = [];
let seenAuth = "";
const remoteRow = JSON.stringify({{ id: "remote-1", text: "Hydrated from Turso Cloud" }});

const mockTurso = http.createServer((req, res) => {{
  if (req.url !== "/v2/pipeline") {{ res.writeHead(404); res.end(); return; }}
  seenAuth = String(req.headers["authorization"] || "");
  const chunks = [];
  req.on("data", (c) => chunks.push(c));
  req.on("end", () => {{
    const body = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    const results = [];
    for (const r of body.requests || []) {{
      if (r.type === "execute") {{
        const sql = String(r.stmt.sql || "");
        pushedSql.push(sql);
        if (sql.startsWith("SELECT id, _json FROM")) {{
          results.push({{
            type: "ok",
            response: {{
              type: "execute",
              result: {{
                cols: [{{ name: "id" }}, {{ name: "_json" }}],
                rows: [[{{ type: "text", value: "remote-1" }}, {{ type: "text", value: remoteRow }}]],
              }},
            }},
          }});
        }} else {{
          results.push({{ type: "ok", response: {{ type: "execute", result: {{ rows: [] }} }} }});
        }}
      }}
    }}
    res.writeHead(200, {{ "Content-Type": "application/json" }});
    res.end(JSON.stringify({{ results }}));
  }});
}});

await new Promise((resolve) => mockTurso.listen(0, "127.0.0.1", resolve));

const child = spawn({rt_json:?}, [{server_json:?}], {{
  env: {{
    ...process.env,
    PORT: "0",
    AETHER_DB_PATH: {db_json:?},
    AETHER_DB_URL: "http://127.0.0.1:" + mockTurso.address().port,
    AETHER_DB_TOKEN: "turso-secret-123",
  }},
  stdio: ["ignore", "pipe", "ignore"],
}});

try {{
  // Let each listener keep its assigned port. The app reports it after hydration.
  const base = await new Promise((resolve, reject) => {{
    const timer = setTimeout(() => reject(new Error("server startup timed out")), 15000);
    let output = "";
    child.stdout.on("data", chunk => {{
      output += chunk;
      const match = output.match(/server running at http:\/\/localhost:(\d+) /);
      if (match) {{
        clearTimeout(timer);
        resolve("http://127.0.0.1:" + match[1]);
      }}
    }});
    child.once("exit", code => {{
      clearTimeout(timer);
      reject(new Error("server exited during startup: " + code));
    }});
  }});

  // 1. Hydrated remote row must already be readable locally
  const notes1 = await fetch(base + "/api/notes").then(r => r.json());
  if (!Array.isArray(notes1) || !notes1.some(n => n.id === "remote-1" && n.text === "Hydrated from Turso Cloud")) {{
    throw new Error("cloud hydrate failed: " + JSON.stringify(notes1));
  }}

  // 2. Write locally and verify push to mock Turso /v2/pipeline
  const created = await fetch(base + "/api/notes", {{
    method: "POST",
    headers: {{ "Content-Type": "application/json" }},
    body: JSON.stringify({{ text: "Replicated back to cloud" }}),
  }}).then(r => r.json());
  if (!created.id) throw new Error("create failed: " + JSON.stringify(created));

  await new Promise((r) => setTimeout(r, 300));
  const health = await fetch(base + "/_aether/health").then(r => r.json());
  if (health.cloud_sync !== "libsql-http" || health.cloud_sync_pushed < 1) {{
    throw new Error("expected cloud_sync libsql-http pushed >= 1: " + JSON.stringify(health));
  }}
  if (seenAuth !== "Bearer turso-secret-123") throw new Error("missing bearer token: " + seenAuth);
  if (!pushedSql.some(s => s.includes('INSERT OR REPLACE INTO "Note"'))) {{
    throw new Error("expected INSERT OR REPLACE push, got: " + JSON.stringify(pushedSql));
  }}
  console.log("CLOUD_SYNC_OK", health.cloud_sync_pushed);
}} finally {{
  child.kill("SIGTERM");
  mockTurso.close();
}}
"#,
        rt_json = rt,
        server_json = out_dir.join("server/server.mjs").display().to_string(),
        db_json = out_dir.join("local.db").display().to_string(),
    );

    let out = Command::new(rt)
        .arg("-e")
        .arg(&driver_script)
        .output()
        .expect("run cloud sync test");
    let _ = fs::remove_dir_all(&out_dir);

    assert!(
        out.status.success(),
        "Cloud Sync E2E failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn v120_deploy_bundle_ai_studio_and_14_mcp_tools() {
    let res = analyze_file("apps/ai-studio.ae").expect("analyze apps/ai-studio.ae");
    assert!(
        !res.has_errors(),
        "ai-studio.ae has errors: {:?}",
        res.diagnostics
    );

    // Inline tests in apps/ai-studio.ae must pass
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("run ai-studio tests");
    assert!(ok, "ai-studio inline tests failed:\n{}", output);

    // Deploy bundle generator
    let deploy_dir =
        std::env::temp_dir().join(format!("aether_v120_deploy_{}", std::process::id()));
    let _ = fs::remove_dir_all(&deploy_dir);
    let plan = generate_deploy_bundle(&res.program, &res.files, &deploy_dir, Some("ai-studio"))
        .expect("generate deploy bundle");
    assert!(plan.uses_ai && plan.has_db && plan.has_ws);
    for rel in [
        "Dockerfile",
        "docker-compose.yml",
        "fly.toml",
        "render.yaml",
        "wrangler.toml",
        "migrations/0001_sqlite.sql",
        "migrations/0001_postgres.sql",
        "dist/server/server.mjs",
        "dist/web/index.html",
        "dist/web/app.js",
        "dist/mobile/App.tsx",
        "dist/edge/worker.mjs",
    ] {
        assert!(
            deploy_dir.join(rel).exists(),
            "missing deploy file '{}'",
            rel
        );
    }
    let web_js = fs::read_to_string(deploy_dir.join("dist/web/app.js")).unwrap();
    let mobile_tsx = fs::read_to_string(deploy_dir.join("dist/mobile/App.tsx")).unwrap();
    assert!(
        web_js.contains("/_aether/upload"),
        "FileUpload must wire /_aether/upload in Web"
    );
    assert!(
        mobile_tsx.contains("fileUpload"),
        "FileUpload must compile to Mobile TSX"
    );

    // 14 MCP tools including aether_deploy & dialect-aware aether_migrate
    let mut mcp = McpServer::new();
    let list_req = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let list_json = parse_json(&mcp.handle_message(&list_req).unwrap()).unwrap();
    let tools = list_json
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(|t| t.as_arr())
        .unwrap();
    assert!(
        tools.len() >= 14,
        "expected at least 14 MCP tools, got {}",
        tools.len()
    );
    assert!(tools
        .iter()
        .any(|t| t.get("name").and_then(|n| n.as_str()) == Some("aether_deploy")));

    let mig_pg = parse_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aether_migrate","arguments":{"file":"apps/ai-studio.ae","dialect":"postgres"}}}"#,
    )
    .unwrap();
    let mig_resp = mcp.handle_message(&mig_pg).unwrap();
    assert!(
        mig_resp.contains("BIGINT") && mig_resp.contains("postgres"),
        "{}",
        mig_resp
    );

    let mcp_deploy_out = deploy_dir.join("mcp-out");
    let dep_req = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"aether_deploy","arguments":{{"file":"apps/ai-studio.ae","out":"{}"}}}}}}"#,
        mcp_deploy_out.display()
    ))
    .unwrap();
    let dep_resp = mcp.handle_message(&dep_req).unwrap();
    assert!(
        dep_resp.contains("Dockerfile") && !dep_resp.contains("\"isError\":true"),
        "{}",
        dep_resp
    );

    let _ = fs::remove_dir_all(&deploy_dir);
}
