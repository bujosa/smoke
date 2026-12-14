use std::fs;
use std::io::Cursor;

use aether::analyze_file;
use aether::codegen::{
    build_program, build_program_with_files, build_program_with_options, test_runner, BuildOptions,
    BuildTarget,
};
use aether::dev::{
    build_dev_targets, build_server_env, ensure_dev_secret, parse_dotenv, server_fingerprint,
    write_dev_hook, write_hmr_state, write_hmr_state_with_kind,
};
use aether::json_parse::{parse_json, JsonVal};
use aether::lsp::{
    discover_entry_file, path_to_uri, read_lsp_message, uri_to_path, write_lsp_message, LspServer,
};
use aether::scaffold::{scaffold_project, ProjectTemplate};

#[test]
fn json_parser_handles_nested_values_escapes_and_surrogates() {
    let raw =
        r#"{"ok": true, "count": -42, "pi": 3.14, "arr": [null, "a\nb\t\"c\"", "\uD83D\uDE80"]}"#;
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

    fs::write(
        dir.join("aether.json"),
        r#"{"name":"demo","entry":"app.ae"}"#,
    )
    .unwrap();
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

#[test]
fn lsp_unrelated_sibling_isolation_and_utf8_uri_roundtrip() {
    // M3: UTF-8 percent-encoding round-trip (no Latin-1 mojibake)
    let unicode_path = std::path::PathBuf::from("/tmp/aether_español_🚀/app.ae");
    let uri = path_to_uri(&unicode_path);
    assert!(
        uri.contains("%C3%B1"),
        "Expected UTF-8 percent-encoding for 'ñ', got: {}",
        uri
    );
    assert_eq!(uri_to_path(&uri).as_deref(), Some(unicode_path.as_path()));

    // M1 & M2: Sibling standalone file next to aether.json gets its own diagnostics
    // and never wipes diagnostics of the project entry.
    let dir = std::env::temp_dir().join(format!("aether_v05_lsp_iso_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    fs::write(
        dir.join("aether.json"),
        r#"{"name":"shop","entry":"shop.ae"}"#,
    )
    .unwrap();
    let shop_path = dir.join("shop.ae");
    let shop_broken = "fn broken_shop() -> Int {\n  const x = 1\n  x\n}\n";
    fs::write(&shop_path, shop_broken).unwrap();

    let sibling_path = dir.join("standalone.ae");
    let sibling_broken = "fn helper_sib() -> Int {\n  const y = 2\n  y\n}\n";
    fs::write(&sibling_path, sibling_broken).unwrap();

    let mut srv = LspServer::new();
    let root_uri = path_to_uri(&fs::canonicalize(&dir).unwrap());
    let shop_uri = path_to_uri(&fs::canonicalize(&shop_path).unwrap());
    let sibling_uri = path_to_uri(&fs::canonicalize(&sibling_path).unwrap());

    let init_msg = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{}"}}}}"#,
        root_uri
    ))
    .unwrap();
    let _ = srv.handle_message(&init_msg);

    // 1. Open shop.ae -> gets E0030
    let open_shop = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"aether","version":1,"text":{}}}}}}}"#,
        shop_uri,
        aether::json::escape_str(shop_broken)
    ))
    .unwrap();
    let (shop_notifs, _) = srv.handle_message(&open_shop);
    assert!(shop_notifs
        .iter()
        .any(|n| n.contains(&shop_uri) && n.contains("E0030")));

    // 2. Open unrelated standalone.ae -> MUST emit E0030 for standalone.ae (M1)
    // AND MUST NOT wipe shop.ae diagnostics (M2)!
    let open_sib = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"aether","version":1,"text":{}}}}}}}"#,
        sibling_uri,
        aether::json::escape_str(sibling_broken)
    ))
    .unwrap();
    let (sib_notifs, _) = srv.handle_message(&open_sib);
    assert!(
        sib_notifs
            .iter()
            .any(|n| n.contains(&sibling_uri) && n.contains("E0030")),
        "Unrelated sibling must still receive its own diagnostics, got: {:?}",
        sib_notifs
    );
    assert!(
        !sib_notifs.iter().any(|n| n.contains(&shop_uri)),
        "Analyzing sibling must NOT clear shop.ae diagnostics, got: {:?}",
        sib_notifs
    );

    // Hover on standalone.ae works
    let hover_sib = parse_json(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{}"}},"position":{{"line":0,"character":5}}}}}}"#,
        sibling_uri
    ))
    .unwrap();
    let (hover_resps, _) = srv.handle_message(&hover_sib);
    assert!(
        hover_resps[0].contains("fn helper_sib()"),
        "Expected hover on standalone.ae, got: {}",
        hover_resps[0]
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn json_parser_linear_speed_and_depth_limit() {
    // M7a: 256 KB string must parse in linear time (well under 500ms)
    let big_str = "a".repeat(256 * 1024);
    let payload = format!(r#"{{"text":"{}"}}"#, big_str);
    let start = std::time::Instant::now();
    let val = parse_json(&payload).expect("large JSON failed");
    assert_eq!(
        val.get("text").and_then(|v| v.as_str()).map(|s| s.len()),
        Some(256 * 1024)
    );
    assert!(
        start.elapsed() < std::time::Duration::from_millis(500),
        "JSON parser took too long ({:?}), likely quadratic",
        start.elapsed()
    );

    // M7b: Deep nesting returns Err instead of overflowing the stack
    let deep = format!("{}{}", "[".repeat(1000), "]".repeat(1000));
    let err = parse_json(&deep).expect_err("deeply nested JSON should error");
    assert!(
        err.to_lowercase().contains("depth"),
        "Unexpected error: {}",
        err
    );
}

#[test]
fn dev_server_env_precedence_and_extern_fingerprint() {
    // M6: CLI --port and dev hook vars override .env; .env still supplies app secrets/vars
    let dotenv = vec![
        ("PORT".to_string(), "3000".to_string()),
        (
            "AETHER_DEV_HOOK".to_string(),
            "file:///evil.mjs".to_string(),
        ),
        ("STRIPE_KEY".to_string(), "sk_test_123".to_string()),
    ];
    let env = build_server_env(
        "4318",
        "file:///real-hook.mjs",
        std::path::Path::new("/tmp/hmr.json"),
        "dev-secret-abc",
        &dotenv,
    );
    assert_eq!(env.get("PORT").map(String::as_str), Some("4318"));
    assert_eq!(
        env.get("AETHER_DEV_HOOK").map(String::as_str),
        Some("file:///real-hook.mjs")
    );
    assert_eq!(
        env.get("STRIPE_KEY").map(String::as_str),
        Some("sk_test_123")
    );
    assert_eq!(
        env.get("AETHER_AUTH_SECRET").map(String::as_str),
        Some("dev-secret-abc")
    );

    // M5: Server fingerprint detects edits to a server-realm extern .mjs module
    let dir = std::env::temp_dir().join(format!("aether_v05_dev_ext_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("helper.mjs"),
        "export function hi(s) { return 'v1:' + s; }\n",
    )
    .unwrap();
    let app = dir.join("app.ae");
    fs::write(
        &app,
        "extern fn hi(s: String) -> String from \"./helper.mjs\" uses [log]\n\nservice S {\n  fn greet(s: String) -> String uses [log] {\n    hi(s)\n  }\n}\n",
    )
    .unwrap();

    let res = analyze_file(&app).unwrap();
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let dist = dir.join("dist");
    build_program_with_files(&res.program, &res.files, BuildTarget::Server, &dist).unwrap();
    let server_path = dist.join("server/server.mjs");
    let fp1 = server_fingerprint(&res.program, &server_path);

    // Edit helper.mjs and rebuild -> server.mjs is identical, but server_fingerprint MUST change
    fs::write(
        dir.join("helper.mjs"),
        "export function hi(s) { return 'v2:' + s; }\n",
    )
    .unwrap();
    build_program_with_files(&res.program, &res.files, BuildTarget::Server, &dist).unwrap();
    let fp2 = server_fingerprint(&res.program, &server_path);
    assert_ne!(
        fp1, fp2,
        "server_fingerprint must detect server-realm extern edits"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_targets_are_ultralight_without_mobile_bloat() {
    let dir = std::env::temp_dir().join(format!("aether_dev_ultralight_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let out_dir = dir.join(".aether-dev");
    fs::create_dir_all(out_dir.join("mobile")).unwrap();
    fs::write(out_dir.join("mobile/App.tsx"), "// stale").unwrap();

    // 1. API-only app: emits ONLY server/server.mjs, removes stale mobile/ and web/
    let api_path = dir.join("api.oki");
    fs::write(
        &api_path,
        "service Ping {\n  @get \"/ping\"\n  fn ping() -> String { return \"ok\" }\n}\n",
    )
    .unwrap();
    let api_res = analyze_file(&api_path).unwrap();
    assert!(!api_res.has_errors(), "{:#?}", api_res.diagnostics);
    let has_web = build_dev_targets(&api_res.program, &api_res.files, &out_dir).unwrap();
    assert!(!has_web, "API-only app should not build web target");
    assert!(out_dir.join("server/server.mjs").is_file());
    assert!(!out_dir.join("web").exists());
    assert!(!out_dir.join("mobile").exists());

    // 2. Fullstack app: emits ONLY server/ + web/, never mobile/
    let fs_path = dir.join("full.oki");
    fs::write(
        &fs_path,
        "service Ping {\n  @get \"/ping\"\n  fn ping() -> String { return \"ok\" }\n}\nview Home() uses [ui] {\n  render { Page(title: \"Hi\") { Heading(\"Hi\") } }\n}\nroute \"/\" -> Home\n",
    )
    .unwrap();
    let fs_res = analyze_file(&fs_path).unwrap();
    assert!(!fs_res.has_errors(), "{:#?}", fs_res.diagnostics);
    let has_web = build_dev_targets(&fs_res.program, &fs_res.files, &out_dir).unwrap();
    assert!(has_web, "Fullstack app should build web target");
    assert!(out_dir.join("server/server.mjs").is_file());
    assert!(out_dir.join("web/index.html").is_file());
    assert!(out_dir.join("web/app.js").is_file());
    assert!(out_dir.join("web/styles.css").is_file());
    assert!(!out_dir.join("mobile").exists());

    // 3. HMR state supports zero-reload CSS kind + dev hook uses fs.watch & swapCss
    write_hmr_state_with_kind(&out_dir, 9, true, "css", None, &[]).unwrap();
    let hmr_raw = fs::read_to_string(out_dir.join("hmr.json")).unwrap();
    assert!(hmr_raw.contains("\"build_id\": 9"));
    assert!(hmr_raw.contains("\"kind\": \"css\""));
    let hook_path = write_dev_hook(&out_dir).unwrap();
    let hook_src = fs::read_to_string(hook_path).unwrap();
    assert!(hook_src.contains("fs.watch"));
    assert!(hook_src.contains("swapCss"));
    assert!(hook_src.contains("Orkalio Compile Error"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runtime_and_css_tree_shaking_keeps_simple_apps_ultralight() {
    let dir = std::env::temp_dir().join(format!("aether_treeshake_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);

    let hello = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello.oki");
    let res = analyze_file(&hello).unwrap();
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let out = dir.join("hello");
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::All,
        &out,
        BuildOptions { minify: true },
    )
    .unwrap();

    let server_js = fs::read_to_string(out.join("server/server.mjs")).unwrap();
    let web_js = fs::read_to_string(out.join("web/app.js")).unwrap();
    let web_css = fs::read_to_string(out.join("web/styles.css")).unwrap();
    let mobile_rt = fs::read_to_string(out.join("mobile/aether-runtime.js")).unwrap();

    // Server omits unused tasks/channels, SQLite/JSON DB, AI/email, net, crypto, Turso sync
    for forbidden in [
        "__ae_ai_provider",
        "__ae$select",
        "createSqliteDb",
        "__ae_net_request",
        "libsql-http",
        "__ae_pure_sha256_bytes",
    ] {
        assert!(
            !server_js.contains(forbidden),
            "hello.oki server.mjs should tree-shake {forbidden}"
        );
    }

    // Web JS omits server providers, chart, codeblock highlighter, ws/live, device, net, crypto, physics, celebrate, storage
    for forbidden in [
        "__ae_ai_provider",
        "__ae_renderChart",
        "__ae_hlCode",
        "__ae_subscribeChannel",
        "__ae_subscribeLive",
        "__ae_net_request",
        "__ae_pure_sha256_bytes",
        "device.camera.capture",
        "const physics=",
        "ui.celebrate=",
        "__aeMemStorage",
    ] {
        assert!(
            !web_js.contains(forbidden),
            "hello.oki web/app.js should tree-shake {forbidden}"
        );
    }

    // Fixpoint core helper pruning + tight VDOM keep hello.oki web/app.js well under 10 KB!
    for forbidden in [
        "__ae_dec_enum",
        "__ae_dec_map",
        "__ae_extern_value",
        "__ae_unique",
        "__ae_tabKey",
        "__aeSvgTags",
    ] {
        assert!(
            !web_js.contains(forbidden),
            "hello.oki web/app.js should prune unused helper {forbidden}"
        );
    }
    assert!(
        web_js.len() < 10 * 1024,
        "hello.oki minified web/app.js should stay under 10 KB, got {} bytes",
        web_js.len()
    );

    // Server subsystem tree-shaking omits unused auth API, fs, rate-limit, and cache
    for forbidden in [
        "hash_password",
        "__aeFsSafeRel",
        "__aeRateBuckets",
        "function __ae_cacheGet",
        "__ae_dec_enum",
        "__ae_extern_value",
    ] {
        assert!(
            !server_js.contains(forbidden),
            "hello.oki server/server.mjs should tree-shake {forbidden}"
        );
    }

    // Web CSS omits unused Splash, Modal, CodeBlock, Docs theme, Chart, Accordion, Table, Tabs, Avatar, Toast/Confetti styles
    for forbidden in [
        ".ae-splash",
        ".ae-modal-backdrop",
        ".ae-codeblock",
        ".ae-page-docs",
        ".ae-chart-svg",
        ".ae-accordion",
        ".ae-table",
        ".ae-tabs",
        ".ae-avatar",
        ".ae-confetti-canvas",
    ] {
        assert!(
            !web_css.contains(forbidden),
            "hello.oki web/styles.css should tree-shake {forbidden}"
        );
    }

    // Edge target omits unused DB, queue, auth, env, http, and core helpers on stateless hello.oki
    build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Edge,
        &out,
        BuildOptions { minify: true },
    )
    .unwrap();
    let edge_js = fs::read_to_string(out.join("edge/worker.mjs")).unwrap();
    for forbidden in [
        "edge-memory",
        "__ae_memory_queue",
        "const physics=",
        "__aeEdgeSessions",
        "__ae_dec_enum",
        "__ae_extern_value",
    ] {
        assert!(
            !edge_js.contains(forbidden),
            "hello.oki edge/worker.mjs should tree-shake {forbidden}"
        );
    }

    // C11 target strips unused auth, rate-limit, and cache subsystems via preprocessor flags
    let c_src = aether::codegen::c_backend::emit_c(&res.program).expect("emit_c hello.oki");
    assert!(c_src.contains("#define AE_HAS_AUTH 0"));
    assert!(c_src.contains("#define AE_HAS_RATE_LIMIT 0"));
    assert!(c_src.contains("#define AE_HAS_CACHE 0"));
    assert!(c_src.contains("ae_parse_headers"));

    // Mobile runtime never embeds server-only LLM API providers
    assert!(!mobile_rt.contains("api.openai.com"));
    assert!(!mobile_rt.contains("api.anthropic.com"));

    // Verify all emitted JS parses cleanly in Node
    for js_file in [
        out.join("server/server.mjs"),
        out.join("web/app.js"),
        out.join("edge/worker.mjs"),
        out.join("mobile/aether-runtime.js"),
    ] {
        let chk = std::process::Command::new("node")
            .arg("--check")
            .arg(&js_file)
            .output()
            .unwrap();
        assert!(
            chk.status.success(),
            "{} failed node --check: {}",
            js_file.display(),
            String::from_utf8_lossy(&chk.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
