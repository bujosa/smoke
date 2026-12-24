//! Projects written while the language was called Onza keep working: their files,
//! their commands, their settings and, above all, the data they stored.
#[allow(dead_code)]
#[path = "support/servers.rs"]
mod servers;

use aether::brand::Brand;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SMOKE: &str = env!("CARGO_BIN_EXE_smoke");
const ONZA: &str = env!("CARGO_BIN_EXE_onza");

fn run(binary: &str, dir: &Path, args: &[&str]) -> String {
    let out = Command::new(binary)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn names_of_an_onza_project_are_still_known() {
    assert_eq!(Brand::Onza.extension(), "oz");
    for file in ["app.oz", "app.onza"] {
        assert_eq!(Brand::from_source(Path::new(file)), Some(Brand::Onza));
    }
    assert_eq!(
        Brand::from_manifest(Path::new("shop/onza.json")),
        Some(Brand::Onza)
    );
}

#[test]
fn smoke_works_on_a_project_that_onza_created() {
    let dir = servers::temp_dir("onza_project");
    run(ONZA, &dir, &["new", "api", "shop"]);
    let shop = dir.join("shop");
    assert!(shop.join("onza.json").is_file() && shop.join("app.oz").is_file());
    let guide = fs::read_to_string(shop.join("README.md")).unwrap();
    assert!(
        !guide.contains("_smoke") && !guide.contains("smoke "),
        "{guide}"
    );

    // A new module takes the extension of the project it joins.
    run(SMOKE, &shop, &["generate", "crud", "Product"]);
    assert!(shop.join("src/product.oz").is_file());
    run(SMOKE, &shop, &["verify"]);

    let sdk = run(SMOKE, &shop, &["sdk", "app.oz", "--lang", "ts"]);
    assert!(sdk.contains("AetherClient as OnzaClient"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_smoke_program_can_import_onza_modules() {
    let dir = servers::temp_dir("onza_import");
    fs::write(dir.join("greet.oz"), "fn greet() -> String { \"hello\" }\n").unwrap();
    fs::write(
        dir.join("main.smoke"),
        "import \"./greet\"\nprint(greet())\n",
    )
    .unwrap();
    assert_eq!(run(SMOKE, &dir, &["run", "main.smoke"]), "hello\n");
    let _ = fs::remove_dir_all(&dir);
}

/// A server that runs in `dir`, so it finds the data directory that is there.
struct Running(Child, u16);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Running {
    fn start(command: &[&str], dir: &Path, settings: &[(&str, &str)]) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        let mut child = Command::new(command[0])
            .args(&command[1..])
            .current_dir(dir)
            .env("PORT", port.to_string())
            .envs(settings.iter().copied())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(child.try_wait().unwrap().is_none(), "the server stopped");
            assert!(Instant::now() < deadline, "the server did not listen");
            std::thread::sleep(Duration::from_millis(25));
        }
        Running(child, port)
    }

    fn call(&self, method: &str, path: &str, body: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", self.1)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{path}: {answer}");
        answer
    }
}

const NOTES: &str = r#"model Note {
  id: String
  text: String
}

service Notes {
  @get "/api/notes"
  fn list() -> List<Note> uses [db.read] { db.all("Note") }

  @post "/api/notes"
  fn add(text: String) -> Note uses [db.write] {
    db.insert("Note", Note(id: uid(), text: text))
  }
}
"#;

/// Store a note where Onza stored it, start the server again and look for the note.
fn keeps_onza_data(command: &[&str], dir: &Path, database: &str) {
    let old = dir.join(".onza-data");
    fs::create_dir(&old).unwrap();
    let path = old.join(database);
    {
        let before = Running::start(command, dir, &[("ONZA_DB_PATH", path.to_str().unwrap())]);
        before.call("POST", "/api/notes", "{\"text\":\"kept\"}");
    }
    assert!(path.is_file(), "ONZA_DB_PATH was ignored");
    let after = Running::start(command, dir, &[]);
    assert!(after.call("GET", "/api/notes", "").contains("kept"));
    for prefix in ["_smoke", "_onza", "_orkalio", "_aether"] {
        after.call("GET", &format!("/{prefix}/health"), "");
    }
    assert!(!dir.join(".smoke-data").exists());
    assert!(!old.join("smoke.db").exists() && !old.join("smoke-c.db").exists());
}

#[test]
fn javascript_servers_keep_reading_onza_data() {
    let dir = servers::temp_dir("onza_data_js");
    fs::write(dir.join("app.oz"), NOTES).unwrap();
    run(SMOKE, &dir, &["build", "app.oz", "--target", "server"]);
    let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".into());
    keeps_onza_data(&[&runtime, "dist/server/server.mjs"], &dir, "onza.db");

    // A program that stored nothing yet starts under the new name.
    let fresh = dir.join("fresh");
    fs::create_dir(&fresh).unwrap();
    let server = Running::start(&[&runtime, "../dist/server/server.mjs"], &fresh, &[]);
    server.call("POST", "/api/notes", "{\"text\":\"new\"}");
    assert!(fresh.join(".smoke-data/smoke.db").is_file());
    drop(server);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn c_binaries_keep_reading_onza_data() {
    let dir = servers::temp_dir("onza_data_c");
    fs::write(dir.join("app.oz"), NOTES).unwrap();
    let analysis = aether::analyze_file(dir.join("app.oz")).unwrap();
    assert!(!analysis.has_errors(), "{:?}", analysis.diagnostics);
    let source = dir.join("main.c");
    fs::write(
        &source,
        aether::codegen::c_backend::emit_c(&analysis.program).unwrap(),
    )
    .unwrap();
    let binary = dir.join("main");
    let cc = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
        .args(["-Wno-unused-function", "-Wno-unused-variable"])
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .args(["-lm", "-pthread", "-ldl"])
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    keeps_onza_data(&[binary.to_str().unwrap()], &dir, "onza-c.db");

    let fresh = dir.join("fresh");
    fs::create_dir(&fresh).unwrap();
    let server = Running::start(&[binary.to_str().unwrap()], &fresh, &[]);
    server.call("POST", "/api/notes", "{\"text\":\"new\"}");
    assert!(fresh.join(".smoke-data/smoke-c.db").is_file());
    drop(server);
    let _ = fs::remove_dir_all(&dir);
}
