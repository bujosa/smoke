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
    (status, hdrs, buf[sep + 4..].to_vec())
}

fn ws_connect(port: u16, channel: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("ws connect");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    // Standard RFC 6455 test key -> expected accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=
    let req = format!(
        "GET /_smoke/ws?channel={channel} HTTP/1.1\r\n\
         Host: 127.0.0.1:{port}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut hdr = Vec::new();
    let mut b = [0u8; 1];
    while !hdr.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b).unwrap();
        hdr.push(b[0]);
    }
    let hdr_str = String::from_utf8_lossy(&hdr);
    assert!(
        hdr_str.contains("101 Switching Protocols"),
        "expected 101 Switching Protocols, got: {hdr_str}"
    );
    assert!(
        hdr_str.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
        "RFC 6455 Sec-WebSocket-Accept mismatch: {hdr_str}"
    );
    s
}

fn ws_send_masked_text(s: &mut TcpStream, text: &str) {
    let payload = text.as_bytes();
    assert!(payload.len() < 126);
    let mask = [0x37u8, 0xFA, 0x21, 0x3D];
    let mut frame = Vec::with_capacity(6 + payload.len());
    frame.push(0x81); // FIN + text
    frame.push(0x80 | (payload.len() as u8)); // MASKED + len
    frame.extend_from_slice(&mask);
    for (i, &byte) in payload.iter().enumerate() {
        frame.push(byte ^ mask[i & 3]);
    }
    s.write_all(&frame).unwrap();
}

