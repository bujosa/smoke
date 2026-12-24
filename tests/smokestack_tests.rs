//! Smokestack: the `app` block, the source it stands for, `smoke eject` and the
//! application it makes on both servers.

#[cfg(unix)]
#[path = "support/servers.rs"]
#[allow(dead_code)] // These tests send a session with every request, through `call`.
mod servers;

use aether::{analyze, analyze_file, CompileOutput};
use std::path::{Path, PathBuf};
use std::process::Command;

const MODELS: &str = r#"
enum Kind { Wood, HardMetal }
model Tag { id: String name: String }
model Item {
  id: String
  title: String
  size: Int = 0
  kind: Kind = Kind.Wood
  @ref(Tag) tag: Option<String> = None
  made: Int = now()
  @secret code: String = ""
  parts: List<String> = []
}
"#;

fn with_models(source: &str) -> (String, CompileOutput) {
    let source = format!("{MODELS}{source}");
    let result = analyze("app.smoke", &source);
    (source, result)
}

/// The Smoke source Smokestack wrote for a program without errors.
fn generated(result: &CompileOutput) -> &str {
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    let file = result
        .files
        .entries
        .iter()
        .find(|e| e.abs_path.is_none() && e.file.name.starts_with("smokestack:"));
    &file.expect("the generated file").file.source
}

