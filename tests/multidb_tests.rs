use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use aether::analyze;
use aether::codegen::test_runner::run_inline_tests;
use aether::codegen::{build_program, BuildTarget};
use aether::deploy::{format_deploy_json, generate_deploy_bundle};
use aether::fmt::format_source;
use aether::migrate::{build_migration_with_dialect, plan_delta, SqlDialect};
use aether::schema::export_schema;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "orkalio-multidb-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

const POLYGLOT_APP: &str = r#"
@db("catalog")
@table("user_accounts")
@timestamps
@soft_delete
model Account {
  id: String
  @unique email: String
  @immutable tenant_id: String
  @secret password_hash: String
  @check(credits >= 0) credits: Int = 0
}

@db("audit")
@collection("audit_events")
@timestamps
model AuditEvent {
  id: String
  @index action: String
  actor: String
}

service Accounts {
  @post "/api/accounts"
  fn create(id: String, email: String, tenant_id: String, password_hash: String, credits: Int) -> Account uses [db.write] {
    let acc = db.insert("Account", Account(
      id: id,
      email: email,
      tenant_id: tenant_id,
      password_hash: password_hash,
      credits: credits
    ))
    let _ev = db.insert("AuditEvent", AuditEvent(
      id: "ev-" + id,
      action: "account.created",
      actor: email
    ))
    acc
  }

  @get "/api/accounts"
  fn list() -> List<Account> uses [db.read] {
    db.all("Account")
  }

  @get "/api/accounts/deleted"
  fn list_deleted() -> List<Account> uses [db.read] {
    db.where("Account", deleted_at_ne: none)
  }

  @patch "/api/accounts/:id/credits"
  fn set_credits(id: String, credits: Int) -> Option<Account> uses [db.write] {
    db.patch("Account", id, credits: credits)
  }

  @patch "/api/accounts/:id/tenant"
  fn set_tenant(id: String, tenant_id: String) -> Option<Account> uses [db.write] {
    db.patch("Account", id, tenant_id: tenant_id)
  }

  @delete "/api/accounts/:id"
  fn remove(id: String) -> Bool uses [db.write] {
    db.delete("Account", id)
  }

  @get "/api/audit"
  fn audit() -> List<AuditEvent> uses [db.read] {
    db.all("AuditEvent")
  }

  @get "/api/dns/:host"
  fn resolve(host: String) -> Result<List<String>, String> uses [net] {
    net.dns(host)
  }
}

test "mocked dns and model contracts" {
  net.mock("DNS api.internal", 200, "[\"10.0.0.1\",\"10.0.0.2\"]")
  match Accounts.resolve("api.internal") {
    ok(addrs) => {
      assert addrs.len() == 2
      assert addrs[0] == "10.0.0.1"
    }
    err(msg) => {
      assert false
    }
  }

  let a = Accounts.create("u1", "ada@example.com", "tenant-a", "super-secret-hash", 50)
  assert a.created_at > 0
  assert a.updated_at >= a.created_at
  assert Accounts.audit().len() == 1

  let deleted = Accounts.remove("u1")
  assert deleted == true
  assert Accounts.list().len() == 0
  assert Accounts.list_deleted().len() == 1
}
"#;

