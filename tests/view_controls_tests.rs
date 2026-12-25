//! Properties of controls and links, and what views share with the document.

use aether::analyze;
use aether::codegen::mobile::emit_mobile;
use aether::codegen::web::emit_web;

const FORM: &str = r#"
view Form() uses [ui] {
  state plan: String = "a"
  state email: String = ""
  state seen: String = ""
  render {
    Link("Plans", to: "/", current: plan == "a")
    Select(value: bind plan, options: ["a", "b"], labels: ["Basic", "Full"], label: "Plan")
    Input(value: bind email, kind: "email", autocomplete: "username", on_change: (text) => { seen = text })
  }
}
route "/" -> Form
"#;

#[test]
fn controls_say_what_they_hold_on_web_and_mobile() {
    let result = analyze("app.smoke", FORM);
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    let web = emit_web(&result.program).js;
    assert!(web.contains(r#""aria-current": (__ae_eq(state.plan, "a")) ? "page" : null"#));
    assert!(web.contains(r#"(["Basic", "Full"])[__at] ?? opt"#));
    assert!(web.contains(r#"autocomplete: "username""#));
    // The state changes first, so the handler can read it.
    let set = web
        .find("state.email = e.target.value;")
        .expect("bound input");
    assert!(web[set..].find("((text) =>").is_some_and(|at| at < 80));

    let mobile = emit_mobile(&result.program);
    assert!(mobile.contains(r#"labels={["Basic", "Full"]}"#));
    assert!(mobile.contains(r#"autoComplete={("username") as any}"#));
    assert!(mobile.contains("accessibilityState={{ selected: Boolean("));
}

#[test]
fn wrong_values_are_reported() {
    for (right, wrong) in [
        (r#"current: plan == "a""#, r#"current: "yes""#),
        (r#"labels: ["Basic", "Full"]"#, r#"labels: "Basic""#),
        (r#"autocomplete: "username""#, r#"autocomplete: "user""#),
        ("on_change: (text) => { seen = text }", "on_change: 3"),
    ] {
        let source = FORM.replace(right, wrong);
        assert_ne!(source, FORM, "{right}");
        assert!(analyze("app.smoke", source).has_errors(), "{wrong}");
    }
}

#[test]
fn the_language_of_a_layout_reaches_the_document() {
    let source = "view Frame() { render { Page(title: \"Panel\", lang: \"es\") { Slot() } } }\nview Home() { render { Frame() { Text(\"Hola\") } } }\nroute \"/\" -> Home\n";
    let result = analyze("app.smoke", source);
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    let html = emit_web(&result.program).html;
    assert!(html.contains("<html lang=\"es\""), "{}", &html[..200]);
}

#[test]
fn functions_that_use_the_screen_work_on_mobile() {
    let source = "fn go(place: String) uses [ui] { ui.navigate(place) }\nview Home() uses [ui] { render { Page(title: \"x\") { Button(label: \"a\", on_click: () => go(\"/\")) } } }\nroute \"/\" -> Home\n";
    let result = analyze("app.smoke", source);
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    let app = emit_mobile(&result.program);
    let (lent, used) = (app.find("let ui: any = null;"), app.find("function go("));
    assert!(lent.is_some() && lent < used);
    assert!(app.contains("  __ae_lendUi(ui);\n"));

    let plain = analyze(
        "app.smoke",
        "view Home() uses [ui] { render { Text(\"a\") } }\nroute \"/\" -> Home\n",
    );
    assert!(!emit_mobile(&plain.program).contains("__ae_lendUi"));
}
