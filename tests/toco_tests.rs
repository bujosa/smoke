use aether::json_parse::{parse_json, JsonVal};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

const BIN: &str = env!("CARGO_BIN_EXE_toco");

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "toco-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &Path, args: &[&str]) -> String {
    run_with(BIN, dir, args)
}

fn run_with(binary: &str, dir: &Path, args: &[&str]) -> String {
    let r = Command::new(binary)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{args:?} {} {}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8(r.stdout).unwrap()
}
fn call(dir: &Path, name: &str, args: &str, expect_error: bool) -> JsonVal {
    mcp_call(BIN, "toco", dir, name, args, expect_error)
}

fn mcp_call(
    binary: &str,
    brand: &str,
    dir: &Path,
    name: &str,
    args: &str,
    expect_error: bool,
) -> JsonVal {
    let input = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}
{{"jsonrpc":"2.0","method":"notifications/initialized"}}
{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"{brand}_{name}","arguments":{args}}}}}
"#
    );
    let mut child = Command::new(binary)
        .arg("mcp")
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let lines = String::from_utf8(output.stdout).unwrap();
    let mut lines = lines.lines();
    assert!(lines.next().unwrap().contains(&format!("{brand}-mcp")));
    let msg = parse_json(lines.next().unwrap()).unwrap();
    assert!(lines.next().is_none());
    let result = msg.get("result").unwrap();
    let text = result.get("content").unwrap().as_arr().unwrap()[0]
        .get("text")
        .unwrap()
        .as_str()
        .unwrap();
    assert_eq!(
        result.get("isError").unwrap().as_bool(),
        Some(expect_error),
        "{name}: {text}"
    );
    parse_json(text).unwrap_or_else(|_| JsonVal::Str(text.into()))
}

#[test]
fn logging_never_corrupts_cli_or_mcp_test_reports() {
    let root = Workspace::new();
    let dir = &root.0;
    let bin = env!("CARGO_BIN_EXE_orkalio");
    let call = |name, fail| {
        mcp_call(
            bin,
            "orkalio",
            dir,
            name,
            r#"{"file":"app.oki","strict":true}"#,
            fail,
        )
    };
    let source = r#"fn main() { print("Hola") }
service Logs { fn notice() uses [log] { log.info("segunda línea") } }
test "verbose" {
  print("checking")
  Logs.notice()
  assert 2 + 2 == 4
}
test "quiet" { assert true }"#;
    fs::write(dir.join("app.oki"), source).unwrap();
    let text = run_with(bin, dir, &["test"]);
    assert!(text.contains("PASS  verbose") && text.contains("segunda línea"));
    let json = parse_json(&run_with(bin, dir, &["test", "--json"])).unwrap();
    for report in [json, call("test", false)] {
        let cases = report.get("results").unwrap().as_arr().unwrap();
        assert_eq!(cases[0].get("logs").unwrap().as_arr().unwrap().len(), 2);
        assert!(cases[1].get("logs").is_none());
    }
    let verified = parse_json(&run_with(bin, dir, &["verify", "--json", "--strict"])).unwrap();
    for report in [verified, call("verify", false)] {
        assert_eq!(report.get("tests_passed").unwrap().as_i64(), Some(2));
    }
    fs::write(dir.join("app.oki"), source.replace("== 4", "== 5")).unwrap();
    let failed = call("verify", true);
    assert_eq!(failed.get("failed").unwrap().as_i64(), Some(1));
    let case = &failed.get("results").unwrap().as_arr().unwrap()[0];
    assert!(case.get("logs").is_some() && case.get("error").is_some());
}

#[test]
fn agents_can_plan_and_create_a_spanish_worker_without_overwriting_files() {
    let root = Workspace::new();
    let dir = &root.0;
    let invoke = |tool: &str, args: &str, error: bool| {
        mcp_call(
            env!("CARGO_BIN_EXE_orkalio"),
            "orkalio",
            dir,
            tool,
            args,
            error,
        )
    };
    let args = r#"{"template":"worker","name":"articulos","es":true}"#;
    let plan = invoke("plan", args, false);
    assert_eq!(plan.get("language").unwrap().as_str(), Some("es"));
    let preview = invoke(
        "new",
        r#"{"template":"worker","name":"articulos","es":true,"dry_run":true}"#,
        false,
    );
    assert_eq!(plan, preview);
    invoke(
        "new",
        r#"{"template":"worker","name":"articulos","es":"false"}"#,
        true,
    );
    assert!(!dir.join("articulos").exists());
    let created = invoke("new", args, false);
    assert_eq!(plan.get("files"), created.get("files"));
    assert_eq!(created.get("language").unwrap().as_str(), Some("es"));
    let readme = dir.join("articulos/README.md");
    let guide = fs::read_to_string(&readme).unwrap();
    assert!(guide.contains("Procesa un artículo") && guide.contains("queue.retry(id)"));
    fs::write(&readme, "Mis cambios").unwrap();
    invoke("new", args, true);
    assert_eq!(fs::read_to_string(&readme).unwrap(), "Mis cambios");
}

