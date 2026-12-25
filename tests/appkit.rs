use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "smoke appkit {} {}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn build(&self, source: &str) -> std::process::Output {
        fs::write(self.0.join("app.smoke"), source).unwrap();
        Command::new(env!("CARGO_BIN_EXE_smoke"))
            .current_dir(&self.0)
            .args(["build", "app.smoke", "--target", "appkit"])
            .output()
            .unwrap()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn emits_only_native_code_and_compiles_the_clipboard_example() {
    let dir = Scratch::new();
    let out = dir.build(include_str!("../examples/clip-shelf/app.smoke"));
    assert!(out.status.success(), "{out:?}");
    let kit = dir.0.join("dist/appkit");
    assert!(fs::read_dir(&kit).unwrap().all(|f| matches!(
        f.unwrap().path().extension().and_then(|s| s.to_str()),
        Some("swift" | "sh")
    )));
    let build = fs::read_to_string(kit.join("build.sh")).unwrap();
    assert!(
        build.contains("-D SMOKE_CLIPBOARD_READ") && build.contains("-D SMOKE_CLIPBOARD_WRITE")
    );
    if cfg!(target_os = "macos") {
        let result = Command::new("bash")
            .current_dir(&kit)
            .arg("build.sh")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let linked = Command::new("otool")
            .current_dir(&kit)
            .args(["-L", "ClipShelf.app/Contents/MacOS/ClipShelf"])
            .output()
            .unwrap();
        assert!(linked.status.success());
        let libs = String::from_utf8_lossy(&linked.stdout);
        assert!(
            libs.contains("SwiftUI")
                && !libs.contains("WebKit")
                && !libs.contains("JavaScriptCore")
        );
    }
}
#[test]
fn refuses_unowned_effects_and_foreign_modules() {
    let dir = Scratch::new();
    let result = dir.build(
        r#"view Other() uses [ui, clipboard.read] { render { Text("Other") } }
view Home() uses [ui] { render { Text("Hello") } }
route "/" -> Home"#,
    );
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("clipboard.read"),
        "{result:?}"
    );
    fs::write(dir.0.join("host.mjs"), "").unwrap();
    let result = dir.build(
        r#"extern fn ask() -> Bool from "./host.mjs" uses [client.host]
view Home() uses [ui, client.host] { render { Text("Hi") } }"#,
    );
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains(".swift"),
        "{result:?}"
    );
}
#[test]
fn native_domain_tests_run_without_node() {
    let dir = Scratch::new();
    let out = dir.build(
        r#"model Note { name: String }
fn names(notes: List<Note>) -> List<String> { notes.map((n) => n.name.trim()) }
test "first trimmed name" {
  let note = Note(name: " café ")
  assert names([note]).first().unwrap_or("") == "café"
}
view Home() uses [ui] { render { Text("Hello") } }"#,
    );
    assert!(out.status.success(), "{out:?}");
    if cfg!(target_os = "macos") {
        let out = Command::new("bash")
            .current_dir(dir.0.join("dist/appkit"))
            .args(["build.sh", "test"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("PASS first trimmed name"));
    }
}

#[test]
fn native_binding_and_local_storage_are_checked_by_swift() {
    let dir = Scratch::new();
    fs::write(
        dir.0.join("HostAPI.swift"),
        r#"
@MainActor enum OzBindings {
    static func greet(_ name: String) async -> String { "Hello " + name }
}"#,
    )
    .unwrap();
    let result = dir.build(
        r#"extern fn greet(name: String) -> String from "./HostAPI.swift" uses [client.local]
view Notes() uses [ui, storage.local, client.local] {
  state name: String = ""
  on_mount {
    let message = greet("Smoke")
    storage.set("note", message)
    name = storage.get("note")
    storage.remove("note")
  }
  render { Input(value: bind name, label: "Name") }
}"#,
    );
    assert!(result.status.success(), "{result:?}");
    if cfg!(target_os = "macos") {
        let compilation = Command::new("bash")
            .current_dir(dir.0.join("dist/appkit"))
            .args(["build.sh", "test"])
            .output()
            .unwrap();
        assert!(compilation.status.success(), "{compilation:?}");
    }
    let web = Command::new(env!("CARGO_BIN_EXE_smoke"))
        .current_dir(&dir.0)
        .args(["build", "app.smoke", "--target", "web"])
        .output()
        .unwrap();
    assert!(!web.status.success());
    assert!(!dir.0.join("dist/web").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn project_test_and_verify_report_native_failures_without_node() {
    let dir = Scratch::new();
    fs::write(
        dir.0.join("smoke.json"),
        r#"{"name":"notes","version":"0.1.0","entry":"app.smoke","target":"appkit"}"#,
    )
    .unwrap();
    let source = r#"fn second<T>(a: T, b: T) -> T { b }
test "named arguments" {
    assert second(b: 7, a: 2) == 7
}
test "failed assertion" { assert 2 == 3 }
test "after failure" { assert true }
view Home() uses [ui] { render { Text("Hello") } }"#;
    fs::write(dir.0.join("app.smoke"), source).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_smoke"))
            .current_dir(&dir.0)
            .env("PATH", "/usr/bin:/bin")
            .args(args)
            .output()
            .unwrap()
    };
    let failed = run(&["verify", "--json"]);
    assert!(!failed.status.success(), "{failed:?}");
    assert!(!dir.0.join("dist").exists());
    let report = run(&["test", "--json"]);
    assert!(!report.status.success(), "{report:?}");
    let json = aether::json_parse::parse_json(&String::from_utf8(report.stdout).unwrap()).unwrap();
    assert_eq!(
        json.get("passed").and_then(|v| v.as_u32()),
        Some(2),
        "{json:?}"
    );
    assert_eq!(json.get("failed").and_then(|v| v.as_u32()), Some(1));
    let selected = run(&[
        "test",
        "app.smoke",
        "--target",
        "appkit",
        "--filter",
        "NAMED",
    ]);
    assert!(selected.status.success(), "{selected:?}");
    assert!(String::from_utf8_lossy(&selected.stdout).contains("1 passed, 0 failed"));
    fs::write(dir.0.join("app.smoke"), source.replace("2 == 3", "2 != 3")).unwrap();
    let verified = run(&["verify"]);
    assert!(verified.status.success(), "{verified:?}");
    assert!(dir.0.join("dist/appkit/Program.swift").is_file());
}

#[test]
fn native_form_controls_support_binding_and_controlled_values() {
    let dir = Scratch::new();
    let out = dir.build(
        r#"view Preferences() uses [ui] {
  state enabled: Bool = true
  state filter: String = ""
  state secret: String = ""
  state mode: String = "All"
  state last: String = ""
  fn choose(next: String) { last = next }
  render {
    Column {
      Input(value: bind filter, kind: "search", label: "Search", control_id: "query")
      Input(value: bind secret, kind: "password", label: "Password")
      Checkbox(checked: bind enabled, label: "Show details", class: "switch", control_id: "show")
      Checkbox(checked: enabled, label: "Details", disabled: !enabled, on_change: (v) => { enabled = v })
      Select(value: bind mode, options: ["All", "Recent"], label: "Mode", class: "embedded", on_change: choose)
      Select(value: mode, options: ["All", "Recent"], label: "Mirror", control_id: "mirror",
        on_change: (v) => { mode = v }, on_cancel: () => { last = "" })
      Select(value: bind mode, options: ["All", "Recent"], label: "Default")
    }
  }
}"#,
    );
    assert!(out.status.success(), "{out:?}");
    let kit = dir.0.join("dist/appkit");
    let program = fs::read_to_string(kit.join("Program.swift")).unwrap();
    for expected in [
        r#"OzCheckbox($oz_enabled, "Show details", "switch", "show", nil)"#,
        "OzCheckbox(.constant(oz_enabled)",
        r#""Mode", "embedded", "", oz_choose, nil)"#,
        "OzSelect(.constant(oz_mode)",
        r#""Mirror", "", "mirror""#,
        r#"OzSelect($oz_mode, ["All", "Recent"], "Default")"#,
        r#"{}, "search")"#,
        r#"{}, "password")"#,
    ] {
        assert!(
            program.contains(expected),
            "missing {expected} in {program}"
        );
    }
    if cfg!(target_os = "macos") {
        // Use the emitted app and controls with a test host, without launching a window.
        fs::write(
            kit.join("Host.swift"),
            include_str!("fixtures/appkit_choices.swift"),
        )
        .unwrap();
        let output = Command::new("bash")
            .current_dir(&kit)
            .args(["build.sh", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}
