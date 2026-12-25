#![cfg(unix)]
//! Filters, `where` rules, bulk deletes and optional values must give the same
//! answers on the JavaScript server and in a C11 binary.

#[path = "support/servers.rs"]
mod servers;

use servers::Server;

const PROGRAM: &str = "tests/fixtures/c11_records.smoke";

fn add(server: &Server, body: &str) -> (u16, String) {
    server.post("/deals", body)
}

fn rules(server: &Server) {
    let rejected = |(status, answer): (u16, String), field: &str| {
        assert_eq!(status, 400, "{answer}");
        assert!(answer.contains(field), "{answer}");
    };
    // The constructor, `with`, `patch` and a record inside a request body.
    rejected(
        add(server, r#"{"id":"bad","name":"bad","amount":-1}"#),
        "Deal.amount",
    );
    rejected(add(server, r#"{"id":"bad","name":""}"#), "Deal.name");
    for how in ["with", "patch"] {
        rejected(
            server.post(
                "/amount",
                &format!(r#"{{"id":"d1","amount":-7,"how":"{how}"}}"#),
            ),
            "Deal.amount",
        );
        let saved = server.post(
            "/amount",
            &format!(r#"{{"id":"d1","amount":2,"how":"{how}"}}"#),
        );
        assert_eq!(saved, (200, "2".into()), "{how}");
    }
    let import = |amount: i32| {
        let deal =
            format!(r#"{{"id":"1","name":"x","amount":{amount},"created_at":1,"updated_at":1}}"#);
        server.post("/import", &format!(r#"{{"deals":[{deal}]}}"#))
    };
    assert_eq!(import(1), (200, "1".into()));
    assert_eq!(import(-1).0, 400);
    assert_eq!(
        server
            .post("/amount", r#"{"id":"no","amount":1,"how":"patch"}"#)
            .0,
        404
    );
}

fn filters(server: &Server) {
    // Lists built at run time, one of them empty.
    assert_eq!(server.get("/companies-with-deals"), r#"["Acme","Birch"]"#);
    assert_eq!(server.get("/count"), r#""2 1 2 0""#);
    assert_eq!(server.get("/count?only=Won"), r#""1 1 2 0""#);
}

fn lists(server: &Server) {
    assert_eq!(
        server.get("/lists?n=2"),
        r#""11 6 7 | 2 -1 0 -1 | true true false | 312b-a | New Won Lost""#
    );
}

fn numbers(server: &Server) {
    for number in [
        "0",
        "-2",
        "0.1",
        "12345.67",
        "1234567.891",
        "0.000001",
        "1.5e-7",
        "1e+21",
        "1000000000000",
        "0.30000000000000004",
        "9007199254740991",
    ] {
        assert_eq!(
            server.get(&format!("/number?value={}", number.replace('+', "%2B"))),
            format!(r#"{{"value":{number},"text":"{number}"}}"#)
        );
    }
}

fn optional_values_for_a_view(server: &Server) {
    // A view tells `Some` from `None`; an HTTP client gets the value or null.
    let args =
        |id: &str, code: &str| format!(r#"{{"args":["{id}","{id}",{code},null,null,1,null]}}"#);
    let (status, answer) = server.post("/_aether/rpc/Deals/add", &args("r1", r#""a\"b""#));
    assert_eq!(status, 200, "{answer}");
    assert!(
        answer.contains(r#""code":{"_tag":"Some","value":"a\"b"}"#),
        "{answer}"
    );
    assert!(answer.contains(r#""units":{"_tag":"None"}"#), "{answer}");
    let (_, answer) = add(server, r#"{"id":"r2","name":"r2"}"#);
    assert_eq!(answer, r#"{"name":"r2","code":null,"units":null}"#);
}

fn bulk_deletes(server: &Server) {
    // DELETE carries its values in the address. The amount of d1 is now 2.
    let delete = |path: &str| server.call("DELETE", path, "", "");
    assert_eq!(delete("/deals?name=one&below=1.5"), (200, "0".into()));
    assert_eq!(delete("/deals?name=one"), (200, "1".into()));
    assert_eq!(delete("/deals?name=one"), (200, "0".into()));
    assert_eq!(delete("/deals").0, 400);

    for (id, topic) in [("m1", "a"), ("m2", "a"), ("m3", "b")] {
        let body = format!(r#"{{"id":"{id}","topic":"{topic}"}}"#);
        assert_eq!(server.post("/memos", &body).0, 200);
    }
    assert_eq!(delete("/memos?topic=a"), (200, r#""2 1""#.into()));
    // A soft-deleted row is already gone.
    assert_eq!(delete("/memos?topic=a"), (200, r#""0 1""#.into()));
}

fn check_all(server: &Server) {
    for (id, name) in [("c1", "Birch"), ("c2", "Acme"), ("c3", "Cedar")] {
        let body = format!(r#"{{"id":"{id}","name":"{name}"}}"#);
        assert_eq!(server.post("/companies", &body).0, 200);
    }
    let first = r#"{"id":"d1","name":"one","company":"c1","stage":"Won","units":4,"amount":5}"#;
    let (status, answer) = add(server, first);
    assert_eq!(
        (status, answer.as_str()),
        (200, r#"{"name":"one","code":null,"units":4}"#)
    );
    let second = r#"{"id":"d2","name":"two","code":"it's","company":"c2","stage":"New","units":5,"amount":1}"#;
    assert_eq!(add(server, second).0, 200);

    filters(server);
    lists(server);
    numbers(server);
    rules(server);
    optional_values_for_a_view(server);
    bulk_deletes(server);
}

#[test]
fn records_work_in_a_c11_binary() {
    check_all(&Server::native("records_c11", PROGRAM));
}

#[test]
fn records_work_on_the_javascript_server() {
    check_all(&Server::javascript("records_js", PROGRAM));
}