#[test]
fn model_dsl_contracts_schema_and_mariadb_mongo_migrations() {
    let checked = analyze("polyglot.oki", POLYGLOT_APP);
    assert!(
        !checked.has_errors(),
        "Expected clean check, got: {:?}",
        checked.diagnostics
    );

    // Formatting preserves model & field attributes
    let formatted = format_source(POLYGLOT_APP);
    assert!(formatted.contains("@db(\"catalog\")"));
    assert!(formatted.contains("@table(\"user_accounts\")"));
    assert!(formatted.contains("@timestamps"));
    assert!(formatted.contains("@soft_delete"));
    assert!(formatted.contains("@secret"));
    assert!(formatted.contains("@immutable"));

    let dir = temp_dir("delta");
    let app_file = dir.join("polyglot.oki");
    fs::write(&app_file, POLYGLOT_APP).unwrap();

    // JSON Schema emits writeOnly, readOnly, and Orkalio storage extensions
    let schema_json = export_schema(app_file.to_str().unwrap(), "Account").expect("Account schema");
    assert!(schema_json.contains("\"writeOnly\": true"));
    assert!(schema_json.contains("\"readOnly\": true"));
    assert!(schema_json.contains("\"x-smoke-db\": \"catalog\""));
    assert!(schema_json.contains("\"x-smoke-table\": \"user_accounts\""));
    assert!(schema_json.contains("\"x-smoke-timestamps\": true"));
    assert!(schema_json.contains("\"x-smoke-soft-delete\": true"));

    // MariaDB / MySQL DDL
    let mysql = build_migration_with_dialect(&checked.program, SqlDialect::Mysql);
    assert_eq!(mysql.dialect, SqlDialect::Mysql);
    assert!(mysql
        .sql
        .contains("CREATE TABLE IF NOT EXISTS `user_accounts`"));
    assert!(mysql.sql.contains("ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"));
    assert!(mysql.sql.contains("`_seq` BIGINT NOT NULL AUTO_INCREMENT"));
    assert!(mysql.sql.contains("`email` VARCHAR(255) NOT NULL"));
    assert!(mysql.sql.contains("`deleted_at` BIGINT"));
    assert!(mysql
        .sql
        .contains("CREATE UNIQUE INDEX `uidx_user_accounts_email`"));

    // MongoDB $jsonSchema + indexes
    let mongo = build_migration_with_dialect(&checked.program, SqlDialect::Mongo);
    assert_eq!(mongo.dialect, SqlDialect::Mongo);
    assert!(mongo.sql.contains("db.createCollection(\"user_accounts\""));
    assert!(mongo.sql.contains("db.createCollection(\"audit_events\""));
    assert!(mongo.sql.contains("$jsonSchema"));
    assert!(mongo.sql.contains(
        "createIndex({ \"email\": 1 }, { name: \"uidx_user_accounts_email\", unique: true })"
    ));

    // Dates in milliseconds arrive as doubles, and absent values are not repeated ones.
    let dated = analyze(
        "app.smoke",
        "@timestamps\nmodel Client { id: String @unique email: Option<String> = None visits: Option<Int> = None }\n",
    );
    assert!(!dated.has_errors(), "{:?}", dated.diagnostics);
    let rules = build_migration_with_dialect(&dated.program, SqlDialect::Mongo).sql;
    let flat: String = rules.split_whitespace().collect();
    assert!(flat.contains(r#""created_at":{"bsonType":["double","int","long"],"multipleOf":1}"#));
    assert!(flat.contains(r#""visits":{"bsonType":["double","int","long","null"],"multipleOf":1}"#));
    assert!(flat.contains(r#"unique:true,partialFilterExpression:{"email":{$type:"string"}}"#));

    // Incremental delta migrations for MariaDB/MySQL and MongoDB
    let v1 = dir.join("v1.oki");
    let v2 = dir.join("v2.oki");
    fs::write(
        &v1,
        "@table(\"items\")\nmodel Item { id: String title: String }\n",
    )
    .unwrap();
    fs::write(
        &v2,
        "@table(\"items\")\nmodel Item { id: String title: String @index sku: String = \"SKU-0\" }\n",
    )
    .unwrap();

    let mysql_delta = plan_delta(
        v1.to_str().unwrap(),
        v2.to_str().unwrap(),
        SqlDialect::Mysql,
    )
    .expect("mysql delta");
    assert!(mysql_delta.sql.contains("START TRANSACTION;"));
    assert!(mysql_delta
        .sql
        .contains("ALTER TABLE `items` ADD COLUMN `sku` VARCHAR(255)"));
    assert!(mysql_delta
        .sql
        .contains("CREATE INDEX `idx_items_sku` ON `items` (`sku`);"));

    let mongo_delta = plan_delta(
        v1.to_str().unwrap(),
        v2.to_str().unwrap(),
        SqlDialect::Mongo,
    )
    .expect("mongo delta");
    assert!(mongo_delta
        .sql
        .contains("db.getCollection(\"items\").updateMany("));
    assert!(mongo_delta.sql.contains("createIndex({ \"sku\": 1 }"));

    // Inline test runner executes mocked net.dns + polyglot stores + timestamps + soft_delete
    let (ok, output) = run_inline_tests(&checked.program).expect("run_inline_tests");
    assert!(ok, "inline tests failed:\n{output}");
}

#[test]
fn mariadb_mongo_targets_and_deploy_bundle_syntax_check() {
    let checked = analyze("polyglot.oki", POLYGLOT_APP);
    assert!(!checked.has_errors(), "{:?}", checked.diagnostics);

    let dir = temp_dir("targets");
    let mysql_arts =
        build_program(&checked.program, BuildTarget::Mysql, &dir).expect("mysql build");
    assert!(mysql_arts
        .iter()
        .any(|a| a.path.ends_with("mysql/schema.sql")));
    assert!(mysql_arts
        .iter()
        .any(|a| a.path.ends_with("mysql/server.mjs")));
    assert!(mysql_arts
        .iter()
        .any(|a| a.path.ends_with("mysql/package.json")));

    let mysql_server = fs::read_to_string(dir.join("mysql/server.mjs")).unwrap();
    assert!(mysql_server.contains("mysql2/promise"));
    assert!(mysql_server.contains("ORKALIO_MARIADB_URL"));
    let mysql_schema = fs::read_to_string(dir.join("mysql/schema.sql")).unwrap();
    assert!(mysql_schema.contains("onza:jobs"));
    assert!(mysql_schema.contains("onza:queue_totals"));

    let mongo_arts =
        build_program(&checked.program, BuildTarget::Mongo, &dir).expect("mongo build");
    assert!(mongo_arts
        .iter()
        .any(|a| a.path.ends_with("mongo/schema.mongosh.js")));
    assert!(mongo_arts
        .iter()
        .any(|a| a.path.ends_with("mongo/server.mjs")));
    assert!(mongo_arts
        .iter()
        .any(|a| a.path.ends_with("mongo/package.json")));

    let mongo_server = fs::read_to_string(dir.join("mongo/server.mjs")).unwrap();
    assert!(mongo_server.contains("MongoClient"));
    assert!(mongo_server.contains("ORKALIO_MONGO_URL"));

    // Verify both generated ESM servers pass `node --check` cleanly
    for rel in ["mysql/server.mjs", "mongo/server.mjs"] {
        let st = Command::new("node")
            .arg("--check")
            .arg(dir.join(rel))
            .status()
            .expect("node --check");
        assert!(st.success(), "node --check failed for {rel}");
    }

    // Verify deploy bundle emits all 4 database migrations + fingerprints
    let deploy_dir = dir.join("deploy");
    let plan = generate_deploy_bundle(
        &checked.program,
        &checked.files,
        &deploy_dir,
        Some("polyglot-app"),
    )
    .expect("deploy bundle");
    assert!(deploy_dir.join("migrations/0001_sqlite.sql").exists());
    assert!(deploy_dir.join("migrations/0001_postgres.sql").exists());
    assert!(deploy_dir.join("migrations/0001_mysql.sql").exists());
    assert!(deploy_dir.join("migrations/0001_mongo.mongosh.js").exists());
    let deploy_json = format_deploy_json(&plan);
    assert!(deploy_json.contains("\"mysql_fingerprint\""));
    assert!(deploy_json.contains("\"mongo_fingerprint\""));
}

#[test]
fn server_live_polyglot_routing_secrets_redaction_dns_and_tracing() {
    let checked = analyze("polyglot.oki", POLYGLOT_APP);
    assert!(!checked.has_errors(), "{:?}", checked.diagnostics);

    let dir = temp_dir("live-server");
    build_program(&checked.program, BuildTarget::Server, &dir).expect("server build");
    let server_js = dir.join("server/server.mjs");
    let db_dir = dir.join("data");
    fs::create_dir_all(&db_dir).unwrap();

    // Pick an ephemeral free port
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let mut child = Command::new("node")
        .arg(&server_js)
        .env("PORT", port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("ORKALIO_DB_PATH", db_dir.join("default.db"))
        .env("ORKALIO_LOG", "json")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn node server");

    let probe = format!(
        r#"
const base = "http://127.0.0.1:{port}";
async function waitUp() {{
  for (let i = 0; i < 250; i++) {{
    try {{
      const r = await fetch(base + "/_aether/health");
      if (r.ok) return;
    }} catch {{}}
    await new Promise(r => setTimeout(r, 50));
  }}
  throw new Error("server timeout");
}}
await waitUp();

// 1. Deep health check with live DB ping + DNS resolution + polyglot stores metadata
const hRes = await fetch(base + "/_aether/health?deep=1&dns=localhost", {{
  headers: {{ "X-Request-Id": "trace-js-101" }}
}});
if (hRes.status !== 200) throw new Error("health status " + hRes.status);
if (hRes.headers.get("x-request-id") !== "trace-js-101") throw new Error("missing x-request-id echo");
if (!hRes.headers.get("server-timing")) throw new Error("missing server-timing");
const health = await hRes.json();
if (!health.ok || !health.checks?.db?.ok || !health.checks?.dns?.ok) {{
  throw new Error("deep health failed: " + JSON.stringify(health));
}}
if (!health.stores?.catalog || !health.stores?.audit) {{
  throw new Error("missing polyglot stores: " + JSON.stringify(health.stores));
}}

// 2. Create account (writes to catalog.db AND audit.db) -> @secret must be stripped from response
const cRes = await fetch(base + "/api/accounts", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "acc-1", email: "grace@example.com", tenant_id: "t-1", password_hash: "TOP-SECRET-XYZ", credits: 100 }})
}});
const created = await cRes.json();
if (cRes.status !== 200) throw new Error("create failed: " + JSON.stringify(created));
if ("password_hash" in created) throw new Error("@secret leaked in POST response: " + JSON.stringify(created));
if (!(created.created_at > 0 && created.updated_at >= created.created_at)) {{
  throw new Error("@timestamps missing: " + JSON.stringify(created));
}}

// 3. RPC response must ALSO strip @secret
const rpcRes = await fetch(base + "/_aether/rpc/Accounts/list", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ args: [] }})
}});
const rpcJson = await rpcRes.json();
if (!Array.isArray(rpcJson.result) || rpcJson.result.length !== 1) throw new Error("rpc list failed");
if ("password_hash" in rpcJson.result[0]) throw new Error("@secret leaked in RPC response!");

