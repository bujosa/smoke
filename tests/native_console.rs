use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "orkalio-native-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn build(&self, src: &str) -> std::process::Output {
        fs::write(self.0.join("app.oki"), src).unwrap();
        Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .current_dir(&self.0)
            .args([
                "build", "app.oki", "--strict", "--target", "native", "--json", "--out", "out dir",
            ])
            .output()
            .unwrap()
    }
    fn executable(&self) -> PathBuf {
        self.0
            .join("out dir/native")
            .join(format!("main{}", std::env::consts::EXE_SUFFIX))
    }
    fn expect(&self, src: &str, output: &str) {
        let build = self.build(src);
        assert!(build.status.success(), "{build:?}");
        let run = Command::new(self.executable()).output().unwrap();
        assert!(run.status.success(), "{run:?}");
        assert_eq!(
            String::from_utf8(run.stdout).unwrap().replace("\r\n", "\n"),
            output
        );
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn hello_and_string_functions_are_standalone_executables() {
    let app = Project::new();
    app.expect(include_str!("../examples/hola.oki"), "Hello, world!\n");
    app.expect(include_str!("../examples/nativo.oki"), "¡Hola, David!\n");
}
#[test]
fn braces_quotes_unicode_and_reused_values_are_data() {
    Project::new().expect(
        r##"
fn show(text:String, n:Int, flag:Bool) -> String { "{text} {n} {flag}" }
fn main() {
  let text = r#"{ "marca": "🐋" }"#
  print(show(text,42,true))
  print(text)
}
"##,
        "{ \"marca\": \"🐋\" } 42 true\n{ \"marca\": \"🐋\" }\n",
    );
}
#[test]
fn unsupported_programs_do_not_fall_back_or_replace_a_previous_binary() {
    let app = Project::new();
    app.expect(include_str!("../examples/hola.oki"), "Hello, world!\n");
    let before = fs::read(app.executable()).unwrap();
    for src in [
        "view Home() uses [ui] {\n  render {\n    Page(title: \"Hi\") { Heading(\"Hi\") }\n  }\n}\nroute \"/\" -> Home\n",
        "service Store {\n  @get \"/items\"\n  fn list() -> List<String> uses [env] {\n    return [env.get(\"X\").unwrap_or(\"none\")]\n  }\n}\n",
    ] {
        let error = app.build(src);
        assert!(!error.status.success());
        assert!(String::from_utf8_lossy(&error.stdout).contains("--target console"));
        assert_eq!(fs::read(app.executable()).unwrap(), before);
    }
}

#[test]
fn lists_models_floats_and_http_services_compile_to_native_executables() {
    Project::new().expect(
        r#"
model Point { x: Float; y: Float }
fn main() {
  let nums = [1.5, 2.5, 6.0]
  let p = Point(x: 3.0, y: 4.0)
  let d = math.sqrt((p.x * p.x) + (p.y * p.y))
  print("{nums.sum()} {d}")
}
"#,
        "10 5\n",
    );

    // Compile examples/hello.oki (HTTP service) straight to native Rust executable
    let app = Project::new();
    let build = app.build(include_str!("../examples/hello.oki"));
    assert!(build.status.success(), "{build:?}");
    assert!(app.executable().is_file());
}

#[test]
fn loops_arithmetic_and_conditionals_compile_to_native_executables() {
    Project::new().expect(
        r#"
fn sum_mod(n: Int) -> Int {
  let mut acc = 0
  let mut i = 1
  while i <= n {
    acc = (acc + (i * 3)) % 1000000007
    i = i + 1
  }
  return acc
}
fn classify(x: Int) -> String {
  if x > 100 { "big" } else { "small" }
}
fn main() {
  let mut range_sum = 0
  for k in 1..=5 {
    range_sum = range_sum + k
  }
  let s = sum_mod(100)
  print("{s} {range_sum} {classify(s)}")
}
"#,
        "15150 15 big\n",
    );
}
