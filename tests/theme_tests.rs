use aether::codegen::{mobile::emit_mobile, web::emit_web};
use aether::{analyze, fmt::format_source};

#[test]
fn theme_defaults_are_order_independent_and_explicit_values_win() {
    let src = r##"
theme Night {
  primary: "#FFEEAA", background: "#030601", muted: "#EEF2EE"
  font: "Open Sans"; spacing: 0; radius: 0
}
theme Day { on_primary: "#112233" primary: "#FFEEAA" }
theme Base {}
fn theme() -> String { "Night" }
view Home() uses [ui] { render { Page(theme: "Night") { Text(theme()) } } }
route "/" -> Home
"##;
    let output = analyze("app.oki", src);
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    let themes = &output.program.themes;
    assert_eq!(themes[0].on_primary, "#000000");
    assert_eq!(themes[0].text, "#F7F7FC");
    assert_eq!(themes[0].muted, "#EEF2EE");
    assert_eq!(themes[1].on_primary, "#112233");
    assert_eq!(themes[2].on_primary, "#FFFFFF");
    assert_eq!(themes[2].font, "system");
    let web = emit_web(&output.program);
    assert!(web
        .html
        .contains(r##"name="theme-color" content="#030601""##));
    assert!(web
        .css
        .contains(r#"--font: "Open Sans", system-ui, sans-serif"#));
    assert!(web.css.contains("--spacing: 0px"));
    let mobile = emit_mobile(&output.program);
    assert!(mobile.contains(r#""font":"Open Sans""#));
    assert!(mobile.contains(r#""radius":0"#));
}

#[test]
fn mobile_theme_binding_does_not_shadow_user_functions_or_component_parameters() {
    let src = r#"
theme Day {}
fn theme() -> String { "Day" }
view Child(theme: String, styles: String) {
  render { Text("{theme} {styles}") }
}
view Root() uses [ui] {
  render { Page(theme: theme()) { Child(theme: theme(), styles: "ok") } }
}
route "/" -> Root
"#;
    let output = analyze("app.oki", src);
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    let mobile = emit_mobile(&output.program);
    assert!(mobile.contains("const __ae_palette: __ae_Theme = __ae_theme(theme())"));
    assert!(mobile.contains("const __ae_styles = __ae_palette.sheet"));
    assert!(mobile.contains("theme={theme()}"));
}

#[test]
fn invalid_theme_properties_and_conflicts_are_diagnosed() {
    for bad in [
        r##"primary: "#123""##,
        r##"background: "#GG0000""##,
        "text: false",
        r#"font: "bad;</style>""#,
        r#"font: " ""#,
        "spacing: 257",
        "radius: -1",
        "title_size: 161",
        "font_size: 7",
        "duration: 15",
        "duration: 120001",
        r#"motion: "zoomOut""#,
        "radius: 1 radius: 2",
        "padding: 10",
        "font:",
    ] {
        let output = analyze("app.oki", format!("theme Wrong {{ {bad} }}"));
        assert!(
            output.diagnostics.iter().any(|d| d.code == "E0052"),
            "{bad}: {:?}",
            output.diagnostics
        );
    }
    for src in ["theme dark {}", "theme A {} theme A {}"] {
        let output = analyze("app.oki", src);
        assert!(
            output.diagnostics.iter().any(|d| d.code == "E0052"),
            "{:?}",
            output.diagnostics
        );
    }
}

#[test]
fn theme_references_check_literal_branches_but_accept_state() {
    for (value, bad) in [
        (r#""Aurra""#, true),
        (r#"if true { "Aurora" } else { "Aurra" }"#, true),
        (r#"match true { true => "Aurra", false => "focus" }"#, true),
        ("name", false),
        (r#""Aurora""#, false),
    ] {
        let src = format!(
            r#"theme Aurora {{}}
view Demo() uses [ui] {{
  state name: String = "Aurora"
  render {{ Page(theme: {value}) {{ Text(name) }} }}
}}
route "/" -> Demo"#
        );
        let result = analyze("app.oki", src);
        assert_eq!(
            result.diagnostics.iter().any(|d| d.code == "E0053"),
            bad,
            "{value}: {:?}",
            result.diagnostics
        );
        assert_eq!(
            result.has_errors(),
            bad,
            "{value}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn formatted_aurora_preserves_motion_defaults_and_explicit_overrides() {
    let source = format_source(include_str!("../examples/aurora.smoke"));
    assert_eq!(source, format_source(&source));
    let result = analyze("aurora.oki", source);
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    assert_eq!(result.program.themes[1].duration, Some(840));
    let mobile = emit_mobile(&result.program);
    assert!(mobile.contains(r#""motion":{"effect":"spring","duration":840}"#));
    assert!(mobile.contains(r#"{...__ae_palette.motion} effect={"float"}"#));
}
