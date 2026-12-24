use aether::brand::Brand;
use std::fs;
use std::path::Path;
use std::process::Command;

fn smoke_bin() -> &'static str {
    env!("CARGO_BIN_EXE_smoke")
}

fn temp_dir(label: &str) -> std::path::PathBuf {
    let mut dir = std::env::temp_dir();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    dir.push(format!("smoke-test-{label}-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn brand_smoke_metadata_and_extensions() {
    assert_eq!(Brand::Smoke.binary(), "smoke");
    assert_eq!(Brand::Smoke.title(), "Smoke");
    assert_eq!(Brand::Smoke.extension(), "smoke");
    assert_eq!(Brand::Smoke.manifest(), "smoke.json");
    assert_eq!(
        Brand::from_source(Path::new("app.smoke")),
        Some(Brand::Smoke)
    );
    assert_eq!(Brand::from_source(Path::new("app.oz")), Some(Brand::Onza));
    assert_eq!(Brand::from_source(Path::new("app.onza")), Some(Brand::Onza));
    assert_eq!(
        Brand::from_source(Path::new("app.oki")),
        Some(Brand::Orkalio)
    );
    assert_eq!(Brand::from_source(Path::new("app.toco")), Some(Brand::Toco));
    assert_eq!(Brand::from_source(Path::new("app.ae")), Some(Brand::Aether));
    assert_eq!(
        Brand::from_manifest(Path::new("/tmp/proj/smoke.json")),
        Some(Brand::Smoke)
    );
}

#[test]
fn smoke_new_verify_and_generate_project() {
    let dir = temp_dir("new-verify");
    let out = Command::new(smoke_bin())
        .current_dir(&dir)
        .args(["new", "api", "shop"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "smoke new failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let shop = dir.join("shop");
    assert!(shop.join("smoke.json").is_file());
    assert!(shop.join("app.smoke").is_file());

    let gen = Command::new(smoke_bin())
        .current_dir(&shop)
        .args(["generate", "crud", "Product"])
        .output()
        .unwrap();
    assert!(
        gen.status.success(),
        "smoke generate failed: {}",
        String::from_utf8_lossy(&gen.stderr)
    );
    assert!(shop.join("src/product.smoke").is_file());
    let entry_src = fs::read_to_string(shop.join("app.smoke")).unwrap();
    assert!(entry_src.contains("import \"./src/product\""));

    let verify = Command::new(smoke_bin())
        .current_dir(&shop)
        .args(["verify", "--json"])
        .output()
        .unwrap();
    assert!(
        verify.status.success(),
        "smoke verify failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn smoke_runs_a_program_with_imports() {
    let dir = temp_dir("run");
    fs::write(
        dir.join("greet.smoke"),
        "fn greet(who: String) -> String {\n  \"Hello, {who}!\"\n}\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.smoke"),
        "import \"./greet\"\n\nprint(greet(\"Ember\"))\n",
    )
    .unwrap();

    let out = Command::new(smoke_bin())
        .current_dir(&dir)
        .args(["run", "main.smoke"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "smoke run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Hello, Ember!"),
        "unexpected stdout: {stdout}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn smoke_sdk_favicon_reserved_route_and_mcp() {
    let dir = temp_dir("sdk-web-mcp");
    let app = dir.join("app.smoke");
    fs::write(
        &app,
        r#"model Note {
  title: String
}

service Notes {
  @get "/api/notes"
  fn list() -> List<Note> {
    []
  }
}

view Home() uses [ui] {
  render {
    Page(title: "Smoke Demo") {
      Heading("White smoke")
    }
  }
}

route "/" -> Home
"#,
    )
    .unwrap();

    // 1. TypeScript & Python SDK emit SmokeClient alias
    let ts_sdk = Command::new(smoke_bin())
        .current_dir(&dir)
        .args(["sdk", "app.smoke", "--lang", "ts"])
        .output()
        .unwrap();
    assert!(ts_sdk.status.success());
    assert!(
        String::from_utf8_lossy(&ts_sdk.stdout).contains("export { AetherClient as SmokeClient };")
    );

    let py_sdk = Command::new(smoke_bin())
        .current_dir(&dir)
        .args(["sdk", "app.smoke", "--lang", "python"])
        .output()
        .unwrap();
    assert!(py_sdk.status.success());
    assert!(String::from_utf8_lossy(&py_sdk.stdout).contains("SmokeClient = AetherClient"));

    // 2. Web build embeds the Smoke favicon + Smoke generator meta
    let web_out = Command::new(smoke_bin())
        .current_dir(&dir)
        .args(["build", "app.smoke", "--target", "web", "--out", "dist"])
        .output()
        .unwrap();
    assert!(
        web_out.status.success(),
        "smoke web build failed: {}",
        String::from_utf8_lossy(&web_out.stderr)
    );
    let html = fs::read_to_string(dir.join("dist/web/index.html")).unwrap();
    assert!(html.contains("Smoke v"));
    assert!(html.contains("aria-label=%22Smoke%22"));

    // 3. Reserved /_smoke/ route is rejected with E0138
    let bad = aether::analyze(
        "bad.smoke",
        "service S { @get \"/_smoke/mine\" fn f() -> Int { 1 } }\n",
    );
    assert!(bad.diagnostics.iter().any(|d| d.code == "E0138"));

    // 4. MCP exposes smoke_* tools
    let mut child = Command::new(smoke_bin())
        .arg("mcp")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n")
        .unwrap();
    let mcp_out = child.wait_with_output().unwrap();
    assert!(mcp_out.status.success());
    let mcp_text = String::from_utf8_lossy(&mcp_out.stdout);
    assert!(mcp_text.contains("smoke_generate"));
    assert!(mcp_text.contains("smoke_spec"));

    let _ = fs::remove_dir_all(&dir);
}
