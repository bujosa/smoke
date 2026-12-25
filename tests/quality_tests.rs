use aether::{analyze, fmt::format_source};
use std::{fs, path::PathBuf, process::Command};

#[test]
fn format_preserves_multiline_literals_and_line_endings() {
    for literal in [
        "\"Hola, café\r\n   espacio    \n\n\n   fin\"",
        "r\"hello\n    four\n  end\"",
        "r##\"café\r\n    }   // comment  \r\n\n\n  \"# {a,b}\n ) \"##",
    ] {
        let input =
            format!("fn sample() -> String{{\r\n {literal}\r\n}}\r\nfn next() -> Int {{ 1 }}\n");
        let formatted = format_source(&input);
        assert_eq!(formatted, format_source(&formatted));
        assert_eq!(
            formatted,
            format!("fn sample() -> String {{\n  {literal}\n}}\nfn next() -> Int {{ 1 }}\n")
        );
        assert!(!analyze("example.oki", formatted).has_errors());
    }
    let incomplete = "fn still_editing() -> String { r#\"text\n  \n ";
    assert_eq!(format_source(incomplete), incomplete);
}

#[test]
fn branches_reject_conflicting_concrete_types() {
    for body in [
        r#"if flag { 3 } else { "three" }"#,
        r#"match flag { true => 3 false => "three" }"#,
        r#"if flag { some(1) } else { some("one") }"#,
    ] {
        let output = analyze(
            "types.oki",
            format!("fn pick(flag: Bool) {{ let a = {body} }}"),
        );
        assert!(
            output.diagnostics.iter().any(|d| d.code == "E0111"),
            "{body}: {:?}",
            output.diagnostics
        );
    }
    let good = analyze(
        "types.oki",
        r#"
fn pick(flag: Bool) -> Result<Int, String> {
  if flag { ok(1) } else { err("missing") }
}
fn ratio(flag: Bool) -> Float { if flag { 1 } else { 0.5 } }
fn maybe(flag: Bool) -> Option<String> { if flag { some("hi") } else { None } }
"#,
    );
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
}

