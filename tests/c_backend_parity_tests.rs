#![cfg(unix)]

use aether::codegen::c_backend::{build_c, emit_c};
use aether::{analyze, analyze_file};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const APP: &str = r#"
enum Stage { Draft, Live }
enum Event { Added, Removed(String) }
model Audit { id: String, action: Event }
model Film {
  id: String
  title: String
  stage: Stage = Stage.Draft
  rank: Int
}
@before "/api/*"
fn begin() {
  http.set_ctx("region", http.header("x-region").unwrap_or("public"))
  for i in 0..20 {
    http.set_ctx("slot-{i}", "{i}")
    http.set_response_header("X-Slot-{i}", "{i}")
  }
}
@middleware
fn check() -> Result<Bool, String> {
  let actor = http.header("x-actor").ok_or("401: Missing actor")?
  http.set_ctx("actor", actor)
  http.set_cookie("actor", actor)
  ok(true)
}
@after "/api/*"
fn finish(status: Int) {
  http.set_response_header("X-Status", "{status}")
  http.set_response_header("X-Region", http.ctx("region").unwrap_or("none"))
}
@on_error
fn failure(status: Int, msg: String) -> String { "{status}/{msg}" }

fn title_of(item: Option<Film>) -> Option<String> {
  let found = item?
  some(found.title)
}

service Library {
  @use(check)
  @post "/api/seed"
  fn seed() -> Int uses [db.write, db.read] {
    let films = [
      Film(id: "a", title: " A A ", rank: 2),
      Film(id: "b", title: "B", rank: 3),
      Film(id: "c", title: "C", rank: 1)
    ]
    for f in films {
      db.upsert("Film", f.with(title: f.title.trim().replace(" ", "-")))
    }
    db.count("Film", stage: Stage.Draft)
  }

  @post "/api/add"
  fn add(id: String, stage: Stage) -> Film uses [db.write] {
    db.insert("Film", Film(id: id, title: "Added", rank: 5, stage: stage))
  }

  @get "/api/list"
  fn list(skip: Option<Int>, stage: Option<Stage>) -> List<Film> uses [db.read] {
    let page = db.where("Film", rank_gt: 0, order_by: "-rank", limit: 1, offset: skip.unwrap_or(0))
    match stage {
      some(s) => page.filter((f) => f.stage == s)
      none => page
    }
  }

  @get "/api/title/:id"
  fn title(id: String) -> Option<String> uses [db.read] {
    title_of(db.find("Film", id))
  }

  @patch "/api/edit/:id"
  fn edit(id: String, stage: Stage) -> Result<String, String> uses [db.read, db.write] {
    let original = db.find("Film", id).ok_or("404: Film missing")?
    let edited = original.with(rank: original.rank + 1)
    db.update("Film", id, edited)
    let saved = db.patch("Film", id, stage: stage).ok_or("404: Patch missing")?
    let label = match saved.stage {
      Stage.Draft => "unpublished"
      Stage.Live => saved.stage.to_string()
    }
    ok("{original.rank}/{saved.rank}/{label}")
  }

  @get "/api/exists/:id"
  fn exists(id: String) -> Bool uses [db.read] { db.exists("Film", id) }

  @get "/api/region"
  @cache 60
  fn region() -> String { http.ctx("region").unwrap_or("missing") }

  @get "/api/context"
  fn context() -> String {
    let slot = http.ctx("slot-19").unwrap_or("missing")
    let user = http.ctx("actor").unwrap_or("anon")
    "{slot}/{user}"
  }

  @post "/api/events"
  fn events(action: Event) -> Result<Event, String> uses [db.read, db.write] {
    db.upsert("Audit", Audit(id: "last", action: action))
    let last = db.find("Audit", "last").ok_or("missing")?
    match last.action {
      Event.Added => ok(Event.Added)
      Event.Removed(reason) => ok(Event.Removed(reason.to_upper()))
    }
  }

  @get "/api/stages"
  fn stages() -> List<Stage> { Stage.values() }

  @get "/api/names"
  fn names() -> List<String> uses [db.read] {
    let mut titles: List<String> = []
    for f in db.all("Film") {
      if f.stage == Stage.Live { continue }
      titles.push(f.title)
    }
    titles
  }
}
"#;

