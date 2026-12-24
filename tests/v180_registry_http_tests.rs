use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

fn smoke_bin() -> &'static str {
    env!("CARGO_BIN_EXE_smoke")
}

fn serve_dir_http(root: PathBuf) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind http registry");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut s = stream;
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            let rel = path.trim_start_matches('/');
            let file_path = root.join(rel);
            if file_path.is_file() {
                let bytes = std::fs::read(&file_path).unwrap_or_default();
                let ct = if rel.ends_with(".json") {
                    "application/json"
                } else if rel.ends_with(".gz") {
                    "application/gzip"
                } else {
                    "text/plain"
                };
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = s.write_all(hdr.as_bytes());
                let _ = s.write_all(&bytes);
            } else {
                let _ = s.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found",
                );
            }
        }
    });
    port
}

fn run_cmd(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(smoke_bin());
    cmd.current_dir(dir).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("run smoke")
}

#[test]
fn http_registry_publish_search_info_install_and_tamper_rejection() {
    let root = std::env::temp_dir().join(format!("smoke_v180_reg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let pkg_dir = root.join("mathkit");
    let reg_dir = root.join("registry");
    let app_dir = root.join("consumer");
    let cache_dir = root.join("cache");
    std::fs::create_dir_all(pkg_dir.join("src")).unwrap();
    std::fs::create_dir_all(&reg_dir).unwrap();
    std::fs::create_dir_all(&app_dir).unwrap();

    std::fs::write(
        pkg_dir.join("smoke.json"),
        r#"{
  "name": "mathkit",
  "version": "1.0.0",
  "description": "Pure integer math helpers for Smoke",
  "kind": "package",
  "entry": "src/lib.smoke",
  "license": "MIT",
  "permissions": []
}
"#,
    )
    .unwrap();
    std::fs::write(
        pkg_dir.join("src/lib.smoke"),
        r#"
fn square(n: Int) -> Int {
  n * n
}
"#,
    )
    .unwrap();

    // 1. Publish to local registry (generates index.json + integrity.sha256 + package.tar.gz)
    let pub_out = run_cmd(
        &root,
        &[
            "pkg",
            "publish",
            pkg_dir.to_str().unwrap(),
            "--registry",
            reg_dir.to_str().unwrap(),
        ],
        &[],
    );
    assert!(
        pub_out.status.success(),
        "pkg publish failed: {}",
        String::from_utf8_lossy(&pub_out.stderr)
    );
    assert!(
        reg_dir.join("index.json").is_file(),
        "index.json must be written"
    );

    // 2. Local search + info
    let search_local = run_cmd(
        &root,
        &[
            "pkg",
            "search",
            "math",
            "--registry",
            reg_dir.to_str().unwrap(),
            "--json",
        ],
        &[],
    );
    assert!(search_local.status.success());
    let sl = String::from_utf8_lossy(&search_local.stdout);
    assert!(sl.contains("\"name\": \"mathkit\"") && sl.contains("\"version\": \"1.0.0\""));

    let info_local = run_cmd(
        &root,
        &[
            "pkg",
            "info",
            "mathkit",
            "--registry",
            reg_dir.to_str().unwrap(),
        ],
        &[],
    );
    assert!(info_local.status.success());
    assert!(String::from_utf8_lossy(&info_local.stdout).contains("pure []"));

    // 3. Serve registry over HTTP and verify remote search + add + audit + run!
    let port = serve_dir_http(reg_dir.clone());
    let url = format!("http://127.0.0.1:{port}");

    let search_http = run_cmd(&root, &["pkg", "search", "math", "--registry", &url], &[]);
    assert!(
        search_http.status.success(),
        "HTTP pkg search failed: {}",
        String::from_utf8_lossy(&search_http.stderr)
    );
    assert!(String::from_utf8_lossy(&search_http.stdout).contains("mathkit@1.0.0"));

    std::fs::write(
        app_dir.join("smoke.json"),
        r#"{ "name": "consumer", "version": "0.1.0", "entry": "app.smoke" }"#,
    )
    .unwrap();
    std::fs::write(
        app_dir.join("app.smoke"),
        r#"
import "mathkit"

test "uses remote registry package" {
  assert(square(9) == 81)
}
"#,
    )
    .unwrap();

    let add_http = run_cmd(
        &root,
        &[
            "add",
            "mathkit",
            "--registry",
            &url,
            "--version",
            "1.0.0",
            "--dir",
            app_dir.to_str().unwrap(),
        ],
        &[("SMOKE_REGISTRY_CACHE", cache_dir.to_str().unwrap())],
    );
    assert!(
        add_http.status.success(),
        "HTTP add failed:\n{}\n{}",
        String::from_utf8_lossy(&add_http.stdout),
        String::from_utf8_lossy(&add_http.stderr)
    );

    let cache = [("SMOKE_REGISTRY_CACHE", cache_dir.to_str().unwrap())];
    let audit = run_cmd(&app_dir, &["pkg", "audit", "--locked"], &cache);
    assert!(
        audit.status.success(),
        "pkg audit --locked failed:\n{}\n{}",
        String::from_utf8_lossy(&audit.stdout),
        String::from_utf8_lossy(&audit.stderr)
    );

    let test_out = run_cmd(&app_dir, &["test"], &cache);
    assert!(
        test_out.status.success(),
        "consumer test failed:\n{}\n{}",
        String::from_utf8_lossy(&test_out.stdout),
        String::from_utf8_lossy(&test_out.stderr)
    );

    // 4. Tamper with integrity digest on server and confirm fresh cache rejects it!
    let fresh_cache = root.join("cache_tamper");
    let tamper_app = root.join("consumer_tamper");
    std::fs::create_dir_all(&tamper_app).unwrap();
    std::fs::write(
        tamper_app.join("smoke.json"),
        r#"{ "name": "consumer_tamper", "version": "0.1.0", "entry": "app.smoke" }"#,
    )
    .unwrap();
    std::fs::write(
        reg_dir.join("mathkit/1.0.0/integrity.sha256"),
        "sha256:0000000000000000000000000000000000000000000000000000000000000000",
    )
    .unwrap();
    let bad_add = run_cmd(
        &root,
        &[
            "add",
            "mathkit",
            "--registry",
            &url,
            "--version",
            "1.0.0",
            "--dir",
            tamper_app.to_str().unwrap(),
        ],
        &[("SMOKE_REGISTRY_CACHE", fresh_cache.to_str().unwrap())],
    );
    assert!(!bad_add.status.success(), "tampered package must fail");
    assert!(
        String::from_utf8_lossy(&bad_add.stderr).contains("Integrity check failed"),
        "expected integrity failure message, got: {}",
        String::from_utf8_lossy(&bad_add.stderr)
    );

    let _ = std::fs::remove_dir_all(&root);
}