// 4. @immutable rejects patching tenant_id with HTTP 400
const immRes = await fetch(base + "/api/accounts/acc-1/tenant", {{
  method: "PATCH",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ tenant_id: "hacked" }})
}});
if (immRes.status !== 400) throw new Error("@immutable should return 400, got " + immRes.status);

// 5. Mutable patch succeeds and updates updated_at
const okPatch = await fetch(base + "/api/accounts/acc-1/credits", {{
  method: "PATCH",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ credits: 250 }})
}});
const patched = await okPatch.json();
if (patched.credits !== 250 || "password_hash" in patched) throw new Error("patch failed: " + JSON.stringify(patched));

// 6. @soft_delete hides record from GET /api/accounts, retains in /api/accounts/deleted
const delRes = await fetch(base + "/api/accounts/acc-1", {{ method: "DELETE" }});
if ((await delRes.json()) !== true) throw new Error("delete failed");
const activeList = await (await fetch(base + "/api/accounts")).json();
const deletedList = await (await fetch(base + "/api/accounts/deleted")).json();
if (activeList.length !== 0 || deletedList.length !== 1) {{
  throw new Error("soft_delete mismatch: active=" + activeList.length + " deleted=" + deletedList.length);
}}

// 7. Secondary @db("audit") store holds AuditEvent
const auditList = await (await fetch(base + "/api/audit")).json();
if (auditList.length !== 1 || auditList[0].action !== "account.created") {{
  throw new Error("audit store failed: " + JSON.stringify(auditList));
}}

