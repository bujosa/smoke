use aether::analyze;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "smoke desktop {} {}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn build(&self, src: &str, target: &str) -> Output {
        fs::write(self.0.join("app.smoke"), src).unwrap();
        Command::new(env!("CARGO_BIN_EXE_smoke"))
            .current_dir(&self.0)
            .args([
                "build",
                "app.smoke",
                "--strict",
                "--minify",
                "--target",
                target,
            ])
            .output()
            .unwrap()
    }

    fn desktop(&self, src: &str) -> PathBuf {
        let result = self.build(src, "desktop");
        assert!(result.status.success(), "{result:?}");
        self.0.join("dist/desktop")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn clipboard_checks_effects_types_and_async_boundaries() {
    for (body, code) in [
        ("let t = clipboard.read_text()", "E0201"),
        ("let t = clipboard.write_text(123)", "E0111"),
        ("let t = clipboard.write_text(bad: \"hi\")", "E0102"),
        ("let t = clipboard.next_text(0)", "E0102"),
        ("let t = clipboard.read()", "E0114"),
        ("let t = clipboard.read_text", "E0105"),
        ("let t = [1].map((n) => clipboard.read_text())", "E0305"),
    ] {
        let source = format!("view Demo() uses [ui, clipboard.write] {{ on_mount {{ {body} }} render {{ Text(\"a\") }} }}");
        let result = analyze("app.smoke", source);
        assert!(
            result.diagnostics.iter().any(|d| d.code == code),
            "{body}: {:?}",
            result.diagnostics
        );
    }
    for (source, code) in [
        (
            r#"view Demo() uses [ui, clipboard.read] {
                render { Text(clipboard.read_text().unwrap_or("")) }
            }"#,
            "E0304",
        ),
        (
            r#"service Demo {
                fn read() -> String uses [clipboard.read] { clipboard.read_text().unwrap_or("") }
            }"#,
            "E0302",
        ),
        (
            r#"fn write() -> String uses [clipboard.write] {
                clipboard.write_text("x").unwrap_or(false)
            }"#,
            "E0111",
        ),
    ] {
        let result = analyze("app.smoke", source);
        assert!(
            result.diagnostics.iter().any(|d| d.code == code),
            "{source}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn opt_in_menu_and_clipboard_are_desktop_only() {
    let project = Project::new();
    let src = include_str!("../examples/clip-shelf/app.smoke");
    let out = project.desktop(src);
    let shell = fs::read_to_string(out.join("build.sh")).unwrap();
    for flag in [
        "SMOKE_MENUBAR",
        "SMOKE_CLIPBOARD_READ",
        "SMOKE_CLIPBOARD_WRITE",
        "NSPasteboardUsageDescription",
        "LSUIElement",
    ] {
        assert!(shell.contains(flag), "{flag}");
    }
    let js = fs::read_to_string(out.join("app.js")).unwrap();
    assert!(js.contains("await clipboard.next_text()"));
    assert!(js.contains("await clipboard.write_text("));
    assert!(Command::new("node")
        .arg("--check")
        .arg(out.join("app.js"))
        .status()
        .unwrap()
        .success());
    let auto = project.build(src, "auto");
    assert!(auto.status.success(), "{auto:?}");
    for target in ["web", "html", "mobile", "all"] {
        let result = project.build(src, target);
        assert!(
            !result.status.success()
                && String::from_utf8_lossy(&result.stderr).contains("--target desktop"),
            "{result:?}"
        );
    }
    let out = project.desktop("view Plain() uses [ui] { render { Text(\"hi\") } }");
    let shell = fs::read_to_string(out.join("build.sh")).unwrap();
    assert!(!shell.contains("SMOKE_") && !shell.contains("LSUIElement"));
    assert!(!fs::read_to_string(out.join("app.js"))
        .unwrap()
        .contains("__ae_clipboard"));
    assert!(!fs::read_to_string(out.join("Host.swift"))
        .unwrap()
        .contains("class ClipboardHandler"));
}

#[test]
fn local_clipboard_names_remain_ordinary_values() {
    let project = Project::new();
    let out = project.desktop(
        r#"view Home() uses [ui] {
        state clipboard: String = "hello"
        render { Text(clipboard.trim()) }
    }"#,
    );
    assert!(!fs::read_to_string(out.join("app.js"))
        .unwrap()
        .contains("__ae_clipboard"));
}

