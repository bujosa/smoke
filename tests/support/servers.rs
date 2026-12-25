//! Runs one Smoke program on the JavaScript server and as a C11 binary, so a
//! test can ask both the same questions.
use aether::analyze_file;
use aether::codegen::c_backend::emit_c;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Server {
    child: Child,
    port: u16,
    pub dir: PathBuf,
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

    /// `program` is a path from the root of the repository.
    pub fn native(name: &str, program: &str) -> Self {
        let dir = temp_dir(name);
        let analysis = analyze_file(root().join(program)).expect("read the program");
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

    pub fn javascript(name: &str, program: &str) -> Self {
        let dir = temp_dir(name);
        let build = Command::new(env!("CARGO_BIN_EXE_smoke"))
            .args(["build", program, "--target", "server", "--out"])
            .arg(&dir)
            .current_dir(root())
            .output()
            .expect("run smoke build");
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

    pub fn call(&self, method: &str, path: &str, token: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let auth = if token.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {token}\r\n")
        };
        // In one write: a server may answer and close before a second one arrives.
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("response");
        let (head, body) = response.split_once("\r\n\r\n").expect("header end");
        let status = head.split(' ').nth(1).and_then(|s| s.parse().ok());
        (status.expect("status"), body.trim().to_string())
    }

    pub fn post(&self, path: &str, body: &str) -> (u16, String) {
        self.call("POST", path, "", body)
    }

    pub fn get(&self, path: &str) -> String {
        let (status, body) = self.call("GET", path, "", "");
        assert_eq!(status, 200, "{path}: {body}");
        body
    }
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("smoke_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
