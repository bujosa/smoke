//! `Shape(path: "...")` literals and the pure `math` / `physics` namespaces.

use aether::codegen::{build_program, console, edge, mobile, test_runner, web, BuildTarget};
use aether::diagnostic::Diagnostic;
use aether::{analyze, CompileOutput};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "orkalio-animation-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Analyzes `source` the way `check` and `check --strict` do.
fn both_modes(source: &str) -> [CompileOutput; 2] {
    let root = Workspace::new();
    let entry = root.0.join("app.oki");
    fs::write(&entry, source).unwrap();
    [false, true].map(|strict| aether::analyze_file_with_mode(&entry, strict).unwrap())
}

fn shape(path: &str) -> String {
    format!(
        r##"fn wave(x: Int) -> String {{ "M0 {{x}}H10" }}
view Demo(flag: Bool, x: Int, d: String) uses [ui] {{
  render {{ Scene(width: 100, height: 100) {{ Shape(path: {path}, fill: "#65F6D2") }} }}
}}"##
    )
}

fn path_errors(output: &CompileOutput) -> Vec<&Diagnostic> {
    output
        .diagnostics
        .iter()
        .filter(|d| d.code == "E0137")
        .collect()
}

/// Runs an ES module in Node and returns what it printed.
fn node(source: &str) -> String {
    let mut child = Command::new("node")
        .args(["--input-type=module", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Node.js runs the generated code");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn orkalio(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

#[test]
fn valid_path_literals_pass_check_and_strict() {
    for path in [
        "M0 0",
        "M0 0H100V100H0Z",
        "m0,0l10,10",
        "M10-20L-30-40",
        "M.5.5L1.5.5",
        "M1e2 1E-2L1.5e+3 0",
        "M0 0 10 10 20 20",
        "M0 0C10 10 20 20 30 30S40 40 50 50",
        "M0 0Q10 10 20 20T30 30",
        "M410 216a118 118 0 1 0 236 0a118 118 0 1 0 -236 0",
        "M0 0A5 5 0 0110 10",
        "M0 0a5,5,0,1,0,10,10 5 5 0 0 1 20 20",
        "M0 0ZM10 10zm5 5Z",
        "  M676.4 344a1.6 1.6 0 1 0 3.2 0a1.6 1.6 0 1 0 -3.2 0Z  ",
    ] {
        for output in both_modes(&shape(&format!("{path:?}"))) {
            assert!(
                output.diagnostics.is_empty(),
                "{path}: {:?}",
                output.diagnostics
            );
        }
    }
}

#[test]
fn every_path_literal_in_the_examples_is_valid() {
    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e, "smoke" | "oki" | "ae"))
            {
                found.push(path);
            }
        }
    }
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples"),
        &mut files,
    );
    let mut paths = 0;
    for file in files {
        let source = fs::read_to_string(&file).unwrap();
        for literal in source.split("Shape(").skip(1) {
            let Some(text) = literal
                .split_once("path: \"")
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(text, _)| text)
                .filter(|text| !text.contains('{'))
            else {
                continue;
            };
            assert_eq!(
                aether::svg_path::validate(text),
                Ok(()),
                "{}: {text}",
                file.display()
            );
            paths += 1;
        }
        if source.contains("Shape(") {
            for strict in [false, true] {
                let output = aether::analyze_file_with_mode(&file, strict).unwrap();
                assert!(
                    path_errors(&output).is_empty(),
                    "{}: {:?}",
                    file.display(),
                    output.diagnostics
                );
            }
        }
    }
    assert!(paths > 50, "found only {paths} Shape paths in the examples");
}

