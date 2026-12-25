use std::process::Command;

fn smoke_bin() -> &'static str {
    env!("CARGO_BIN_EXE_aether")
}

#[test]
fn traits_default_methods_overrides_and_generic_bounds_run_in_js_and_c11() {
    let dir = std::env::temp_dir().join(format!("smoke_v180_traits_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let src = r#"
trait Printable {
  fn label(self) -> String
  fn banner(self) -> String {
    "[" + self.label() + "]"
  }
}

trait Billable {
  fn cents(self) -> Int
}

model User {
  name: String
  tier_cents: Int
}

model Bot {
  id: Int
}

enum Plan {
  Free
  Pro
}

impl Printable for User {
  fn label(self) -> String {
    self.name
  }
}

impl Billable for User {
  fn cents(self) -> Int {
    self.tier_cents
  }
}

impl Printable for Bot {
  fn label(self) -> String {
    "bot-{self.id}"
  }

  fn banner(self) -> String {
    "<" + self.label() + ">"
  }
}

impl Printable for Plan {
  fn label(self) -> String {
    match self {
      Plan.Free => "free",
      Plan.Pro => "pro",
    }
  }
}

fn announce<T: Printable>(item: T) -> String {
  "Hello " + item.banner()
}

fn double_announce<T: Printable>(item: T) -> String {
  announce(item) + "!"
}

fn invoice_line<T: Printable + Billable>(item: T) -> String {
  "{item.label()}:{item.cents()}"
}

fn main() {
  let u = User(name: "Ada", tier_cents: 1900)
  let b = Bot(id: 7)
  let p = Plan.Pro
  print(u.banner())
  print(b.banner())
  print(announce(u))
  print(announce(b))
  print(double_announce(p))
  print(invoice_line(u))
}

test "traits, default methods, overrides, enums, and multi-bounds" {
  let u = User(name: "Ada", tier_cents: 1900)
  let b = Bot(id: 7)
  let p = Plan.Pro
  assert(u.banner() == "[Ada]")
  assert(b.banner() == "<bot-7>")
  assert(announce(u) == "Hello [Ada]")
  assert(announce(b) == "Hello <bot-7>")
  assert(double_announce(p) == "Hello [pro]!")
  assert(invoice_line(u) == "Ada:1900")
}
"#;

    let app = dir.join("app.smoke");
    std::fs::write(&app, src).unwrap();

    // 1. Check
    let check = Command::new(smoke_bin())
        .args(["check", app.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "smoke check failed:\n{}\n{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );

    // 2. Test runner (JS)
    let test = Command::new(smoke_bin())
        .args(["test", app.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        test.status.success(),
        "smoke test failed:\n{}\n{}",
        String::from_utf8_lossy(&test.stdout),
        String::from_utf8_lossy(&test.stderr)
    );

    // 3. C11 native compilation + execution (zero warnings!)
    #[cfg(unix)]
    {
        let analyzed = aether::analyze("app.smoke", src);
        assert!(
            !analyzed.has_errors(),
            "analyze errors: {:?}",
            analyzed.diagnostics
        );
        let c_code = aether::codegen::c_backend::emit_c(&analyzed.program)
            .expect("traits program must compile to C11");
        let c_file = dir.join("traits.c");
        let c_bin = dir.join("traits_c11_bin");
        std::fs::write(&c_file, c_code).unwrap();
        let cc = Command::new("cc")
            .args([
                "-std=c11",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Wno-unused-function",
                "-Wno-unused-variable",
                "-Werror",
                c_file.to_str().unwrap(),
                "-o",
                c_bin.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            cc.status.success(),
            "C11 compile with -Wall -Wextra -Werror failed:\n{}",
            String::from_utf8_lossy(&cc.stderr)
        );
        let run = Command::new(&c_bin).output().unwrap();
        assert!(run.status.success(), "C11 binary execution failed");
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert_eq!(
            stdout.trim(),
            "[Ada]\n<bot-7>\nHello [Ada]\nHello <bot-7>\nHello [pro]!\nAda:1900"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn traits_report_clear_diagnostics_for_missing_methods_and_unsatisfied_bounds() {
    let missing_method = r#"
trait Named {
  fn name(self) -> String
}
model Item { id: Int }
impl Named for Item {}
"#;
    let out = aether::analyze("test.smoke", missing_method);
    assert!(
        out.diagnostics.iter().any(|d| d.code == "E0153"),
        "Expected E0153 for missing required trait method, got: {:?}",
        out.diagnostics
    );

    let unknown_trait = r#"
model Item { id: Int }
impl MissingTrait for Item {
  fn foo(self) -> String { "x" }
}
"#;
    let out2 = aether::analyze("test.smoke", unknown_trait);
    assert!(
        out2.diagnostics.iter().any(|d| d.code == "E0152"),
        "Expected E0152 for unknown trait, got: {:?}",
        out2.diagnostics
    );

    let bad_sig = r#"
trait Named {
  fn name(self) -> String
}
model Item { id: Int }
impl Named for Item {
  fn name(self) -> Int { self.id }
}
"#;
    let out3 = aether::analyze("test.smoke", bad_sig);
    assert!(
        out3.diagnostics.iter().any(|d| d.code == "E0154"),
        "Expected E0154 for mismatched trait return type, got: {:?}",
        out3.diagnostics
    );

    let unsatisfied_bound = r#"
trait Named {
  fn name(self) -> String
}
model Dog { id: Int }
fn greet<T: Named>(x: T) -> String { x.name() }
fn main() {
  let d = Dog(id: 1)
  print(greet(d))
}
"#;
    let out4 = aether::analyze("test.smoke", unsatisfied_bound);
    assert!(
        out4.diagnostics.iter().any(|d| d.code == "E0155"),
        "Expected E0155 for unsatisfied trait bound, got: {:?}",
        out4.diagnostics
    );
}

#[test]
fn traits_work_across_imported_modules() {
    let dir = std::env::temp_dir().join(format!("smoke_v180_traits_mod_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    std::fs::write(
        dir.join("contracts.smoke"),
        r#"
trait Describable {
  fn title(self) -> String
  fn card(self) -> String {
    "Card: " + self.title()
  }
}
"#,
    )
    .unwrap();

    let main_oz = dir.join("main.smoke");
    std::fs::write(
        &main_oz,
        r#"
import "./contracts" as c

model Book {
  name: String
}

impl c.Describable for Book {
  fn title(self) -> String { self.name }
}

fn show<T: c.Describable>(x: T) -> String {
  x.card()
}

test "cross-file trait impl and bound" {
  let b = Book(name: "Smoke")
  assert(show(b) == "Card: Smoke")
}
"#,
    )
    .unwrap();

    let test = Command::new(smoke_bin())
        .args(["test", main_oz.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        test.status.success(),
        "Cross-file trait test failed:\n{}\n{}",
        String::from_utf8_lossy(&test.stdout),
        String::from_utf8_lossy(&test.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}
