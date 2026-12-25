use aether::analyze;
use aether::codegen::c_backend::emit_c;
use aether::codegen::test_runner::run_inline_tests_filtered;
use aether::codegen::{build_program, BuildTarget};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn impl_blocks_on_models_and_enums_work_end_to_end() {
    let src = r#"
model Rect {
  width: Float
  height: Float
}

impl Rect {
  fn square(size: Float) -> Rect {
    Rect(width: size, height: size)
  }

  fn area(self) -> Float {
    self.width * self.height
  }

  fn scale(self, factor: Float) -> Rect {
    self.with(width: self.width * factor, height: self.height * factor)
  }
}

enum Status {
  Open
  Closed(String)
}

impl Status {
  fn default_status() -> Status {
    Status.Open
  }

  fn is_open(self) -> Bool {
    match self {
      Status.Open => true
      Status.Closed(_) => false
    }
  }

  fn label(self) -> String {
    match self {
      Status.Open => "open"
      Status.Closed(reason) => "closed: {reason}"
    }
  }
}

test "model impl static, instance, named args, and chaining" {
  let r = Rect.square(3.0)
  assert r.area() == 9.0
  let big = r.scale(factor: 2.0)
  assert big.area() == 36.0
  assert Rect.square(2.0).scale(3.0).area() == 36.0
}

test "enum impl static and instance methods" {
  let s = Status.default_status()
  assert s.is_open()
  assert s.label() == "open"
  let c = Status.Closed("done")
  assert !c.is_open()
  assert c.label() == "closed: done"
}
"#;
    let res = analyze("impl_test.smoke", src);
    assert!(
        !res.has_errors(),
        "unexpected errors: {:?}",
        res.diagnostics
    );

    let (ok, report) = run_inline_tests_filtered(&res.program, None, &[]).expect("run tests");
    assert!(ok, "tests failed:\n{report}");
    assert!(report.contains("\"passed\": 2"), "report: {report}");

    // Filter test by substring (case-insensitive)
    let (ok_f, report_f) =
        run_inline_tests_filtered(&res.program, Some("ENUM"), &[]).expect("run filtered");
    assert!(ok_f, "filtered test failed:\n{report_f}");
    assert!(report_f.contains("\"total\": 1"), "report: {report_f}");
    assert!(report_f.contains("\"passed\": 1"), "report: {report_f}");
}

#[test]
fn impl_diagnostics_catch_unknown_type_duplicates_and_receiver_mismatch() {
    let bad_target = r#"
model User { name: String }
impl Ghost {
  fn greet(self) -> String { "hi" }
}
"#;
    let r1 = analyze("bad_target.smoke", bad_target);
    assert!(
        r1.diagnostics.iter().any(|d| d.code == "E0150"),
        "expected E0150, got {:?}",
        r1.diagnostics
    );

    let dup_method = r#"
model Item { name: String }
impl Item {
  fn tag(self) -> String { self.name }
  fn tag(self) -> String { self.name }
}
"#;
    let r2 = analyze("dup.smoke", dup_method);
    assert!(
        r2.diagnostics.iter().any(|d| d.code == "E0151"),
        "expected E0151, got {:?}",
        r2.diagnostics
    );

    let bad_with = r#"
model Item { name: String }
impl Item {
  fn with(self) -> Item { self }
}
"#;
    let r3 = analyze("bad_with.smoke", bad_with);
    assert!(
        r3.diagnostics.iter().any(|d| d.code == "E0151"),
        "expected E0151 for .with override, got {:?}",
        r3.diagnostics
    );

    let mismatch = r#"
model Counter { n: Int }
impl Counter {
  fn zero() -> Counter { Counter(n: 0) }
  fn val(self) -> Int { self.n }
}
fn main() {
  let c = Counter.zero()
  let _a = Counter.val()
  let _b = c.zero()
}
"#;
    let r4 = analyze("mismatch.smoke", mismatch);
    let e0102_count = r4.diagnostics.iter().filter(|d| d.code == "E0102").count();
    assert!(
        e0102_count >= 2,
        "expected >=2 E0102 receiver mismatch errors, got {:?}",
        r4.diagnostics
    );
}

