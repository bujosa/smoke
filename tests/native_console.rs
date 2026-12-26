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
    app.expect(include_str!("../examples/hola.smoke"), "Hello, world!\n");
    app.expect(include_str!("../examples/nativo.smoke"), "¡Hola, David!\n");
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
    app.expect(include_str!("../examples/hola.smoke"), "Hello, world!\n");
    let before = fs::read(app.executable()).unwrap();
    for src in [
        "view Home() uses [ui] {\n  render {\n    Page(title: \"Hi\") { Heading(\"Hi\") }\n  }\n}\nroute \"/\" -> Home\n",
        "service Store {\n  @get \"/items\"\n  fn list() -> List<String> uses [env] {\n    return [env.get(\"X\").unwrap_or(\"none\")]\n  }\n}\n",
    ] {
        let error = app.build(src);
        assert!(!error.status.success());
        let text = String::from_utf8_lossy(&error.stdout);
        assert!(
            text.contains(":1:") || text.contains(":3:"),
            "it says where: {text}"
        );
        assert!(text.contains("The console and server targets"), "{text}");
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

    // Compile examples/hello.smoke (HTTP service) straight to native Rust executable
    let app = Project::new();
    let build = app.build(include_str!("../examples/hello.smoke"));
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

#[test]
fn specializes_list_helpers_without_a_script_runtime() {
    let p = Project::new();
    let example = include_str!("../examples/genericos.smoke");
    p.expect(example, "Luna\n42\n");
    p.expect(
        r#"
fn edge<T>(xs: List<T>, fallback: T) -> T { xs.last().unwrap_or(fallback) }
fn wrap<U>(xs: List<U>, fallback: U) -> U { edge(fallback: fallback, xs: xs) }
fn main() {
  let empty: List<String> = []
  print(wrap(empty, "missing"))
  print(wrap([1,2,3], 0))
}"#,
        "missing\n3\n",
    );
    fs::write(p.0.join("app.smoke"), example).unwrap();
    let mut targets: Vec<&[&str]> = vec![&[], &["--target", "native"]];
    if cfg!(unix)
        && ["clang", "cc"].iter().any(|cc| {
            Command::new(cc)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        })
    {
        targets.push(&["--target", "c"]);
    }
    for flags in targets {
        let output = Command::new(env!("CARGO_BIN_EXE_smoke"))
            .current_dir(&p.0)
            .args(["run", "app.smoke"])
            .args(flags)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            "Luna\n42\n"
        );
    }
}

#[test]
fn direct_scalar_generic_run_does_not_require_any_tool_on_path() {
    if aether::codegen::direct_native::NativeArch::host().is_err() {
        return;
    }
    let p = Project::new();
    fs::write(
        p.0.join("scalar.smoke"),
        "fn identity<T>(v: T) -> T { v }\nfn main() { print(identity(42)) }",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_smoke"))
        .current_dir(&p.0)
        .env("PATH", "")
        .args(["run", "scalar.smoke", "--target", "bin"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "42");
    fs::write(
        p.0.join("list.smoke"),
        include_str!("../examples/genericos.smoke"),
    )
    .unwrap();
    let rejected = Command::new(env!("CARGO_BIN_EXE_smoke"))
        .current_dir(&p.0)
        .args(["run", "list.smoke", "--target", "bin"])
        .output()
        .unwrap();
    assert!(!rejected.status.success(), "{rejected:?}");
    assert!(rejected.stdout.is_empty());
}
