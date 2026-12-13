//! `physics.bounce` on a Canvas and the generated `torus` of `Solid`.

use aether::codegen::{console, mobile, test_runner, web};
use aether::{analyze, CompileOutput};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "orkalio-bounce-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn both_modes(source: &str) -> [CompileOutput; 2] {
    let root = Workspace::new();
    let entry = root.0.join("app.oki");
    fs::write(&entry, source).unwrap();
    [false, true].map(|strict| aether::analyze_file_with_mode(&entry, strict).unwrap())
}

fn node(source: &str) -> String {
    let mut child = Command::new("node")
        .args(["--input-type=module", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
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

/// Evaluates JavaScript expressions against the runtime every target ships.
fn runtime(expressions: &str) -> String {
    node(&format!(
        "{}\nconsole.log(JSON.stringify([{expressions}]));",
        mobile::emit_mobile_runtime()
    ))
}

/// A ball thrown up from the floor at 640 px/s under 640 px/s². It lands after
/// 2 s and each rebound keeps half of the speed, so every value is exact.
const SALTO: &str = r##"
fn altura(t: Float) -> Float { physics.bounce(384, -640, 640, 384, 0.5, t) }

view Salto() uses [ui] {
  state pausa: Bool = false
  render {
    Page(title: "Salto") {
      Canvas(width: 960, height: 540, duration: 4000, fps: 30, paused: pausa, alt: "Una pelota rebota") {
        Rect(y: 384, width: 960, height: 156, fill: "#306980")
        Circle(x: 480, y: altura(seconds) - 28, radius: 28, fill: "#FFE57D")
        Circle(x: 200, y: physics.bounce(100, 0, 980, 384, 0.8, seconds) - 12, radius: 12, fill: "#FFFFFF")
      }
      Solid(kind: "torus", alt: "Anillo", speed: 24, particles: 60, paused: pausa)
      Button(label: "Pausa", on_click: () => { pausa = !pausa })
    }
  }
}
route "/" -> Salto

test "el vuelo libre coincide con physics.fall" {
  assert altura(0.0) == 384
  assert altura(0.5) == physics.fall(384, -640, 640, 0.5)
  assert altura(1.0) == 64
  assert altura(2.0) == 384
}

test "cada rebote conserva la mitad de la velocidad" {
  assert altura(2.5) == 304
  assert altura(3.0) == 384
  assert altura(3.25) == 364
  assert altura(3.5) == 384
}

test "la pelota termina en reposo sobre el suelo" {
  assert altura(4.0) == 384
  assert altura(60.0) == 384
  assert physics.bounce(100, 0, 10, 300, 0, 50) == 300
}

test "sin perdida el rebote se repite" {
  assert physics.bounce(0, 0, 10, 20, 1, 1) == 5
  assert physics.bounce(0, 0, 10, 20, 1, 2) == 20
  assert physics.bounce(0, 0, 10, 20, 1, 4) == 0
  assert physics.bounce(0, 0, 10, 20, 1, 4001) == 5
}
"##;

#[test]
fn bounce_takes_numbers_and_returns_float_in_both_modes() {
    for output in both_modes(SALTO) {
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        let (ok, report) = test_runner::run_inline_tests(&output.program).unwrap();
        assert!(ok, "{report}");
    }
    let [_, strict] = both_modes("fn f() -> Int { physics.bounce(0, 0, 10, 20, 0.5, 1) }");
    assert!(
        strict
            .diagnostics
            .iter()
            .any(|d| d.code == "E0111" && d.message.contains("expected 'Int', found 'Float'")),
        "{:?}",
        strict.diagnostics
    );
}

#[test]
fn bounce_reports_wrong_arguments_with_its_signature() {
    let signature = "Signature: physics.bounce(y0: Float, vy: Float, g: Float, floor: Float, \
        restitution: Float, t: Float) -> Float.";
    for (source, message) in [
        (
            "fn f() -> Float { physics.bounce(0, 0, 10, 20, 0.5) }",
            "'physics.bounce' expects 6 argument(s), got 5",
        ),
        (
            r#"fn f() -> Float { physics.bounce(0, 0, 10, 20, "0.5", 1) }"#,
            "argument 'restitution' of 'physics.bounce'",
        ),
    ] {
        for output in both_modes(source) {
            let found = output
                .diagnostics
                .iter()
                .find(|d| d.message.contains(message))
                .unwrap_or_else(|| panic!("{message}: {:?}", output.diagnostics));
            if message.contains("expects") {
                assert_eq!(found.hint.as_deref(), Some(signature));
            }
        }
    }
    for output in both_modes("fn f() -> Float { physics.rebound(0, 0, 10, 20, 0.5, 1) }") {
        let found = output
            .diagnostics
            .iter()
            .find(|d| d.message.contains("Unknown method 'physics.rebound'"))
            .unwrap_or_else(|| panic!("{:?}", output.diagnostics));
        assert!(
            found.hint.as_deref().unwrap_or("").contains("bounce"),
            "{:?}",
            found.hint
        );
    }
}

#[test]
fn bounce_is_continuous_bounded_and_loses_energy() {
    // Samples of one drop from 284 px above the floor at 384, with gravity 980.
    let samples = runtime(
        "Array.from({length: 2001}, (_, i) => physics.bounce(100, 0, 980, 384, 0.8, i / 200))",
    );
    let heights: Vec<f64> = samples
        .trim()
        .trim_start_matches("[[")
        .trim_end_matches("]]")
        .split(',')
        .map(|n| 384.0 - n.parse::<f64>().unwrap())
        .collect();
    assert_eq!(heights[0], 284.0);
    // Top speed is sqrt(2 * 980 * 284) ≈ 746 px/s, so 5 ms moves less than 4 px.
    for pair in heights.windows(2) {
        assert!((pair[0] - pair[1]).abs() < 4.0, "{pair:?}");
    }
    assert!(heights.iter().all(|h| (0.0..=284.0).contains(h)));
    // Rebound heights fall by restitution squared: 284, 181.76, 116.33, ...
    let mut peaks = Vec::new();
    for i in 1..heights.len() - 1 {
        if heights[i] > heights[i - 1] && heights[i] >= heights[i + 1] {
            peaks.push(heights[i]);
        }
    }
    assert!(peaks.len() >= 6, "{peaks:?}");
    for (n, peak) in peaks.iter().take(6).enumerate() {
        let exact = 284.0 * 0.64f64.powi(n as i32 + 1);
        assert!((peak - exact).abs() < 0.05, "{n}: {peak} vs {exact}");
    }
    // It rests at 0.7613 * (1 + 2 * 0.8 / 0.2) ≈ 6.85 s.
    assert!(heights[1380..].iter().all(|h| *h < 0.01));
}

#[test]
fn bounce_handles_edges_without_surprises() {
    assert_eq!(
        runtime(
            "physics.bounce(100, 0, 10, 300, 0.5, -3), \
             physics.bounce(500, 0, 10, 300, 0.5, 0), \
             physics.bounce(0, 0, -10, -20, 1, 1), \
             physics.bounce(0, 0, -10, -20, 1, 3), \
             physics.bounce(0, 10, 0, 20, 0.5, 1), \
             physics.bounce(0, 10, 0, 20, 0.5, 4), \
             physics.bounce(0, -10, 0, 20, 0.5, 4), \
             physics.bounce(0, 0, 10, 20, 7, 4), \
             physics.bounce(0, 0, 10, 20, -7, 4), \
             physics.bounce(0, 0, 10, 20, 0.5, 1e9), \
             physics.bounce(0, 0, 10, 20, 0.999, 1e9), \
             physics.bounce(0, 0, 10, 20, 0.5, NaN)"
        ),
        "[100,300,-5,-5,10,10,-40,0,20,20,20,null]\n"
    );
    // After hundreds of rebounds the shortcut agrees with the plain sum.
    let late = runtime(
        "(() => { const e = 0.999, a = 10; let speed = 20 * e, start = 2, n = 0; \
           while (n < 700) { start += 2 * speed / a; speed *= e; n++; } \
           const rest = 0.25 * 2 * speed / a; \
           return [physics.bounce(0, 0, a, 20, e, start + rest), 20 - (speed * rest - 0.5 * a * rest * rest)]; })()",
    );
    let pair: Vec<f64> = late
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .map(|n| n.parse().unwrap())
        .collect();
    assert!((pair[0] - pair[1]).abs() < 1e-6, "{pair:?}");
    assert!(pair[0] < 19.0, "{pair:?}");
}

#[test]
fn a_bouncing_canvas_and_a_torus_reach_web_mobile_and_console() {
    let program = analyze("app.oki", SALTO).program;

    let js = web::emit_web(&program).js;
    for needle in [
        "physics.bounce(100, 0, 980, 384, 0.8, seconds)",
        "bounce(y0, vy, g, floor, restitution, t)",
        "torus: __ae_torus(18, 8, 1.42, 0.64)",
        "orkalio-solid",
    ] {
        assert!(js.contains(needle), "app.js lacks {needle}");
    }

    let app = mobile::emit_mobile(&program);
    for needle in [
        "time, log, rand, math, physics,",
        "physics.bounce(100, 0, 980, 384, 0.8, seconds)",
        "torus: __ae_torus(18, 8, 1.42, 0.64)",
        "function __ae_Solid(",
        "kind={\"torus\"}",
    ] {
        assert!(app.contains(needle), "App.tsx lacks {needle}");
    }
    assert!(mobile::emit_mobile_package_json(&program).contains("react-native-svg"));

    let source = "fn main() {\n  print(physics.bounce(384, -640, 640, 384, 0.5, 2.5))\n}\n";
    for output in both_modes(source) {
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        let module = console::emit(&output.program, false).unwrap();
        assert_eq!(node(&module), "304\n");
    }
}

#[test]
fn solid_accepts_torus_and_rejects_unknown_kinds() {
    let page = |kind: &str| {
        format!(
            "view V() uses [ui] {{ render {{ Page(title: \"V\") {{ Solid(kind: \"{kind}\", alt: \"Figura\") }} }} }}\nroute \"/\" -> V\n"
        )
    };
    for output in both_modes(&page("torus")) {
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
    }
    for output in both_modes(&page("sphere")) {
        let found = output
            .diagnostics
            .iter()
            .find(|d| d.code == "E0137")
            .unwrap_or_else(|| panic!("{:?}", output.diagnostics));
        assert_eq!(
            found.message,
            "Invalid token 'sphere' for prop 'kind' on 'Solid'"
        );
        assert_eq!(
            found.hint.as_deref(),
            Some("Allowed values for 'Solid.kind': crystal, cube, diamond, torus.")
        );
    }
}