#[test]
fn mcp_can_start_empty_plan_extend_and_verify_without_a_shell() {
    let root = Workspace::new();
    let dir = &root.0;
    let catalog = call(dir, "examples", "{}", false);
    let templates = catalog.get("templates").unwrap().as_arr().unwrap();
    assert_eq!(templates.len(), aether::scaffold::STARTERS.len());
    assert!(templates
        .iter()
        .any(|entry| entry.get("name").and_then(|n| n.as_str()) == Some("endpoint")));
    let button = call(dir, "ui", r#"{"component":"Button"}"#, false);
    assert_eq!(button.get("components").unwrap().as_arr().unwrap().len(), 1);
    let args = r#"{"template":"api","name":"shop"}"#;
    let plan = call(dir, "plan", args, false);
    assert!(!dir.join("shop").exists());
    let new = call(dir, "new", args, false);
    assert_eq!(plan.get("files"), new.get("files"));
    assert_eq!(new.get("entry").unwrap().as_str(), Some("app.toco"));
    let entry = dir.join("shop/app.toco");
    let original = fs::read_to_string(&entry).unwrap();
    let add = r#"{"dir":"shop","kind":"crud","name":"Product"}"#;
    let plan = call(dir, "plan", add, false);
    let module = dir.join("shop/src/product.toco");
    assert!(!module.exists());
    assert_eq!(fs::read_to_string(&entry).unwrap(), original);
    call(dir, "generate", add, false);
    assert_eq!(
        fs::read_to_string(&module).unwrap(),
        plan.get("source").unwrap().as_str().unwrap()
    );
    let current = fs::read_to_string(&entry).unwrap();
    assert!(current.starts_with(&original));
    call(dir, "generate", add, true);
    assert_eq!(fs::read_to_string(&entry).unwrap(), current);
    let file = r#"{"file":"shop/app.toco"}"#;
    let api = call(dir, "openapi", file, false);
    assert!(api
        .get("paths")
        .unwrap()
        .get("/api/products/{id}")
        .unwrap()
        .get("patch")
        .is_some());
    let report = call(dir, "verify", r#"{"dir":"shop","minify":true}"#, false);
    assert_eq!(report.get("tests_passed").unwrap().as_u32(), Some(4));
    assert!(dir.join("shop/dist/server/server.mjs").exists());
    assert!(!dir.join("shop/dist/web").exists());
    call(
        dir,
        "build",
        r#"{"file":"shop/app.toco","out":"raw"}"#,
        false,
    );
    assert!(!dir.join("raw/web").exists());
    let server = |p: &str| fs::read(dir.join(p).join("server/server.mjs")).unwrap();
    assert!(server("raw").len() > server("shop/dist").len());
    call(dir, "build", r#"{"dir":"shop","minify":"false"}"#, true);
    call(dir, "new", r#"{"name":"../escape"}"#, true);
    call(
        dir,
        "generate",
        r#"{"dir":"shop","kind":"view","name":"../escape"}"#,
        true,
    );
    call(
        dir,
        "generate",
        r#"{"dir":"shop","kind":"model","name":"Item"}"#,
        true,
    );
    assert!(!dir.join("shop/src/item.toco").exists());
}

#[test]
fn endpoint_starter_matches_the_first_lesson_and_has_a_single_server_target() {
    let root = Workspace::new();
    let intro = orkalio(&root.0, &["new", "endpoint", "saludo", "--es"]);
    assert!(intro.contains("orkalio test") && intro.contains("orkalio dev"));
    assert!(intro.contains("http://localhost:3000/hello"));
    let dir = root.0.join("saludo");
    assert_eq!(
        fs::read_to_string(dir.join("app.oki")).unwrap(),
        include_str!("../examples/hello.smoke")
    );
    let readme = fs::read_to_string(dir.join("README.md")).unwrap();
    assert!(readme.contains("curl -i http://localhost:3000/hello") && readme.contains("200 OK"));
    let output = orkalio(&dir, &["verify", "--strict"]);
    assert!(output.contains("1 test passed."));
    assert!(dir.join("dist/server/server.mjs").is_file());
    assert!(!dir.join("dist/web").exists() && !dir.join("dist/mobile").exists());
}

#[test]
fn all_toco_projects_can_be_opened_by_the_legacy_binary() {
    let root = Workspace::new();
    for starter in aether::scaffold::STARTERS {
        let dir = root.0.join(starter.name);
        run(&root.0, &["new", starter.name, starter.name]);
        assert!(dir.join("toco.json").is_file());
        let file = dir.join(if starter.name == "package" {
            "src/lib.toco"
        } else {
            "app.toco"
        });
        assert!(file.is_file());
        let report = run(&dir, &["verify", "--minify"]);
        assert!(report.contains("1 test passed") || report.contains("tests passed"));
        let old = Command::new(env!("CARGO_BIN_EXE_aether"))
            .arg("check")
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(old.status.success(), "{}", starter.name);
        if starter.name == "worker" {
            let context = run(&dir, &["context", "--json"]);
            assert!(context.contains("article.slug") && context.contains("Articles.assign_slug"));
        }
    }
}

#[test]
fn mixed_modules_and_packages_keep_project_defaults() {
    let root = Workspace::new();
    run(&root.0, &["new", "package", "tools"]);
    run(&root.0, &["new", "web", "site"]);
    let site = root.0.join("site");
    run(&site, &["add", "tools", "--path", "../tools"]);
    assert!(site.join("toco.lock").exists());
    assert!(!site.join("aether.json").exists());
    fs::write(site.join("old.ae"), "fn legacy() -> Int { 42 }\n").unwrap();
    fs::write(site.join("new.toco"), "fn modern() -> Int { 1 }\n").unwrap();
    fs::write(
        site.join("app.toco"),
        r#"import "./old"
import "./new"
import { clamp } from "tools/lib"
test "mixed sources" { assert clamp(legacy(), 0, modern()) == 1 }
"#,
    )
    .unwrap();
    run(&site, &["verify"]);
    assert!(site.join("dist/web/index.html").exists());
    let pkg = root.0.join("tools");
    run(&pkg, &["pkg", "pack", "--out", "archive.tar.gz"]);
    let list = Command::new("tar")
        .current_dir(pkg)
        .args(["-tzf", "archive.tar.gz"])
        .output()
        .unwrap();
    let files = String::from_utf8(list.stdout).unwrap();
    assert!(files.contains("src/lib.toco") && files.contains("toco.json"));
}

#[test]
fn verification_stops_before_building_on_failed_tests() {
    let root = Workspace::new();
    fs::write(root.0.join("app.toco"), r#"test "fail" { assert false }"#).unwrap();
    let report = call(&root.0, "verify", "{}", true);
    assert_eq!(report.get("failed").unwrap().as_u32(), Some(1));
    assert!(!root.0.join("dist").exists());
}

fn smoke(dir: &Path, args: &[&str]) -> String {
    run_with(env!("CARGO_BIN_EXE_smoke"), dir, args)
}
fn orkalio(dir: &Path, args: &[&str]) -> String {
    run_with(env!("CARGO_BIN_EXE_orkalio"), dir, args)
}

#[test]
fn orkalio_generates_short_files_and_verifies_the_documented_api() {
    let root = Workspace::new();
    orkalio(&root.0, &["new", "api", "aether-shop", "--es"]);
    let shop = root.0.join("aether-shop");
    let entry = shop.join("app.oki");
    let source = fs::read_to_string(&entry).unwrap();
    assert!(orkalio(&shop, &["context"]).starts_with("# Orkalio Context: app.oki"));
    assert!(orkalio(&shop, &["openapi"]).contains("Generated by Orkalio"));
    assert!(orkalio(&shop, &["migrate"]).starts_with("-- Orkalio SQLite Migration"));
    assert!(orkalio(&shop, &["bench", "--iterations", "1"]).contains("Orkalio Compiler Benchmark"));
    assert!(source.contains(r#"import "./src/services""#));
    assert!(fs::read_to_string(shop.join("orkalio.json"))
        .unwrap()
        .contains("aether-shop"));
    let guide = fs::read_to_string(shop.join("README.md")).unwrap();
    assert!(guide.contains("orkalio verify") && guide.contains("app.oki"));
    let plan = orkalio(
        &shop,
        &["generate", "crud", "Product", "--dry-run", "--json"],
    );
    assert!(plan.contains("product.oki"));
    assert_eq!(source, fs::read_to_string(&entry).unwrap());
    assert!(!shop.join("src/product.oki").exists());
    orkalio(&shop, &["generate", "crud", "Product"]);
    assert!(fs::read_to_string(&entry)
        .unwrap()
        .contains(r#"import "./src/product""#));
    let report = orkalio(&shop, &["verify", "--minify", "--json"]);
    assert_eq!(
        parse_json(&report)
            .unwrap()
            .get("tests_passed")
            .unwrap()
            .as_u32(),
        Some(4)
    );
    assert!(shop.join("dist/server/server.mjs").is_file());
}

#[test]
fn orkalio_keeps_legacy_manifests_and_prefers_the_importing_suffix() {
    let root = Workspace::new();
    orkalio(&root.0, &["new", "package", "tools"]);
    let pkg = root.0.join("tools");
    orkalio(&pkg, &["pkg", "pack", "--out", "archive.tar.gz"]);
    let list = Command::new("tar")
        .current_dir(&pkg)
        .args(["-tzf", "archive.tar.gz"])
        .output()
        .unwrap();
    let files = String::from_utf8(list.stdout).unwrap();
    assert!(files.contains("src/lib.oki") && files.contains("orkalio.json"));
    for (binary, brand, ext, value) in [
        (env!("CARGO_BIN_EXE_orkalio"), "orkalio", "oki", 1),
        (BIN, "toco", "toco", 2),
        (env!("CARGO_BIN_EXE_aether"), "aether", "ae", 3),
    ] {
        run_with(binary, &root.0, &["new", "web", brand]);
        let dir = root.0.join(brand);
        orkalio(&dir, &["add", "tools", "--path", "../tools"]);
        assert!(dir.join(format!("{brand}.lock")).is_file());
        assert_eq!(dir.join("orkalio.json").exists(), brand == "orkalio");
        for (suffix, n) in [("oki", 1), ("toco", 2), ("ae", 3)] {
            fs::write(
                dir.join(format!("choice.{suffix}")),
                format!("fn pick() -> Int {{ {n} }}\n"),
            )
            .unwrap();
        }
        fs::write(dir.join("old.ae"), "fn low() -> Int { 0 }\n").unwrap();
        fs::write(dir.join("other.toco"), "fn high() -> Int { 4 }\n").unwrap();
        fs::write(
            dir.join(format!("app.{ext}")),
            format!(
                r#"import "./choice"
import "./old"
import "./other"
import {{ clamp }} from "tools/lib"
test "uses matching source" {{ assert clamp(pick(), low(), high()) == {value} }}
"#
            ),
        )
        .unwrap();
        orkalio(&dir, &["verify"]);
        let html = fs::read_to_string(dir.join("dist/web/index.html")).unwrap();
        assert!(html.to_lowercase().contains(&format!("built with {brand}")));
    }
}

#[test]
fn markdown_examples_check_and_run() {
    let workspace = Workspace::new();
    let dir = &workspace.0;
    for doc in [
        include_str!("../README.md"),
        include_str!("../docs/LANGUAGE_SPEC.md"),
    ] {
        let mut examples = 0;
        for (fence, ext) in [
            ("```smoke\n", "smoke"),
            ("```oz\n", "oz"),
            ("```oki\n", "oki"),
        ] {
            for block in doc.split(fence).skip(1) {
                let (code, _) = block.split_once("\n```").expect("unclosed code example");
                let demo = format!("demo.{ext}");
                fs::write(dir.join(&demo), code).unwrap();
                smoke(dir, &["check", &demo]);
                if code.lines().any(|line| line.starts_with("test ")) {
                    smoke(dir, &["test", &demo]);
                }
                examples += 1;
            }
        }
        assert!(examples > 0);
    }

    // Each snippet belongs to its own walkthrough and insertion point.
    let snippet = |heading: &str| {
        include_str!("../docs/SMOKE.md")
            .split_once(heading)
            .unwrap()
            .1
            .split("\n## ")
            .next()
            .unwrap()
            .split_once("```smoke\n")
            .unwrap()
            .1
            .split_once("\n```")
            .unwrap()
            .0
    };
    fs::write(dir.join("theme.smoke"), snippet("## Temas compartidos")).unwrap();
    smoke(dir, &["check", "theme.smoke", "--strict"]);

    let motion = snippet("## Anima una escena");
    fs::write(
        dir.join("scene.smoke"),
        format!("view Demo() uses [ui] {{ render {{ {motion} }} }}"),
    )
    .unwrap();
    smoke(dir, &["check", "scene.smoke", "--strict"]);

    let example = snippet("## Comparte una función entre proyectos");
    smoke(dir, &["new", "package", "utils", "--es"]);
    smoke(dir, &["new", "web", "portada", "--es"]);
    let site = dir.join("portada");
    smoke(&site, &["add", "utils", "--path", "../utils"]);
    smoke(&site, &["pkg", "audit"]);
    let entry = site.join("app.smoke");
    let code = fs::read_to_string(&entry).unwrap();
    fs::write(entry, format!("import \"utils\"\n{code}\n{example}\n")).unwrap();
    smoke(&site, &["verify"]);
}

#[test]
fn locked_audit_checks_local_files_without_touching_the_lockfile() {
    let binary = env!("CARGO_BIN_EXE_orkalio");
    let root = Workspace::new();
    let app = root.0.join("app");
    run_with(binary, &root.0, &["new", "web", "app"]);
    run_with(binary, &root.0, &["new", "package", "utils"]);
    let audit = |locked: bool, ok: bool| {
        let mut cmd = Command::new(binary);
        cmd.current_dir(&app).args(["pkg", "audit", "--json"]);
        if locked {
            cmd.arg("--locked");
        }
        let result = cmd.output().unwrap();
        let text = String::from_utf8(result.stdout).unwrap();
        assert_eq!(result.status.success(), ok, "{text}");
        let report = parse_json(&text).unwrap();
        assert_eq!(report.get("ok").unwrap().as_bool(), Some(ok));
        report
    };
    let lock = app.join("orkalio.lock");
    assert!(audit(true, false).get("error").is_some());
    assert!(!lock.exists());
    run_with(binary, &app, &["add", "utils", "--path", "../utils"]);
    audit(true, true);
    let original = fs::read_to_string(&lock).unwrap();
    let source = root.0.join("utils/src/lib.oki");
    let code = fs::read_to_string(&source).unwrap();
    fs::write(&source, format!("// revised\n{code}")).unwrap();
    audit(false, true);
    let drift = audit(true, false);
    let args = r#"{"dir":"app","locked":true}"#;
    let report = mcp_call(binary, "orkalio", &root.0, "pkg_audit", args, false);
    assert_eq!(report, drift);
    assert!(format!("{report:?}").contains("integrity"));
    assert_eq!(fs::read_to_string(&lock).unwrap(), original);
    run_with(binary, &app, &["install"]);
    audit(true, true);
    fs::write(&source, "fn broken( {").unwrap();
    audit(false, false);
    fs::remove_file(&source).unwrap();
    audit(false, false);
    fs::write(&lock, "{}").unwrap();
    audit(true, false);
    assert_eq!(fs::read_to_string(&lock).unwrap(), "{}");
}

#[cfg(unix)]
#[test]
fn packaging_rejects_symlinks_and_handles_dash_prefixed_files() {
    let binary = env!("CARGO_BIN_EXE_orkalio");
    let root = Workspace::new();
    run_with(binary, &root.0, &["new", "package", "utils"]);
    let dir = root.0.join("utils");
    fs::write(dir.join("-sample.oki"), "fn answer() -> Int { 42 }").unwrap();
    let preview = run_with(binary, &dir, &["pkg", "pack", "--dry-run", "--json"]);
    let plan = parse_json(&preview).unwrap();
    assert_eq!(plan.get("dry_run").unwrap().as_bool(), Some(true));
    assert!(!dir.join("utils-0.1.0.tar.gz").exists());
    let (archive, digest, count) = aether::package::pack_package(&dir, None).unwrap();
    assert_eq!(
        plan.get("integrity").unwrap().as_str(),
        Some(digest.as_str())
    );
    assert_eq!(plan.get("files").unwrap().as_arr().unwrap().len(), count);
    let contents = Command::new("tar")
        .arg("-tzf")
        .arg(archive)
        .output()
        .unwrap();
    assert!(contents.status.success());
    assert!(String::from_utf8(contents.stdout)
        .unwrap()
        .contains("-sample.oki"));
    std::os::unix::fs::symlink(&dir, dir.join("cycle")).unwrap();
    let err = aether::package::pack_package(&dir, None).unwrap_err();
    assert!(err.contains("symbolic link"), "{err}");
}

#[test]
fn sdk_exposes_orkalio_without_masking_a_user_type() {
    let root = Workspace::new();
    let dir = &root.0;
    orkalio(dir, &["new", "api", "store"]);
    let store = dir.join("store");
    for (lang, alias) in [
        ("ts", "AetherClient as OrkalioClient"),
        ("python", "OrkalioClient = AetherClient"),
    ] {
        let sdk = orkalio(&store, &["sdk", "--lang", lang]);
        assert!(sdk.contains("Generated by Orkalio"));
        assert!(sdk.contains(alias));
        assert!(sdk.contains("class AetherClient"));
        fs::write(dir.join("custom.oki"), "model OrkalioClient { id: String }").unwrap();
        let sdk = orkalio(dir, &["sdk", "custom.oki", "--lang", lang]);
        assert!(!sdk.contains(alias));
    }
}

#[test]
fn spanish_examples_match_the_starter_sources_on_disk() {
    let root = Workspace::new();
    let compiler = env!("CARGO_BIN_EXE_orkalio");
    for (template, source) in [("mobile", "app.oki"), ("fullstack", "src/views.oki")] {
        let parent = root.0.join(template);
        fs::create_dir(&parent).unwrap();
        let args = format!(r#"{{"template":"{template}","es":true}}"#);
        let example = mcp_call(compiler, "orkalio", &parent, "examples", &args, false);
        assert!(!parent.join("demo").exists());
        orkalio(&parent, &["new", template, "demo", "--es"]);
        let files = example.get("files").unwrap().as_arr().unwrap();
        for f in files {
            let path = f.get("path").unwrap().as_str().unwrap();
            let disk = fs::read_to_string(parent.join("demo").join(path)).unwrap();
            assert_eq!(f.get("source").unwrap().as_str(), Some(disk.as_str()));
            assert!(!disk.contains("{{"), "unresolved substitution in {path}");
        }
        orkalio(&parent, &["new", template, "english/demo"]);
        let english = fs::read_to_string(parent.join("english/demo").join(source)).unwrap();
        let spanish = fs::read_to_string(parent.join("demo").join(source)).unwrap();
        let guide = fs::read_to_string(parent.join("demo/README.md")).unwrap();
        assert!(guide.contains("SDK 52") && guide.contains("npm run typecheck"));
        if template == "fullstack" {
            assert!(guide.contains("EXPO_PUBLIC_SMOKE_API_URL"));
            assert!(guide.contains("10.0.2.2:3000"));
            assert!(guide.contains("src/views.oki"));
            assert!(spanish.contains("Escribe un título") && spanish.contains("Actualizar lista"));
            assert!(english.contains("Enter a title") && english.contains("Refresh list"));
            assert!(spanish.contains("on_live [Note]"));
        } else {
            assert!(spanish.contains("Meta alcanzada") && english.contains("Goal reached"));
        }
        orkalio(&parent.join("demo"), &["check"]);
        orkalio(&parent.join("english/demo"), &["check"]);
    }
}

#[test]
fn type_errors_agree_across_cli_and_mcp_and_stop_before_emitting_files() {
    let root = Workspace::new();
    let dir = &root.0;
    let compiler = env!("CARGO_BIN_EXE_orkalio");
    fs::write(dir.join("app.oki"), "import \"./data\"\n").unwrap();
    fs::write(
        dir.join("data.oki"),
        r#"
fn wrong() -> Int { 2.5 }
fn items() -> List<Int> { [1, "oops", 3] }
fn scores() -> Map<String, Int> { {"a": 2, "b": false} }
view Files() uses [ui, net] {
    fn got(url: Int) {}
    render { Page(title: "Files") { FileUpload(label: "File", on_upload: got) } }
}
"#,
    )
    .unwrap();
    for tool in ["check", "test", "build", "verify"] {
        // Every check is always on. '--strict' is accepted and changes nothing.
        let plain = Command::new(compiler)
            .current_dir(dir)
            .args([tool, "--json"])
            .output()
            .unwrap();
        let out = Command::new(compiler)
            .current_dir(dir)
            .args([tool, "--strict", "--json"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(plain.stdout, out.stdout, "{tool}");
        let report = parse_json(&String::from_utf8(out.stdout).unwrap()).unwrap();
        let diagnostics = report.get("diagnostics").unwrap().as_arr().unwrap();
        assert_eq!(diagnostics.len(), 4, "{tool}: {report:?}");
        for error in diagnostics {
            assert_eq!(error.get("code").unwrap().as_str(), Some("E0111"));
            assert!(error
                .get("file")
                .unwrap()
                .as_str()
                .unwrap()
                .ends_with("data.oki"));
        }
        let mcp = mcp_call(
            compiler,
            "orkalio",
            dir,
            tool,
            r#"{"file":"app.oki","strict":true}"#,
            tool != "check",
        );
        assert_eq!(mcp.get("diagnostics"), report.get("diagnostics"), "{tool}");
        let mcp = mcp_call(
            compiler,
            "orkalio",
            dir,
            tool,
            r#"{"file":"app.oki"}"#,
            tool != "check",
        );
        assert_eq!(mcp.get("diagnostics"), report.get("diagnostics"), "{tool}");
        let invalid = mcp_call(
            compiler,
            "orkalio",
            dir,
            tool,
            r#"{"file":"app.oki","strict":"yes"}"#,
            true,
        );
        assert!(invalid.as_str().unwrap().contains("boolean"));
        assert!(!dir.join("dist").exists());
    }
}

#[test]
fn strict_inference_checks_nested_numbers_and_contextual_ui_handlers() {
    let root = Workspace::new();
    let entry = root.0.join("app.oki");
    for (source, expected) in [
        ("fn ratio() -> Int { 7 / 2 }", "Float"),
        ("fn bad() -> Int { 3 * false }", "numeric operand"),
        (
            "fn notify(send: Action<String>) { send(12) }",
            "action 'send'",
        ),
        ("fn notify(send: Action<String>) { send() }", "expects 1"),
        (
            r#"view Bad() uses [ui] { render { FileUpload(accept: 42) } }"#,
            "accept",
        ),
        (
            "fn nested() -> List<Option<Int>> { [None, some(1), some(2.5)] }",
            "Option<Float>",
        ),
        (
            "fn ids() -> List<List<Int>> { [[], [1], [false]] }",
            "list element",
        ),
        (
            r#"view Ui() uses [ui] {
           fn text(s: String) {}
           render { Checkbox(checked: true, on_change: (b) => text(b)) }
        }"#,
            "Bool",
        ),
        (
            r#"view Ui() uses [ui, net] {
           fn count(n: Int) {}
           render { FileUpload(on_upload: (path) => count(path)) }
        }"#,
            "String",
        ),
    ] {
        fs::write(&entry, source).unwrap();
        let result = aether::analyze_file_with_mode(&entry, true).unwrap();
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "E0111" && d.message.contains(expected)),
            "{source}: {:?}",
            result.diagnostics
        );
    }
    fs::write(
        &entry,
        r#"
fn a(flag: Bool) -> Float { if flag { 1 } else { 2.5 } }
fn b(flag: Bool) -> Float { if flag { 2.5 } else { 1 } }
fn numbers() -> List<Float> { [1, 2.5, 3] }
fn other() -> List<Float> { [1.5, 2] }
fn pages() -> Int { ceil(7 / 2) }
view Ui() uses [ui, net] {
    fn received(path: String) {}
    fn unused() {}
    render { Page(title: "Files") {
        FileUpload(on_upload: (s) => received(s))
        Checkbox(checked: false, on_change: unused)
    } }
}
"#,
    )
    .unwrap();
    orkalio(&root.0, &["check", "--strict"]);
}

#[test]
fn console_entry_runs_once_and_builds_a_standalone_module() {
    let root = Workspace::new();
    let dir = &root.0;
    fs::write(dir.join("hola.oki"), include_str!("../examples/hola.smoke")).unwrap();
    assert_eq!(
        orkalio(dir, &["run", "hola.oki", "--strict"]),
        "Hello, world!\n"
    );
    assert!(!dir.join("dist").exists());
    assert!(!dir.join(".smoke-data").exists() && !dir.join(".aether-data").exists());
    orkalio(dir, &["build", "hola.oki", "--minify"]);
    assert!(!dir.join("dist/server").exists());
    let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".to_owned());
    assert_eq!(
        run_with(&runtime, dir, &["dist/console/main.mjs"]),
        "Hello, world!\n"
    );
    fs::write(dir.join("hola.oki"), "print(1)\nprint(2)\n").unwrap();
    assert_eq!(orkalio(dir, &["run", "hola.oki"]), "1\n2\n");
}

#[test]
fn inferred_generics_are_local_to_each_call() {
    let root = Workspace::new();
    let dir = &root.0;
    fs::write(
        dir.join("app.oki"),
        include_str!("../examples/genericos.smoke"),
    )
    .unwrap();
    assert_eq!(orkalio(dir, &["run", "--strict"]), "Luna\n42\n");
    orkalio(dir, &["test", "--strict"]);
    fs::write(
        dir.join("app.oki"),
        r#"
fn second<A,B>(a: A,b: B) -> B { b }
fn wrap<T>(x: T) -> List<T> { [second(b: x, a: 2)] }
fn main() {
  let a: List<Int> = wrap(3)
  let b: List<String> = wrap("hola")
  print(b.first().unwrap_or(""))
}
"#,
    )
    .unwrap();
    assert_eq!(orkalio(dir, &["run", "--strict"]), "hola\n");
}

#[test]
fn invalid_console_and_generic_programs_fail_before_execution() {
    let root = Workspace::new();
    for (src, reason) in [
        ("fn main(x: Int) { print(x) }", "no parameters"),
        (
            r#"fn twice<T: Number>(n:T)->T { n+n } print(twice("text"))"#,
            "E0111",
        ),
        (
            "model Box<T> { value: T } fn read(b: Box) -> Bool { true }",
            "E0101",
        ),
        (
            r#"model Box<T> { value:T } fn main() { let n:Box<Int> = Box(value:"hola") }"#,
            "E0111",
        ),
        (
            r#"model Box<T> { value:T } fn main() { print(json.decode("Box","[]")) }"#,
            "E0101",
        ),
        (
            "fn f()->Result<Int,String>{ok(2)} fn work(){print(parallel.all([f()],50))} fn main(){work()}",
            "E0201",
        ),
        ("fn main() { print(1) }\nprint(2)", "main"),
        ("fn id<T>(x:T) -> T { 1 }", "E0111"),
        ("fn f<T,T>(x:T) -> T { x }", "E0100"),
        ("fn f<Int>(x:Int) -> Int { x }", "E0100"),
        ("fn f<T>() -> T { 1 }", "Cannot infer"),
        ("fn id<T>(x:T) -> T { x }\nfn bad(x:T) -> T { x }", "E0101"),
        (
            "fn id<T>(x:T) -> T { x }\nfn main() { let a: String = id(4) }",
            "E0111",
        ),
        (
            "fn both<T>(xs:List<T>, y:T) -> T { y }\nprint(both([1],true))",
            "E0111",
        ),
        (
            "fn id<T>(x:T) -> List<T> { [x] }\nfn main() { let a: List<Int> = id(true) }",
            "E0111",
        ),
    ] {
        fs::write(root.0.join("app.oki"), src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .args(["run", "--strict"])
            .current_dir(&root.0)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && out.stdout.is_empty() && stderr.contains(reason),
            "{src} -> {stderr}"
        );
    }
}

#[test]
fn local_registry_pins_versions_and_checks_before_adding() {
    let w = Workspace::new();
    let dir = &w.0;
    let reject = |args: &[&str], reason: &str| {
        let r = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(
            !r.status.success() && err.contains(reason),
            "{args:?} -> {err}"
        );
    };
    orkalio(dir, &["new", "package", "utiles"]);
    orkalio(dir, &["new", "minimal", "demo"]);
    let publish = ["pkg", "publish", "utiles", "--registry", "registro"];
    let add = [
        "add",
        "utiles",
        "--dir",
        "demo",
        "--registry",
        "registro",
        "--version",
        "0.1.0",
    ];
    orkalio(dir, &publish);
    reject(&publish, "already exists");
    assert!(dir.join("registro/utiles/0.1.0/package.tar.gz").is_file());
    fs::write(dir.join("utiles/src/lib.oki"), "broken").unwrap();
    reject(
        &[
            "add",
            "utiles",
            "--dir",
            "demo",
            "--registry",
            "registro",
            "--version",
            "../",
        ],
        "exact release",
    );
    orkalio(dir, &add);
    fs::write(
        dir.join("demo/app.oki"),
        "import \"utiles\"\nprint(slugify(\"Sol Azul\"))",
    )
    .unwrap();
    assert_eq!(
        orkalio(dir, &["run", "demo/app.oki", "--strict"]),
        "sol-azul\n"
    );
    orkalio(dir, &["pkg", "audit", "demo", "--locked"]);
    let lock = fs::read(dir.join("demo/orkalio.lock")).unwrap();
    fs::write(
        dir.join("registro/utiles/0.1.0/src/lib.oki"),
        "fn change() {}",
    )
    .unwrap();
    reject(&add, "Integrity check failed");
    assert_eq!(lock, fs::read(dir.join("demo/orkalio.lock")).unwrap());
}

#[test]
fn generic_models_and_ordered_task_groups() {
    let root = Workspace::new();
    let dir = &root.0;
    for (src, expected) in [
        (
            include_str!("../examples/cajas.smoke"),
            "Hello, world!\n42\n",
        ),
        (
            include_str!("../examples/paralelo.smoke"),
            "primero, segundo\n",
        ),
    ] {
        fs::write(dir.join("app.oki"), src).unwrap();
        assert_eq!(orkalio(dir, &["run", "--strict"]), expected);
        orkalio(dir, &["test", "--strict"]);
    }
}