// 8. Real net.dns("localhost") resolution
const dnsList = await (await fetch(base + "/api/dns/localhost")).json();
if (!Array.isArray(dnsList) || dnsList.length === 0) {{
  throw new Error("net.dns localhost failed: " + JSON.stringify(dnsList));
}}
console.log("POLYGLOT_OK");
"#
    );

    let out = Command::new("node")
        .arg("--input-type=module")
        .arg("-e")
        .arg(&probe)
        .output()
        .expect("run live server probe");

    let _ = child.kill();
    let srv_out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let srv_stdout = String::from_utf8_lossy(&srv_out.stdout);
    assert!(
        out.status.success() && stdout.contains("POLYGLOT_OK"),
        "Live polyglot probe failed:\nprobe stdout={stdout}\nprobe stderr={stderr}\nserver stderr={}",
        String::from_utf8_lossy(&srv_out.stderr)
    );

    // Verify isolated per-@db SQLite database files exist on disk!
    assert!(
        db_dir.join("catalog.db").exists(),
        "expected isolated catalog.db"
    );
    assert!(
        db_dir.join("audit.db").exists(),
        "expected isolated audit.db"
    );

    // Verify structured JSON request logging captured our trace ID & level
    assert!(
        srv_stdout.contains("\"request_id\":\"trace-js-101\"")
            && srv_stdout.contains("\"level\":\"info\""),
        "expected structured JSON access log, got:\n{srv_stdout}"
    );
}

