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
        include_str!("../examples/hello.oki"),
        "fn main() { print([1,2,3]) }",
    ] {
        let error = app.build(src);
        assert!(!error.status.success());
        assert!(String::from_utf8_lossy(&error.stdout).contains("--target console"));
        assert_eq!(fs::read(app.executable()).unwrap(), before);
    }
}