#[test]
fn invalid_path_literals_report_the_problem_and_its_place() {
    // (path literal, message, underlined source text, hint fragment)
    for (literal, message, underlined, hint) in [
        (
            r#""M0 0L10""#,
            "Invalid Shape.path: 'L' needs 2 numbers per segment, found 1 (character 5)",
            "L10",
            "Write L x y",
        ),
        (
            r#""L0 0""#,
            "Invalid Shape.path: a path must start with M or m, found 'L' (character 1)",
            "L",
            "M0 0L100 50",
        ),
        (
            r#""10 10H5""#,
            "Invalid Shape.path: a path must start with M or m, found a number (character 1)",
            "10",
            "M10",
        ),
        (
            r#""M0 0X5 5""#,
            "Invalid Shape.path: unknown path command 'X' (character 5)",
            "X",
            "Path commands are M, L, H, V, C, S, Q, T, A and Z",
        ),
        (
            r#""M0 0C1 2 3 4 5Z""#,
            "Invalid Shape.path: 'C' needs 6 numbers per segment, found 5 (character 5)",
            "C1 2 3 4 5",
            "Write C x1 y1 x2 y2 x y",
        ),
        (
            r#""M0 0L10 10 20""#,
            "Invalid Shape.path: 'L' repeats in groups of 2 numbers, found 1 extra (character 12)",
            "20",
            "Write L x y",
        ),
        (
            r#""M0 0Z5 5""#,
            "Invalid Shape.path: Z closes the shape and takes no numbers (character 6)",
            "5",
            "Start the next shape with M or m",
        ),
        (
            r#""M0 0A5 5 0 2 0 10 10""#,
            "Invalid Shape.path: an arc flag must be 0 or 1, found '2' (character 12)",
            "2",
            "large-arc and sweep are single digits",
        ),
        (
            r#""M0 0a5 5 0 1 0 10""#,
            "Invalid Shape.path: 'a' needs 7 numbers per segment, found 6 (character 5)",
            "a5 5 0 1 0 10",
            "Write a rx ry rotation large-arc sweep x y",
        ),
        (
            r#""M0,,0""#,
            "Invalid Shape.path: only one comma can separate two numbers (character 4)",
            ",",
            "Remove the extra comma",
        ),
        (
            r#""M0 0,L5 5""#,
            "Invalid Shape.path: a comma must be followed by a number (character 5)",
            ",",
            "commas only separate two numbers",
        ),
        (
            r#""M5. 0""#,
            "Invalid Shape.path: a decimal point needs a digit after it (character 2)",
            "5.",
            "Write 5 or 5.0",
        ),
        (
            r#""M1e 0""#,
            "Invalid Shape.path: an exponent needs digits (character 2)",
            "1e",
            "1e3",
        ),
        (
            r#""M0 0L−5 5""#,
            "Invalid Shape.path: '−' is not a minus sign (character 6)",
            "−",
            "keyboard hyphen",
        ),
        (
            r#""""#,
            "Invalid Shape.path: the path is empty",
            r#""""#,
            "Start with a moveto",
        ),
        // Escapes and raw strings change the layout, so the whole literal is underlined.
        (
            r#""M0 0\nL5""#,
            "Invalid Shape.path: 'L' needs 2 numbers per segment, found 1 (character 6)",
            r#""M0 0\nL5""#,
            "Write L x y",
        ),
        (
            r#"r"M0 0L5""#,
            "Invalid Shape.path: 'L' needs 2 numbers per segment, found 1 (character 5)",
            r#"r"M0 0L5""#,
            "Write L x y",
        ),
    ] {
        for output in both_modes(&shape(literal)) {
            let errors = path_errors(&output);
            assert_eq!(errors.len(), 1, "{literal}: {:?}", output.diagnostics);
            assert_eq!(output.diagnostics.len(), 1, "{:?}", output.diagnostics);
            let error = errors[0];
            assert_eq!(error.message, message, "{literal}");
            let (file, span) = output.files.resolve(error.span);
            assert_eq!(file.slice(span), underlined, "{literal}");
            assert!(
                error.hint.as_deref().is_some_and(|h| h.contains(hint)),
                "{literal}: {:?}",
                error.hint
            );
        }
    }
}

#[test]
fn dynamic_paths_are_not_rejected() {
    for value in [
        r#""M{x} 0L bogus""#,
        "d",
        "wave(x)",
        r#""M0 0" + d"#,
        r#"if flag { d } else { wave(x) }"#,
        r#"if flag { "M{x} 0 L" } else { "M0 0H5" }"#,
    ] {
        for output in both_modes(&shape(value)) {
            assert!(
                output.diagnostics.is_empty(),
                "{value}: {:?}",
                output.diagnostics
            );
        }
    }
}

