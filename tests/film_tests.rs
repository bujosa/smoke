use aether::analyze;
use aether::codegen::{film, mobile, web};
use std::path::Path;

#[test]
fn multiline_canvas_props_do_not_add_an_extra_level_to_the_body() {
    let program = r#"view Test() {
  render {
    Canvas(width: 120,
      height: 100) {
      Circle(x: 20,
        y: 20, radius: 8)
    }
  }
}
"#;
    assert_eq!(aether::fmt::format_source(program), program);
}

#[test]
fn clock_is_scoped_to_canvas_layers_and_checked_before_generation() {
    for (body, code) in [
        ("Circle(x: 2,y: 3,radius: 4)", "E0131"),
        ("Canvas() { Text(\"no\") }", "E0131"),
        ("Canvas() { Circle(x: 2, y: 3) }", "E0131"),
        ("Canvas(fps: 61) { Particles() }", "E0137"),
        ("Canvas(width: 5000) { Particles() }", "E0137"),
        ("Canvas(duration: 0) { Particles() }", "E0137"),
        ("Canvas() { Particles(count: 1000000000) }", "E0137"),
        ("Canvas() { Particles(kind: \"haze\") }", "E0137"),
        ("Canvas() { Shader(kind: \"typo\") }", "E0137"),
        ("Canvas() { Line(x1: 1,y1: 4,x2: 4,y2: true) }", "E0111"),
        ("Canvas() { Circle(x: seconds,y: 10,radius: -3) }", "E0137"),
        ("Canvas() { if progress { Particles() } }", "E0113"),
        ("Canvas() { Shader(field: u * v, speed: 12) }", "E0137"),
        ("Canvas() { Shader(field: round(v)) }", "E0137"),
        ("Canvas() { Shader(field: true) }", "E0111"),
        ("Canvas() { Circle(x: u,y: 1,radius: 2) }", "E0105"),
        (
            "Canvas() { Particles() } Text(seconds.to_string())",
            "E0105",
        ),
        ("Canvas() { if true { Shader() { Particles() } } }", "E0131"),
        (
            "Canvas() { Rect(width: 3,height: 6, fill: \"blue\") }",
            "E0137",
        ),
    ] {
        let app = analyze("main.oki", format!("view Home() {{ render {{ {body} }} }}"));
        assert!(
            app.diagnostics.iter().any(|d| d.code == code),
            "{body}: {:?}",
            app.diagnostics
        );
    }
}

#[test]
fn canvas_shares_compiled_branches_and_has_no_optional_renderer_in_plain_apps() {
    let src = r#"
view App() {
  state n: Int = 4
  render {
    Canvas(width: 480, height: 270) {
      Shape(path: "M0 0H400V225Z")
      for i in 0..n {
        if frame_ms < 3000 {
          Circle(x: progress * i,y: seconds,radius: 9)
        } else {
          Line(x1: i,y1: 1,x2: i,y2: 40)
        }
      }
    }
  }
}"#;
    let app = analyze("demo.oki", src);
    assert!(!app.has_errors(), "{:?}", app.diagnostics);
    let js = web::emit_web(&app.program).js;
    let ts = mobile::emit_mobile(&app.program);
    assert!(ts.contains("backgroundColor: spec.background"));
    assert!(ts.contains(r#"backgroundColor: "transparent""#));
    for artifact in [&js, &ts] {
        assert!(artifact.contains("draw: (frame_ms, seconds, progress)"));
        assert!(!artifact.contains("function __ae_filmShader("));
        assert!(!artifact.contains("function __ae_filmParticles("));
    }
    assert!(mobile::emit_mobile_package_json(&app.program).contains("react-native-webview"));
    assert!(!mobile::emit_mobile_package_json(&app.program).contains("react-native-svg"));
    let other = analyze("hello.oki", r#"view Hello() {render { Text("Hello!") }}"#);
    assert!(!mobile::emit_mobile_package_json(&other.program).contains("react-native-webview"));
    assert!(!web::emit_web(&other.program)
        .js
        .contains("function __ae_filmPlayer("));
}

#[test]
fn pixel_formula_is_compiled_to_data_on_both_targets() {
    let app = analyze(
        "pixel.oki",
        "view Home() { render {Canvas() { Shader(field: u * 0.5 + v * progress) } } }",
    );
    assert!(!app.has_errors(), "{:?}", app.diagnostics);
    for output in [
        web::emit_web(&app.program).js,
        mobile::emit_mobile(&app.program),
    ] {
        assert!(output.contains("up*vp*+"));
        assert!(output.contains("function __ae_filmField("));
        assert!(!output.contains("function __ae_filmShader("));
    }
}

#[test]
fn shader_math_stays_inside_the_pixel_formula() {
    let app = analyze(
        "spiral.oki",
        "view Home() { render { Canvas() { Shader(field: math.lerp(u, v, math.atan2(v, u))) } } }",
    );
    assert!(!app.has_errors(), "{:?}", app.diagnostics);
    let output = web::emit_web(&app.program).js;
    assert!(output.contains("uvvutl"));
    assert!(output.contains("float angleOf"));
}

#[test]
fn editor_lists_the_same_canvas_props_as_the_compiler() {
    let completions = aether::symbols::SymbolIndex::default().completions(None);
    for (name, props) in aether::checker::UI_COMPONENTS {
        assert!(
            completions.iter().any(|(label, kind, detail)| label == name
                && *kind == "view"
                && props.iter().all(|p| detail.contains(p))),
            "missing {name}"
        );
    }
}

#[test]
fn encoder_refuses_to_guess_or_overwrite() {
    let src = r#"view App() {render{ Column() { Landscape() Landscape() } }}"#;
    let app = analyze("demo.oki", src);
    assert!(!app.has_errors());
    assert!(film::export(&app.program, Path::new("bad.extension"))
        .unwrap_err()
        .contains(".mp4"));
    let file = std::env::temp_dir().join(format!("orkalio-existing-{}.mp4", std::process::id()));
    let mut existing = std::fs::File::create_new(&file).unwrap();
    std::io::Write::write_all(&mut existing, b"keep").unwrap();
    drop(existing);
    assert!(film::export(&app.program, &file)
        .unwrap_err()
        .contains("already exists"));
    assert_eq!(std::fs::read(&file).unwrap(), b"keep");
    std::fs::remove_file(&file).unwrap();
    assert!(film::export(&app.program, &file)
        .unwrap_err()
        .contains("one Canvas"));
    assert!(!file.exists());
}

#[test]
fn encoder_checks_the_audio_file_before_running_code() {
    let app = analyze("demo.oki", "view App() {render{ Landscape() }}");
    assert!(!app.has_errors());
    let dir = std::env::temp_dir();
    let file = dir.join(format!("orkalio-audio-{}.mp4", std::process::id()));
    let missing = dir.join(format!("orkalio-missing-{}.mp3", std::process::id()));
    let error = film::export_with_audio(&app.program, &file, Some(&missing)).unwrap_err();
    assert!(error.contains("was not found") && error.contains("--audio"));
    assert!(error.contains(&missing.display().to_string()));
    assert!(film::export_with_audio(&app.program, &file, Some(&dir))
        .unwrap_err()
        .contains("is not a file"));
    assert!(!file.exists());
}
