use aether::json_parse::{parse_json, JsonVal};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "aether_cli_{}_{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aether"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn success(dir: &Path, args: &[&str]) -> String {
    let output = run(dir, args);
    assert!(output.status.success(), "{args:?} failed: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn json(dir: &Path, args: &[&str]) -> JsonVal {
    parse_json(&success(dir, args)).unwrap()
}

#[test]
fn help_is_specific_bilingual_and_has_no_side_effects() {
    let w = Workspace::new();
    let dir = &w.0;
    let intro = success(dir, &[]);
    assert!(intro.contains("aether new hello\n  cd hello\n  aether dev"));
    assert!(!intro.contains("migrate"));
    let machine = json(dir, &["help", "--json"]);
    let commands = machine.get("commands").unwrap().as_arr().unwrap();
    let details = json(dir, &["help", "build", "--json"]);
    let build = details.get("commands").unwrap().as_arr().unwrap();
    assert_eq!(build.len(), 1);
    assert!(commands.contains(&build[0]));
    assert_eq!(
        build[0].get("example").unwrap().as_str(),
        Some("aether build --target web")
    );
    let catalog = success(dir, &["help"]);
    assert!(catalog.contains("migrate"));
    for line in catalog
        .lines()
        .filter(|s| s.starts_with("  ") && !s.starts_with("  aether ") && !s.starts_with("  cd "))
    {
        let topic = line.trim().split("  ").next().unwrap();
        let mut args: Vec<_> = topic.split_whitespace().collect();
        args.push("--help");
        let text = success(dir, &args);
        args.pop();
        args.insert(0, "help");
        assert_eq!(success(dir, &args), text);
        assert!(text.contains(&format!("aether {topic}")) && text.contains("Example"));
    }
    assert!(success(dir, &["build", "-h", "--es"]).contains("Ejemplo"));
    assert!(success(dir, &["help", "--es"]).contains("Primeros pasos"));
    assert!(success(dir, &["new", "accidental", "--help"]).contains("--template"));
    assert!(success(dir, &["pkg", "pack", "--out", "archive", "--help"]).contains("file.tar.gz"));
    assert_eq!(success(dir, &["run", "-h"]), success(dir, &["dev", "-h"]));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

#[test]
fn generated_projects_work_without_repeating_the_entry_file() {
    let w = Workspace::new();
    for (template, entry) in [
        ("minimal", "app.ae"),
        ("fullstack", "app.ae"),
        ("api", "app.ae"),
        ("web", "app.ae"),
        ("mobile", "app.ae"),
        ("worker", "app.ae"),
        ("edge", "app.ae"),
        ("package", "src/lib.ae"),
    ] {
        let created = success(&w.0, &["new", "--template", template, template]);
        assert!(created.contains(match template {
            "package" => "aether pkg pack",
            "mobile" => "npm start",
            _ => "aether dev",
        }));
        let project = w.0.join(template);
        let context = json(&project, &["context", "--json"]);
        assert_eq!(context.get("entry").unwrap().as_str(), Some(entry));
        assert!(success(&project, &["check"]).contains("OK"));
        assert!(success(&project, &["test"]).contains("0 failed"));
        assert_eq!(
            json(&project, &["test", "--json"])
                .get("ok")
                .unwrap()
                .as_bool(),
            Some(true)
        );
    }
    let dir = w.0.join("fullstack");
    success(
        &dir,
        &["build", "--target", "web", "--minify", "--out", "site"],
    );
    assert!(dir.join("site/web/index.html").is_file());
    assert!(!dir.join("site/server").exists());
    success(&dir, &["build", "--target=edge", "--out=edge_example"]);
    assert!(dir.join("edge_example/edge/worker.mjs").is_file());
    assert!(json(&dir, &["schema", "--model", "Note"])
        .get("$defs")
        .is_some());
    success(
        &dir,
        &[
            "migrate",
            "--from",
            "app.ae",
            "--dialect",
            "postgres",
            "--json",
        ],
    );
}

#[test]
fn project_resolution_respects_explicit_files_and_rejects_bad_manifests() {
    let w = Workspace::new();
    let dir = &w.0;
    fs::write(dir.join("app.ae"), "model FromApp { id: String }").unwrap();
    fs::write(dir.join("custom.ae"), "model FromManifest { id: String }").unwrap();
    assert!(success(dir, &["outline"]).contains("FromApp"));
    fs::write(dir.join("aether.json"), r#"{"entry":"custom.ae"}"#).unwrap();
    assert!(success(dir, &["outline"]).contains("FromManifest"));
    for invalid in ["{", "[]", r#"{"entry":123}"#, r#"{"entry":"missing.ae"}"#] {
        fs::write(dir.join("aether.json"), invalid).unwrap();
        let out = run(dir, &["check", "--json"]);
        assert!(!out.status.success());
        let err = parse_json(&String::from_utf8(out.stdout).unwrap()).unwrap();
        assert_eq!(err.get("ok").unwrap().as_bool(), Some(false));
        assert!(err
            .get("error")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("aether.json"));
        assert!(success(dir, &["outline", "app.ae"]).contains("FromApp"));
    }
    let nested = dir.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("aether.json"), r#"{"entry":"../app.ae"}"#).unwrap();
    assert!(!run(&nested, &["fmt", "-w"]).status.success());
    assert_eq!(
        fs::read_to_string(dir.join("app.ae")).unwrap(),
        "model FromApp { id: String }"
    );
}

#[test]
fn mistakes_show_next_steps_before_any_writes() {
    let w = Workspace::new();
    let dir = &w.0;
    for (args, hint) in [
        (vec!["buidl"], "Did you mean 'build'"),
        (vec!["build", "--targt", "web"], "--target"),
        (vec!["build", "--out", "--json"], "Missing value"),
        (vec!["dev", "--port", "70000"], "65535"),
        (vec!["bench", "--iterations", "0"], "positive"),
        (vec!["build", "--target=weeb"], "Did you mean 'web'"),
        (vec!["fmt", "--write=false"], "takes no value"),
        (vec!["check", "missing.ae", "--json"], "Cannot find"),
        (vec!["check"], "aether new hello"),
        (vec!["fmt", "-w", "--check"], "Choose"),
        (vec!["schema"], "--model"),
        (vec!["new", "one", "two"], "Unknown template 'one'"),
        (vec!["new", "weeb", "site"], "Did you mean 'web'?"),
        (
            vec!["new", "weeb", "sitio", "--es"],
            "¿Quisiste decir 'web'?",
        ),
        (vec!["new", "bad{name}"], "simple project name"),
        (
            vec!["new", "demo", "--template", "api", "--template", "minimal"],
            "only once",
        ),
        (vec!["pkg", "auidt"], "pkg audit"),
    ] {
        let output = run(dir, &args);
        assert!(!output.status.success(), "{args:?}");
        let message = [output.stdout, output.stderr].concat();
        assert!(
            String::from_utf8_lossy(&message).contains(hint),
            "{args:?}: {}",
            String::from_utf8_lossy(&message)
        );
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

#[test]
fn failed_and_empty_test_reports_are_readable_and_json_is_preserved() {
    let w = Workspace::new();
    let dir = &w.0;
    fs::write(dir.join("app.ae"), "").unwrap();
    assert!(success(dir, &["test"]).contains("No tests found"));
    fs::write(dir.join("app.ae"), r#"test "not equal" { assert 1 == 2 }"#).unwrap();
    let text = run(dir, &["test"]);
    assert!(!text.status.success());
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(
        stdout.contains("FAIL  not equal") && stdout.contains("0 passed, 1 failed"),
        "{stdout}"
    );
    let raw = run(dir, &["test", "--json"]);
    assert!(!raw.status.success());
    let report = parse_json(&String::from_utf8(raw.stdout).unwrap()).unwrap();
    assert_eq!(report.get("failed").unwrap().as_i64(), Some(1));
    assert!(report.get("results").unwrap().as_arr().unwrap()[0]
        .get("error")
        .is_some());
}

#[test]
fn a_failed_test_says_where_it_is() {
    let w = Workspace::new();
    let dir = &w.0;
    fs::write(
        dir.join("cart.ae"),
        "fn before(n: Int) -> Int {\n  assert n > 0\n  n - 1\n}\n",
    )
    .unwrap();
    fs::write(
        dir.join("app.ae"),
        r#"import "./cart.ae"

test "in the test" {
  let n = before(2)
  assert n == 2
}

test "in another file" {
  let n = before(0)
}

test "outside an assertion" {
  let gone: Option<Int> = None
  let n = gone.unwrap()
}
"#,
    )
    .unwrap();
    let raw = run(dir, &["test", "--json"]);
    let report = parse_json(&String::from_utf8(raw.stdout).unwrap()).unwrap();
    let places: Vec<_> = report
        .get("results")
        .unwrap()
        .as_arr()
        .unwrap()
        .iter()
        .map(|test| {
            let file = test.get("file").unwrap().as_str().unwrap();
            (
                Path::new(file).file_name().unwrap().to_str().unwrap(),
                test.get("line").unwrap().as_i64().unwrap(),
                test.get("column").unwrap().as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        places,
        [("app.ae", 5, 3), ("cart.ae", 2, 3), ("app.ae", 12, 1)]
    );

    let text = String::from_utf8(run(dir, &["test"]).stdout).unwrap();
    assert!(text.contains("app.ae:5:3\n"), "{text}");
    assert!(
        text.ends_with("\nBlack smoke. 0 passed, 3 failed\n"),
        "{text}"
    );
}

#[test]
fn verify_explains_failures_to_people() {
    let w = Workspace::new();
    let dir = &w.0;
    let app = dir.join("app.ae");
    let explain = |source: &str| {
        fs::write(&app, source).unwrap();
        let output = run(dir, &["verify"]);
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let failed = explain(r#"test "sum" { assert 1 + 1 == 3 }"#);
    assert!(
        failed.contains("FAIL  sum") && !failed.contains('{'),
        "{failed}"
    );
    let wrong = explain(r#"fn main() { let n: Int = "one" }"#);
    assert!(
        wrong.starts_with("error[") && wrong.contains("^^^"),
        "{wrong}"
    );
}

#[test]
fn color_is_only_for_terminals_unless_asked() {
    let w = Workspace::new();
    let dir = &w.0;
    fs::write(dir.join("app.ae"), r#"test "sum" { assert 1 + 1 == 3 }"#).unwrap();
    let out = |force: bool, args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_aether"));
        command
            .args(args)
            .current_dir(dir)
            .env_remove("NO_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .env_remove("FORCE_COLOR");
        if force {
            command.env("FORCE_COLOR", "1");
        }
        String::from_utf8(command.output().unwrap().stdout).unwrap()
    };
    assert!(!out(false, &["test"]).contains('\x1b'));
    assert!(out(true, &["test"]).contains("\x1b[1;38;5;202mFAIL"));
    assert!(!out(true, &["test", "--json"]).contains('\x1b'));
}

#[test]
fn doctor_and_version_use_the_manifest_version() {
    let w = Workspace::new();
    assert_eq!(
        success(&w.0, &["--version"]).trim(),
        format!("aether {}", env!("CARGO_PKG_VERSION"))
    );
    let report = json(&w.0, &["doctor", "--json"]);
    assert_eq!(
        report.get("compiler_version").unwrap().as_str(),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn ui_help_exposes_the_checker_properties_and_suggests_typos() {
    let w = Workspace::new();
    let dir = &w.0;
    let all = json(dir, &["help", "ui", "--json"]);
    let components = all.get("components").unwrap().as_arr().unwrap();
    assert_eq!(components.len(), aether::checker::UI_COMPONENTS.len());
    let detail = json(dir, &["help", "ui", "heading", "--json"]);
    let selected = detail.get("components").unwrap().as_arr().unwrap();
    assert_eq!(selected.len(), 1);
    assert!(components.contains(&selected[0]));
    assert!(selected[0]
        .get("props")
        .unwrap()
        .as_arr()
        .unwrap()
        .contains(&JsonVal::Str("control_id".into())));
    let help = success(dir, &["help", "ui", "Button", "--es"]);
    assert!(help.contains("on_click") && help.contains("class"));
    let page = success(dir, &["help", "ui", "Page", "--es"]);
    assert!(page.contains(r#"Page(theme: "Alba")"#) && page.contains("Tema compartido"));
    let motion = success(dir, &["help", "ui", "Motion"]);
    assert!(motion.contains("spring") && motion.contains("inherits"));
    let out = run(dir, &["help", "ui", "Buton"]);
    assert!(!out.status.success());
    assert!(String::from_utf8(out.stderr)
        .unwrap()
        .contains("Did you mean 'Button'"));
}

#[test]
fn simple_pages_find_imported_themes_once_and_keep_css_classes() {
    let w = Workspace::new();
    let root = &w.0;
    fs::write(
        root.join("design.oki"),
        r##"theme Tide { primary: "#124951" spacing: 22 }"##,
    )
    .unwrap();
    fs::write(root.join("base.oki"), r#"import "./design.oki""#).unwrap();
    for options in [
        r#"theme: "Tide", class: "tasks""#,
        r#"class: "tasks", theme: "Tide""#,
    ] {
        let source = include_str!("../examples/tareas.smoke")
            .replace("page Home {", &format!("page Home({options}) {{"));
        fs::write(
            root.join("app.oki"),
            format!("import \"./design.oki\"\nimport \"./base.oki\"\n{source}"),
        )
        .unwrap();
        let output = aether::analyze_file(root.join("app.oki")).unwrap();
        assert!(!output.has_errors(), "{:?}", output.diagnostics);
        assert_eq!(output.program.themes.len(), 1);
        let web = aether::codegen::web::emit_web(&output.program);
        assert!(web.html.contains(r#"data-ae-theme="Tide""#));
        assert!(web.css.contains("--spacing: 22px"));
        assert!(web.js.contains(r#""tasks""#));
        assert!(
            aether::codegen::mobile::emit_mobile(&output.program).contains(r#"__ae_theme("Tide")"#)
        );
    }
}

#[test]
fn css_imports_keep_first_use_order_across_modules_and_builds() {
    let w = Workspace::new();
    let root = &w.0;
    fs::create_dir(root.join("parts")).unwrap();
    fs::write(
        root.join("app.oki"),
        r#"
import "./base.css"
import "./parts/home.oki"
import "./last.css"
import "./parts/home.css"
route "/" -> Home
"#,
    )
    .unwrap();
    fs::write(
        root.join("parts/home.oki"),
        r#"
import "../base.css"
import "./home.css"
view Home() uses [ui] {
  render {
    Page(class: "reader") {
      Heading(class: "cover", text: "Hello")
      Motion(class: "fade") { Text("Details", class: "caption") }
    }
  }
}
"#,
    )
    .unwrap();
    let first = ".reader { --paper: #ffe; }";
    let second = r#".cover::after { content: "a  b"; }"#;
    let last = "@media (width < 30rem) { .reader { gap: 2px; } }";
    for (path, css) in [
        ("base.css", first),
        ("parts/home.css", second),
        ("last.css", last),
    ] {
        fs::write(root.join(path), css).unwrap();
    }
    for target in ["all", "desktop", "web"] {
        success(
            root,
            &[
                "build", "app.oki", "--strict", "--target", target, "--minify",
            ],
        );
        let dir = root.join(if target == "desktop" {
            "dist/desktop"
        } else {
            "dist/web"
        });
        let css = fs::read_to_string(dir.join("styles.css")).unwrap();
        assert!(css.ends_with(&format!("\n{first}\n{second}\n{last}")));
        assert_eq!(css.matches(first).count(), 1);
        assert_eq!(css.matches(second).count(), 1);
        let html = fs::read_to_string(dir.join("index.html")).unwrap();
        assert!(html.contains("<h1>Hello</h1>"));
    }
    let native = fs::read_to_string(root.join("dist/mobile/App.tsx")).unwrap();
    assert!(!native.contains("class=") && !native.contains("--paper"));
    let edited = root.join("base.css").canonicalize().unwrap();
    let overlay = std::collections::HashMap::from([(edited, ".new {}".to_string())]);
    let out = aether::analyze_file_with_overlay(root.join("app.oki"), &overlay).unwrap();
    assert!(!out.has_errors());
    assert_eq!(out.files.entries.len(), 2);
    assert_eq!(out.program.stylesheets[0].source, ".new {}");
}

#[test]
fn css_imports_reject_unsupported_forms_and_missing_files_at_the_import() {
    let w = Workspace::new();
    let root = w.0.join("site");
    fs::create_dir(&root).unwrap();
    fs::write(w.0.join("outside.css"), ".outside {}").unwrap();
    fs::write(root.join("theme.css"), ".local {}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(w.0.join("outside.css"), root.join("alias.css")).unwrap();
    for (decl, code) in [
        (r#"import "./missing.css""#, "E0041"),
        (r#"import "./theme.css" as theme"#, "E0047"),
        (r#"import { color } from "./theme.css""#, "E0047"),
        (r#"import "https://example.org/site.css""#, "E0047"),
        (r#"import "../outside.css""#, "E0047"),
        #[cfg(unix)]
        (r#"import "./alias.css""#, "E0047"),
    ] {
        fs::write(root.join("app.oki"), decl).unwrap();
        let out = aether::analyze_file(root.join("app.oki")).unwrap();
        assert_eq!(out.diagnostics[0].code, code, "{decl}");
        assert_eq!(out.diagnostics[0].span.start, decl.find('"').unwrap());
        assert!(out.program.stylesheets.iter().all(|s| s.source.is_empty()));
    }
}

#[test]
fn starter_catalog_matches_dry_run_generated_files_and_build_targets() {
    let w = Workspace::new();
    let dir = &w.0;
    let catalog = json(dir, &["new", "--list", "--json"]);
    let templates = catalog.get("templates").unwrap().as_arr().unwrap();
    assert_eq!(catalog.get("default").unwrap().as_str(), Some("fullstack"));
    assert_eq!(templates.len(), 14);
    assert_eq!(success(dir, &["new"]), success(dir, &["new", "--list"]));
    assert!(success(dir, &["new", "--list", "--es"]).contains("plantilla"));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);

    for template in templates {
        let field = |key| template.get(key).unwrap().as_str().unwrap();
        let kind = field("name");
        let folder = format!("my-{kind}");
        let dest = dir.join(&folder);
        let preview = json(dir, &["new", kind, &folder, "--dry-run", "--json"]);
        assert_eq!(preview.get("dry_run").unwrap().as_bool(), Some(true));
        assert!(!dest.exists());
        let created = json(dir, &["new", kind, &folder, "--json"]);
        assert_eq!(created.get("dry_run").unwrap().as_bool(), Some(false));
        assert_eq!(preview.get("files"), created.get("files"));
        assert_eq!(created.get("template").unwrap().as_str(), Some(kind));
        assert!(dest.join(field("entry")).is_file());
        assert!(dest.join(field("edit")).is_file());
        assert!(dest.join("README.md").is_file());
        for file in created.get("files").unwrap().as_arr().unwrap() {
            let content = fs::read_to_string(dest.join(file.as_str().unwrap())).unwrap();
            assert!(
                !content.contains("{{") && !content.is_empty(),
                "{kind} {file:?}"
            );
        }
        if kind == "package" {
            assert!(success(&dest, &["pkg", "pack"]).contains("Packed"));
            continue;
        }
        let targets = match kind {
            "routines" => vec!["console"],
            "animation" => vec!["html"],
            "api" | "endpoint" | "worker" => vec!["server"],
            "fullstack" | "smokestack" | "simple" | "minimal" => vec!["mobile", "server", "web"],
            _ => vec![kind],
        };
        let build = json(&dest, &["build", "--json"]);
        let mut actual = Vec::new();
        for artifact in build.get("artifacts").unwrap().as_arr().unwrap() {
            assert!(dest
                .join(artifact.get("path").unwrap().as_str().unwrap())
                .is_file());
            actual.push(artifact.get("target").unwrap().as_str().unwrap());
        }
        actual.sort_unstable();
        actual.dedup();
        assert_eq!(actual, targets);
        assert_eq!(
            field("target"),
            if actual.len() == 1 { actual[0] } else { "all" }
        );
        if targets.contains(&"mobile") {
            let mobile = dest.join("dist/mobile");
            let app = fs::read_to_string(mobile.join("App.tsx")).unwrap();
            assert!(app.contains("from \"./smoke-runtime.js\""));
            assert!(app.contains("http://localhost:3000"));
            assert!(app.contains("http://10.0.2.2:3000"));
            assert!(app.contains("process.env.EXPO_PUBLIC_ORKALIO_API_URL"));
            assert!(app.contains("process.env.EXPO_PUBLIC_AETHER_API_URL"));
            let config = parse_json(&fs::read_to_string(mobile.join("app.json")).unwrap()).unwrap();
            assert_eq!(
                config
                    .get("expo")
                    .unwrap()
                    .get("newArchEnabled")
                    .unwrap()
                    .as_bool(),
                Some(true)
            );
            assert!(mobile.join("smoke-runtime.js").is_file());
        }
        if kind == "mobile" {
            let manifest =
                parse_json(&fs::read_to_string(dest.join("dist/mobile/package.json")).unwrap())
                    .unwrap();
            let deps = manifest.get("dependencies").unwrap();
            assert!(deps.get("expo-asset").is_some());
            assert!(deps.get("react-native-safe-area-context").is_some());
            assert!(deps.get("expo-haptics").is_some());
            assert!(deps.get("expo-location").is_none());
        }
    }
}

#[test]
fn starter_build_defaults_survive_adding_packages_and_allow_explicit_overrides() {
    let w = Workspace::new();
    success(&w.0, &["new", "package", "helpers"]);
    success(&w.0, &["new", "web", "my site"]);
    let site = w.0.join("my site");
    success(&site, &["add", "helpers", "--path", "../helpers"]);
    let manifest = parse_json(&fs::read_to_string(site.join("aether.json")).unwrap()).unwrap();
    assert_eq!(manifest.get("target").unwrap().as_str(), Some("web"));
    success(&site, &["build"]);
    assert!(site.join("dist/web/index.html").is_file());
    assert!(!site.join("dist/server").exists());
    success(&site, &["build", "--target", "server", "--out", "override"]);
    assert!(site.join("override/server/server.mjs").is_file());
    assert!(!site.join("override/web").exists());
    success(&site, &["build", "app.ae", "--out", "explicit"]);
    assert!(site.join("explicit/mobile/App.tsx").is_file());
    success(&w.0, &["new", "api"]);
    assert!(
        w.0.join("api/src/views.ae").is_file(),
        "single argument remains the project name"
    );
}

#[test]
fn starter_errors_are_machine_readable_and_never_overwrite_work() {
    let w = Workspace::new();
    let dir = &w.0;
    for args in [
        vec!["new", "weeb", "demo", "--json"],
        vec!["new", "demo", "--template", "other", "--json"],
        vec!["new", "--list", "demo", "--json"],
        vec!["new", "api", "demo", "--template", "web", "--json"],
        vec!["new", "package", "Invalid Name", "--json"],
        vec!["new", "--template", "api", "--dry-run", "--json"],
    ] {
        let out = run(dir, &args);
        assert!(!out.status.success(), "{args:?}");
        let result = parse_json(&String::from_utf8(out.stdout).unwrap()).unwrap();
        assert_eq!(result.get("ok").unwrap().as_bool(), Some(false));
        assert!(result.get("error").unwrap().as_str().is_some());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
    }
    let demo = dir.join("demo");
    fs::create_dir(&demo).unwrap();
    fs::write(demo.join("app.ae"), "original").unwrap();
    let out = run(dir, &["new", "api", "demo", "--json"]);
    assert!(!out.status.success());
    assert_eq!(fs::read_to_string(demo.join("app.ae")).unwrap(), "original");
    let es = run(dir, &["new", "web", "demo", "--es"]);
    assert!(!es.status.success());
    assert!(String::from_utf8_lossy(&es.stderr).contains("Elige otra carpeta"));
    assert_eq!(fs::read_dir(demo).unwrap().count(), 1);
}

#[test]
fn machine_mode_reports_filesystem_and_build_failures_as_json() {
    let w = Workspace::new();
    fs::write(w.0.join("app.ae"), "fn main() { print(42) }").unwrap();
    for cmd in [
        "check", "fix", "test", "build", "outline", "context", "desktop",
    ] {
        let out = if cmd == "desktop" {
            run(&w.0, &["build", "app.ae", "--target", "desktop", "--json"])
        } else {
            run(&w.0, &[cmd, "missing.ae", "--json"])
        };
        assert!(!out.status.success(), "{cmd}: {out:?}");
        let json = parse_json(&String::from_utf8_lossy(&out.stdout))
            .unwrap_or_else(|e| panic!("{cmd}: {e} {out:?}"));
        assert_eq!(json.get("ok"), Some(&JsonVal::Bool(false)));
        assert!(!json.get("error").unwrap().as_str().unwrap().is_empty());
    }
}

#[test]
fn standalone_html_embeds_local_resources_and_rejects_server_projects() {
    let w = Workspace::new();
    let dir = &w.0;
    fs::write(
        dir.join("local.css"),
        r#".water::before { content: "</style> 50% #"; }"#,
    )
    .unwrap();
    fs::write(
        dir.join("app.oki"),
        r#"
import "./local.css"
view Norte() {
  render {
    Page(title: "Fiordo") {
      Landscape(sky: "night", time: 20000, village: false, class: "water")
      Text("Mar · </ScRiPt>")
    }
  }
}
route "/" -> Norte
"#,
    )
    .unwrap();
    let args = [
        "build", "app.oki", "--target", "html", "--strict", "--minify",
    ];
    success(dir, &args);
    let output = dir.join("dist/html");
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
    let doc = fs::read_to_string(output.join("index.html")).unwrap();
    assert!(doc.contains("script-src data:"));
    assert!(doc.contains("href=\"data:text/css;charset=utf-8,"));
    assert!(doc.contains("src=\"data:text/javascript;charset=utf-8,"));
    assert!(!doc.contains("./app.js") && !doc.contains("./styles.css"));
    assert!(doc.contains("%3C%2Fstyle%3E%2050%25%20%23"));
    assert!(doc.contains("%C2%B7%20%3C%2FScRiPt%3E"));
    assert!(doc.contains("__ae_landRenderer"));
    assert_eq!(doc.to_lowercase().matches("</script>").count(), 1);
    fs::write(
        dir.join("app.oki"),
        r#"view Demo() { render { Text("Hi") } }
route "/" -> Demo
route "/two" -> Demo"#,
    )
    .unwrap();
    let rejected = run(dir, &args);
    assert!(!rejected.status.success());
    assert!(format!(
        "{}{}",
        String::from_utf8_lossy(&rejected.stderr),
        String::from_utf8_lossy(&rejected.stdout)
    )
    .contains("single local page"));
}

#[test]
fn animated_landscape_is_only_linked_when_referenced() {
    let w = Workspace::new();
    for (body, present) in [
        (r#"Landscape(terrain: "open", wind: 100, speed: 0)"#, true),
        ("Text(\"Hello\")", false),
    ] {
        fs::write(
            w.0.join("app.oki"),
            format!("view Demo() {{ render {{ {body} }} }}"),
        )
        .unwrap();
        success(&w.0, &["build", "app.oki", "--strict"]);
        for (path, needle) in [
            ("web/app.js", "__ae_landRenderer"),
            ("mobile/package.json", "react-native-webview"),
            ("mobile/App.tsx", "__ae_landRenderer"),
        ] {
            let source = fs::read_to_string(w.0.join("dist").join(path)).unwrap();
            assert_eq!(source.contains(needle), present, "{path}");
        }
    }
}
