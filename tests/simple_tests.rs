use aether::{
    analyze,
    ast::Item,
    brand::Brand,
    fmt::format_source,
    scaffold::{localized_example, ProjectTemplate},
};

const TASKS: &str = include_str!("../examples/tareas.smoke");

#[test]
fn spanish_starter_compiles_the_original_example_and_keeps_its_source() {
    let plan = localized_example(ProjectTemplate::Simple, Brand::Orkalio, true).to_pretty();
    assert!(plan.contains(&aether::json::Json::s(TASKS).to_pretty()));
    assert_eq!(format_source(TASKS), TASKS);
    let output = analyze("tasks.oki", TASKS);
    assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
    assert!(output
        .program
        .items
        .iter()
        .any(|i| matches!(i, Item::Model(m) if m.has_db_id() && m.fields.len()==3)));
    assert!(output
        .program
        .items
        .iter()
        .any(|i| matches!(i, Item::Service(s) if s.name=="TaskApi" && s.methods.len()==6)));
    assert!(output
        .program
        .items
        .iter()
        .any(|i| matches!(i, Item::Test(_))));
}

#[test]
fn compact_pages_accept_a_literal_css_class() {
    let source = TASKS.replace("page Home {", r#"page Home(class: "tasks paper") {"#);
    let out = analyze("tasks.oki", &source);
    assert!(!out.has_errors(), "{:?}", out.diagnostics);
    assert!(aether::codegen::web::emit_web(&out.program)
        .js
        .contains("tasks paper"));
    assert!(!aether::codegen::mobile::emit_mobile(&out.program).contains("tasks paper"));
    assert_eq!(format_source(&source), source);
    assert!(analyze("tasks.oki", source.replace(r#""tasks paper""#, "42")).has_errors());
}

#[test]
fn contextual_keywords_do_not_change_ordinary_models_or_functions() {
    let output = analyze(
        "plain.oki",
        "model Person { title: String } fn page(api: String) -> String { api }",
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert!(matches!(&output.program.items[0], Item::Model(m) if !m.has_db_id()));
}

#[test]
fn supports_other_models_read_only_pages_and_reordered_declarations() {
    let output = analyze(
        "posts.oki",
        r#"
        page Feed { title "Updates" for post in Post.all { text post.body } }
        api Post { crud }
        model Post { id: String body: String votes: Int }
        api Category { crud }
        model Category { name: String enabled: Bool = true }
    "#,
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert!(output
        .program
        .items
        .iter()
        .any(|i| matches!(i, Item::Service(s) if s.name=="PostApi" && s.methods.len()==5)));
}

#[test]
fn malformed_or_ambiguous_shorthand_fails_at_the_original_tokens() {
    for (before, after, expected) in [
        ("crud", "curd", "crud"),
        ("checkbox task.done", "checkbox task.title", "Bool"),
        ("text task.title", "text task.missing", "String"),
        ("Task.create", "Other.create", "Task.create"),
        ("task.done", "row.done", "task"),
        ("Bool = false", "Bool", "defaults"),
        ("model Task {", "model Task { id: Int", "id: String"),
        ("api Task", "api Missing", "same file"),
        ("title: String", "title: List<String>", "complex fields"),
        ("api Task", "api Task { crud } api Task", "Duplicate api"),
        ("api Task {\n  crud\n}", "", "Add api Task"),
        (
            "title: String",
            "title: String _created: String",
            "shadowing",
        ),
    ] {
        let source = TASKS.replace(before, after);
        let output = analyze("error.oki", &source);
        assert!(output.has_errors(), "{source}");
        assert!(
            output
                .diagnostics
                .iter()
                .any(|d| d.message.contains(expected)),
            "{source} {:?}",
            output.diagnostics
        );
        for d in &output.diagnostics {
            assert!(d.span.end <= source.len(), "{d:?}");
        }
    }
}

#[test]
fn labels_cannot_become_interpolation_or_extra_declarations() {
    let title = TASKS.replace("Mis tareas", r#"\" {missing()} ✓\" } service Injected {"#);
    let output = analyze("labels.oki", title);
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(
        output
            .program
            .items
            .iter()
            .filter(|i| matches!(i, Item::Service(_)))
            .count(),
        1
    );
}

#[test]
fn rejects_an_ambiguous_root_and_incompatible_event_handlers() {
    let routes = analyze("routes.oki", format!("{TASKS}\nroute \"/\" -> Home"));
    assert!(routes
        .diagnostics
        .iter()
        .any(|d| d.message.contains("Duplicate route")));
    let wrong = analyze(
        "gesture.oki",
        r#"
        view Demo() uses [ui] {
            render { Page(title: "Demo") { Button(label: "Try", on_long_press: 7) } }
        }
    "#,
    );
    assert!(wrong.has_errors());
}

#[test]
fn imported_compact_routes_keep_file_provenance_and_package_permissions() {
    use std::fs;
    let root = std::env::temp_dir().join(format!("orkalio-compact-{}", std::process::id()));
    let pkg = root.join("lib");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        root.join("orkalio.json"),
        r#"{"name":"demo","dependencies":{"shared":{"path":"./lib","permissions":[]}}}"#,
    )
    .unwrap();
    fs::write(
        pkg.join("orkalio.json"),
        r#"{"name":"shared","entry":"lib.oki","permissions":[]}"#,
    )
    .unwrap();
    fs::write(
        pkg.join("lib.oki"),
        "model Note { body: String }\napi Note { crud }\n",
    )
    .unwrap();
    let file = root.join("app.oki");
    fs::write(&file, "import \"shared\"\n").unwrap();
    let output = aether::analyze_file(&file).unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(
        output
            .diagnostics
            .iter()
            .any(|d| d.code == "E0309" && d.span.start > output.file.source.len()),
        "{:?}",
        output.diagnostics
    );
}