#[test]
fn a_mistake_is_reported_once_where_it_was_written() {
    let plan = |fields: &str| format!("model Plan {{ {fields} }}\napp X {{ resource Plan }}");
    let cases: Vec<(String, &str, &str, &str)> = vec![
        // Source, code, underlined text, part of the message or hint.
        ("app X { }".into(), "E0054", "X", "at least one resource"),
        ("app { resource Item }".into(), "E0011", "{", "application name"),
        ("app X { resource Itm }".into(), "E0054", "Itm", "Did you mean 'Item'?"),
        ("app X { resource Item resource Item }".into(), "E0054", "Item", "already a resource"),
        ("app X { resource Item }\napp Y { resource Tag }".into(), "E0054", "Y", "one 'app' block"),
        (r#"app X { lang "fr" resource Item }"#.into(), "E0054", r#""fr""#, "no texts"),
        (r#"app X { accent "teal" resource Item }"#.into(), "E0054", r#""teal""#, "not a color"),
        (r#"app X { title "A" title "B" resource Item }"#.into(), "E0050", "title", "at most once"),
        (r#"app X { theme "A" resource Item }"#.into(), "E0050", "theme", "Use title, lang"),
        ("app X { resource Item { colums title } }".into(), "E0050", "colums", "named_by"),
        ("app X { resource Item { columns titel } }".into(), "E0054", "titel", "Did you mean 'title'?"),
        ("app X { resource Item { columns size, size } }".into(), "E0054", "size", "appears twice"),
        ("app X { resource Item { columns code } }".into(), "E0054", "code", "that a form can edit"),
        ("app X { resource Item { named_by size } }".into(), "E0054", "size", "cannot name a record"),
        (r#"app X { resource Item { label nope "x" } }"#.into(), "E0054", "nope", "title, size, kind, tag"),
        (r#"app X { resource Item { write "all" } }"#.into(), "E0054", r#""all""#, "write access"),
        (r#"app X { resource Item { title "Team" } }"#.into(), "E0054", r#""Team""#, "'/team'"),
        (r#"app X { resource Item { title "Tags" } resource Tag }"#.into(), "E0054", "Tag", "share the address"),
        (r#"app X { link "Home" -> "home" resource Item }"#.into(), "E0054", r#""home""#, "not a path"),
        (plan("id: String name: String steps: List<String>"), "E0054", "steps", "type List<String>"),
        (plan("id: String name: String @secret key: String"), "E0054", "key", "@secret"),
        (plan("id: String name: String page: Int"), "E0054", "page", "Rename the field"),
        (plan("id: String size: Int"), "E0054", "Plan", "names a record"),
        (plan("name: String"), "E0054", "Plan", "cannot be stored"),
        ("fn stack_member() -> Int { 1 }\napp X { resource Item }".into(), "E0054", "stack_member", "already declares"),
        // A view that uses the frame of a broken app is not a second mistake.
        (
            "app X { resource Itm }\nview V() uses [ui] { render { StackShell(section: \"\", title: \"a\") { Text(\"b\") } } }".into(),
            "E0054",
            "Itm",
            "no model",
        ),
    ];
    for (source, code, underlined, text) in cases {
        let (whole, result) = with_models(&source);
        let [found] = result.diagnostics.as_slice() else {
            panic!("{source}: {:?}", result.diagnostics);
        };
        let said = format!(
            "{} {}",
            found.message,
            found.hint.clone().unwrap_or_default()
        );
        assert_eq!(found.code, code, "{source}: {said}");
        assert_eq!(
            &whole[found.span.start..found.span.end],
            underlined,
            "{source}"
        );
        assert!(said.contains(text), "{source}: {said}");
    }
}

#[test]
fn app_is_an_ordinary_name_everywhere_else() {
    let source = "fn app(resource: Int) -> Int { resource }\nlet result = app(2)\nprint(result)\n";
    let result = analyze("app.smoke", source);
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn the_form_leaves_alone_what_the_program_fills_in() {
    let (_, result) = with_models(
        r#"app X { resource Item { label HardMetal "Steel" label size "Height" } resource Tag { write "admin" } }"#,
    );
    let source = generated(&result);
    for field in ["title", "size", "kind", "tag"] {
        assert!(source.contains(&format!("state field_{field}:")), "{field}");
    }
    for field in ["made", "code", "parts"] {
        assert!(!source.contains(&format!("field_{field}")), "{field}");
    }
    for text in ["Steel", "Height", "Wood"] {
        assert!(source.contains(text), "{text}");
    }
    // Everybody edits items; only an administrator changes tags.
    let writer = |service: &str| {
        let at = source.find(&format!("service {service} ")).expect(service);
        let create = &source[at..][source[at..].find("fn create(").unwrap()..];
        create.lines().nth(1).unwrap().trim().to_string()
    };
    assert_eq!(writer("ItemApi"), "let _ = stack_member()?");
    assert_eq!(writer("TagApi"), "let _ = stack_admin()?");
}

#[test]
fn a_route_of_the_project_replaces_the_page_of_smokestack() {
    let page = "view Mine(which: String) uses [ui, net, storage.local] {\n  render { StackShell(section: \"/items\", title: \"Mine\") { Text(which) } }\n}\nroute \"/items/:which\" -> Mine\napp X { resource Item }";
    let (_, result) = with_models(page);
    let source = generated(&result);
    assert!(
        !source.contains("route \"/items/:id\""),
        "two routes for one address"
    );
    assert!(source.contains("route \"/items\" -> ItemList"));
    assert!(source.contains("route \"/items/new\" -> ItemNew"));
}

#[test]
fn the_language_of_the_app_reaches_the_document() {
    let (_, result) = with_models(r#"app X { lang "es" resource Item }"#);
    assert!(generated(&result).contains("Vuelve a entrar para continuar"));
    let html = aether::codegen::web::emit_web(&result.program).html;
    assert!(html.contains("<html lang=\"es\""), "{}", &html[..200]);
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("smoke_smokestack_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn smoke(dir: &Path, args: &[&str]) -> (bool, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_smoke"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run smoke");
    let text = [done.stdout, done.stderr].concat();
    (done.status.success(), String::from_utf8_lossy(&text).into())
}

#[test]
fn eject_gives_the_source_back_without_changing_the_app() {
    let dir = temp_dir("eject");
    let app = "import { Item, Tag } from \"./models.smoke\"\n\napp Shop {\n  title \"Shop\"\n  accent \"#0F766E\"\n  resource Item\n  resource Tag\n}\n\ntest \"mine\" { assert ItemApi.list().is_err() }\n";
    std::fs::write(dir.join("app.smoke"), app).unwrap();
    std::fs::write(dir.join("models.smoke"), MODELS).unwrap();
    let before = analyze_file(dir.join("app.smoke")).unwrap();
    assert!(!before.has_errors(), "{:?}", before.diagnostics);

    let (ok, printed) = smoke(&dir, &["eject", "app.smoke"]);
    assert!(ok, "{printed}");
    assert!(printed.contains("service ItemApi"));
    assert_eq!(std::fs::read_to_string(dir.join("app.smoke")).unwrap(), app);

    // A stylesheet with other rules is never overwritten.
    std::fs::write(dir.join("smokestack.css"), "body { color: red }").unwrap();
    let (ok, message) = smoke(&dir, &["eject", "app.smoke", "--write"]);
    assert!(!ok && message.contains("already exists"), "{message}");
    assert_eq!(std::fs::read_to_string(dir.join("app.smoke")).unwrap(), app);
    std::fs::remove_file(dir.join("smokestack.css")).unwrap();

    let (ok, message) = smoke(&dir, &["eject", "app.smoke", "--write"]);
    assert!(ok, "{message}");
    let written = std::fs::read_to_string(dir.join("app.smoke")).unwrap();
    assert!(!written.contains("app Shop"));
    assert!(written.contains("test \"mine\""));
    assert_eq!(
        aether::fmt::format_source(&written),
        written,
        "already formatted"
    );

    // The page, its styles and its tests are the same.
    let after = analyze_file(dir.join("app.smoke")).unwrap();
    let css = |r: &CompileOutput| aether::codegen::web::emit_web(&r.program).css;
    assert_eq!(css(&before), css(&after));
    let (ok, tests) = smoke(&dir, &["test", "app.smoke"]);
    assert!(ok && tests.contains("2 passed"), "{tests}");

    let (ok, message) = smoke(&dir, &["eject", "app.smoke"]);
    assert!(!ok && message.contains("no 'app' block"), "{message}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_editor_never_points_at_the_generated_file() {
    use aether::json_parse::parse_json;
    let dir = temp_dir("editor").canonicalize().unwrap();
    let source = "model Tag {\n  id: String\n  name: String\n}\n\napp Shop { resource Tag }\n\nfn who() -> Result<String, String> uses [auth.user, db.read] {\n  let me = stack_member()?\n  ok(me.name)\n}\n";
    std::fs::write(dir.join("app.smoke"), source).unwrap();
    let uri = aether::lsp::path_to_uri(&dir.join("app.smoke"));
    let mut server = aether::lsp::LspServer::new();
    let mut ask = |method: &str, line: usize, word: &str| {
        let column = source.lines().nth(line).unwrap().find(word).unwrap() + 1;
        let request = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":{line},"character":{column}}},"newName":"other"}}}}"#
        );
        server
            .handle_message(&parse_json(&request).unwrap())
            .0
            .join("\n")
    };
    // The name of the app stands for everything written from it.
    let found = ask("definition", 8, "stack_member");
    assert!(found.contains(r#""line":5,"character":4"#), "{found}");
    assert!(ask("hover", 8, "stack_member").contains("StackAccount"));
    assert!(ask("rename", 8, "stack_member").contains(r#""result":null"#));
    let renamed = ask("rename", 0, "Tag");
    assert!(!renamed.contains("smokestack:"), "{renamed}");
    assert_eq!(renamed.matches(r#""newText""#).count(), 2, "{renamed}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
mod http {
    use super::servers::Server;

    const PROGRAM: &str = "examples/taller.smoke";

    /// The text of a field in a flat JSON answer.
    fn text(json: &str, field: &str) -> String {
        let start = json
            .find(&format!("\"{field}\":\""))
            .unwrap_or_else(|| panic!("{field}: {json}"));
        json[start + field.len() + 4..]
            .split('"')
            .next()
            .unwrap()
            .to_string()
    }

    fn check(server: &Server) {
        let ask = |method: &str, path: &str, token: &str, body: &str, status: u16| {
            let (got, answer) = server.call(method, path, token, body);
            assert_eq!(got, status, "{method} {path}: {answer}");
            answer
        };
        // Nobody reads anything before signing in.
        for path in [
            "/api/clientes",
            "/api/clientes/x",
            "/api/stack/people",
            "/api/resumen",
        ] {
            ask("GET", path, "", "", 401);
            ask("GET", path, "made-up", "", 401);
        }
        ask("POST", "/api/clientes", "", r#"{"nombre":"Rosa"}"#, 401);

        // The first account is the administrator, and there is only one first account.
        assert_eq!(ask("GET", "/api/stack/setup", "", "", 200), "true");
        let owner = r#"{"name":"Ana","email":"Ana@taller.example","password":"una-clave-larga"}"#;
        let ana = text(&ask("POST", "/api/stack/setup", "", owner, 200), "token");
        ask("POST", "/api/stack/setup", "", owner, 403);
        let people = ask("GET", "/api/stack/people", &ana, "", 200);
        assert!(
            !people.contains("password") && !people.contains("scrypt"),
            "{people}"
        );
        let person = |role: &str| {
            format!(
                r#"{{"name":"Leo","email":"leo@taller.example","role":"{role}","password":"otra-clave-larga"}}"#
            )
        };
        ask("POST", "/api/stack/people", &ana, &person("root"), 400);
        let leo_id = text(
            &ask("POST", "/api/stack/people", &ana, &person("member"), 200),
            "id",
        );
        ask("POST", "/api/stack/people", &ana, &person("member"), 409);
        ask(
            "POST",
            "/api/stack/session",
            "",
            r#"{"email":"leo@taller.example","password":"no-es-esta"}"#,
            400,
        );
        let leo = text(
            &ask(
                "POST",
                "/api/stack/session",
                "",
                r#"{"email":"leo@taller.example","password":"otra-clave-larga"}"#,
                200,
            ),
            "token",
        );

        // A member works with orders and clients, and only reads the price list.
        let rosa = text(
            &ask(
                "POST",
                "/api/clientes",
                &leo,
                r#"{"nombre":"Rosa","correo":"r@x.example"}"#,
                200,
            ),
            "id",
        );
        ask(
            "POST",
            "/api/clientes",
            &leo,
            r#"{"nombre":"Otra","correo":"r@x.example"}"#,
            409,
        );
        ask("POST", "/api/clientes", &leo, r#"{"nombre":"  "}"#, 400);
        ask(
            "POST",
            "/api/repuestos",
            &leo,
            r#"{"nombre":"Filtro","precio":12}"#,
            403,
        );
        ask(
            "POST",
            "/api/repuestos",
            &ana,
            r#"{"nombre":"Filtro","precio":-1}"#,
            400,
        );
        ask(
            "POST",
            "/api/repuestos",
            &ana,
            r#"{"nombre":"Filtro","precio":12}"#,
            200,
        );
        assert!(ask("GET", "/api/repuestos", &leo, "", 200).contains("Filtro"));
        ask("GET", "/api/stack/people", &leo, "", 403);

        // A link has to exist, and keeps its record from being deleted.
        ask(
            "POST",
            "/api/ordenes-de-trabajo",
            &leo,
            r#"{"titulo":"Frenos","cliente":"nadie"}"#,
            400,
        );
        let order = format!(
            r#"{{"titulo":"Frenos","cliente":"{rosa}","responsable":"{leo_id}","estado":"EnCurso","horas":1.5,"fecha_entrega":"","notas":""}}"#
        );
        let id = text(
            &ask("POST", "/api/ordenes-de-trabajo", &leo, &order, 200),
            "id",
        );
        let list = ask(
            "GET",
            "/api/ordenes-de-trabajo?estado=EnCurso&q=fre",
            &leo,
            "",
            200,
        );
        assert!(
            list.contains("\"total\":1") && list.contains("Rosa") && list.contains("Leo"),
            "{list}"
        );
        assert!(
            ask("GET", "/api/ordenes-de-trabajo?estado=Listo", &leo, "", 200)
                .contains("\"total\":0")
        );
        ask("DELETE", &format!("/api/clientes/{rosa}"), &leo, "", 409);
        ask(
            "PUT",
            &format!("/api/ordenes-de-trabajo/{id}"),
            &leo,
            &order.replace("Frenos", "Luces"),
            200,
        );
        ask("PUT", "/api/ordenes-de-trabajo/nada", &leo, &order, 404);

        // Removing a person ends their sessions and frees their orders.
        ask(
            "DELETE",
            &format!("/api/stack/people/{leo_id}"),
            &ana,
            "",
            200,
        );
        ask("GET", "/api/clientes", &leo, "", 401);
        let order = ask(
            "GET",
            &format!("/api/ordenes-de-trabajo/{id}"),
            &ana,
            "",
            200,
        );
        assert!(
            order.contains("Luces") && order.contains("\"responsable\":null"),
            "{order}"
        );
        let (status, _) = server.call("DELETE", "/api/stack/people/owner", &ana, "");
        assert!(
            (400..500).contains(&status),
            "the last administrator stays: {status}"
        );

        ask(
            "DELETE",
            &format!("/api/ordenes-de-trabajo/{id}"),
            &ana,
            "",
            200,
        );
        ask("DELETE", &format!("/api/clientes/{rosa}"), &ana, "", 200);
        ask("DELETE", "/api/stack/session", &ana, "", 200);
        ask("GET", "/api/clientes", &ana, "", 401);
    }

    #[test]
    fn the_app_works_in_a_c11_binary() {
        check(&Server::native("stack_c11", PROGRAM));
    }

    #[test]
    fn the_app_works_on_the_javascript_server() {
        check(&Server::javascript("smokestack_js", PROGRAM));
    }
}
