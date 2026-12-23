#![cfg(unix)]
//! Accounts, transactions and links between records must behave the same on
//! the JavaScript server and in a C11 binary, on the same program.

use aether::analyze;
use aether::codegen::c_backend::{emit_c, take_unsupported};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PROGRAM: &str = include_str!("fixtures/c11_accounts.oz");
/// `crypto.scryptSync` with Node's defaults, as the JavaScript server stores it.
const NODE_HASH: &str = "scrypt$000102030405060708090a0b0c0d0e0f$de80d2d851931c72340c8d4c3f0a89dfc12b4713fb6a951ac04be530d1b2d02d94b40092fd69131ec69abdc8787823bba859f6fc71e3bf26ce2f0dbb8db05654";

struct Server {
    child: Child,
    port: u16,
    dir: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Server {
    fn start(mut command: Command, dir: PathBuf) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("free port")
            .port();
        let child = command
            .env("PORT", port.to_string())
            .env("AETHER_DB_PATH", dir.join("app.db"))
            .env("AETHER_AUTH_SECRET", "a-secret-used-only-by-this-test-run")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start server");
        let mut server = Server { child, port, dir };
        let deadline = Instant::now() + Duration::from_secs(15);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            if let Some(status) = server.child.try_wait().expect("server status") {
                panic!("the server stopped before listening: {status}");
            }
            assert!(Instant::now() < deadline, "the server did not listen");
            std::thread::sleep(Duration::from_millis(25));
        }
        server
    }

    fn native(name: &str) -> Self {
        let dir = temp_dir(name);
        let analysis = analyze("c11_accounts.oz", PROGRAM);
        assert!(!analysis.has_errors(), "{:?}", analysis.diagnostics);
        let source = dir.join("main.c");
        std::fs::write(&source, emit_c(&analysis.program).expect("compile to C")).unwrap();
        let binary = dir.join("main");
        let cc = Command::new("cc")
            .args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror"])
            .args(["-Wno-unused-function", "-Wno-unused-variable"])
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .args(["-lm", "-pthread", "-ldl"])
            .output()
            .expect("run cc");
        assert!(
            cc.status.success(),
            "{}",
            String::from_utf8_lossy(&cc.stderr)
        );
        Server::start(Command::new(binary), dir)
    }

    fn javascript(name: &str) -> Self {
        let dir = temp_dir(name);
        let build = Command::new(env!("CARGO_BIN_EXE_onza"))
            .args(["build", "tests/fixtures/c11_accounts.oz", "--target"])
            .args(["server", "--out"])
            .arg(&dir)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run onza build");
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".into());
        let mut command = Command::new(runtime);
        command.arg(dir.join("server/server.mjs"));
        Server::start(command, dir)
    }

    fn call(&self, method: &str, path: &str, token: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let auth = if token.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {token}\r\n")
        };
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("response");
        let (head, body) = response.split_once("\r\n\r\n").expect("header end");
        let status = head.split(' ').nth(1).and_then(|s| s.parse().ok());
        (status.expect("status"), body.trim().to_string())
    }

    fn post(&self, path: &str, body: &str) -> (u16, String) {
        self.call("POST", path, "", body)
    }

    fn get(&self, path: &str) -> String {
        let (status, body) = self.call("GET", path, "", "");
        assert_eq!(status, 200, "{path}: {body}");
        body
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("onza_accounts_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The text inside a JSON string that needs no escapes.
fn text(json: &str) -> &str {
    json.trim_matches('"')
}

fn passwords(server: &Server) {
    let verify = |password: &str, hash: &str| {
        let body = format!(r#"{{"p":"{password}","h":"{hash}"}}"#);
        let (status, answer) = server.post("/verify", &body);
        assert_eq!(status, 200, "{answer}");
        answer == "true"
    };
    assert!(verify("ñandú 🐆", NODE_HASH));
    assert!(!verify("ñandú", NODE_HASH));
    for damaged in ["", "scrypt$", "scrypt$zz$zz", "bcrypt$aa$bb"] {
        assert!(!verify("ñandú 🐆", damaged), "{damaged}");
    }
    let (_, first) = server.post("/hash", r#"{"p":"correct horse battery"}"#);
    let (_, second) = server.post("/hash", r#"{"p":"correct horse battery"}"#);
    assert_ne!(first, second, "each hash needs its own salt");
    assert!(verify("correct horse battery", text(&first)));
    assert!(!verify("correct horse batterY", text(&first)));
    assert_eq!(
        server.post("/hmac", r#"{"k":"","m":""}"#).1,
        r#""b613679a0814d9ec772f95d778c35fc5ff1697c493715653c6c712144292c5ad""#
    );
    for (a, b, same) in [("abc", "abc", "true"), ("abc", "abcd", "false")] {
        let body = format!(r#"{{"a":"{a}","b":"{b}"}}"#);
        assert_eq!(server.post("/same", &body).1, same);
    }
}

fn tokens(server: &Server) {
    // The id used to be copied into the signed JSON without escapes, so a name
    // like this one could add a second "role".
    let names = [
        ("bob", 200),
        (r#"bob\",\"role\":\"admin"#, 200),
        (r"tab\tslash\\", 200),
    ];
    for (name, expected) in names {
        let (status, token) = server.post("/login", &format!(r#"{{"id":"{name}"}}"#));
        assert_eq!(status, 200, "{token}");
        let (status, who) = server.call("GET", "/whoami", text(&token), "");
        assert_eq!((status, who), (expected, format!("\"{name}\"")));
        let (status, body) = server.call("GET", "/admin", text(&token), "");
        assert_eq!(status, 403, "{name} became an administrator: {body}");
    }
}

fn transactions(server: &Server) {
    let post = |path: &str, body: &str, status: u16, answer: &str| {
        assert_eq!(
            server.post(path, body),
            (status, answer.to_string()),
            "{path} {body}"
        );
    };
    let unique = r#"{"error":"A record with this unique value already exists"}"#;
    let link = r#"{"error":"A linked record is missing or still in use"}"#;

    post("/tx/commit", r#"{"a":"t1","b":"t2"}"#, 200, "2");
    post(
        "/tx/rollback",
        r#"{"a":"t3"}"#,
        400,
        r#"{"error":"no thanks"}"#,
    );
    // `?` and `return` inside a loop leave the callback, not the function.
    for name in ["", "stop"] {
        let body = format!(r#"{{"a":"q","name":"{name}"}}"#);
        post("/tx/question", &body, 400, r#"{"error":"wrapped"}"#);
    }
    assert_eq!(server.get("/logs"), "0");
    post("/tx/question", r#"{"a":"q","name":"early"}"#, 200, "7");
    assert_eq!(server.get("/logs"), "1");
    // An inner rollback keeps what the outer transaction wrote.
    post("/tx/nested", r#"{"a":"n"}"#, 200, "2");
    // A failed write leaves nothing behind, and the next transaction works.
    post("/tx/commit", r#"{"a":"t5","b":"t5"}"#, 409, unique);
    post("/tx/crash", r#"{"a":"z"}"#, 409, link);
    assert_eq!(server.get("/logs"), "2");
    assert_eq!(
        server.get("/teams"),
        r#"[{"id":"t1","name":"t1"},{"id":"t2","name":"t2"},{"id":"q-1","name":"early"}]"#
    );
}

fn links(server: &Server) {
    let link = r#"{"error":"A linked record is missing or still in use"}"#.to_string();
    let orphan = server.post("/player", r#"{"id":"p0","team":"ghost"}"#);
    assert_eq!(orphan, (409, link.clone()));
    for (path, team) in [("/player", "t1"), ("/coach", "t1"), ("/badge", "t2")] {
        let body = format!(r#"{{"id":"x1","team":"{team}"}}"#);
        assert_eq!(server.post(path, &body), (200, "true".into()), "{path}");
    }
    assert_eq!(server.post("/drop", r#"{"id":"t2"}"#), (409, link));
    assert_eq!(server.post("/drop", r#"{"id":"t1"}"#), (200, "true".into()));
    assert_eq!(server.get("/players"), "[]");
    assert_eq!(server.get("/coaches"), r#"[{"id":"x1","team":null}]"#);
}

fn rejected_job(server: &Server) {
    for team in ["ghost", "t2"] {
        let (status, _) = server.post("/enqueue", &format!(r#"{{"team":"{team}"}}"#));
        assert_eq!(status, 200);
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while !server.get("/players").contains("job-t2") {
        assert!(Instant::now() < deadline, "the second job never ran");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!server.get("/players").contains("job-ghost"));
}

fn values(server: &Server) {
    assert_eq!(
        server.get("/math?a=5&b=2.5"),
        r#""5 3 9 1.5 3 -2 5 2""#,
        "min, max and rounding"
    );
    let (_, echo) = server.post("/echo", r#"{"s":"bell\u0007 esc\u001b"}"#);
    assert_eq!(echo, r#"{"id":"x","msg":"bell\u0007 esc\u001b"}"#);
}

fn check_all(server: &Server) {
    passwords(server);
    tokens(server);
    transactions(server);
    links(server);
    rejected_job(server);
    values(server);
}

#[test]
fn accounts_transactions_and_links_work_in_a_c11_binary() {
    check_all(&Server::native("c11"));
}

#[test]
fn accounts_transactions_and_links_work_on_the_javascript_server() {
    check_all(&Server::javascript("js"));
}

#[test]
fn parallel_transactions_do_not_mix() {
    let server = Server::native("parallel");
    std::thread::scope(|scope| {
        for n in 0..8 {
            let server = &server;
            scope.spawn(move || {
                for i in 0..10 {
                    let (a, b) = (format!("a{n}-{i}"), format!("b{n}-{i}"));
                    let body = format!(r#"{{"a":"{a}","b":"{b}"}}"#);
                    assert_eq!(server.post("/tx/commit", &body).0, 200);
                    let body = format!(r#"{{"a":"r{n}-{i}"}}"#);
                    assert_eq!(server.post("/tx/rollback", &body).0, 400);
                }
            });
        }
    });
    let teams = server.get("/teams");
    assert_eq!(teams.matches(r#""id""#).count(), 160);
    assert!(!teams.contains(r#""id":"r"#), "a rolled back team was kept");
}

#[test]
fn a_build_names_the_expression_c_cannot_compile() {
    let source = "service Api {\n  @get \"/a\" fn a(x: String) -> List<String> {\n    [x].flat_map((n) => [n])\n  }\n}\n";
    let analysis = analyze("gap.oz", source);
    assert!(!analysis.has_errors(), "{:?}", analysis.diagnostics);
    assert!(emit_c(&analysis.program).is_err());
    let span = take_unsupported().expect("the place where the C backend stopped");
    assert!(source[span.start..span.end].contains("flat_map"));

    let dir = temp_dir("gap");
    let file: &Path = &dir.join("gap.oz");
    std::fs::write(file, source).unwrap();
    let build = Command::new(env!("CARGO_BIN_EXE_onza"))
        .args(["build", "gap.oz", "--target", "c"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let message = String::from_utf8_lossy(&build.stderr).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!build.status.success());
    assert!(
        message.contains("gap.oz:3:") && message.contains("flat_map"),
        "{message}"
    );
}
