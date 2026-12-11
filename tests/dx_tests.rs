use std::fs;
use std::io::Cursor;

use aether::analyze_file;
use aether::codegen::{build_program, test_runner, BuildTarget};
use aether::dev::{ensure_dev_secret, parse_dotenv, write_dev_hook, write_hmr_state};
use aether::json_parse::{parse_json, JsonVal};
use aether::lsp::{
    discover_entry_file, path_to_uri, read_lsp_message, write_lsp_message, LspServer,
};
use aether::scaffold::{scaffold_project, ProjectTemplate};

#[test]
fn json_parser_handles_nested_values_escapes_and_surrogates() {
    let raw = r#"{"ok": true, "count": -42, "pi": 3.14, "arr": [null, "a\nb\t\"c\"", "\uD83D\uDE80"]}"#;
    let val = parse_json(raw).expect("parse_json failed");
    assert_eq!(val.get("ok").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(val.get("count").and_then(|v| v.as_i64()), Some(-42));
    let arr = val.get("arr").and_then(|v| v.as_arr()).unwrap();
    assert_eq!(arr[0], JsonVal::Null);
    assert_eq!(arr[1].as_str(), Some("a\nb\t\"c\""));
    assert_eq!(arr[2].as_str(), Some("🚀"));
}

#[test]
fn lsp_framing_diagnostics_hover_definition_and_code_actions() {
    // 1. Test Content-Length framing round-trip
    let mut wire = Vec::new();
    let sample = r#"{"jsonrpc":"2.0","id":1,"method":"shutdown"}"#;
    write_lsp_message(&mut wire, sample).unwrap();
    let mut cur = Cursor::new(wire);
    let decoded = read_lsp_message(&mut cur).unwrap().unwrap();
    assert_eq!(decoded, sample);

    // 2. Multi-file temp project with aether.json
    let dir = std::env::temp_dir().join(format!("aether_v05_lsp_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    fs::write(dir.join("aether.json"), r#"{"name":"demo","entry":"app.ae"}"#).unwrap();
    let models_path = dir.join("models.ae");
    fs::write(
        &models_path,
        "model Ticket {\n  id: String\n  title: String\n}\n\nservice Tickets {\n  fn list() -> Result<List<Ticket>, String> uses [db.read, net] {\n    ok(db.all(\"Ticket\"))\n  }\n}\n",
    )
    .unwrap();
    let app_path = dir.join("app.ae");
    let app_broken = "import \"./models.ae\"\n\nfn check_it() -> Int {\n  const x = 1\n  x\n}\n\nview App() uses [ui, net] {\n  fn load() uses [net] {\n    let _r = Tickets.list()\n  }\n  render {\n    Page(title: \"Demo\") { Text(\"Hi\") }\n  }\n}\n";
    fs::write(&app_path, app_broken).unwrap();

    // Entry discovery from imported child finds app.ae via aether.json
    let discovered = discover_entry_file(&models_path, Some(&dir));
    assert_eq!(
        fs::canonicalize(&discovered).unwrap(),
        fs::canonicalize(&app_path).unwrap()
    );

    let mut srv = LspServer::new();
    let root_uri = path_to_uri(&fs::canonicalize(&dir).unwrap());
    let app_uri = path_to_uri(&fs::canonicalize(&app_path).unwrap());

    // initialize
    let init_msg = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{}"}}}}"#,
        root_uri
    ))
    .unwrap();
    let (resps, exit) = srv.handle_message(&init_msg);
    assert!(!exit);
    assert!(resps[0].contains("\"hoverProvider\":true"));
    assert!(resps[0].contains("\"definitionProvider\":true"));

    // didOpen on app.ae with `const x = 1` -> publishDiagnostics + quickfix codeAction
    let open_msg = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"aether","version":1,"text":{}}}}}}}"#,
        app_uri,
        aether::json::escape_str(app_broken)
    ))
    .unwrap();
    let (notifs, _) = srv.handle_message(&open_msg);
    assert!(
        notifs.iter().any(|n| n.contains("E0030")),
        "Expected E0030 diagnostic in publishDiagnostics, got: {:?}",
        notifs
    );

    // codeAction on line 3 (`const x = 1`) offers quickfix replacing `const` with `let`
    let ca_msg = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"{}"}},"range":{{"start":{{"line":3,"character":0}},"end":{{"line":3,"character":10}}}}}}}}"#,
        app_uri
    ))
    .unwrap();
    let (ca_resps, _) = srv.handle_message(&ca_msg);
    assert!(
        ca_resps[0].contains("\"newText\":\"let\""),
        "Expected quickfix to replace const with let, got: {}",
        ca_resps[0]
    );

    // hover on `Tickets.list` (line 9, col 22) shows RPC signature
    let hover_msg = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{}"}},"position":{{"line":9,"character":22}}}}}}"#,
        app_uri
    ))
    .unwrap();
    let (hover_resps, _) = srv.handle_message(&hover_msg);
    assert!(
        hover_resps[0].contains("/_aether/rpc/Tickets/list"),
        "Expected RPC hover info for Tickets.list, got: {}",
        hover_resps[0]
    );

    // definition on `Tickets.list` jumps to models.ae!
    let def_msg = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/definition","params":{{"textDocument":{{"uri":"{}"}},"position":{{"line":9,"character":22}}}}}}"#,
        app_uri
    ))
    .unwrap();
    let (def_resps, _) = srv.handle_message(&def_msg);
    assert!(
        def_resps[0].contains("models.ae"),
        "Expected definition to point to models.ae, got: {}",
        def_resps[0]
    );

    // didChange fixing `const` -> `let` clears diagnostics
    let app_fixed = app_broken.replace("const x = 1", "let x = 1");
    let change_msg = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"text":{}}}]}}}}"#,
        app_uri,
        aether::json::escape_str(&app_fixed)
    ))
    .unwrap();
    let (fix_notifs, _) = srv.handle_message(&change_msg);
    assert!(
        fix_notifs.iter().any(|n| n.contains("\"diagnostics\":[]")),
        "Expected cleared diagnostics after didChange, got: {:?}",
        fix_notifs
    );

    // shutdown + exit
    let shut = parse_json(r#"{"jsonrpc":"2.0","id":5,"method":"shutdown"}"#).unwrap();
    let (_, exit1) = srv.handle_message(&shut);
    assert!(!exit1);
    let ex = parse_json(r#"{"jsonrpc":"2.0","method":"exit"}"#).unwrap();
    let (_, exit2) = srv.handle_message(&ex);
    assert!(exit2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scaffold_all_three_templates_pass_check_test_and_build() {
    let base = std::env::temp_dir().join(format!("aether_v05_scaffold_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);

    for (name, tmpl) in [
        ("demo-fullstack", ProjectTemplate::Fullstack),
        ("demo-api", ProjectTemplate::Api),
        ("demo-minimal", ProjectTemplate::Minimal),
    ] {
        let dir = base.join(name);
        let written = scaffold_project(&dir, name, tmpl)
            .unwrap_or_else(|e| panic!("Scaffold {} failed: {}", name, e));
        assert!(!written.is_empty());

        // Refuses non-empty directory on second attempt
        assert!(scaffold_project(&dir, name, tmpl).is_err());

        let entry = dir.join("app.ae");
        let res = analyze_file(&entry).expect("analyze_file failed");
        assert!(
            !res.has_errors(),
            "Template {} had errors: {:#?}",
            name,
            res.diagnostics
        );

        let (ok, output) = test_runner::run_inline_tests(&res.program).expect("tests failed");
        assert!(ok, "Template {} inline tests failed:\n{}", name, output);

        let dist = dir.join("dist");
        build_program(&res.program, BuildTarget::All, &dist).expect("build failed");
        let check_web = std::process::Command::new("node")
            .arg("--check")
            .arg(dist.join("web/app.js"))
            .output()
            .unwrap();
        assert!(
            check_web.status.success(),
            "Template {} web/app.js failed node --check",
            name
        );
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn dev_dotenv_secret_and_hmr_hook_are_valid() {
    let parsed = parse_dotenv("# comment\nPORT=4000\nexport API_KEY=\"secret-123\"\nEMPTY=\n");
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0], ("PORT".to_string(), "4000".to_string()));
    assert_eq!(parsed[1], ("API_KEY".to_string(), "secret-123".to_string()));

    let dir = std::env::temp_dir().join(format!("aether_v05_dev_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let s1 = ensure_dev_secret(&dir).unwrap();
    let s2 = ensure_dev_secret(&dir).unwrap();
    assert_eq!(s1, s2, "Dev secret should persist across restarts");

    let hook = write_dev_hook(&dir).unwrap();
    write_hmr_state(&dir, 7, true, None, &[]).unwrap();
    let hmr_raw = fs::read_to_string(dir.join("hmr.json")).unwrap();
    assert!(hmr_raw.contains("\"build_id\": 7"));

    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(&hook)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "dev-hook.mjs failed node --check: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
