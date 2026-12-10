use aether::analyze;
use aether::codegen::{build_program, test_runner, BuildTarget};
use aether::diagnostic::diagnostics_to_json;
use aether::fixer::apply_fixes;
use aether::outline::build_outline_json;

#[test]
fn tasks_example_passes_all_checks_and_tests() {
    let src = include_str!("../examples/tasks.ae");
    let res = analyze("examples/tasks.ae", src);
    assert!(
        !res.has_errors(),
        "Expected no errors, got: {:?}",
        res.diagnostics
    );

    let outline = build_outline_json(&res.program, &res.file);
    assert!(outline.contains("\"Task\""));
    assert!(outline.contains("/_aether/rpc/Tasks/create"));
    assert!(outline.contains("\"TaskApp\""));

    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("inline tests failed");
    assert!(ok, "Inline tests failed:\n{}", output);
    assert!(output.contains("\"passed\": 3"));
}

#[test]
fn broken_boundary_emits_structured_ai_diagnostics_and_fixes() {
    let src = include_str!("../examples/broken_boundary.ae");
    let res = analyze("examples/broken_boundary.ae", src);
    assert!(res.has_errors());

    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"E0201"), "Expected missing effect E0201, got {:?}", codes);
    assert!(codes.contains(&"E0301"), "Expected boundary error E0301, got {:?}", codes);
    assert!(codes.contains(&"E0108"), "Expected invalid bind E0108, got {:?}", codes);
    assert!(codes.contains(&"E0104"), "Expected unknown route view E0104, got {:?}", codes);

    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(json.contains("\"suggested_fixes\""));
    assert!(json.contains("uses [db.write]"));
    assert!(json.contains("bind text"));
    assert!(json.contains("BrokenView"));
}

#[test]
fn builds_all_three_targets_cleanly() {
    let src = include_str!("../examples/tasks.ae");
    let res = analyze("examples/tasks.ae", src);
    assert!(!res.has_errors());

    let out = std::env::temp_dir().join(format!("aether_build_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let artifacts = build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    assert_eq!(artifacts.len(), 5); // server.mjs, index.html, app.js, styles.css, App.tsx

    let server_js = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(server_js.contains("/_aether/rpc/"));
    assert!(server_js.contains("const Tasks ="));

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web_js.contains("function mount_TaskApp"));
    assert!(web_js.contains("__ae_rpc(\"Tasks\", \"create\""));

    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile_tsx.contains("from \"react-native\""));
    assert!(mobile_tsx.contains("export default function TaskApp()"));

    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn ai_anti_habit_diagnostics_auto_heal_to_clean_code() {
    let messy_llm_code = r#"
model Item {
  id: String
  name: String
}

service Items {
  async function create(name: String) -> Result<Item, String> {
    const item = Item(id: uid(), name: name)
    if name === "" {
      return err("empty")
    } else if name !== "ok" {
      db.insert("Item", item)
    }
    ok(item)
  }
}
"#;
    let report = apply_fixes("messy.ae", messy_llm_code);
    assert!(
        report.applied.len() >= 5,
        "Expected >= 5 auto-fixes, got {}: {:?}",
        report.applied.len(),
        report.applied
    );
    assert_eq!(
        report.remaining_errors, 0,
        "Expected 0 remaining errors after auto-fix! Result:\n{}",
        report.source
    );
    assert!(report.source.contains("fn create"));
    assert!(report.source.contains("let item ="));
    assert!(report.source.contains("uses [db.write]"));
    assert!(report.source.contains("name == \"\""));
    assert!(report.source.contains("name != \"ok\""));
}

#[test]
fn early_return_inside_if_works_at_runtime() {
    let src = r#"
fn classify(n: Int) -> String {
  if n < 0 {
    return "neg"
  }
  if n == 0 {
    return "zero"
  }
  "pos"
}

test "early returns work properly" {
  assert classify(-5) == "neg"
  assert classify(0) == "zero"
  assert classify(7) == "pos"
}
"#;
    let res = analyze("early_ret.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Early return test failed:\n{}", output);
}