#[test]
fn literals_in_branches_are_checked_and_an_empty_branch_draws_nothing() {
    for value in [
        r#"if flag { "M0 0H5" } else { "" }"#,
        r#"if flag { "M0 0H5" } else { if x > 2 { "M0 0V5Z" } else { " " } }"#,
        r#"match x { 1 => "M0 0H5", _ => "" }"#,
    ] {
        for output in both_modes(&shape(value)) {
            assert!(
                output.diagnostics.is_empty(),
                "{value}: {:?}",
                output.diagnostics
            );
        }
    }
    for (value, underlined) in [
        (r#"if flag { "M0 0Q1 2 3" } else { "" }"#, "Q1 2 3"),
        (r#"if flag { d } else { "M0 0L" }"#, "L"),
        (r#"match x { 1 => "M0 0H5", _ => "H5" }"#, "H"),
    ] {
        for output in both_modes(&shape(value)) {
            let errors = path_errors(&output);
            assert_eq!(errors.len(), 1, "{value}: {:?}", output.diagnostics);
            let (file, span) = output.files.resolve(errors[0].span);
            assert_eq!(file.slice(span), underlined, "{value}");
        }
    }
}

#[test]
fn check_and_strict_print_the_path_error_and_fail() {
    let root = Workspace::new();
    fs::write(root.0.join("app.oki"), shape(r#""M0 0L10""#)).unwrap();
    for args in [
        vec!["check", "app.oki"],
        vec!["check", "app.oki", "--strict"],
    ] {
        let (ok, text) = orkalio(&root.0, &args);
        assert!(!ok, "{text}");
        assert!(
            text.contains(
                "error[E0137]: Invalid Shape.path: 'L' needs 2 numbers per segment, found 1 (character 5)"
            ),
            "{text}"
        );
        assert!(text.contains("^^^"), "{text}");
        assert!(
            text.contains(r#"hint: Write L x y, for example "L100 50"."#),
            "{text}"
        );
    }
}

const NUMBERS: &str = r#"
fn trig(n: Int, x: Float) -> Float {
  math.sin(n) + math.cos(x) + math.sqrt(n) + math.atan2(n, x) + math.pi() + math.lerp(n, x, 0.5)
}
fn drop(n: Int, x: Float) -> Float { physics.fall(n, x, 9.8, n) }
fn touch(n: Int, x: Float) -> Bool { physics.hit(n, n, x, x, n, 1.5) }
fn root<T: Number>(n: T) -> Float { math.sqrt(n) }
fn tenths() -> Int { round(math.sin(1) * 10) }
fn nested() -> Float { math.lerp(math.cos(0), physics.fall(0, 1, 2, 3), math.sqrt(0.25)) }
fn flags(xs: List<Float>) -> List<Bool> { xs.map((x) => physics.hit(x, 0, 1, 0, 0, 1)) }
"#;

#[test]
fn numeric_calls_take_int_or_float_and_return_float_or_bool() {
    for output in both_modes(NUMBERS) {
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
    }
    // A Float result never fits an Int, with or without the old '--strict' flag.
    for output in both_modes("fn whole() -> Int { math.sqrt(4) }") {
        assert!(
            output
                .diagnostics
                .iter()
                .any(|d| d.code == "E0111" && d.message.contains("expected 'Int', found 'Float'")),
            "{:?}",
            output.diagnostics
        );
    }
}

#[test]
fn numeric_call_mistakes_are_reported_in_both_modes() {
    for (source, code, message) in [
        (
            r#"fn f() -> Float { math.sin("x") }"#,
            "E0111",
            "argument 'x' of 'math.sin': expected 'Float', found 'String'",
        ),
        (
            "fn f() -> Float { math.lerp(0, true, 1) }",
            "E0111",
            "argument 'b' of 'math.lerp': expected 'Float', found 'Bool'",
        ),
        (
            "fn f() -> Float { physics.fall(0, 0, [9.8], 2) }",
            "E0111",
            "argument 'g' of 'physics.fall'",
        ),
        (
            r#"fn f() -> Bool { physics.hit(0, 0, 1, 0, 0, "1") }"#,
            "E0111",
            "argument 'r2' of 'physics.hit'",
        ),
        (
            "fn f() -> String { math.sqrt(4) }",
            "E0111",
            "expected 'String', found 'Float'",
        ),
        (
            "fn f() -> Float { physics.hit(0, 0, 1, 0, 0, 1) }",
            "E0111",
            "expected 'Float', found 'Bool'",
        ),
        (
            "fn f() -> Float { math.cos() }",
            "E0102",
            "'math.cos' expects 1 argument(s), got 0",
        ),
        (
            "fn f() -> Float { math.pi(1) }",
            "E0102",
            "'math.pi' expects 0 argument(s), got 1",
        ),
        (
            "fn f() -> Float { math.atan2(1) }",
            "E0102",
            "'math.atan2' expects 2 argument(s), got 1",
        ),
        (
            "fn f() -> Float { math.lerp(0, 1) }",
            "E0102",
            "'math.lerp' expects 3 argument(s), got 2",
        ),
        (
            "fn f() -> Float { physics.fall(0, 0, 9.8) }",
            "E0102",
            "'physics.fall' expects 4 argument(s), got 3",
        ),
        (
            "fn f() -> Bool { physics.hit(0, 0, 1, 2, 2) }",
            "E0102",
            "'physics.hit' expects 6 argument(s), got 5",
        ),
        (
            "fn f() -> Float { math.atan2(x: 1, y: 2) }",
            "E0102",
            "'math.atan2' takes its arguments by position",
        ),
        (
            "fn f() -> Float { math.tan(1) }",
            "E0114",
            "Unknown method 'math.tan'",
        ),
        (
            "fn f() -> Bool { physics.collide(0, 0, 1, 0, 0, 1) }",
            "E0114",
            "Unknown method 'physics.collide'",
        ),
        (
            "fn f() -> Float { math.PI }",
            "E0114",
            "Unknown member 'math.PI'",
        ),
        (
            "fn f() -> Float { math.pi }",
            "E0114",
            "'math.pi' is a function: call it as 'math.pi()'",
        ),
        (
            "fn math() -> Int { 1 }",
            "E0036",
            "Function name 'math' is taken by the built-in 'math' namespace",
        ),
        (
            "enum physics { Solid }",
            "E0036",
            "Enum name 'physics' is taken by the built-in 'physics' namespace",
        ),
        (
            r#"view Juego() uses [ui] {
  state y: Float = 0.0
  fn physics() { y = physics.fall(0, 0, 10, 1) }
  render { Button("Paso", on_click: physics) }
}"#,
            "E0036",
            "View method 'physics' hides the built-in 'physics' namespace, so 'physics.fall' cannot be called here",
        ),
    ] {
        for output in both_modes(source) {
            assert!(
                output
                    .diagnostics
                    .iter()
                    .any(|d| d.code == code && d.message.contains(message)),
                "{source}: {:?}",
                output.diagnostics
            );
        }
    }
}

#[test]
fn numeric_mistakes_come_with_a_signature_or_a_fix() {
    let hint = |source: &str| {
        let output = analyze("app.oki", source);
        assert_eq!(output.diagnostics.len(), 1, "{:?}", output.diagnostics);
        output.diagnostics[0].clone()
    };
    assert_eq!(
        hint("fn f() -> Bool { physics.hit(0, 0, 1) }").hint.unwrap(),
        "Signature: physics.hit(x1: Float, y1: Float, r1: Float, x2: Float, y2: Float, r2: Float) -> Bool."
    );
    assert_eq!(
        hint("fn f() -> Float { physics.fall(1) }").hint.unwrap(),
        "Signature: physics.fall(y0: Float, vy: Float, g: Float, t: Float) -> Float."
    );
    for (source, replacement) in [
        ("fn f() -> Float { math.sqroot(4) }", "sqrt"),
        ("fn f() -> Float { math.mix(0, 1, 0.5) }", "lerp"),
        (
            "fn f() -> Bool { physics.collide(0, 0, 1, 0, 0, 1) }",
            "hit",
        ),
        ("fn f() -> Float { math.PI }", "pi()"),
        ("fn f() -> Float { math.pi }", "pi()"),
    ] {
        let fixes = hint(source).suggested_fixes;
        assert_eq!(fixes.len(), 1, "{source}");
        assert_eq!(fixes[0].replacement, replacement, "{source}");
    }
}

#[test]
fn the_editor_completes_numeric_functions_with_their_signatures() {
    let output = analyze("app.oki", "fn main() { print(math.pi()) }");
    let index = aether::symbols::SymbolIndex::build(&output.program, &output.files);
    let labels = |namespace: &str| -> Vec<String> {
        index
            .completions(Some(namespace))
            .into_iter()
            .map(|(label, kind, detail)| format!("{kind} {label}: {detail}"))
            .collect()
    };
    assert_eq!(
        labels("math"),
        [
            "method sin: math.sin(x: Float) -> Float",
            "method cos: math.cos(x: Float) -> Float",
            "method sqrt: math.sqrt(x: Float) -> Float",
            "method atan2: math.atan2(y: Float, x: Float) -> Float",
            "method pi: math.pi() -> Float",
            "method lerp: math.lerp(a: Float, b: Float, t: Float) -> Float",
        ]
    );
    assert_eq!(
        labels("physics"),
        [
            "method fall: physics.fall(y0: Float, vy: Float, g: Float, t: Float) -> Float",
            "method bounce: physics.bounce(y0: Float, vy: Float, g: Float, floor: Float, restitution: Float, t: Float) -> Float",
            "method hit: physics.hit(x1: Float, y1: Float, r1: Float, x2: Float, y2: Float, r2: Float) -> Bool",
        ]
    );
    let top_level = index.completions(None);
    for namespace in ["math", "physics"] {
        assert!(top_level
            .iter()
            .any(|(label, kind, _)| label == namespace && *kind == "module"));
    }
}

#[test]
fn local_names_math_and_physics_keep_their_meaning() {
    let source = r#"
model Score { math: Int, physics: Int }
fn total(physics: Score) -> Int {
  let math = physics.math
  math + physics.physics
}
fn names(math: List<String>) -> Int { math.len() }
fn each(xs: List<Score>) -> Int {
  let mut n = 0
  for physics in xs { n = n + physics.physics }
  xs.map((math) => math.math).sum() + n
}
view Notas() uses [ui] {
  state math: String = "ocho"
  state physics: List<String> = ["a"]
  render { Page(title: "Notas") { Text(math.to_upper()) Text("{physics.len()}") } }
}
route "/" -> Notas
test "locals named after the namespaces" {
  assert total(Score(math: 2, physics: 3)) == 5
  assert names(["a", "b"]) == 2
  assert each([Score(math: 1, physics: 2)]) == 3
}
"#;
    for output in both_modes(source) {
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        let (ok, report) = test_runner::run_inline_tests(&output.program).unwrap();
        assert!(ok, "{report}");
    }
}

/// Pure functions that draw: every value below is exact in floating point.
const DRAWING: &str = r##"
fn sun_x(t: Int) -> Float { math.lerp(0, 10, t / 4.0) }
fn sun_y(t: Int) -> Float { physics.fall(0, 0, 10, t) }
fn ray() -> Float { math.sqrt(16) * math.cos(0) + math.sin(0) + math.atan2(0, 1) }
fn wave(t: Int) -> String { "M0 {sun_y(t)}L{sun_x(t)} {ray()}" }
fn touching(t: Int) -> Bool { physics.hit(sun_x(t), 0, 2, 8, 0, 1) }

view Cielo() uses [ui] {
  state t: Int = 2
  render {
    Page(title: "Cielo") {
      Scene(width: 100, height: 100, alt: "Sol") {
        Shape(path: wave(t), stroke: "#FFFFFF", weight: 2)
        Shape(path: if touching(t) { "M0 0H10V10Z" } else { "" }, fill: "#FFE794")
        Shape(path: "M{sun_x(t)} {sun_y(t)}a2 2 0 1 0 4 0a2 2 0 1 0 -4 0Z", fill: "#FFE794")
      }
      Text("pi {math.pi()}")
      Button("Avanzar", on_click: () => { t = t + 1 })
    }
  }
}
route "/" -> Cielo

test "pure numeric functions" {
  assert math.sin(0) == 0
  assert math.cos(0) == 1
  assert math.sqrt(9) == 3
  assert math.atan2(0, 1) == 0
  assert math.atan2(1, 0) * 2 == math.pi()
  assert math.pi() > 3.14159 && math.pi() < 3.1416
  assert math.lerp(2, 4, 0) == 2
  assert math.lerp(2, 4, 0.5) == 3
  assert math.lerp(2, 4, 1) == 4
  assert math.lerp(0.1, 0.7, 1) == 0.7
  assert math.lerp(10, 20, 2) == 30
  assert physics.fall(100, 0, 0, 5) == 100
  assert physics.fall(0, 3, 0, 2) == 6
  assert physics.fall(0, 0, 10, 2) == 20
  assert physics.fall(50, -20, 10, 2) == 30
  assert physics.hit(0, 0, 5, 8, 0, 3)
  assert !physics.hit(0, 0, 5, 9, 0, 3)
  assert physics.hit(0, 0, 1.5, 3, 4, 3.5)
  assert !physics.hit(0, 0, 1, 3, 4, 3.5)
  assert physics.hit(1, 1, 0, 1, 1, 0)
}

test "drawing with pure functions" {
  assert wave(2) == "M0 20L5 4"
  assert touching(2)
  assert !touching(0)
}
"##;

const DRAWING_PROBE: &str = "console.log(JSON.stringify([wave(2), touching(2), touching(0), \
    sun_x(2), ray(), math.pi(), physics.hit(0, 0, 1, 3, 0, 1)]));";
const DRAWING_VALUES: &str = "[\"M0 20L5 4\",true,false,5,4,3.141592653589793,false]\n";

#[test]
fn drawing_functions_run_on_the_server_and_in_the_web_bundle() {
    for output in both_modes(DRAWING) {
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        let (ok, report) = test_runner::run_inline_tests(&output.program).unwrap();
        assert!(ok, "{report}");
    }
    let program = analyze("app.oki", DRAWING).program;
    // The page mounts on its last line. Everything before it runs without a DOM.
    let js = web::emit_web(&program).js;
    let mount = js.rfind("\nmount_Cielo(").expect("single page mount");
    assert_eq!(
        node(&format!("{}\n{DRAWING_PROBE}", &js[..mount])),
        DRAWING_VALUES
    );
}

#[test]
fn drawing_functions_reach_every_target() {
    let program = analyze("app.oki", DRAWING).program;

    let app = mobile::emit_mobile(&program);
    for needle in [
        "time, log, rand, math, physics,",
        "function wave(t)",
        "physics.fall(0, 0, 10, t)",
        "math.lerp(0, 10, (t / 4))",
    ] {
        assert!(app.contains(needle), "App.tsx lacks {needle}");
    }
    let probe = "console.log(JSON.stringify([math.lerp(0, 10, 0.5), math.sqrt(16), \
        physics.fall(0, 0, 10, 2), physics.hit(0, 0, 2, 3, 0, 1), math.pi()]));";
    assert_eq!(
        node(&format!("{}\n{probe}", mobile::emit_mobile_runtime())),
        "[5,4,20,true,3.141592653589793]\n"
    );

    let worker = edge::emit_edge_worker(&program);
    assert!(worker.contains("const math = {") && worker.contains("const physics = {"));

    let root = Workspace::new();
    for target in [
        BuildTarget::All,
        BuildTarget::Edge,
        BuildTarget::Html,
        BuildTarget::Desktop,
        BuildTarget::Postgres,
    ] {
        let out = root.0.join(format!("{target:?}"));
        let artifacts =
            build_program(&program, target, &out).unwrap_or_else(|e| panic!("{target:?}: {e}"));
        for artifact in artifacts {
            let name = artifact.path.to_string_lossy().into_owned();
            if !name.ends_with(".js") && !name.ends_with(".mjs") {
                continue;
            }
            let check = Command::new("node")
                .args(["--input-type=module", "--check"])
                .stdin(fs::File::open(&artifact.path).unwrap())
                .output()
                .unwrap();
            assert!(
                check.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&check.stderr)
            );
            let source = fs::read_to_string(&artifact.path).unwrap();
            assert!(source.contains("const physics = {"), "{name}");
        }
    }
}

#[test]
fn console_programs_print_numeric_results() {
    let source = r#"
fn main() {
  print(math.lerp(0, 10, 0.5))
  print(math.sqrt(16) + math.cos(0))
  print(physics.fall(50, -20, 10, 2))
  print(physics.hit(0, 0, 1, 1, 1, 1))
  print(physics.hit(0, 0, 1, 3, 3, 1))
}
"#;
    for output in both_modes(source) {
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        let module = console::emit(&output.program, false).unwrap();
        assert_eq!(node(&module), "5\n5\n30\ntrue\nfalse\n");
    }
}

#[test]
fn a_drawing_page_verifies_and_exports_as_one_minified_file() {
    let root = Workspace::new();
    fs::write(root.0.join("app.oki"), DRAWING).unwrap();
    let (ok, report) = orkalio(
        &root.0,
        &["verify", "app.oki", "--strict", "--minify", "--json"],
    );
    assert!(ok, "{report}");
    let report = aether::json_parse::parse_json(&report).unwrap();
    assert_eq!(report.get("ok").and_then(|v| v.as_bool()), Some(true));
    let (ok, text) = orkalio(
        &root.0,
        &[
            "build", "app.oki", "--target", "html", "--minify", "--strict",
        ],
    );
    assert!(ok, "{text}");
    assert!(root.0.join("dist/html/index.html").is_file());
}