#[test]
fn c11_native_model_contracts_secret_redaction_dns_and_json_logging() {
    let src = r#"
@table("c_users")
@timestamps
@soft_delete
model User {
  id: String
  name: String
  @secret api_key: String
}

service Users {
  @post "/api/users"
  fn create(id: String, name: String, api_key: String) -> User uses [db.write] {
    db.insert("User", User(id: id, name: name, api_key: api_key))
  }

  @get "/api/users"
  fn list() -> List<User> uses [db.read] {
    db.all("User")
  }

  @delete "/api/users/:id"
  fn remove(id: String) -> Bool uses [db.write] {
    db.delete("User", id)
  }

  @get "/api/dns/:host"
  fn dns(host: String) -> Result<List<String>, String> uses [net] {
    net.dns(host)
  }
}
"#;

    let checked = analyze("c_contracts.oki", src);
    assert!(!checked.has_errors(), "{:?}", checked.diagnostics);

    let dir = temp_dir("c11-contracts");
    let arts = build_program(&checked.program, BuildTarget::C, &dir).expect("C build");
    let bin = arts
        .iter()
        .find(|a| a.path.file_name().and_then(|n| n.to_str()) == Some("main"))
        .expect("native C binary")
        .path
        .clone();
    assert!(bin.exists());

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let mut child = Command::new(&bin)
        .env("PORT", port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("ORKALIO_DB_PATH", dir.join("c11.db"))
        .env("ORKALIO_LOG", "json")
        .env("ORKALIO_WORKERS", "2")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn C11 server");

    let probe = format!(
        r#"
const base = "http://127.0.0.1:{port}";
async function waitUp() {{
  for (let i = 0; i < 250; i++) {{
    try {{
      const r = await fetch(base + "/_aether/health");
      if (r.ok) return;
    }} catch {{}}
    await new Promise(r => setTimeout(r, 40));
  }}
  throw new Error("C11 server timeout");
}}
await waitUp();

// 1. Deep health + DNS + X-Request-Id + Server-Timing
const hRes = await fetch(base + "/_aether/health?deep=1&dns=localhost", {{
  headers: {{ "X-Request-Id": "trace-c11-42" }}
}});
if (hRes.status !== 200) throw new Error("C11 health status " + hRes.status);
if (hRes.headers.get("x-request-id") !== "trace-c11-42") throw new Error("C11 missing x-request-id echo");
if (!hRes.headers.get("server-timing")) throw new Error("C11 missing server-timing");
const health = await hRes.json();
if (!health.ok || health.db_driver !== "sqlite-wal" || !health.checks?.db?.ok || !health.checks?.dns?.ok) {{
  throw new Error("C11 deep health failed: " + JSON.stringify(health));
}}

// 2. Create user -> @timestamps stamped, @secret api_key stripped
const cRes = await fetch(base + "/api/users", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "u1", name: "Linus", api_key: "sk-live-secret-999" }})
}});
const created = await cRes.json();
if ("api_key" in created) throw new Error("C11 leaked @secret api_key: " + JSON.stringify(created));
if (!(created.created_at > 0 && created.updated_at >= created.created_at)) {{
  throw new Error("C11 @timestamps missing: " + JSON.stringify(created));
}}

// 3. Soft delete hides user from GET /api/users
const dRes = await fetch(base + "/api/users/u1", {{ method: "DELETE" }});
if ((await dRes.json()) !== true) throw new Error("C11 delete failed");
const list = await (await fetch(base + "/api/users")).json();
if (!Array.isArray(list) || list.length !== 0) throw new Error("C11 soft_delete failed: " + JSON.stringify(list));

// 4. Native POSIX getaddrinfo net.dns("localhost")
const dns = await (await fetch(base + "/api/dns/localhost")).json();
if (!Array.isArray(dns) || dns.length === 0) throw new Error("C11 net.dns failed: " + JSON.stringify(dns));

console.log("C11_MULTIDB_OK");
"#
    );

    let out = Command::new("node")
        .arg("--input-type=module")
        .arg("-e")
        .arg(&probe)
        .output()
        .expect("run C11 probe");

    let _ = child.kill();
    let srv_out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let srv_stdout = String::from_utf8_lossy(&srv_out.stdout);
    assert!(
        out.status.success() && stdout.contains("C11_MULTIDB_OK"),
        "C11 probe failed:\nprobe stdout={stdout}\nprobe stderr={stderr}\nserver stderr={}",
        String::from_utf8_lossy(&srv_out.stderr)
    );
    assert!(
        srv_stdout.contains("\"request_id\":\"trace-c11-42\"")
            && srv_stdout.contains("\"level\":\"info\""),
        "C11 structured JSON log missing:\n{srv_stdout}"
    );
}