#[test]
fn impl_methods_survive_web_and_server_tree_shaking_and_compile_to_c11() {
    let src = r#"
model Box {
  w: Int
  h: Int
}

impl Box {
  fn make(w: Int, h: Int) -> Box {
    Box(w: w, h: h)
  }

  fn area(self) -> Int {
    self.w * self.h
  }
}

service Boxes {
  @get "/api/area"
  fn compute(w: Int, h: Int) -> Int {
    Box.make(w, h).area()
  }
}

view Home {
  state b: Box = Box.make(4, 5)
  render {
    Text(text: "{b.area()}")
  }
}

route "/" -> Home
"#;
    let res = analyze("fullstack_impl.smoke", src);
    assert!(
        !res.has_errors(),
        "unexpected errors: {:?}",
        res.diagnostics
    );

    let tmp = std::env::temp_dir().join(format!("smoke_v170_impl_fs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = build_program(&res.program, BuildTarget::All, &tmp).expect("build all");
    let server_js = std::fs::read_to_string(tmp.join("server/server.mjs")).expect("server.mjs");
    let web_js = std::fs::read_to_string(tmp.join("web/app.js")).expect("web/app.js");
    assert!(
        server_js.contains("__impl_Box__make") && server_js.contains("__impl_Box__area"),
        "server bundle missing impl fns"
    );
    assert!(
        web_js.contains("__impl_Box__make") && web_js.contains("__impl_Box__area"),
        "web bundle missing impl fns"
    );
    let _ = std::fs::remove_dir_all(&tmp);

    // Also verify Native C11 backend emits & compiles cleanly with -Wall -Wextra -Werror
    let console_src = r#"
model Box {
  w: Int
  h: Int
}

impl Box {
  fn make(w: Int, h: Int) -> Box {
    Box(w: w, h: h)
  }
  fn area(self) -> Int {
    self.w * self.h
  }
}

fn main() {
  let b = Box.make(6, 7)
  print("{b.area()}")
}
"#;
    let cres = analyze("console_impl.smoke", console_src);
    assert!(!cres.has_errors(), "{:?}", cres.diagnostics);
    let c_code = emit_c(&cres.program).expect("emit_c");
    let c_dir = std::env::temp_dir().join(format!("smoke_v170_impl_c_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&c_dir);
    let c_file = c_dir.join("main.c");
    let bin_file = c_dir.join("app");
    std::fs::write(&c_file, &c_code).unwrap();
    let cc = Command::new("cc")
        .args([
            "-std=c11",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-variable",
            c_file.to_str().unwrap(),
            "-o",
            bin_file.to_str().unwrap(),
            "-lm",
        ])
        .output()
        .expect("cc");
    assert!(
        cc.status.success(),
        "C11 compile failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(&bin_file).output().expect("run binary");
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
    let _ = std::fs::remove_dir_all(&c_dir);
}

#[test]
fn cli_repl_and_test_filter_work() {
    let bin = env!("CARGO_BIN_EXE_smoke");

    // 1. Test `smoke repl` piped stdin session
    let mut child = Command::new(bin)
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn smoke repl");
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "model Pt {{\n  x: Int\n  y: Int\n}}").unwrap();
        writeln!(
            stdin,
            "impl Pt {{\n  fn sum(self) -> Int {{\n    self.x + self.y\n  }}\n}}"
        )
        .unwrap();
        writeln!(stdin, "let p = Pt(x: 19, y: 23)").unwrap();
        writeln!(stdin, "p.sum()").unwrap();
        writeln!(stdin, ":quit").unwrap();
    }
    let out = child.wait_with_output().expect("wait repl");
    assert!(
        out.status.success(),
        "repl failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.lines().any(|l| l.trim() == "42"),
        "expected '42' in repl stdout, got:\n{stdout}"
    );

    // 2. Test `smoke test --filter`
    let tmp = std::env::temp_dir().join(format!("smoke_v170_filter_{}.smoke", std::process::id()));
    std::fs::write(
        &tmp,
        r#"
test "alpha math" {
  assert 2 + 2 == 4
}
test "beta string" {
  assert "hi".len() == 2
}
"#,
    )
    .unwrap();
    let tout = Command::new(bin)
        .args(["test", tmp.to_str().unwrap(), "--filter", "beta", "--json"])
        .output()
        .expect("run smoke test --filter");
    let _ = std::fs::remove_file(&tmp);
    assert!(
        tout.status.success(),
        "smoke test --filter failed: {}",
        String::from_utf8_lossy(&tout.stderr)
    );
    let j = String::from_utf8_lossy(&tout.stdout);
    assert!(
        j.contains("\"total\": 1") && j.contains("beta string"),
        "{j}"
    );
}

#[test]
fn impl_works_across_imported_modules_and_aliases() {
    let dir = std::env::temp_dir().join(format!("smoke_v170_xfile_impl_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("models.smoke"),
        r#"
model Money {
  cents: Int
}

impl Money {
  fn dollars(d: Int) -> Money {
    Money(cents: d * 100)
  }
  fn add(self, other: Money) -> Money {
    Money(cents: self.cents + other.cents)
  }
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("app.smoke"),
        r#"
import "./models.smoke" as m

impl m.Money {
  fn doubled(self) -> m.Money {
    self.add(self)
  }
}

test "cross-file impl via module alias" {
  let a = m.Money.dollars(5)
  let b = a.doubled()
  assert b.cents == 1000
}
"#,
    )
    .unwrap();
    let res = aether::analyze_file(dir.join("app.smoke")).expect("analyze_file");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !res.has_errors(),
        "cross-file impl errors: {:?}",
        res.diagnostics
    );
    let (ok, report) = run_inline_tests_filtered(&res.program, None, &[]).expect("run tests");
    assert!(ok, "cross-file impl test failed:\n{report}");
}
