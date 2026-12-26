//! Scripts, entry-point effects, error recovery and the short concurrency forms.
use aether::fixer::apply_fixes;
use aether::{analyze, analyze_file_with_mode};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "orkalio-script-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    /// Standard output of `orkalio run --strict` for a program that must succeed.
    fn output(&self, source: &str) -> String {
        fs::write(self.0.join("app.oki"), source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .args(["run", "--strict"])
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(result.status.success(), "{source}\n{result:?}");
        assert!(
            result.stderr.is_empty(),
            "a console run prints only the program output: {result:?}"
        );
        String::from_utf8(result.stdout).unwrap()
    }
    /// Standard output, standard error and exit code of a program that must stop with an error.
    fn failure(&self, source: &str) -> (String, String, Option<i32>) {
        fs::write(self.0.join("app.oki"), source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .args(["run", "--strict"])
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{source}\n{result:?}");
        (
            String::from_utf8(result.stdout).unwrap(),
            String::from_utf8(result.stderr).unwrap(),
            result.status.code(),
        )
    }
    /// Diagnostic codes for a source file, checked in both modes.
    fn codes(&self, source: &str) -> Vec<String> {
        fs::write(self.0.join("app.oki"), source).unwrap();
        let normal = codes_of(&analyze_file_with_mode(self.0.join("app.oki"), false).unwrap());
        let strict = codes_of(&analyze_file_with_mode(self.0.join("app.oki"), true).unwrap());
        assert_eq!(normal, strict, "{source}");
        normal
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn codes_of(out: &aether::CompileOutput) -> Vec<String> {
    out.diagnostics.iter().map(|d| d.code.clone()).collect()
}

fn hint(source: &str) -> String {
    let out = analyze("app.oki", source);
    assert_eq!(out.diagnostics.len(), 1, "{source}: {:#?}", out.diagnostics);
    out.diagnostics[0].hint.clone().unwrap_or_default()
}

#[test]
fn top_level_statements_run_in_order_next_to_declarations() {
    let w = Workspace::new();
    let out = w.output(
        r#"
model Item { name: String  price: Int }
fn total(items: List<Item>) -> Int { items.map((i) => i.price).sum() }

let items = [Item(name: "pan", price: 3), Item(name: "café", price: 5)]
let mut count = 0
for item in items {
  count += 1
  print("{count}. {item.name}")
}
if total(items) > 5 { print("total {total(items)}") } else { print("poco") }
let mut n = 3
while n > 0 { n -= 1 }
print(n)
match items.first() {
  Some(first) => print(first.name)
  None => print("vacío")
}

test "suma" { assert total([Item(name: "x", price: 2)]) == 2 }
"#,
    );
    assert_eq!(out, "1. pan\n2. café\ntotal 8\n0\npan\n");
}

#[test]
fn the_entry_point_needs_no_uses_clause_but_other_functions_do() {
    let w = Workspace::new();
    // Top-level statements and an explicit main both perform effects freely.
    assert_eq!(w.output("time.wait(1)\nprint(\"listo\")"), "listo\n");
    assert_eq!(
        w.output("fn main() { time.wait(1) print(rand.int(1, 1)) }"),
        "1\n"
    );
    // A declared effect list on main keeps working and may be incomplete.
    assert_eq!(
        w.output("fn main() uses [time] { time.wait(1) let c = channel<Int>(1) print(c.send(2)) }"),
        "ok(true)\n"
    );
    // The effects of a callee still reach the entry point without being written.
    assert_eq!(
        w.output("fn nap() -> Int uses [time] { time.wait(1) 7 }\nprint(nap())"),
        "7\n"
    );
    // Functions with callers keep the explicit contract.
    assert_eq!(
        w.codes("fn nap() { time.wait(1) }\nnap()"),
        vec!["E0201".to_string()]
    );
    assert_eq!(
        w.codes("fn nap() { time.wait(1) }\nfn main() { nap() }"),
        vec!["E0201".to_string()]
    );
    // An imported module cannot hide effects behind a function named main.
    fs::write(w.0.join("lib.oki"), "fn main() { time.wait(1) }").unwrap();
    assert_eq!(
        w.codes("import \"./lib.oki\"\nfn start() { print(1) }"),
        vec!["E0201".to_string()]
    );
}

#[test]
fn one_mistake_gives_one_message() {
    let w = Workspace::new();
    for (source, code) in [
        // A broken signature does not report the body or the calls that follow.
        ("fn add(a, b) {\n  a + b\n}\nprint(add(2, 3))", "E0010"),
        // A broken statement does not report every token left on the line.
        (
            "fn main() {\n  let p = {name: \"Ana\", age: 30}\n  print(p)\n}",
            "E0018",
        ),
        ("let total = = 5\nprint(total)", "E0018"),
        ("let xs = [1, 2\nprint(xs)", "E0010"),
        ("print(1)\n}\nprint(2)", "E0012"),
        ("class Persona {\n  nombre: String\n}\nprint(1)", "E0012"),
    ] {
        assert_eq!(w.codes(source), vec![code.to_string()], "{source}");
    }
    // Independent mistakes on different lines are all reported in one pass.
    assert_eq!(
        w.codes("fn a(x) { x }\nfn b(y) { y }\nprint(1)"),
        vec!["E0010".to_string(), "E0010".to_string()]
    );
    // A mistake the parser fully understood keeps the semantic checks.
    let codes = w.codes("const a = 1\nprint(b)");
    assert!(codes.contains(&"E0030".to_string()) && codes.contains(&"E0105".to_string()));
}

#[test]
fn messages_name_the_orkalio_way() {
    for (source, expected) in [
        ("for i in range(3) { print(i) }", "0..n"),
        ("println(\"hola\")", "print(value)"),
        ("console.log(\"hola\")", "print(value)"),
        ("let n = 5\nprint(str(n))", "to_string()"),
        ("sleep(100)", "time.wait"),
        ("let ok2 = True", "true and false"),
        (
            "let mut c = 3\nfn f() -> Int { c }\nprint(f())",
            "with a fixed value",
        ),
        (
            "let a = b + 1\nlet mut b = 2\nprint(a)",
            "declared further down",
        ),
        ("fn add(a, b) { a + b }", "a: Int"),
        ("let p = {name: \"Ana\"}", "{\"name\": value}"),
        ("let a = true\nif a and a { print(1) }", "&&"),
        (
            "let n = 1\nif n < 1 { print(1) } elif n < 2 { print(2) }",
            "else if",
        ),
        ("return 5", "inside a function"),
    ] {
        let hint = hint(source);
        assert!(hint.contains(expected), "{source}: {hint}");
    }
    let out = analyze("app.oki", "fn add(a, b) { a + b }");
    assert_eq!(out.diagnostics[0].message, "Parameter 'a' needs a type");
    let out = analyze("app.oki", "let xs = [1, 2\nprint(xs)");
    assert_eq!(out.diagnostics[0].message, "Expected ']', found 'print'");
}

#[test]
fn fix_never_swaps_a_name_for_a_different_function() {
    // `range` is not a misspelling of `rand`: it is the range of another language.
    let source = "fn main() {\n  for i in range(3) { print(i) }\n}\n";
    let report = apply_fixes("app.oki", source);
    assert_eq!(report.source, source.replace("range(3)", "0..3"));
    assert_eq!(report.remaining_errors, 0);
    for source in [
        "fn main() { print(suma(1), Map()) }",
        "fn main() { let xs = [1] print(xs.mop((x) => x)) }",
        "fn main() { let total = 1 print(tot) }",
    ] {
        assert_eq!(apply_fixes("app.oki", source).source, source);
    }
    // Real typos are still repaired: a swapped pair, a dropped or a wrong letter.
    for (typo, fixed) in [("toatl", "total"), ("totl", "total"), ("totak", "total")] {
        let report = apply_fixes(
            "app.oki",
            &format!("fn main() {{ let total = 1 print({typo}) }}"),
        );
        assert_eq!(
            report.source,
            format!("fn main() {{ let total = 1 print({fixed}) }}")
        );
        assert_eq!(report.remaining_errors, 0);
    }
    let report = apply_fixes("app.oki", "let mut i = 0\ni++\ni--\nprint(i)");
    assert_eq!(report.source, "let mut i = 0\ni += 1\ni -= 1\nprint(i)");
    assert_eq!(report.remaining_errors, 0);
}

#[test]
fn a_model_written_with_braces_is_repaired_into_a_call() {
    let model = "model Item { name: String, tags: Map<String, Int> }\n";
    let braces = format!(
        "{model}let tea = Item {{ name: \"Tea\", tags: {{\"hot\": 1}} }}\nprint(tea.name)\n"
    );
    let found = analyze("app.oki", &braces);
    assert_eq!(codes_of(&found), ["E0018"]);
    assert!(found.diagnostics[0]
        .message
        .contains("'Item' is created with parentheses"));
    let report = apply_fixes("app.oki", &braces);
    assert_eq!(
        report.source,
        format!("{model}let tea = Item(name: \"Tea\", tags: {{\"hot\": 1}})\nprint(tea.name)\n")
    );
    assert_eq!(report.remaining_errors, 0);
    // A block after a name in capitals is left alone.
    let block =
        "enum Light { Red, Green }\nlet now = Light.Red\nif now == Light.Red { print(\"stop\") }\n";
    assert_eq!(codes_of(&analyze("app.oki", block)), Vec::<String>::new());
}

#[test]
fn a_text_shows_values_as_print_does() {
    let w = Workspace::new();
    let out = w.output(
        r#"
model Item { name: String, price: Float }
enum Size { Small, Large(Int) }
fn wrap<T>(x: T) -> String { "<{x}>" }
let item = Item(name: "Tea", price: 4.5)
let failed: Result<Int, String> = err("bad")
let names = ["a"]
print("{item} {[10, 20]} {names} {some(3)} {failed} {Size.Small} {Size.Large(2)}")
print("{item.name} {item.price} {1 + 1} {true}")
print(wrap(item), wrap(3), wrap("s"))
"#,
    );
    assert_eq!(
        out,
        "{name: \"Tea\", price: 4.5} [10, 20] [\"a\"] some(3) err(\"bad\") Small Large(2)\n\
         Tea 4.5 2 true\n<{name: \"Tea\", price: 4.5}> <3> <s>\n"
    );
}

#[test]
fn syntax_from_other_languages_gets_a_way_out() {
    for (source, expected) in [
        (
            "enum Shape { Circle(Float), Rect(Float, Float) }",
            "Group them in a model",
        ),
        (
            "enum Shape { Rect(width: Float, height: Float) }",
            "Group them in a model",
        ),
        (
            "model R { w: Float }\nenum Shape { Rect(R) }\nfn f(s: Shape) -> Float { match s { Shape.Rect(w, h) => w } }",
            "Name the whole value",
        ),
        (
            "fn greet(n: String) -> String { n }\nprint(\"say {greet(\"Ana\")}\")",
            "A quote inside {...} ends the text",
        ),
        (
            "fn greet(n: String) -> String { n }\nlet said = \"say {greet(\"Ana\")}\"",
            "A quote inside {...} ends the text",
        ),
        (
            "test \"t\" { match some(3) { some(v) => assert v == 3\n none => {} } }",
            "put it inside braces",
        ),
    ] {
        assert!(hint(source).contains(expected), "{source}: {}", hint(source));
    }
    // The escaped quote the hint names is accepted.
    let w = Workspace::new();
    assert_eq!(
        w.output(
            "fn greet(n: String) -> String { \"hi \" + n }\nprint(\"say {greet(\\\"Ana\\\")}\")\n"
        ),
        "say hi Ana\n"
    );
    // A finding made twice is reported once.
    let twice = "let mut sent = 0\nfn bump() { sent += 1 }\nbump()\n";
    assert_eq!(w.codes(twice), ["E0105"]);
}

#[test]
fn print_shows_values_as_they_are_written() {
    let w = Workspace::new();
    let out = w.output(
        r#"
model P { n: String }
enum Estado { Listo, Cancelado(String) }
print(ok(5))
print(err("mal"))
print(some("x"))
print(none)
print([P(n: "a")], ["A", "B"])
print({"a": [1.5, 2], "con espacio": [3]})
print(Estado.Listo)
print(Estado.Cancelado("duplicado"))
print("texto {1 + 1}", 3, true)
"#,
    );
    assert_eq!(
        out,
        "ok(5)\nerr(\"mal\")\nsome(\"x\")\nnone\n[{n: \"a\"}] [\"A\", \"B\"]\n{a: [1.5, 2], \"con espacio\": [3]}\nListo\nCancelado(\"duplicado\")\ntexto 2 3 true\n"
    );
}

#[test]
fn tasks_return_plain_values_and_use_default_limits() {
    let w = Workspace::new();
    let out = w.output(
        r#"
let doble = (n) => {
  time.wait(2)
  n * 2
}
print(parallel.map([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], doble))
print(parallel.map([3, 1, 3], 2, 1000, doble))
print(parallel.settle([3, 0], (id) => {
  if id == 0 { return err("id inválido") }
  ok(id)
}))
print(parallel.all([() => 1, () => 2]))
print(parallel.any([() => err("no"), () => "sí"]))
print(parallel.race([() => { time.wait(40) "lento" }, () => "rápido"], 500))

let mensajes = channel<String>()
spawn { mensajes.send("hola") }
print(mensajes.receive())

let silenciosa = spawn { time.wait(1) }
print(silenciosa.join())
let valor = spawn { 41 + 1 }
print(valor.join())

let avisos = channel<Int>(2)
avisos.send(7)?
print(parallel.select([avisos]))
"#,
    );
    assert_eq!(
        out,
        "ok([2, 4, 6, 8, 10, 12, 14, 16, 18, 20])\nok([6, 2, 6])\nok([ok(3), err(\"id inválido\")])\nok([1, 2])\nok(\"sí\")\nok(\"rápido\")\nok(\"hola\")\nok(true)\nok(42)\nok(7)\n"
    );
    // The default pool runs eight callbacks at a time.
    let out = w.output(
        r#"
fn peak() -> Int uses [server.tasks, time] {
  let active = channel<Int>(64)
  let seen = parallel.map([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12], (n) => {
    active.send(n)?
    time.wait(20)
    n
  })
  let mut waiting = 0
  while active.receive(1).is_ok() { waiting += 1 }
  waiting
}
print(peak())
"#,
    );
    assert_eq!(out, "12\n");
    // Type rules still apply to plain results and to the optional arguments.
    for (source, code) in [
        (
            "let xs: List<String> = parallel.map([1], (n) => n).unwrap()",
            "E0111",
        ),
        ("print(parallel.map([1], 2, (n) => n))", "E0102"),
        ("print(parallel.all())", "E0102"),
        ("print(parallel.map([1], (n) => err(404)))", "E0111"),
        (
            "let t = spawn { 1 }\nlet b: Bool = t.join().unwrap()",
            "E0111",
        ),
        ("let c = channel<Int>()\nc.send(\"x\")", "E0111"),
    ] {
        assert!(w.codes(source).contains(&code.to_string()), "{source}");
    }
}

#[test]
fn the_reference_examples_run_as_written() {
    let blocks: Vec<&str> = aether::spec::AETHER_AGENT_SPEC
        .split("```aether\n")
        .skip(1)
        .filter_map(|rest| rest.split("```").next())
        .collect();
    let w = Workspace::new();
    let start = blocks.iter().find(|b| b.contains("model Item")).unwrap();
    assert_eq!(
        w.output(start),
        "Tea: 4.5\nCup: 9\nTotal: 16.335\nFound Tea\nthree\nlarge 42\nok(5) err(\"3 is odd\")\n5\n"
    );
    let tasks = blocks.iter().find(|b| b.contains("parallel.map")).unwrap();
    assert_eq!(
        w.output(tasks),
        "ok([100, 200, 300])\nok([100, 200])\nok(\"hello\")\nok(true)\n"
    );
}

#[test]
fn the_short_reference_keeps_the_language_and_leaves_out_the_catalogues() {
    let read = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let (full, core) = (read(&["spec"]), read(&["spec", "--core"]));
    for heading in [
        "## Start here",
        "## Core Rules",
        "## Lambdas and generics",
        "## Concurrency",
        "## Programs, servers and builds",
    ] {
        assert!(core.contains(heading), "{heading}");
    }
    for heading in ["## Backend APIs", "## UI Primitives", "## CLI & MCP"] {
        assert!(
            full.contains(heading) && !core.contains(heading),
            "{heading}"
        );
    }
    assert!(
        core.contains("orkalio spec`"),
        "it names the full reference"
    );
    assert!(
        core.len() * 2 < full.len(),
        "{} of {}",
        core.len(),
        full.len()
    );
}

#[test]
fn mixing_main_with_top_level_statements_is_explained_once() {
    let w = Workspace::new();
    let source = "fn main() { print(\"a\") }\nprint(\"b\")\n";
    assert_eq!(w.codes(source), ["E0100"]);
    assert!(hint(source).contains("Keep one starting point"));
}

#[test]
fn hints_teach_the_documented_spelling() {
    for (source, expected) in [
        ("print(\"a\".upper())", "to_upper"),
        ("print(\"a\".strip())", "trim"),
        ("print([1].length())", "len"),
        ("let mut xs = [1]\nxs.append(2)", "push"),
    ] {
        assert!(
            hint(source).contains(expected),
            "{source}: {}",
            hint(source)
        );
    }
    let w = Workspace::new();
    let file = w.0.join("app.oki");
    fs::write(
        &file,
        "fn half(n: Int) -> Result<Int, String> { ok(n / 2) }",
    )
    .unwrap();
    let out = analyze_file_with_mode(&file, true).unwrap();
    let hints: Vec<_> = out
        .diagnostics
        .iter()
        .filter_map(|d| d.hint.clone())
        .collect();
    assert!(hints.iter().any(|h| h.contains("floor()")), "{hints:?}");
}

#[test]
fn habits_from_other_languages_are_repaired_into_a_running_program() {
    // `var` is read as `let mut`, so a later assignment adds no second message.
    let source =
        "const name = \"Ana\"\nvar age = 30\nage++\nif age === 31 { print(\"Hi \" + name) }\n";
    let report = apply_fixes("app.oki", source);
    assert_eq!(
        report.source,
        "let name = \"Ana\"\nlet mut age = 30\nage += 1\nif age == 31 { print(\"Hi \" + name) }\n"
    );
    assert_eq!(report.remaining_errors, 0);
    assert_eq!(Workspace::new().output(&report.source), "Hi Ana\n");
}

#[test]
fn an_imported_file_cannot_run_statements_of_its_own() {
    let w = Workspace::new();
    fs::write(
        w.0.join("util.oki"),
        "fn double(n: Int) -> Int { n * 2 }\nprint(\"loaded\")\n",
    )
    .unwrap();
    assert_eq!(w.codes("import \"./util\"\nprint(double(4))\n"), ["E0048"]);
    fs::write(w.0.join("util.oki"), "fn double(n: Int) -> Int { n * 2 }\n").unwrap();
    assert_eq!(w.output("import \"./util\"\nprint(double(4))\n"), "8\n");
}

#[test]
fn a_failed_comparison_reports_the_expression_and_both_values() {
    let w = Workspace::new();
    fs::write(
        w.0.join("app.oki"),
        "fn double(n: Int) -> Int { n * 2 }\n\
         test \"numbers\" { assert double(2) == 5 }\n\
         test \"lists\" { assert [1, 2].map(double) != [2, 4] }\n\
         test \"other conditions\" { assert double(2) > 10 }\n\
         test \"own message\" { assert double(2) == 5, \"custom\" }\n\
         test \"passes\" {\n  assert double(2) == 4\n  assert double(2) != 5\n}\n",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .args(["test", "--strict"])
        .current_dir(&w.0)
        .output()
        .unwrap();
    assert!(!result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    for expected in [
        "Assertion failed: double(2) == 5\n          left:  4\n          right: 5\n",
        "Assertion failed: [1, 2].map(double) != [2, 4]\n          left:  [2, 4]\n          right: [2, 4]\n",
        "  FAIL  other conditions\n        Assertion failed: double(2) > 10\n",
        "  FAIL  own message\n        custom\n",
        "  PASS  passes\n",
        "1 passed, 4 failed",
    ] {
        assert!(text.contains(expected), "{expected:?} not in:\n{text}");
    }
    assert!(!text.contains("__ae_"), "{text}");
}

#[test]
fn hints_cover_service_calls_c_style_loops_null_and_map_mutation() {
    let service = "service Numbers { fn health() -> String { \"ok\" } }\n";
    let source = format!("{service}test \"h\" {{ assert health() == \"ok\" }}\n");
    assert!(hint(&source).contains("Call it as 'Numbers.health(...)'"));
    let report = apply_fixes("app.oki", &source);
    assert!(report.source.contains("assert Numbers.health() == \"ok\""));
    assert_eq!(report.remaining_errors, 0);

    let source = "let xs = [1]\nfor (let i = 0; i < 3; i++) { print(i) }\n";
    assert!(hint(source).contains("for i in 0..n"));

    let report = apply_fixes("app.oki", "let age: Option<Int> = null\nprint(age)\n");
    assert_eq!(report.source, "let age: Option<Int> = none\nprint(age)\n");
    assert_eq!(report.remaining_errors, 0);

    let report = apply_fixes("app.oki", "let m = {\"a\": 1}\nm.set(\"b\", 2)\nprint(m)\n");
    assert_eq!(
        report.source,
        "let mut m = {\"a\": 1}\nm.set(\"b\", 2)\nprint(m)\n"
    );
    assert_eq!(report.remaining_errors, 0);
}

#[test]
fn a_top_level_let_with_a_fixed_value_is_visible_everywhere() {
    let w = Workspace::new();
    // Functions, tests and model defaults read it. The order of the lines does not matter.
    let out = w.output(
        r#"
enum Plan { Free, Pro }
model Line {
  name: String
  rate: Float = RATE
}
let SAMPLE = Line(name: "tea")
let LABEL = "VAT {RATE * 100}%"
let RATE = 0.21
let PRICES = [10, 20]
let LIMITS = {"free": 1, "pro": 5}
let PLAN = Plan.Pro
let NOTHING: Option<Int> = none

fn total(price: Float) -> Float { price * (1 + RATE) }
fn shadowed(RATE: Float) -> Float {
  let LABEL = "local"
  RATE * LABEL.len()
}

print(LABEL)
print(total(100.0))
print(SAMPLE.rate)
for price in PRICES { print(total(price)) }
print(LIMITS.get("pro"))
print(PLAN == Plan.Pro)
print(NOTHING)
print(shadowed(2.0))

test "tests read it too" { assert total(100.0) == 121.0 }
"#,
    );
    assert_eq!(
        out,
        "VAT 21%\n121\n0.21\n12.1\n24.2\nsome(5)\ntrue\nnone\n10\n"
    );
    // A file with 'fn main' may declare them next to it.
    assert_eq!(
        w.output("let GREETING = \"hola\"\nfn main() { print(GREETING) }\n"),
        "hola\n"
    );
    // A value that is computed or changes stays with the top-level statements.
    assert_eq!(
        w.output(
            "fn double(n: Int) -> Int { n * 2 }\nlet f = double\nlet mut count = 1\n\
             count += 1\nlet later = count + 1\nprint(f(later))\n"
        ),
        "6\n"
    );
    let hint_for = |source: &str| hint(source);
    assert!(hint_for("let mut c = 3\nfn f() -> Int { c }\nprint(f())").contains("fixed value"));
}

#[test]
fn a_script_variable_may_share_its_name_with_a_built_in() {
    let w = Workspace::new();
    // Everyday names such as 'email', 'max' or 'time' are also built-ins.
    assert_eq!(
        w.output(
            "let email = \"ana@example.com\"\nlet max = 10\nlet time = max + 5\n\
             print(\"{email} {max} {time}\")\n"
        ),
        "ana@example.com 10 15\n"
    );
    // Such a value stays with the top-level statements, and a function is told why.
    let shared =
        "let email = \"ana@example.com\"\nfn to() -> String { \"to \" + email }\nprint(to())\n";
    assert_eq!(w.codes(shared), ["E0105"]);
    assert!(hint(shared).contains("Rename the variable, for example 'email_value'"));
    // A built-in module is never a value on its own.
    let bare = "fn to() -> String { \"to \" + email }\nprint(to())\n";
    assert_eq!(w.codes(bare), ["E0105"]);
    assert!(hint(bare).contains("email.name(...)"));
    // An imported file shares its constants, so it has to choose another name.
    fs::write(w.0.join("config.oki"), "let max = 10\n").unwrap();
    assert_eq!(w.codes("import \"./config\"\nprint(1)\n"), ["E0036"]);
}

#[test]
fn constants_are_shared_between_files() {
    let w = Workspace::new();
    fs::write(
        w.0.join("config.oki"),
        "let BASE = \"https://api.example.com\"\nlet LIMIT = 3\n",
    )
    .unwrap();
    fs::write(
        w.0.join("routes.oki"),
        "import \"./config\"\nlet USERS = \"{BASE}/users\"\n\
         fn path_of(id: Int) -> String { \"{USERS}/{id}\" }\n",
    )
    .unwrap();
    assert_eq!(
        w.output(
            "import \"./routes\"\nimport \"./config\" as cfg\n\
             let TOP = cfg.LIMIT * 2\nfn main() {\n  print(path_of(7))\n  print(TOP)\n}\n"
        ),
        "https://api.example.com/users/7\n6\n"
    );
    // An imported file still cannot run statements of its own.
    fs::write(
        w.0.join("routes.oki"),
        "let mut hits = 0\nfn path_of() -> Int { 1 }\n",
    )
    .unwrap();
    assert_eq!(
        w.codes("import \"./routes\"\nprint(path_of())\n"),
        ["E0048"]
    );
}

#[test]
fn a_constant_cannot_change_and_a_counter_is_still_repaired() {
    let source = "let RATE = 0.21\nlet TAGS = [1]\nfn change() {\n  RATE = 0.5\n  TAGS.push(2)\n}\nchange()\n";
    let out = analyze("app.oki", source);
    assert_eq!(codes_of(&out), ["E0112", "E0112"]);
    for d in &out.diagnostics {
        assert!(d.suggested_fixes.is_empty(), "{d:?}");
        assert!(d.hint.as_deref().unwrap().contains("every function shares"));
    }
    // At the top level the same mistake is a counter that needs 'let mut'.
    let report = apply_fixes(
        "app.oki",
        "let total = 0\nfor n in [1, 2] { total = total + n }\nprint(total)\n",
    );
    assert!(report.source.starts_with("let mut total = 0\n"));
    assert_eq!(report.remaining_errors, 0);

    let w = Workspace::new();
    assert_eq!(w.codes("let a = 1\nlet a = 2\nprint(a)\n"), ["E0100"]);
    assert_eq!(
        w.codes("let double = 4\nfn double(n: Int) -> Int { n * 2 }\nprint(double(1))\n"),
        ["E0100"]
    );
}

#[test]
fn an_ignored_result_is_an_error_and_let_underscore_discards_it() {
    let w = Workspace::new();
    let save =
        "fn save(n: Int) -> Result<Int, String> { if n < 0 { return err(\"negative\") } ok(n) }\n";
    for (body, count) in [
        ("save(1)\n", 1),
        ("fn quiet() { save(1) }\nquiet()\n", 1),
        ("if true { save(1) } else { save(2) }\n", 2),
        ("for n in 0..2 { save(n) }\n", 1),
        ("let t = spawn { save(1) }\nt.join()\n", 1),
        // Used, passed on, handled or dropped on purpose.
        ("let r = save(1)\nprint(r)\n", 0),
        (
            "fn pass() -> Result<Int, String> { save(1)?\n save(2) }\nprint(pass())\n",
            0,
        ),
        (
            "match save(1) { Ok(n) => print(n), Err(e) => print(e) }\n",
            0,
        ),
        (
            "let _ = save(1)\nlet _ = save(2)\nlet _ = if true { save(3) } else { save(4) }\n",
            0,
        ),
        ("print([1, 2].map((n) => save(n)))\n", 0),
    ] {
        let codes = w.codes(&format!("{save}{body}"));
        assert_eq!(codes, vec!["E0123"; count], "{body}");
    }
    assert_eq!(
        w.output(&format!(
            "{save}let _ = save(-1)\nlet _ = save(2)\nprint(\"done\")\n"
        )),
        "done\n"
    );
    // A test repairs it with '.unwrap()', so a failed step fails the test where it happens.
    let source = format!("{save}test \"steps\" {{\n  save(1)\n  assert save(2) == ok(2)\n}}\n");
    let report = apply_fixes("app.oki", &source);
    assert!(
        report.source.contains("  save(1).unwrap()\n"),
        "{}",
        report.source
    );
    assert_eq!(report.remaining_errors, 0);
    // The services and pages written by 'api' and 'page' handle their own results.
    assert!(w
        .codes("model Task {\n  title: String\n  done: Bool = false\n}\napi Task { crud }\npage Home {\n  title \"Tasks\"\n  input \"New\" -> Task.create\n  for task in Task.all {\n    checkbox task.done\n    text task.title\n  }\n}\n")
        .is_empty());
}

#[test]
fn a_failed_program_stops_with_one_clear_line() {
    let w = Workspace::new();
    let save = "fn save(n: Int) -> Result<Int, String> { if n < 0 { return err(\"negative: {n}\") } ok(n) }\n";
    // '?' in the main program passes a success on and stops at the first failure.
    for program in [
        format!("{save}print(save(1)?)\nsave(-1)?\nprint(\"unreachable\")\n"),
        format!(
            "{save}fn main() {{\n  print(save(1)?)\n  save(-1)?\n  print(\"unreachable\")\n}}\n"
        ),
    ] {
        let (out, err, code) = w.failure(&program);
        assert_eq!(
            (out.as_str(), err.as_str(), code),
            ("1\n", "error: negative: -1\n", Some(1))
        );
    }
    let (out, err, code) =
        w.failure("let xs: List<Int> = []\nprint(\"start\")\nprint(xs.first().unwrap())\n");
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        (
            "start\n",
            "error: unwrap failed: the value is none\n",
            Some(1)
        )
    );
    let (_, err, _) =
        w.failure("fn first(xs: List<Int>) -> Option<Int> { xs.first() }\nprint(first([])?)\n");
    assert_eq!(err, "error: a value is missing (none)\n");
    // Elsewhere '?' still needs a function that returns Result or Option.
    assert_eq!(
        w.codes(&format!("{save}fn helper() {{ save(1)? }}\nhelper()\n")),
        ["E0401"]
    );
    assert_eq!(
        w.codes(&format!("{save}test \"t\" {{ save(1)? }}\n")),
        ["E0401"]
    );
}

#[test]
fn a_client_bundle_leaves_out_the_constants_it_does_not_read() {
    let w = Workspace::new();
    fs::write(
        w.0.join("app.oki"),
        r#"
let TITLE = "Shop"
let INTERNAL = "server-only-value"
let TAGS = ["new", "sale"]

service Shop {
  fn tags() -> Result<List<String>, String> uses [net] {
    if INTERNAL.is_empty() { return err("no key") }
    ok(TAGS)
  }
}

view Home() uses [ui] {
  render {
    Column {
      Text(TITLE)
      for tag in TAGS { Text(tag) }
    }
  }
}

route "/" -> Home

test "the service reads both" { assert Shop.tags() == ok(["new", "sale"]) }
"#,
    )
    .unwrap();
    let run = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .args(args)
            .current_dir(&w.0)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
    };
    run(&["test", "--strict"]);
    run(&[
        "build", "app.oki", "--target", "all", "--strict", "--minify", "--out", "dist",
    ]);
    let read = |path: &str| fs::read_to_string(w.0.join(path)).unwrap();
    let (web, mobile, server) = (
        read("dist/web/app.js"),
        read("dist/mobile/App.tsx"),
        read("dist/server/server.mjs"),
    );
    for client in [&web, &mobile] {
        assert!(
            client.contains("const TITLE=\"Shop\";") || client.contains("const TITLE = \"Shop\";")
        );
        assert!(client.contains("const TAGS=") || client.contains("const TAGS = "));
        assert!(!client.contains("server-only-value"));
    }
    assert!(
        server.contains("const INTERNAL=\"server-only-value\";")
            || server.contains("const INTERNAL = \"server-only-value\";")
    );
}

#[test]
fn the_orkalio_names_reach_the_same_routes_and_settings() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let w = Workspace::new();
    for path in ["/_orkalio/mine", "/_aether/mine"] {
        let taken = format!("service S {{ @get \"{path}\" fn f() -> String {{ \"a\" }} }}");
        assert_eq!(w.codes(&taken), ["E0138"], "{path}");
    }
    fs::write(
        w.0.join("app.oki"),
        "model Task {\n  title: String\n}\n\napi Task {\n  crud\n}\n",
    )
    .unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .args(["build", "app.oki", "--target", "server"])
        .current_dir(&w.0)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".into());
    let mut server = Command::new(&runtime)
        .arg("dist/server/server.mjs")
        .current_dir(&w.0)
        .env("PORT", "0")
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("ORKALIO_DB_MEMORY", "1")
        .env_remove("AETHER_DB_MEMORY")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
    let port = lines
        .by_ref()
        .take(30)
        .map_while(Result::ok)
        .find_map(|line| {
            let tail = line.split("http://localhost:").nth(1)?;
            let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u16>().ok()
        });
    let client = port.map(|port| {
        let script = format!(
            r#"
const base = "http://127.0.0.1:{port}";
const json = async (path, init) => {{
  const res = await fetch(base + path, init);
  return [res.status, await res.json()];
}};
const post = (body) => ({{ method: "POST", headers: {{ "content-type": "application/json" }}, body: JSON.stringify(body) }});
const same = (a, b) => {{ if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(JSON.stringify(a) + " != " + JSON.stringify(b)); }};

const [status, health] = await json("/_orkalio/health");
same([status, health.ok], [200, true]);
same((await json("/_aether/health"))[0], 200);
same((await json("/_orkalio/openapi.json"))[1].openapi, "3.1.0");
const [, made] = await json("/api/tasks", post({{ title: "write" }}));
same(made.title, "write");
const [, listed] = await json("/_orkalio/rpc/TaskApi/list", post({{ args: [] }}));
same(listed.result.value.map((t) => t.title), ["write"]);

const [missing, why] = await json("/tasks", post({{ title: "lost" }}));
same(missing, 404);
same(why.error, "No route for POST /tasks");
same(why.routes.includes("POST /api/tasks"), true);

await new Promise((resolve, reject) => {{
  const ws = new WebSocket("ws://127.0.0.1:{port}/_orkalio/ws?channel=news");
  ws.onopen = () => {{ ws.close(); resolve(); }};
  ws.onerror = () => reject(new Error("the socket did not open"));
  setTimeout(() => reject(new Error("the socket timed out")), 3000);
}});
"#
        );
        Command::new(&runtime)
            .args(["-e", &script])
            .output()
            .unwrap()
    });
    let _ = server.kill();
    let _ = server.wait();
    let client = client.expect("the server printed its address");
    assert!(client.status.success(), "{client:?}");
    assert!(
        !w.0.join(".smoke-data").exists() && !w.0.join(".aether-data").exists(),
        "ORKALIO_DB_MEMORY=1 keeps the data in memory"
    );
}