#[test]
fn native_permissions_are_independent_and_owned_by_the_root_view() {
    let project = Project::new();
    for (operation, capability, enabled, disabled) in [
        ("read_text()", "read", "READ", "WRITE"),
        ("write_text(\"x\")", "write", "WRITE", "READ"),
    ] {
        let src = format!("view App() uses [ui, clipboard.{capability}] {{ on_mount {{ let r = clipboard.{operation} }} render {{ Text(\"ok\") }} }}");
        let out = project.desktop(&src);
        let shell = fs::read_to_string(out.join("build.sh")).unwrap();
        assert!(shell.contains(&format!("-D SMOKE_CLIPBOARD_{enabled}")));
        assert!(!shell.contains(&format!("-D SMOKE_CLIPBOARD_{disabled}")));
        assert_eq!(
            shell.contains("NSPasteboardUsageDescription"),
            capability == "read"
        );
    }
    let src="view App() uses [ui] { render { Text(\"hi\") } }\nview Other() uses [ui, clipboard.read] { render { Text(\"hi\") } }";
    let result = project.build(src, "desktop");
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains("root view"),
        "{result:?}"
    );
}

#[test]
fn desktop_bundles_declared_client_modules_only() {
    let project = Project::new();
    fs::create_dir(project.0.join("host")).unwrap();
    fs::write(
        project.0.join("host/helper.mjs"),
        "export function greet() { return 'hi'; }",
    )
    .unwrap();
    fs::write(project.0.join("host/other.mjs"), "").unwrap();
    let src = r#"extern fn greet() -> String from "./host/helper.mjs" uses [client.greeting]
view Hello() uses [ui, client.greeting, storage.local] {
  on_mount { storage.set("message", greet()) }
  render { Text("hi") }
}"#;
    let out = project.desktop(src);
    assert!(out.join("extern/host/helper.mjs").exists());
    assert!(!out.join("extern/host/other.mjs").exists());
    let host = fs::read_to_string(out.join("Host.swift")).unwrap();
    assert!(host.contains("/extern/host/helper.mjs") && !host.contains("/extern/host/other.mjs"));
    assert!(!project.build(src, "html").status.success());
    fs::write(project.0.join("unsafe name.mjs"), "").unwrap();
    for spec in ["npm:missing", "node:fs", "./unsafe name.mjs"] {
        let result = project.build(&src.replace("./host/helper.mjs", spec), "desktop");
        assert!(!result.status.success(), "{spec} should be rejected");
    }
    let plain = "view Hello() uses [ui] { render { Text(\"hi\") } }";
    for invalid in [
        "service Example { fn test_value() -> Int { 1 } }",
        "route \"/extra\" -> Hello",
        "extern fn backend() -> Int from \"./host/helper.mjs\" uses [server.local]",
    ] {
        let result = project.build(&format!("{invalid}\n{plain}"), "desktop");
        assert!(!result.status.success(), "{invalid} should be rejected");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_build_and_private_pasteboard_round_trip() {
    let project = Project::new();
    let out = project.desktop(include_str!("../examples/clip-shelf/app.smoke"));
    let run = |tool: &str, args: &[&str]| {
        let result = Command::new(tool)
            .current_dir(&out)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{tool}: {result:?}");
    };
    run("bash", &["build.sh"]);
    run(
        "codesign",
        &["--verify", "--deep", "--strict", "ClipShelf.app"],
    );
    fs::write(
        project.0.join("probe.mjs"),
        r#"
export function report(value) {
  const saved = localStorage.getItem("__ae_s:probe");
  window.webkit.messageHandlers.report.postMessage([value, saved]);
  return true;
}"#,
    )
    .unwrap();
    project.desktop(
        r#"extern fn report(value: String) -> Bool from "./probe.mjs" uses [client.probe]
view Probe() uses [ui, clipboard.read, clipboard.write, storage.local, client.probe] {
  on_mount {
    let first = clipboard.read_text().unwrap_or("failed")
    let wrote = clipboard.write_text("second").unwrap_or(false)
    let second = clipboard.read_text().unwrap_or("failed")
    storage.set("probe", "stored")
    let saved = storage.get("probe")
    let done = report("{first}/{wrote}/{second}/{saved}")
  }
  render { Text("Ready") }
}"#,
    );
    fs::write(out.join("Probe.swift"), include_str!("desktop/Probe.swift")).unwrap();
    run(
        "swiftc",
        &[
            "-swift-version",
            "6",
            "-warnings-as-errors",
            "-D",
            "SMOKE_CLIPBOARD_READ",
            "-D",
            "SMOKE_CLIPBOARD_WRITE",
            "Host.swift",
            "Probe.swift",
            "-o",
            "probe",
        ],
    );
    run("./probe", &[]);
}
