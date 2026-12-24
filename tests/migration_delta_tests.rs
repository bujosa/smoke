use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use aether::ast::Program;
use aether::codegen::backend::{emit_db_schema_js, DB_RUNTIME_JS};
use aether::codegen::js_expr::{emit_full_core_runtime, EmitCtx};
use aether::json::escape_str;
use aether::json_parse::parse_json;
use aether::mcp::McpServer;
use aether::migrate::{build_delta, build_migration_with_dialect, SqlDialect::*};

const BEFORE: &str = include_str!("../examples/migrations/before.smoke");
const AFTER: &str = include_str!("../examples/migrations/after.smoke");

fn program(src: &str) -> Program {
    let res = aether::analyze("model.ae", src);
    assert!(!res.has_errors(), "{:?}", res.diagnostics);
    res.program
}

#[test]
fn plans_are_deterministic_and_do_not_recreate_existing_tables() {
    let (before, after) = (program(BEFORE), program(AFTER));
    for dialect in [Sqlite, Postgres] {
        let delta = build_delta(&before, &after, dialect);
        assert_eq!(delta.status(), "ready");
        assert_eq!(
            delta.to_json(),
            build_delta(&before, &after, dialect).to_json()
        );
        assert_eq!(
            delta.fingerprint,
            build_migration_with_dialect(&after, dialect).fingerprint
        );
        assert_ne!(delta.from_fingerprint, delta.fingerprint);
        let sql = delta.sql;
        assert!(
            sql.find("CREATE TABLE \"Team\"").unwrap() < sql.find("ALTER TABLE \"Task\"").unwrap()
        );
        assert!(sql.contains("ON DELETE SET NULL"));
        assert!(sql.contains("DEFAULT 'O''Brien'"));
        assert!(!sql.contains("CREATE TABLE \"Task\""));
        assert!(sql.ends_with("COMMIT;\n"));
        if dialect == Postgres {
            assert!(!sql.contains("PRAGMA") && !sql.contains(r#""_seq""#));
            assert!(sql.contains("BOOLEAN NOT NULL DEFAULT TRUE"));
            assert!(sql.contains("BIGINT NOT NULL DEFAULT -2"));
        }
        let unchanged = build_delta(&after, &after, dialect);
        assert_eq!(unchanged.status(), "unchanged");
        assert!(unchanged.sql.is_empty());
    }
}

#[test]
fn unsafe_change_blocks_the_entire_plan_including_valid_steps() {
    for fields in [
        "title: String; owner: String",
        "title: Int",
        "title: Option<String>",
        "title: String; owner: String = uid()",
        "title: String; @unique tag: String = \"x\"",
        "title: String; score: Int where score > 0",
        "@unique title: String",
        "renamed: String",
    ] {
        let new = program(&format!(
            "model Task {{ id: String; ok_field: Option<Int>; {fields} }}"
        ));
        let delta = build_delta(&program(BEFORE), &new, Sqlite);
        assert_eq!(delta.status(), "blocked", "{fields}");
        assert!(delta.sql.is_empty());
    }
    let removed = build_delta(&program(AFTER), &program(BEFORE), Postgres);
    assert!(removed
        .blockers
        .iter()
        .any(|b| b.contains("Team: table removed")));
    assert!(removed
        .blockers
        .iter()
        .any(|b| b.contains("Task.title: index removed")));
    let changed = program(&AFTER.replace("set_null", "restrict").replace("-2", "-1"));
    let delta = build_delta(&program(AFTER), &changed, Sqlite);
    assert_eq!(delta.blockers.len(), 2);
    assert!(delta.sql.is_empty());
}

#[test]
fn internal_columns_are_reserved_even_before_first_db_call() {
    let bad = aether::analyze("bad.ae", "model Task { id: String; _seq: Int }");
    assert!(bad.diagnostics.iter().any(|d| d.code == "E0116"));
    let models = program("model Payload { id: Int; value: String }");
    assert!(build_migration_with_dialect(&models, Sqlite)
        .tables
        .is_empty());
}

#[test]
fn sqlite_applied_plan_and_automatic_boot_retain_data_indexes_and_references() {
    let (before, after) = (program(BEFORE), program(AFTER));
    let base = build_migration_with_dialect(&before, Sqlite);
    let delta = build_delta(&before, &after, Sqlite);
    let mut js = String::from(
        r#"
import assert from "node:assert/strict";
import crypto from "node:crypto";
import { AsyncLocalStorage } from "node:async_hooks";
const Database = typeof Bun === "undefined" ? (await import("node:sqlite")).DatabaseSync : (await import("bun:sqlite")).Database;
"#,
    );
    js.push_str(&emit_full_core_runtime());
    js.push_str(DB_RUNTIME_JS);
    js.push_str(&emit_db_schema_js(&after, &EmitCtx::from_program(&after)));
    js.push_str(&format!(
        "const base = {};\nconst delta = {};\n",
        escape_str(&base.sql),
        escape_str(&delta.sql)
    ));
    js.push_str(
        r#"
for (const explicit of [true, false]) {
  const conn = new Database(":memory:");
  conn.exec(base);
  conn.exec(base);
  conn.exec("INSERT INTO Task (id, title, _seq) VALUES ('b','two',2), ('a','one',1)");
  if (explicit) conn.exec(delta);
  const store = createSqliteDb(function() {return conn}, ":memory:");
  store.__init(__aetherSchema);
  store.__init(__aetherSchema);
  assert.deepEqual(store.all("Task").map(t => t.id), ["a","b"]);
  const row = store.all("Task")[0];
  assert.equal(row.owner, "O'Brien");
  assert.equal(row.priority, -2);
  assert.equal(row.weight, 0.5);
  assert.equal(row.active, true);
  assert.equal(row.team_id._tag, "None");
  assert.throws(() => conn.exec("UPDATE Task SET team_id='missing'"), /FOREIGN KEY/i);
  conn.exec("INSERT INTO Team (id,name,_seq) VALUES ('t','team',3)");
  conn.exec("UPDATE Task SET team_id='t'");
  conn.exec("DELETE FROM Team WHERE id='t'");
  assert.equal(store.all("Task")[0].team_id._tag, "None");
  const indexed = conn.prepare("PRAGMA index_list(Task)").all()
    .flatMap(i => conn.prepare("PRAGMA index_info(" + i.name + ")").all().map(c => c.name));
  for (const field of ["_seq", "seq", "title", "team_id"]) assert.ok(indexed.includes(field));
  conn.close();
}
// One-time scripts must fail on drift and support rollback of earlier steps.
const drift = new Database(":memory:");
drift.exec(base);
drift.exec("ALTER TABLE Task ADD COLUMN owner TEXT");
assert.throws(() => drift.exec(delta), /duplicate column/i);
drift.exec("ROLLBACK");
assert.equal(drift.prepare("PRAGMA table_info(Team)").all().length, 0);
assert.ok(!drift.prepare("PRAGMA table_info(Task)").all().some(c => c.name === "priority"));
drift.close();
"#,
    );
    let cmd = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".into());
    let mut runtime = Command::new(&cmd);
    if cmd == "node" {
        runtime.arg("--input-type=module");
    }
    let mut child = runtime
        .arg("-")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("AETHER_DB_MEMORY", "1")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(js.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn cli_and_mcp_agree_and_never_overwrite_an_incremental_script() {
    let dir = std::env::temp_dir().join(format!("aether_delta_{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let before = dir.join("before.ae");
    let after = dir.join("after.ae");
    let file = dir.join("upgrade.sql");
    fs::write(&before, BEFORE).unwrap();
    fs::write(&after, AFTER).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_aether"))
            .arg("migrate")
            .arg(&after)
            .arg("--from")
            .arg(&before)
            .arg("--json")
            .arg("--out")
            .arg(&file)
            .output()
            .unwrap()
    };
    let request = parse_json(&format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"aether_migrate","arguments":{{"file":{},"from":{}}}}}}}"#, escape_str(after.to_str().unwrap()), escape_str(before.to_str().unwrap()))).unwrap();
    let mut mcp = McpServer::new();
    let mut check = |success| {
        let output = run();
        assert_eq!(
            output.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let cli = parse_json(&String::from_utf8(output.stdout).unwrap()).unwrap();
        let res = parse_json(&mcp.handle_message(&request).unwrap()).unwrap();
        let result = res.get("result").unwrap();
        assert_eq!(result.get("isError").unwrap().as_bool(), Some(!success));
        let json = result.get("content").unwrap().as_arr().unwrap()[0]
            .get("text")
            .unwrap()
            .as_str()
            .unwrap();
        assert_eq!(cli, parse_json(json).unwrap());
    };
    check(true);
    let original = fs::read(&file).unwrap();
    assert!(!run().status.success());
    fs::write(&after, "model Task { id: String }").unwrap();
    check(false);
    assert_eq!(fs::read(&file).unwrap(), original);
    for owned in [before, after, file] {
        fs::remove_file(owned).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn enum_storage_and_new_reference_cycles_are_checked() {
    let source =
        "enum StateKind { Open, Done }\nmodel Ticket { id: String; kind: Option<StateKind> }";
    let original = program(source);
    for variants in ["Open", "Open, Done, Failed(String)"] {
        let next = program(&source.replace("Open, Done", variants));
        let plan = build_delta(&original, &next, Sqlite);
        assert_eq!(plan.status(), "blocked");
        assert!(plan.blockers[0].contains("Ticket.kind"));
    }
    let extended = program(&source.replace("Open, Done", "Open, Done, Pending"));
    assert_eq!(
        build_delta(&original, &extended, Sqlite).status(),
        "unchanged"
    );
    let cycle = program("model A { id: String; @ref(B) b: Option<String> }\nmodel B { id: String; @ref(A) a: Option<String> }");
    assert_eq!(
        build_delta(&program(""), &cycle, Postgres).status(),
        "blocked"
    );
    assert_eq!(build_delta(&program(""), &cycle, Sqlite).status(), "ready");
}