#[test]
fn workers_are_checked_before_codegen() {
    for (body, code) in [
        (r#"@worker "" fn run() {}"#, "E0143"),
        (r#"@worker "x" fn run(n: Int) {}"#, "E0143"),
        (r#"@worker "x" fn run(a: String, b: String) {}"#, "E0143"),
        (r#"@worker "x" fn run() uses [auth.user] {}"#, "E0301"),
        (r#"@retries 2 fn run() {}"#, "E0139"),
        (r#"@worker "x" @retries 0 fn run() {}"#, "E0139"),
        (r#"@worker "x" @retries 1 @retries 2 fn run() {}"#, "E0022"),
        (
            r#"@worker "x" fn run() {} } service B { @worker "x" fn other() {}"#,
            "E0144",
        ),
    ] {
        let result = analyze("jobs.oki", format!("service A {{ {body} }}"));
        assert!(
            result.diagnostics.iter().any(|d| d.code == code),
            "{body}: {:?}",
            result.diagnostics
        );
    }
}

struct TemporaryProject(PathBuf);
impl Drop for TemporaryProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(cmd: &mut Command) {
    let result = cmd.output().unwrap();
    assert!(
        result.status.success(),
        "{cmd:?}\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn queue_transactions_restarts_competing_consumers_and_replay() {
    let root = std::env::temp_dir().join(format!("orkalio-workers-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let project = TemporaryProject(root);
    let dir = &project.0;
    fs::write(dir.join("app.oki"), include_str!("fixtures/workers.oki")).unwrap();
    let compiler = env!("CARGO_BIN_EXE_orkalio");
    let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".to_owned());
    for driver in ["sqlite", "json"] {
        run(Command::new(compiler)
            .current_dir(dir)
            .env("AETHER_DB_DRIVER", driver)
            .env("AETHER_TEST_RUNTIME", &runtime)
            .arg("test"));
    }
    for target in ["server", "edge"] {
        run(Command::new(compiler)
            .current_dir(dir)
            .args(["build", "--target", target, "--minify"]));
    }
    run(Command::new(runtime).current_dir(dir).arg(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/worker_runtime.mjs"
    )));
}

#[test]
fn patterns_callbacks_and_arithmetic_agree_with_the_runtime() {
    let root = std::env::temp_dir().join(format!("orkalio-patterns-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let project = TemporaryProject(root);
    fs::write(
        project.0.join("app.oki"),
        r#"
fn handle(r: Result<Int, String>) -> Int {
  match r { ok(n) => n err(_) => -1 }
}
fn name(o: Option<String>) -> String {
  match o { none => "empty" some(value) => value }
}
fn even(n: Int) -> Bool { n % 2 == 0 }
fn twice<T: Number>(n: T) -> T { n * 2 }
fn combine<T: Number>(acc: T, n: T) -> T { acc + n }
fn low<T: Number>(n: T) -> T { min(-n, n - 1) }
fn total<T: Number>(xs: List<T>) -> T { xs.sum() }
fn descending(a: Int, b: Int) -> Int { b - a }
test "constructors and patterns" {
  assert handle(ok(3)) == 3
  assert handle(err("bad")) == -1
  assert name(some("Luz")) == "Luz"
  assert name(None) == "empty"
  if let none() = none() { assert true } else { assert false }
  if let some(n) = some(8) { assert n == 8 } else { assert false }
}
test "list callbacks and numeric literals" {
  let values = [10, 2, 3]
  let result: List<Int> = values.filter(even).map(twice).sorted()
  assert result[0] == 4
  assert result[1] == 20
  assert result.reduce(0, combine) == 24
  assert values.find(even).unwrap() == 10
  assert values.sorted()[0] == 2
  assert values.sorted(descending)[0] == 10
  assert values[0] == 10
  assert ["z", "a"].sorted()[0] == "a"
  assert total([1.25, 2.5]) == 3.75
  assert low(3) == -3
  assert 42.toFixed(2) == "42.00"
  assert 42.toString() == "42"
  assert 4.0.toFixed(1) == "4.0"
}
"#,
    )
    .unwrap();
    run(Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .current_dir(&project.0)
        .args(["test", "--strict"]));
}

#[test]
fn invalid_programs_fail_before_codegen() {
    for (code, src) in [
        ("E0124", "fn f() { if let Smoe(x) = some(3) { print(x) } }"),
        ("E0124", "fn f() { match ok(3) { Nope(n) => n _ => 0 } }"),
        ("E0120", "fn f(o: Option<Int>) -> Int { match o { none => 0 } }"),
        ("E0111", r#"fn f(x: Bool) -> String { if x { "yes" } else { print(1) } }"#),
        ("E0111", "fn f(o: Option<Int>) -> Int { match o { Some(n) => n None => print(0) } }"),
        ("E0111", "fn f(a: String) -> Bool { true } fn g() { [1].filter(f) }"),
        ("E0102", "fn f(a: Int, b: Int) -> Int { a + b } fn g() { [1].map(f) }"),
        ("E0111", "fn f<T: Number>(a: T) -> T { a } fn g() { [true].map(f) }"),
        ("E0305", "fn wait_n(n: Int) -> Int uses [time] { time.wait(1) n } fn g() uses [time] { [1].map(wait_n) }"),
        ("E0111", r#"fn f() { some(1).unwrap_or("abc") }"#),
        ("E0111", r#"fn f() { ok(1).unwrap_or("abc") }"#),
        ("E0102", "fn f() { some(1).unwrap_or() }"),
        ("E0102", "fn f() { [1].sorted(1,2) }"),
        ("E0111", "fn f(x: Result<Int, Bool>) -> Result<Int, String> { ok(x?) }"),
        ("E0106", r#"model User { id: String name: String } fn f() { User("u1") }"#),
        ("E0102", r#"model Note { text: String } fn f() { Note("one", "two") }"#),
        ("E0102", r#"model Note { text: String } fn f() { Note("once", text: "twice") }"#),
        ("E0137", r#"view V() uses [ui] { render { Heading("Hi", level: 7) } }"#),
        ("E0137", r#"view V() uses [ui] { render { Heading("Hi", level: 0) } }"#),
        ("E0111", r#"view V() uses [ui] { render { Heading("Hi", level: "2") } }"#),
    ] {
        let output = analyze("bad.oki", src);
        assert!(output.diagnostics.iter().any(|d| d.code == code), "{code} {src}: {:?}", output.diagnostics);
    }
}

#[test]
fn strict_list_and_number_regressions_report_the_offending_expression() {
    let root = std::env::temp_dir().join(format!("orkalio-regressions-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let project = TemporaryProject(root);
    let entry = project.0.join("app.oki");
    for (source, code, message, target) in [
        (
            r#"test "mixed" { let xs: List<String> = ["uno"].concat([2]) assert xs[1].trim() == "2" }"#,
            "E0111",
            "concat",
            "[2]",
        ),
        (
            r#"test "flat" { let xs: List<String> = [[1]].flat() assert xs[0].trim() == "1" }"#,
            "E0111",
            "List<Int>",
            "[[1]].flat()",
        ),
        (
            r#"fn twice(n: Int) -> Int { n * 2 } test "callback" { let fn2 = twice let xs: List<String> = [1,2].map(fn2) assert xs[0].trim() == "2" }"#,
            "E0111",
            "List<Int>",
            "[1,2].map(fn2)",
        ),
        (
            r#"test "args" { let xs: List<String> = ["uno"].map((a,b,c,d) => d.trim()) assert xs.len() == 1 }"#,
            "E0102",
            "callback",
            "(a,b,c,d) => d.trim()",
        ),
        (
            r#"test "fmt" { assert 42.toFixed(101) == "42" }"#,
            "E0145",
            "0..100",
            "101",
        ),
        (
            r#"test "fmt" { assert 42.toString(1) == "42" }"#,
            "E0145",
            "2..36",
            "1",
        ),
    ] {
        fs::write(&entry, source).unwrap();
        let out = aether::analyze_file_with_mode(&entry, true).unwrap();
        assert!(
            out.diagnostics.iter().any(|d| d.code == code
                && d.message.contains(message)
                && &source[d.span.start..d.span.end] == target),
            "{source}: {:?}",
            out.diagnostics
        );
    }
}

#[test]
fn list_and_number_checks_preserve_valid_programs() {
    let root = std::env::temp_dir().join(format!("orkalio-valid-callbacks-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let project = TemporaryProject(root);
    fs::write(
        project.0.join("app.oki"),
        r#"
fn twice(n: Int) -> Int { n * 2 }
fn same<T>(n: T) -> T { n }
fn add(a: Int, b: Int) -> Int { a + b }
fn format(n: Int, digits: Int) -> String { n.toFixed(digits) }
test "typed copies and flattening" {
  let a = [1,2]
  let b: List<Float> = a.concat([3.5], [], 4)
  assert b == [1,2,3.5,4]
  assert a == [1,2]
  let xs: List<Int> = [].concat([1], [2])
  assert xs == [1,2]
  let deep = [[[1],[2]]]
  let zero: List<List<List<Int>>> = deep.flat(0)
  let one: List<List<Int>> = deep.flat()
  let two: List<Int> = deep.flat(2)
  assert zero == deep
  assert one == [[1],[2]]
  assert two == [1,2]
  assert xs.flat() == xs
}
test "immutable function aliases keep signatures" {
  let f = twice
  let g = f
  let copy = same
  let plus = add
  let values: List<Int> = [1,2].map(g).map(copy)
  let labels: List<String> = ["label"].map(copy)
  assert values == [2,4]
  assert labels == ["label"]
  assert values.reduce(0, plus) == 6
  assert [1,2].map(() => 3) == [3,3]
}
test "precision and base boundaries" {
  assert 42.toFixed(0) == "42"
  assert 42.toFixed(100).len() == 103
  assert format(2, 2) == "2.00"
  assert 42.toString(2) == "101010"
  assert 35.toString(36) == "z"
  assert 42.to_string() == "42"
}
"#,
    )
    .unwrap();
    run(Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .current_dir(&project.0)
        .args(["test", "--strict"]));
}

#[test]
fn callbacks_preserve_arity_parameters_effects_and_async_restrictions() {
    for (code, source) in [
        ("E0102", "fn f() { [1].reduce(0, (a, b, c) => a + b) }"),
        ("E0102", "fn f() { [1].filter((a,b) => true) }"),
        ("E0102", "fn f() { let transform = (a,b) => a let ys = [1].map(transform) }"),
        ("E0102", "fn add(a:Int,b:Int) -> Int { a+b } fn f() { let g = add let ys = [1].map(g) }"),
        ("E0111", "fn size(s: String) -> Int { s.len() } fn f() { let g = size let h = g let ys = [1].map(h) }"),
        ("E0111", "fn num<T: Number>(n:T) -> T { n } fn f() { let g = num let ys = [true].map(g) }"),
        ("E0113", "fn twice(n:Int) -> Int { n * 2 } fn f() { let g = twice let ys = [1].filter(g) }"),
        ("E0305", "fn slow(n:Int) -> Int uses [time] { time.wait(1) n } fn f() uses [time] { let g = slow let h = g let ys = [1].map(h) }"),
        ("E0201", "fn record(n:Int) -> Int uses [log] { log.info(n) n } fn f() { let g = record let ys = [1].map(g) }"),
    ] {
        let checked = analyze("test.oki", source);
        assert!(checked.diagnostics.iter().any(|d| d.code == code), "{source}: {:?}", checked.diagnostics);
    }
}

#[test]
fn format_ranges_and_flattening_handle_signed_depths_and_wrong_types() {
    for (code, source) in [
        ("E0145", "fn f() { 3.5.toFixed(-1) }"),
        ("E0145", "fn f() { 12.toString(37) }"),
        ("E0111", r#"fn f() { 3.toFixed("1") }"#),
        ("E0111", "fn f() { 3.toString(false) }"),
        ("E0102", "fn f() { 3.toString(10,10) }"),
        ("E0102", "fn f() { 3.to_string(2) }"),
        ("E0102", "fn f() { [[1]].flat(1,2) }"),
        ("E0111", "fn f() { [[1]].flat(false) }"),
        ("E0111", "fn f() -> List<Int> { [[1]].flat(-1) }"),
        ("E0111", "fn f() -> List<String> { [[1]].flat(99999999) }"),
    ] {
        let checked = analyze("test.oki", source);
        assert!(
            checked.diagnostics.iter().any(|d| d.code == code),
            "{source}: {:?}",
            checked.diagnostics
        );
    }
}