fn ws_read_text_frame(s: &mut TcpStream) -> String {
    let mut hdr = [0u8; 2];
    s.read_exact(&mut hdr).unwrap();
    assert_eq!(hdr[0] & 0x0f, 0x1, "expected text opcode");
    let mut len = (hdr[1] & 0x7f) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        s.read_exact(&mut ext).unwrap();
        len = u16::from_be_bytes(ext) as usize;
    }
    let mut payload = vec![0u8; len];
    s.read_exact(&mut payload).unwrap();
    String::from_utf8(payload).unwrap()
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn c11_native_websockets_cron_and_ai_work_end_to_end() {
    // 1. Start local OpenAI-compatible mock server for ai.complete / ai.extract / ai.stream
    let ai_listener = TcpListener::bind("127.0.0.1:0").expect("bind ai mock");
    let ai_port = ai_listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in ai_listener.incoming().flatten() {
            let mut s = stream;
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).unwrap_or(0);
            let req_text = String::from_utf8_lossy(&buf[..n]);
            let content = if req_text.contains("Return ONLY a valid JSON object") {
                r#"{\"category\":\"billing\",\"priority\":1,\"summary\":\"Double charge\"}"#
            } else {
                "AI native reply from C11"
            };
            let body = format!(r#"{{"choices":[{{"message":{{"content":"{content}"}}}}]}}"#);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    let src = r#"
model CronTick {
  id: String
  note: String
}

model Ticket {
  category: String
  priority: Int
  summary: String
}

service Hub {
  @cron "* * * * *"
  fn heartbeat() -> Bool uses [db.write] {
    db.insert("CronTick", CronTick(id: "tick-1", note: "cron-fired"))
    true
  }

  @get "/api/cron-ticks"
  fn cron_ticks() -> Int uses [db.read] {
    db.count("CronTick")
  }

  @post "/api/broadcast"
  fn broadcast(msg: String) -> Bool uses [net] {
    realtime.publish("lobby", msg)
  }

  @get "/api/presence"
  fn presence() -> Int uses [net] {
    realtime.presence("lobby")
  }

  @post "/api/triage"
  fn triage(text: String) -> Result<Ticket, String> uses [ai] {
    ai.extract("Ticket", text, model: "gpt-4o-mini")
  }

  @post "/api/stream-ai"
  fn stream_ai(prompt: String) -> Result<String, String> uses [ai, net] {
    ai.stream(prompt, channel: "lobby", model: "gpt-4o-mini")
  }

  @get "/api/cosine"
  fn cosine_check() -> Float {
    ai.cosine([1.0, 0.0], [1.0, 0.0])
  }
}

view ChatRoom() uses [ui, net] {
  state messages: List<String> = []
  on_channel "lobby" (msg: String) {
    messages = messages.concat([msg])
  }
  render {
    Column(gap: 8) {
      Heading("Native C11 Chat")
      for m in messages {
        Text(m)
      }
    }
  }
}

route "/" -> ChatRoom
"#;

    let analyzed = analyze("hub.smoke", src);
    assert!(
        !analyzed.has_errors(),
        "analyze failed: {:?}",
        analyzed.diagnostics
    );

    let c_code = emit_c(&analyzed.program).expect("must compile to native C11");
    let dir = std::env::temp_dir().join(format!("smoke_v180_c11_rt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c_path = dir.join("server.c");
    let bin_path = dir.join("server_bin");
    std::fs::write(&c_path, &c_code).unwrap();

    let mut cc = Command::new("cc");
    cc.args([
        "-std=c11",
        "-O2",
        "-Wall",
        "-Wextra",
        "-Wno-unused-function",
        "-Wno-unused-variable",
        "-Werror",
        c_path.to_str().unwrap(),
        "-o",
        bin_path.to_str().unwrap(),
        "-lm",
        "-lpthread",
    ]);
    #[cfg(target_os = "linux")]
    cc.arg("-ldl");
    let compile = cc.output().unwrap();
    assert!(
        compile.status.success(),
        "C11 compile failed:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let port = free_port();
    let child = Command::new(&bin_path)
        .current_dir(&dir)
        .env("PORT", port.to_string())
        .env("SMOKE_WORKERS", "2")
        .env("AI_BASE_URL", format!("http://127.0.0.1:{ai_port}/v1"))
        .env("AI_API_KEY", "test-key")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn native C11 server");
    let _guard = ChildGuard(child);
    assert!(wait_ready(port), "C11 server did not start in time");

    // 2. Verify @cron "* * * * *" fired in background thread
    let mut cron_fired = false;
    for _ in 0..20 {
        let (st, _, body) = http_req(port, "GET", "/api/cron-ticks", &[], &[]);
        if st == 200
            && String::from_utf8_lossy(&body)
                .trim()
                .parse::<i64>()
                .unwrap_or(0)
                >= 1
        {
            cron_fired = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert!(
        cron_fired,
        "@cron '* * * * *' job did not run in C11 background thread"
    );

    // 3. Verify RFC 6455 WebSockets: 2 clients in "lobby", stats, presence, bidirectional broadcast
    let mut ws1 = ws_connect(port, "lobby");
    let mut ws2 = ws_connect(port, "lobby");
    thread::sleep(Duration::from_millis(80));

    let (st_stats, _, body_stats) = http_req(port, "GET", "/_smoke/ws/stats", &[], &[]);
    assert_eq!(st_stats, 200);
    let stats_s = String::from_utf8_lossy(&body_stats);
    assert!(
        stats_s.contains("\"lobby\":2"),
        "unexpected ws stats: {stats_s}"
    );

    let (st_pres, _, body_pres) = http_req(port, "GET", "/api/presence", &[], &[]);
    assert_eq!(st_pres, 200);
    assert_eq!(String::from_utf8_lossy(&body_pres).trim(), "2");

    ws_send_masked_text(&mut ws1, "hello-from-ws1");
    let recv2 = ws_read_text_frame(&mut ws2);
    assert!(
        recv2.contains("\"channel\":\"lobby\"") && recv2.contains("\"payload\":\"hello-from-ws1\""),
        "ws2 did not receive broadcast from ws1: {recv2}"
    );
    let _ = ws_read_text_frame(&mut ws1);

    // 4. Verify realtime.publish() from service route reaches WebSocket client
    let (st_bc, _, _) = http_req(
        port,
        "POST",
        "/api/broadcast",
        &[("Content-Type", "application/json")],
        br#"{"msg":"from-service-route"}"#,
    );
    assert_eq!(st_bc, 200);
    let recv_svc = ws_read_text_frame(&mut ws2);
    assert!(
        recv_svc.contains("\"payload\":\"from-service-route\""),
        "ws2 did not receive realtime.publish: {recv_svc}"
    );

    // 5. Verify native ai.extract("Ticket", ...) via dlopen libcurl
    let (st_ai, _, body_ai) = http_req(
        port,
        "POST",
        "/api/triage",
        &[("Content-Type", "application/json")],
        br#"{"text":"I was charged twice on my card"}"#,
    );
    assert_eq!(
        st_ai,
        200,
        "ai.extract failed: {}",
        String::from_utf8_lossy(&body_ai)
    );
    let ai_s = String::from_utf8_lossy(&body_ai);
    assert!(
        ai_s.contains("\"category\":\"billing\"") && ai_s.contains("\"priority\":1"),
        "unexpected ai.extract response: {ai_s}"
    );

    // 6. Verify native ai.stream(..., channel: "lobby") broadcasts over WebSockets
    let (st_str, _, body_str) = http_req(
        port,
        "POST",
        "/api/stream-ai",
        &[("Content-Type", "application/json")],
        br#"{"prompt":"Say hello"}"#,
    );
    assert_eq!(st_str, 200);
    assert!(String::from_utf8_lossy(&body_str).contains("AI native reply from C11"));
    let recv_ai = ws_read_text_frame(&mut ws2);
    assert!(
        recv_ai.contains("AI native reply from C11"),
        "ws2 did not receive ai.stream broadcast: {recv_ai}"
    );

    // 7. Verify ai.cosine
    let (st_cos, _, body_cos) = http_req(port, "GET", "/api/cosine", &[], &[]);
    assert_eq!(st_cos, 200);
    let cos_val: f64 = String::from_utf8_lossy(&body_cos).trim().parse().unwrap();
    assert!((cos_val - 1.0).abs() < 1e-6);

    drop(ws1);
    drop(ws2);
    let _ = std::fs::remove_dir_all(&dir);
}
