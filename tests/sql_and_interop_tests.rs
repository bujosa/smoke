use aether::analyze;
use aether::codegen::js_expr::{emit_extern_fn_js, EmitCtx};
use aether::codegen::test_runner::run_inline_tests;

#[test]
fn extern_node_builtin_and_npm_package_interop_end_to_end() {
    let src = r#"
extern fn randomUUID() -> String from "node:crypto" uses [server.crypto]
extern fn createCharge(cents: Int) -> Result<String, String> from "npm:stripe" uses [server.payments]
extern fn parseSchema(raw: String) -> String from "@acme/validator" uses [server.parse]

service CryptoSvc {
  fn make_id() -> String uses [server.crypto] {
    randomUUID()
  }
}

test "node:crypto randomUUID runs natively without wrapper files" {
  let id1 = CryptoSvc.make_id()
  let id2 = CryptoSvc.make_id()
  assert id1.len() == 36
  assert id1 != id2
}
"#;
    let res = analyze("npm_node_interop.oki", src);
    assert!(!res.has_errors(), "Diagnostics: {:#?}", res.diagnostics);

    // Verify generated ESM import specifiers strip "npm:" and keep "node:crypto" & "@acme/validator"
    let ctx = EmitCtx::default();
    let emitted: String = res
        .program
        .items
        .iter()
        .filter_map(|it| match it {
            aether::ast::Item::Fn(f) if f.extern_from.is_some() => Some(emit_extern_fn_js(f, &ctx)),
            _ => None,
        })
        .collect();
    assert!(
        emitted.contains("await import(\"node:crypto\")"),
        "{emitted}"
    );
    assert!(emitted.contains("await import(\"stripe\")"), "{emitted}");
    assert!(
        emitted.contains("await import(\"@acme/validator\")"),
        "{emitted}"
    );
    assert!(emitted.contains("__mod.default"), "{emitted}");

    // Execute the live test calling real Node.js `node:crypto` randomUUID()!
    let (ok, output) = run_inline_tests(&res.program).expect("test runner failed");
    assert!(ok, "inline test failed:\n{}", output);
}

#[test]
fn extern_package_security_and_boundary_rules() {
    let bad = r#"
extern fn bad1(s: String) -> String from "../escape.mjs"
extern fn bad2(s: String) -> String from "/etc/passwd"
extern fn bad3(s: String) -> String from "https://evil.example/x.mjs"
extern fn bad4(s: String) -> String from "file:///tmp/x.mjs"
extern fn bad5(s: String) -> String from "node:crypto" uses [client.ui]
"#;
    let res = analyze("bad_extern.oki", bad);
    let e0043 = res.diagnostics.iter().filter(|d| d.code == "E0043").count();
    let e0308 = res.diagnostics.iter().filter(|d| d.code == "E0308").count();
    assert_eq!(e0043, 4, "expected 4 E0043 errors: {:#?}", res.diagnostics);
    assert_eq!(
        e0308, 1,
        "expected 1 E0308 error for node:* with client.*: {:#?}",
        res.diagnostics
    );
}

#[test]
fn typed_raw_sql_and_exec_typecheck_and_capability_checks() {
    let valid = r#"
model Movie {
  id: Id
  title: String
  score: Int
}

service Analytics {
  fn top_movies(min_score: Int) -> List<Movie> uses [db.read] {
    let rows = db.sql("Movie", "SELECT * FROM \"Movie\" WHERE score >= ? ORDER BY score DESC", [min_score])
    rows
  }

  fn boost_score(movie_id: String, delta: Int) -> Int uses [db.write] {
    db.exec("UPDATE \"Movie\" SET score = score + ? WHERE id = ?", [delta, movie_id])
  }
}

test "db.sql and db.exec execute parameterized SQL live on SQLite" {
  db.insert("Movie", Movie(id: "m1", title: "Alpha", score: 70))
  db.insert("Movie", Movie(id: "m2", title: "Beta", score: 92))
  db.insert("Movie", Movie(id: "m3", title: "Gamma", score: 85))

  let high = Analytics.top_movies(80)
  assert high.len() == 2
  assert high[0].title == "Beta"
  assert high[1].title == "Gamma"

  let changed = Analytics.boost_score("m1", 25)
  assert changed == 1
  let refreshed = Analytics.top_movies(90)
  assert refreshed.len() == 2
  assert refreshed[0].id == "m1"
  assert refreshed[0].score == 95
}
"#;
    let res = analyze("raw_sql_ok.oki", valid);
    assert!(!res.has_errors(), "Diagnostics: {:#?}", res.diagnostics);
    let (ok, output) = run_inline_tests(&res.program).expect("raw SQL inline test runner failed");
    assert!(ok, "raw SQL inline test failed:\n{}", output);

    // Mutating SQL inside read-only db.sql must be rejected with E0305,
    // and missing db.write on db.exec must be rejected!
    let bad = r#"
model Movie {
  id: Id
  title: String
}

service BadAnalytics {
  fn sneaky() -> List<Movie> uses [db.read] {
    db.sql("Movie", "DELETE FROM \"Movie\"", [])
  }

  fn missing_write() -> Int uses [db.read] {
    db.exec("UPDATE \"Movie\" SET title = ?", ["x"])
  }
}
"#;
    let res_bad = analyze("raw_sql_bad.oki", bad);
    assert!(
        res_bad.diagnostics.iter().any(|d| d.code == "E0305"),
        "expected E0305 for mutating db.sql: {:#?}",
        res_bad.diagnostics
    );
    assert!(
        res_bad.diagnostics.iter().any(|d| d.code == "E0201"),
        "expected E0201 for db.exec without db.write: {:#?}",
        res_bad.diagnostics
    );
}
