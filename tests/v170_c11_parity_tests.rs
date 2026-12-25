#![cfg(unix)]

use aether::analyze;
use aether::codegen::c_backend::emit_c;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind 0");
    l.local_addr().unwrap().port()
}

fn wait_ready(port: u16) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

fn http_req(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (u16, String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    if !body.is_empty() {
        s.write_all(body).unwrap();
    }
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let sep = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("http header sep");
    let hdrs = String::from_utf8_lossy(&buf[..sep]).to_string();
    let status: u16 = hdrs
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let resp_body = buf[sep + 4..].to_vec();
    (status, hdrs, resp_body)
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn c11_native_db_sql_workers_every_net_http_and_uploads() {
    // 1. Start tiny local HTTP echo server for net.get / net.post
    let echo_listener = TcpListener::bind("127.0.0.1:0").expect("bind echo");
    let echo_port = echo_listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in echo_listener.incoming().flatten() {
            let mut s = stream;
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let mut req_buf = [0u8; 4096];
            let n = s.read(&mut req_buf).unwrap_or(0);
            let txt = String::from_utf8_lossy(&req_buf[..n]);
            let first = txt.lines().next().unwrap_or("");
            let resp_body = if first.starts_with("POST ") {
                let body = txt.split("\r\n\r\n").nth(1).unwrap_or("");
                format!("echo-post:{body}")
            } else {
                "echo-get:ok".to_string()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    // 2. Write Smoke app exercising ALL 4 new C11 parity pillars!
    let src = format!(
        r#"
model Note {{
  id: String
  title: String
  score: Int
}}

model Audit {{
  id: String
  msg: String
}}

service App {{
  @post "/api/seed"
  fn seed(id: String, title: String, score: Int) -> Int uses [db.write] {{
    db.exec("INSERT INTO \"Note\" (\"_seq\", \"id\", \"title\", \"score\") VALUES (?, ?, ?, ?)", [1, id, title, score])
  }}

  @get "/api/query"
  fn query_min(min_score: Int) -> List<Note> uses [db.read] {{
    db.sql("Note", "SELECT id, title, score FROM \"Note\" WHERE score >= ? ORDER BY score DESC", [min_score])
  }}

  @post "/api/enqueue"
  fn enqueue_job(payload: String) -> String uses [db.write] {{
    queue.enqueue("audit", payload)
  }}

  @worker "audit"
  @retries 2
  fn on_audit(payload: String) -> Result<String, String> uses [db.write] {{
    let _ = db.insert("Audit", Audit(id: "", msg: "worker:{{payload}}"))
    ok("done")
  }}

  @every 1
  fn heartbeat() uses [db.write] {{
    let _ = db.insert("Audit", Audit(id: "", msg: "tick"))
  }}

  @get "/api/audits"
  fn audits() -> List<Audit> uses [db.read] {{
    db.all("Audit")
  }}

  @get "/api/fetch"
  fn fetch_remote() -> Result<String, String> uses [net] {{
    net.get("http://127.0.0.1:{echo_port}/ping", timeout_ms: 3000)
  }}

  @post "/api/send"
  fn send_remote(body: String) -> Result<String, String> uses [net] {{
    net.post("http://127.0.0.1:{echo_port}/echo", body, timeout_ms: 3000)
  }}

  @post "/api/token"
  fn issue() -> String uses [secrets] {{
    auth.issue_token("user-42", "user")
  }}
}}
"#
    );

    let res = analyze("c11_parity.smoke", &src);
    assert!(!res.has_errors(), "analyze errors: {:?}", res.diagnostics);

    let c_code = emit_c(&res.program).expect("emit_c should support all v1.7.0 C11 features");
    let dir = std::env::temp_dir().join(format!("smoke_v170_c11_parity_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c_file = dir.join("server.c");
    let bin_file = dir.join("server");
    std::fs::write(&c_file, &c_code).unwrap();

    // Compile strictly with -Wall -Wextra -Werror!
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
            "-pthread",
            "-ldl",
        ])
        .output()
        .expect("cc compile");
    assert!(
        cc.status.success(),
        "C11 compile failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    // 3. Boot native C11 binary in public upload mode
    let port = free_port();
    let db_path = dir.join("test.db");
    let uploads_dir = dir.join("uploads");
    let child = Command::new(&bin_file)
        .env("PORT", port.to_string())
        .env("SMOKE_DB_PATH", db_path.to_str().unwrap())
        .env("SMOKE_UPLOADS_DIR", uploads_dir.to_str().unwrap())
        .env("SMOKE_WORKERS", "2")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn c11 server");
    let _guard = ChildGuard(child);
    assert!(wait_ready(port), "C11 server did not become ready");

    // 3a. db.exec + db.sql
    let (st, _, b) = http_req(
        port,
        "POST",
        "/api/seed",
        &[("Content-Type", "application/json")],
        br#"{"id":"n1","title":"Alpha","score":95}"#,
    );
    assert_eq!(st, 200, "seed1: {}", String::from_utf8_lossy(&b));
    assert_eq!(String::from_utf8_lossy(&b).trim(), "1");

    let (st, _, b) = http_req(
        port,
        "POST",
        "/api/seed",
        &[("Content-Type", "application/json")],
        br#"{"id":"n2","title":"Beta","score":40}"#,
    );
    assert_eq!(st, 200, "seed2: {}", String::from_utf8_lossy(&b));

    let (st, _, b) = http_req(port, "GET", "/api/query?min_score=50", &[], b"");
    assert_eq!(st, 200, "query: {}", String::from_utf8_lossy(&b));
    let qtxt = String::from_utf8_lossy(&b);
    assert!(
        qtxt.contains("Alpha") && !qtxt.contains("Beta"),
        "db.sql output: {qtxt}"
    );

    // 3b. @worker + queue.enqueue + /_smoke/queues + @every 1
    let (st, _, b) = http_req(
        port,
        "POST",
        "/api/enqueue",
        &[("Content-Type", "application/json")],
        br#"{"payload":"hello-job"}"#,
    );
    assert_eq!(st, 200, "enqueue: {}", String::from_utf8_lossy(&b));

    // Poll until background thread drains the worker job AND @every 1 fires!
    let mut worker_done = false;
    let mut tick_done = false;
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline && (!worker_done || !tick_done) {
        let (st, _, b) = http_req(port, "GET", "/api/audits", &[], b"");
        if st == 200 {
            let txt = String::from_utf8_lossy(&b);
            if txt.contains("worker:hello-job") {
                worker_done = true;
            }
            if txt.contains("\"tick\"") {
                tick_done = true;
            }
        }
        if !worker_done || !tick_done {
            thread::sleep(Duration::from_millis(100));
        }
    }
    assert!(
        worker_done,
        "@worker job was not drained by background thread"
    );
    assert!(tick_done, "@every 1 job did not fire on background thread");

    let (st, _, b) = http_req(port, "GET", "/_smoke/queues", &[], b"");
    assert_eq!(st, 200);
    let qstats = String::from_utf8_lossy(&b);
    assert!(
        qstats.contains("\"ok\":true")
            && qstats.contains("\"pending\":0")
            && qstats.contains("\"audit\""),
        "/_smoke/queues: {qstats}"
    );

    // 3c. net.get & net.post via dlopen(libcurl)
    let (st, _, b) = http_req(port, "GET", "/api/fetch", &[], b"");
    assert_eq!(st, 200, "net.get: {}", String::from_utf8_lossy(&b));
    let ftxt = String::from_utf8_lossy(&b);
    assert!(ftxt.contains("echo-get:ok"), "net.get body: {ftxt}");

    let (st, _, b) = http_req(
        port,
        "POST",
        "/api/send",
        &[("Content-Type", "application/json")],
        br#"{"body":"payload-123"}"#,
    );
    assert_eq!(st, 200, "net.post: {}", String::from_utf8_lossy(&b));
    let ptxt = String::from_utf8_lossy(&b);
    assert!(
        ptxt.contains("echo-post:payload-123"),
        "net.post body: {ptxt}"
    );

    // 3d. Binary raw upload (with embedded NUL bytes) + download
    let raw_bytes: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00hello-binary\x00end";
    let (st, _, b) = http_req(
        port,
        "POST",
        "/_smoke/upload?filename=logo.png",
        &[("Content-Type", "application/octet-stream")],
        raw_bytes,
    );
    assert_eq!(st, 200, "raw upload: {}", String::from_utf8_lossy(&b));
    let ujson = String::from_utf8_lossy(&b);
    let url_start = ujson.find("\"url\":\"").expect("url field") + 7;
    let url_end = ujson[url_start..].find('"').unwrap() + url_start;
    let file_url = &ujson[url_start..url_end];
    assert!(
        file_url.starts_with("/_smoke/files/") && file_url.ends_with("-logo.png"),
        "{file_url}"
    );

    let (st, hdrs, downloaded) = http_req(port, "GET", file_url, &[], b"");
    assert_eq!(st, 200, "download raw");
    assert_eq!(downloaded.as_slice(), raw_bytes, "binary bytes corrupted!");
    assert!(
        hdrs.contains("image/png") && hdrs.contains("X-Content-Type-Options: nosniff"),
        "download headers: {hdrs}"
    );

    // 3e. Multipart upload + download
    let mp = b"--BOUND42\r\nContent-Disposition: form-data; name=\"file\"; filename=\"note.txt\"\r\nContent-Type: text/plain\r\n\r\nmultipart-content-ok\r\n--BOUND42--\r\n";
    let (st, _, b) = http_req(
        port,
        "POST",
        "/_smoke/upload",
        &[("Content-Type", "multipart/form-data; boundary=BOUND42")],
        mp,
    );
    assert_eq!(st, 200, "multipart upload: {}", String::from_utf8_lossy(&b));
    let mjson = String::from_utf8_lossy(&b);
    let ms = mjson.find("\"url\":\"").unwrap() + 7;
    let me = mjson[ms..].find('"').unwrap() + ms;
    let mp_url = &mjson[ms..me];
    let (st, _, mp_dl) = http_req(port, "GET", mp_url, &[], b"");
    assert_eq!(st, 200);
    assert_eq!(mp_dl.as_slice(), b"multipart-content-ok");

    // 4. Verify SMOKE_UPLOAD_ACCESS=private enforces Bearer auth on C11!
    drop(_guard);
    let priv_port = free_port();
    let priv_child = Command::new(&bin_file)
        .env("PORT", priv_port.to_string())
        .env("SMOKE_DB_PATH", db_path.to_str().unwrap())
        .env("SMOKE_UPLOADS_DIR", uploads_dir.to_str().unwrap())
        .env("SMOKE_UPLOAD_ACCESS", "private")
        .env("SMOKE_DISABLE_JOBS", "1")
        .env("SMOKE_WORKERS", "2")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn private server");
    let _priv_guard = ChildGuard(priv_child);
    assert!(wait_ready(priv_port), "private C11 server not ready");

    // Unauthenticated upload must return 401
    let (st, _, _) = http_req(
        priv_port,
        "POST",
        "/_smoke/upload?filename=secret.txt",
        &[],
        b"top-secret",
    );
    assert_eq!(st, 401, "private upload without auth must return 401");

    // Issue token and upload with Bearer auth
    let (st, _, tb) = http_req(priv_port, "POST", "/api/token", &[], b"{}");
    assert_eq!(st, 200);
    let tok = String::from_utf8_lossy(&tb)
        .trim()
        .trim_matches('"')
        .to_string();
    let auth_val = format!("Bearer {tok}");
    let (st, _, ub) = http_req(
        priv_port,
        "POST",
        "/_smoke/upload?filename=secret.txt",
        &[("Authorization", auth_val.as_str())],
        b"top-secret",
    );
    assert_eq!(
        st,
        200,
        "private upload with auth: {}",
        String::from_utf8_lossy(&ub)
    );
    let pjson = String::from_utf8_lossy(&ub);
    let ps = pjson.find("\"url\":\"").unwrap() + 7;
    let pe = pjson[ps..].find('"').unwrap() + ps;
    let purl = &pjson[ps..pe];

    // Unauthenticated download must return 401; authenticated download returns 200
    let (st, _, _) = http_req(priv_port, "GET", purl, &[], b"");
    assert_eq!(st, 401, "private download without auth must return 401");
    let (st, _, pdl) = http_req(
        priv_port,
        "GET",
        purl,
        &[("Authorization", auth_val.as_str())],
        b"",
    );
    assert_eq!(st, 200);
    assert_eq!(pdl.as_slice(), b"top-secret");

    drop(_priv_guard);
    let _ = std::fs::remove_dir_all(&dir);
}