fn program() -> aether::ast::Program {
    let result = analyze("native.oki", APP);
    assert!(!result.has_errors(), "{:#?}", result.diagnostics);
    result.program
}

#[test]
fn postgres_queries_use_the_pool_and_bound_pagination() {
    let c = emit_c(&program()).unwrap();
    for needle in [
        "ORKALIO_PG_POOL",
        "AE_PG_POOL_SIZE 8",
        "ae_pg_checkout(",
        "ae_pg_checkin(",
        "ae_pg_query(sql, n, values, write)",
        "LIMIT $2 OFFSET $3",
        "RETURNING",
    ] {
        assert!(c.contains(needle), "missing {needle}");
    }
    assert!(!c.contains("ae_pg_conn"));
    assert!(!c.contains("ae_db_mu"));
}

struct Server {
    child: Child,
    dir: PathBuf,
    address: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Server {
    fn start(program: &aether::ast::Program, name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("orkalio-c-parity-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        build_c(program, &dir).unwrap();
        let child = Command::new(dir.join("c/main"))
            .current_dir(&dir)
            .env_remove("ORKALIO_POSTGRES_URL")
            .env("AETHER_DB_MEMORY", "1")
            .env("PORT", "0")
            .env("ORKALIO_HOST", "127.0.0.1")
            .env("ORKALIO_WORKERS", "2")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Self {
            child,
            dir,
            address: String::new(),
        };
        let mut banner = String::new();
        BufReader::new(server.child.stdout.take().unwrap())
            .read_line(&mut banner)
            .unwrap();
        server.address = banner
            .split_once("http://")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned();
        server
    }

    fn exchange(&self, requests: &str) -> String {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(requests.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    fn request(&self, method: &str, path: &str, body: &str, status: u16) -> String {
        let response=self.exchange(&format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()));
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
        response.split_once("\r\n\r\n").unwrap().1.to_string()
    }
}

#[test]
fn native_hooks_enums_crud_and_try_work_on_live_http() {
    let server = Server::start(&program(), "crud");
    assert_eq!(
        server.request("POST", "/api/seed", "", 401),
        r#""401/Missing actor""#
    );
    assert_eq!(
        server.request("GET", "/api/stages", "", 200),
        r#"["Draft","Live"]"#
    );
    assert_eq!(
        server.request(
            "POST",
            "/api/events",
            r#"{"action":{"_tag":"Removed","value":"expired"}}"#,
            200
        ),
        r#"{"_tag":"Removed","value":"EXPIRED"}"#
    );
    assert_eq!(
        server.request("POST", "/api/events", r#"{"action":"Added"}"#, 200),
        r#""Added""#
    );
    let pipeline = server.exchange(concat!(
        "POST /api/seed HTTP/1.1\r\nHost: localhost\r\nX-Actor: tester\r\nX-Region: west\r\nContent-Length: 0\r\n\r\n",
        "GET /api/context HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    ));
    let (first, second) = pipeline.split_once("\r\n\r\n3HTTP/1.1").unwrap();
    assert!(first.contains("Set-Cookie: actor=tester;"));
    assert!(first.contains("X-Region: west"));
    assert!(second.contains("X-Status: 200"));
    assert!(second.contains("X-Region: public"));
    assert!(second.contains("X-Slot-19: 19"));
    assert!(!second.contains("Set-Cookie:"));
    assert!(second.ends_with(r#""19/anon""#));
    let west = server.exchange("GET /api/region HTTP/1.1\r\nHost: localhost\r\nX-Region: west\r\nConnection: close\r\n\r\n");
    assert!(west.ends_with(r#""west""#));
    assert_eq!(server.request("GET", "/api/region", "", 200), r#""public""#);
    assert_eq!(
        server.request(
            "POST",
            "/_orkalio/rpc/Library/title",
            r#"{"args":["absent"]}"#,
            200
        ),
        r#"{"result":{"_tag":"None"}}"#
    );
    assert_eq!(
        server.request("GET", "/api/list?skip=1&stage=Draft", "", 200),
        r#"[{"id":"a","title":"A-A","stage":"Draft","rank":2}]"#
    );
    server.request("GET", "/api/list?stage=Unknown", "", 400);
    assert_eq!(server.request("GET", "/api/exists/a", "", 200), "true");
    assert_eq!(server.request("GET", "/api/title/a", "", 200), r#""A-A""#);
    server.request("GET", "/api/title/missing", "", 404);
    let patch = r#"{"stage":"Live"}"#;
    assert_eq!(
        server.request("PATCH", "/api/edit/missing", patch, 404),
        r#""404/Film missing""#
    );
    assert_eq!(
        server.request("PATCH", "/api/edit/a", patch, 200),
        r#""2/3/Live""#
    );
    assert_eq!(server.request("GET", "/api/names", "", 200), r#"["B","C"]"#);
    server.request("POST", "/api/add", r#"{"id":"a","stage":"Draft"}"#, 409);
    assert_eq!(server.request("GET", "/api/title/a", "", 200), r#""A-A""#);
    server.request("POST", "/api/add", r#"{"id":"d","stage":"Live"}"#, 200);
    assert_eq!(server.request("GET", "/api/exists/d", "", 200), "true");
}

#[test]
fn folder_imports_and_service_middleware_boot_as_one_native_app() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/modular/app.oki");
    let result = analyze_file(&source).unwrap();
    assert!(!result.has_errors(), "{:#?}", result.diagnostics);
    let server = Server::start(&result.program, "modules");
    assert!(server.request("GET", "/", "", 200).contains("<html"));
    assert_eq!(server.request("GET", "/api/notes", "", 200), "[]");
    server.request("GET", "/api/admin/stats", "", 401);
}

#[test]
fn native_c11_supports_on_live_views_and_streams_sse_events() {
    let src = r#"
model Note {
  id: Id
  body: String
}

service Notes {
  @get "/api/notes"
  fn list() -> List<Note> uses [db.read] {
    db.all("Note")
  }

  @post "/api/notes"
  fn add(body: String) -> Note uses [db.write] {
    db.insert("Note", Note(id: uid(), body: body))
  }
}

view Board uses [ui, net] {
  state notes: List<Note> = []

  on_mount {
    notes = Notes.list()
  }

  on_live [Note] {
    notes = Notes.list()
  }

  render {
    Page(title: "Live Native") {
      Heading("Live Native")
      for n in notes {
        Text(n.body)
      }
    }
  }
}

route "/" -> Board
"#;
    let res = analyze("live_native.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let server = Server::start(&res.program, "live_sse");

    // Open an SSE stream to /_aether/events?models=Note
    let mut sse = TcpStream::connect(&server.address).expect("connect sse");
    sse.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    sse.write_all(
        b"GET /_aether/events?models=Note HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n",
    )
    .unwrap();

    // Read initial SSE headers + `: connected`
    let mut buf = [0u8; 1024];
    let mut acc = String::new();
    while !acc.contains(": connected") {
        let n = sse.read(&mut buf).expect("read sse handshake");
        assert!(n > 0, "sse closed prematurely: {acc}");
        acc.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(acc.contains("HTTP/1.1 200 OK"), "{acc}");
    assert!(acc.contains("text/event-stream"), "{acc}");

    // Trigger a DB write on another connection -> C11 reactor must push `event: change`!
    server.request("POST", "/api/notes", r#"{"body":"hello sse"}"#, 200);

    while !acc.contains("event: change") {
        let n = sse.read(&mut buf).expect("read sse change event");
        assert!(n > 0, "sse closed before event: {acc}");
        acc.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(acc.contains("data: {\"gen\":"), "{acc}");
}
