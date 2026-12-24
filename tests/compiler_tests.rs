use aether::codegen::{build_program, test_runner, BuildTarget};
use aether::diagnostic::{diagnostics_to_json, diagnostics_to_json_with_map};
use aether::fixer::{apply_fixes, apply_fixes_file};
use aether::outline::{build_outline_json, build_outline_json_with_map};
use aether::{analyze, analyze_file};

#[test]
fn tasks_example_passes_all_checks_and_tests() {
    let src = include_str!("../examples/tasks.smoke");
    let res = analyze("examples/tasks.smoke", src);
    assert!(
        !res.has_errors(),
        "Expected no errors, got: {:?}",
        res.diagnostics
    );

    let outline = build_outline_json(&res.program, &res.file);
    assert!(outline.contains("\"Task\""));
    assert!(outline.contains("/_aether/rpc/Tasks/create"));
    assert!(outline.contains("\"TaskApp\""));

    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("inline tests failed");
    assert!(ok, "Inline tests failed:\n{}", output);
    assert!(output.contains("\"passed\": 3"));
}

#[test]
fn broken_boundary_emits_structured_ai_diagnostics_and_fixes() {
    let src = include_str!("../examples/broken_boundary.smoke");
    let res = analyze("examples/broken_boundary.smoke", src);
    assert!(res.has_errors());

    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(
        codes.contains(&"E0201"),
        "Expected missing effect E0201, got {:?}",
        codes
    );
    assert!(
        codes.contains(&"E0301"),
        "Expected boundary error E0301, got {:?}",
        codes
    );
    assert!(
        codes.contains(&"E0108"),
        "Expected invalid bind E0108, got {:?}",
        codes
    );
    assert!(
        codes.contains(&"E0104"),
        "Expected unknown route view E0104, got {:?}",
        codes
    );

    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(json.contains("\"suggested_fixes\""));
    assert!(json.contains("uses [db.write]"));
    assert!(json.contains("bind text"));
    assert!(json.contains("BrokenView"));
}

#[test]
fn builds_all_three_targets_cleanly() {
    let src = include_str!("../examples/tasks.smoke");
    let res = analyze("examples/tasks.smoke", src);
    assert!(!res.has_errors());

    let out = std::env::temp_dir().join(format!("aether_build_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let artifacts = build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    assert_eq!(artifacts.len(), 9); // tsconfig.json, server.mjs, index.html, app.js, styles.css, App.tsx, smoke-runtime.js, package.json, app.json

    let server_js = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(server_js.contains("/_aether/rpc/"));
    assert!(server_js.contains("const Tasks ="));

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web_js.contains("function mount_TaskApp"));
    assert!(web_js.contains("__ae_rpc(\"Tasks\", \"create\""));

    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile_tsx.contains("from \"react-native\""));
    assert!(mobile_tsx.contains("export default function TaskApp()"));

    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn ai_anti_habit_diagnostics_auto_heal_to_clean_code() {
    let messy_llm_code = r#"
model Item {
  id: String
  name: String
}

service Items {
  async function create(name: String) -> Result<Item, String> {
    const item = Item(id: uid(), name: name)
    if name === "" {
      return err("empty")
    } else if name !== "ok" {
      db.insert("Item", item)
    }
    ok(item)
  }
}
"#;
    let report = apply_fixes("messy.ae", messy_llm_code);
    assert!(
        report.applied.len() >= 5,
        "Expected >= 5 auto-fixes, got {}: {:?}",
        report.applied.len(),
        report.applied
    );
    assert_eq!(
        report.remaining_errors, 0,
        "Expected 0 remaining errors after auto-fix! Result:\n{}",
        report.source
    );
    assert!(report.source.contains("fn create"));
    assert!(report.source.contains("let item ="));
    assert!(report.source.contains("uses [db.write]"));
    assert!(report.source.contains("name == \"\""));
    assert!(report.source.contains("name != \"ok\""));
}

#[test]
fn early_return_inside_if_works_at_runtime() {
    let src = r#"
fn classify(n: Int) -> String {
  if n < 0 {
    return "neg"
  }
  if n == 0 {
    return "zero"
  }
  "pos"
}

test "early returns work properly" {
  assert classify(-5) == "neg"
  assert classify(0) == "zero"
  assert classify(7) == "pos"
}
"#;
    let res = analyze("early_ret.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Early return test failed:\n{}", output);
}

// ---- Paso 0 tests ----

#[test]
fn interpolation_fix_does_not_corrupt_file() {
    let src = r#"fn greet(name: String) -> String {
  "¡Hola, {naem}!"
}
"#;
    let report = apply_fixes("interp.ae", src);
    assert_eq!(
        report.remaining_errors, 0,
        "Expected 0 errors after fix, got:\n{}",
        report.source
    );
    assert!(
        report.source.starts_with("fn greet(name: String)"),
        "Byte 0 was corrupted:\n{}",
        report.source
    );
    assert!(
        report.source.contains("\"¡Hola, {name}!\""),
        "Interpolation was not fixed cleanly:\n{}",
        report.source
    );

    // Escaped string with interpolation typo must not corrupt file either
    let escaped_src = "fn greet(name: String) -> String {\n  \"line1\\n{naem}\"\n}\n";
    let escaped_report = apply_fixes("escaped.ae", escaped_src);
    assert!(
        escaped_report.source.starts_with("fn greet"),
        "Escaped interpolation corrupted byte 0:\n{}",
        escaped_report.source
    );
    assert_eq!(escaped_report.source, escaped_src);
}

#[test]
fn state_shadowing_rejected() {
    let src = r#"
view Counter uses [ui] {
  state count: Int = 0
  derived doubled = count * 2

  fn bad_param(count: Int) -> Int {
    count + 1
  }

  fn bad_let() -> Int {
    let doubled = 10
    doubled
  }

  render {
    Text(text: "{count}")
  }
}
"#;
    let res = analyze("shadow.ae", src);
    let e0109_count = res.diagnostics.iter().filter(|d| d.code == "E0109").count();
    assert_eq!(
        e0109_count, 2,
        "Expected 2 E0109 shadowing errors, got: {:?}",
        res.diagnostics
    );
}

#[test]
fn newline_separates_call_and_index() {
    let src = r#"
fn compute(x: Int) -> Int {
  let a = x
  (a + 1)
}

fn chain(xs: List<Int>) -> Int {
  let ys = xs
    .filter((n) => n > 1)
  ys.len()
}

test "newline separates postfix parens but keeps dot chains" {
  assert compute(5) == 6
  assert chain([1, 2, 3]) == 2
}
"#;
    let res = analyze("newline.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Newline test failed:\n{}", output);
}

#[test]
fn server_only_fn_not_emitted_to_client() {
    let src = r#"
model Note {
  id: String
  body: String
}

fn secret_db_helper(id: String) -> Option<Note> uses [db.read] {
  db.find("Note", id)
}

fn shared_format(s: String) -> String {
  s.trim()
}

view NoteView uses [ui] {
  render {
    Text(text: shared_format("hi"))
  }
}
"#;
    let res = analyze("filter_fn.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let out = std::env::temp_dir().join(format!("aether_filter_fn_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");

    let server_js = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();

    assert!(server_js.contains("function secret_db_helper("));
    assert!(server_js.contains("hasOwnProperty.call(__aetherServices"));
    assert!(!web_js.contains("function secret_db_helper("));
    assert!(web_js.contains("function shared_format("));
    assert!(!mobile_tsx.contains("function secret_db_helper("));
    assert!(mobile_tsx.contains("function shared_format("));

    let _ = std::fs::remove_dir_all(&out);
}

// ---- U4 tests ----

#[test]
fn question_mark_returns_err_instead_of_throwing() {
    let src = r#"
model Box {
  id: String
  qty: Int
}

fn positive(n: Int) -> Result<Int, String> {
  if n <= 0 {
    return err("must be positive: {n}")
  }
  ok(n)
}

fn add_positives(a: Int, b: Int) -> Result<Int, String> {
  let x = positive(a)?
  let y = positive(b)?
  ok(x + y)
}

fn nested_arg_try(a: Int, b: Int) -> Result<Int, String> {
  ok(positive(a)? * 10 + positive(b)?)
}

fn sum_all_positives(nums: List<Int>) -> Result<Int, String> {
  let mut total = 0
  for n in nums {
    total = total + positive(n)?
  }
  ok(total)
}

fn find_box_qty(id: String) -> Result<Int, String> uses [db.read] {
  let b = db.find("Box", id).ok_or("Box not found: {id}")?
  ok(b.qty)
}

fn opt_double(x: Option<Int>) -> Option<Int> {
  let v = x?
  some(v * 2)
}

test "question mark propagates Err and None cleanly" {
  let r1 = add_positives(2, 3)
  assert r1.is_ok()
  assert r1.unwrap() == 5

  let r2 = add_positives(2, -7)
  assert r2.is_err()
  let msg = match r2 {
    Ok(_) => ""
    Err(e) => e
  }
  assert msg == "must be positive: -7"

  let r3 = nested_arg_try(3, -1)
  assert r3.is_err()

  let r4 = sum_all_positives([1, 2, -4, 5])
  assert r4.is_err()
  let msg4 = match r4 {
    Ok(_) => ""
    Err(e) => e
  }
  assert msg4 == "must be positive: -4"

  let r5 = find_box_qty("missing-1")
  assert r5.is_err()
  let msg5 = match r5 {
    Ok(_) => ""
    Err(e) => e
  }
  assert msg5 == "Box not found: missing-1"

  db.insert("Box", Box(id: "b1", qty: 9))
  let r6 = find_box_qty("b1")
  assert r6.is_ok()
  assert r6.unwrap() == 9

  assert opt_double(some(4)).unwrap() == 8
  assert opt_double(None).is_none()
}
"#;
    let res = analyze("try_op.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "? test failed:\n{}", output);
}

#[test]
fn return_inside_let_match_exits_function() {
    let src = r#"
fn double_if_ok(r: Result<Int, String>) -> Result<Int, String> {
  let v = match r {
    Ok(x) => x
    Err(e) => return err("wrapped: {e}")
  }
  ok(v * 2)
}

test "return inside let-match exits enclosing function" {
  let a = double_if_ok(ok(21))
  assert a.is_ok()
  assert a.unwrap() == 42

  let b = double_if_ok(err("boom"))
  assert b.is_err()
  let msg = match b {
    Ok(_) => ""
    Err(e) => e
  }
  assert msg == "wrapped: boom"
}
"#;
    let res = analyze("let_match_ret.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "let-match return test failed:\n{}", output);
}

#[test]
fn question_mark_misuse_is_rejected() {
    let src = r#"
fn bad_plain(r: Result<Int, String>) -> Int {
  r?
}

fn bad_lambda(xs: List<Result<Int, String>>) -> Result<List<Int>, String> {
  ok(xs.map((r) => r?))
}

fn helper(x: Int) -> Int { x }

fn bad_iife_return(r: Result<Int, String>) -> Result<Int, String> {
  ok(helper(match r {
    Ok(v) => v
    Err(e) => return err(e)
  }))
}
"#;
    let res = analyze("bad_try.ae", src);
    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"E0401"), "Expected E0401, got {:?}", codes);
    assert!(codes.contains(&"E0402"), "Expected E0402, got {:?}", codes);
    assert!(codes.contains(&"E0404"), "Expected E0404, got {:?}", codes);
}

// ---- U2 tests ----

#[test]
fn enum_match_is_exhaustive_error() {
    let src = r#"
enum OrderStatus {
  Confirmed
  Shipped
  Cancelled(String)
}

fn label(s: OrderStatus) -> String {
  match s {
    OrderStatus.Confirmed => "ok"
    OrderStatus.Cancelled(r) => r
  }
}
"#;
    let res = analyze("enum_exh.ae", src);
    assert!(res.has_errors(), "Expected E0120 hard error");
    let e0120 = res
        .diagnostics
        .iter()
        .find(|d| d.code == "E0120")
        .expect("Expected E0120 diagnostic");
    assert!(
        e0120.message.contains("OrderStatus.Shipped"),
        "Expected E0120 to name OrderStatus.Shipped, got: {}",
        e0120.message
    );
}

#[test]
fn enum_runtime_roundtrip() {
    let src = r#"
enum Tab { Shop, Orders }

enum OrderStatus {
  Confirmed
  Shipped
  Cancelled(String)
}

model Parcel {
  id: String
  status: OrderStatus = OrderStatus.Confirmed
}

fn describe_status(s: OrderStatus) -> String {
  match s {
    OrderStatus.Confirmed => "Confirmado"
    OrderStatus.Shipped => "Enviado"
    OrderStatus.Cancelled(reason) => "Cancelado: {reason}"
  }
}

test "enum equality, payload, values(), model default, and DB roundtrip" {
  assert Tab.Shop == Tab.Shop
  assert Tab.Shop != Tab.Orders
  assert Tab.values().len() == 2

  let p1 = Parcel(id: "p1")
  assert p1.status == OrderStatus.Confirmed
  assert describe_status(p1.status) == "Confirmado"

  let p2 = Parcel(id: "p2", status: OrderStatus.Cancelled("Sin stock"))
  db.insert("Parcel", p2)
  let loaded = db.find("Parcel", "p2").unwrap()
  assert describe_status(loaded.status) == "Cancelado: Sin stock"
  assert describe_status(OrderStatus.Shipped) == "Enviado"
}
"#;
    let res = analyze("enum_rt.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let outline = build_outline_json(&res.program, &res.file);
    assert!(outline.contains("\"enums\""));
    assert!(outline.contains("\"OrderStatus\""));
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Enum runtime test failed:\n{}", output);
}

#[test]
fn enum_ai_habits_autofix() {
    let src = r#"
enum Tab { Shop, Orders }

fn describe(t: Tab) -> String {
  if t == Tab::Shop {
    return "s"
  }
  match t {
    Shop => "shop"
    Orders => "orders"
  }
}
"#;
    let report = apply_fixes("enum_fix.ae", src);
    assert_eq!(
        report.remaining_errors, 0,
        "Expected 0 errors after autofix, got:\n{}",
        report.source
    );
    assert!(report.source.contains("Tab.Shop"));
    assert!(report.source.contains("Tab.Orders"));
}

#[test]
fn literal_match_requires_wildcard() {
    let src = r#"
fn grade(x: Int) -> String {
  match x {
    1 => "one"
    2 => "two"
  }
}
"#;
    let res = analyze("lit_match.ae", src);
    assert!(res.has_errors());
    assert!(
        res.diagnostics.iter().any(|d| d.code == "E0120"),
        "Expected E0120 for non-exhaustive literal match, got: {:?}",
        res.diagnostics
    );
}

// ---- U3 tests ----

#[test]
fn unknown_component_and_prop_autofix() {
    let src = r#"
view App uses [ui] {
  render {
    Page(title: "Demo") {
      Buton(labl: "Click me")
    }
  }
}
"#;
    let report = apply_fixes("ui_typo.ae", src);
    assert_eq!(
        report.remaining_errors, 0,
        "Expected 0 errors after cascading autofix, got:\n{}",
        report.source
    );
    assert!(report.source.contains("Button(label: \"Click me\")"));
}

#[test]
fn component_contract_errors() {
    let src = r#"
view BadCard(title: String, count: Int) uses [ui] {
  render {
    Card {
      Text(text: "{title}: {count}")
    }
  }
}

view Root uses [ui] {
  render {
    Page(title: "Root") {
      BadCard(title: "Hi") {
        Text(text: "extra child")
      }
    }
  }
}

route "/" -> BadCard
"#;
    let res = analyze("comp_err.ae", src);
    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"E0132"), "Expected E0132, got {:?}", codes);
    assert!(codes.contains(&"E0134"), "Expected E0134, got {:?}", codes);
    assert!(codes.contains(&"E0136"), "Expected E0136, got {:?}", codes);
}

#[test]
fn component_builds_on_web_and_mobile() {
    let src = r#"
model Product {
  id: String
  name: String
  price_cents: Int
}

view ProductCard(product: Product, busy: Bool, on_add: Action) uses [ui] {
  derived label = "+ Agregar {product.name}"
  render {
    Card(padding: 14, variant: "product") {
      Text(text: product.name)
      Price(cents: product.price_cents)
      Button(label: label, disabled: busy, on_click: on_add)
    }
  }
}

view ShopApp uses [ui] {
  state items: List<Product> = []
  state busy: Bool = false

  fn add_item(p: Product) uses [ui] {
    ui.toast("Added {p.name}")
  }

  render {
    Page(title: "Shop") {
      for p in items {
        ProductCard(product: p, busy: busy, on_add: () => add_item(p), key: p.id)
      }
    }
  }
}

route "/" -> ShopApp
"#;
    let res = analyze("comp_build.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_comp_build_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(
        web_js.contains("function __view_ProductCard("),
        "Web bundle missing __view_ProductCard"
    );
    assert!(
        web_js.contains("mount_ShopApp("),
        "Web bundle should mount ShopApp"
    );

    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(
        mobile_tsx.contains("export default function ShopApp()"),
        "Mobile bundle should export ShopApp even when ProductCard is declared first"
    );
    assert!(
        mobile_tsx.contains("function __view_ProductCard("),
        "Mobile bundle missing __view_ProductCard"
    );

    // Verify web bundle passes node --check
    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .expect("node --check failed to run");
    assert!(
        check.status.success(),
        "node --check failed on web/app.js: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    let _ = std::fs::remove_dir_all(&out);
}

// ---- U1 tests ----

#[test]
fn typeck_rejects_obvious_mismatches() {
    let src = r#"
model Task {
  id: String
  title: String
  qty: Int = 1
}

fn bad_checks(t: Task) -> Result<Int, String> uses [db.read] {
  let x: Int = "hello"
  let y = 1
  y = 2
  let bad_title = t.titel
  let bad_with = t.with(qyt: 3)
  let bad_meth = t.title.contains("a")
  let bad_len = t.title.length
  let bad_tbl = db.count("Taks")
  let bad_ctor = Task(id: 5, title: true)
  if "not a bool" {
    return ok(x)
  }
  let found = db.find("Task", "1")?
  ok(found.qty + bad_tbl)
}
"#;
    let res = analyze("probe.ae", src);
    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"E0110"), "Expected E0110, got {:?}", codes);
    assert!(codes.contains(&"E0111"), "Expected E0111, got {:?}", codes);
    assert!(codes.contains(&"E0112"), "Expected E0112, got {:?}", codes);
    assert!(codes.contains(&"E0113"), "Expected E0113, got {:?}", codes);
    assert!(codes.contains(&"E0114"), "Expected E0114, got {:?}", codes);
    assert!(codes.contains(&"E0115"), "Expected E0115, got {:?}", codes);
    assert!(codes.contains(&"E0403"), "Expected E0403, got {:?}", codes);

    // Check deterministic fixes
    let e0110 = res
        .diagnostics
        .iter()
        .find(|d| d.code == "E0110" && d.message.contains("titel"))
        .unwrap();
    assert_eq!(e0110.suggested_fixes[0].replacement, "title");

    let e0112 = res.diagnostics.iter().find(|d| d.code == "E0112").unwrap();
    assert_eq!(e0112.suggested_fixes[0].replacement, "mut ");

    let e0115 = res.diagnostics.iter().find(|d| d.code == "E0115").unwrap();
    assert_eq!(e0115.suggested_fixes[0].replacement, "\"Task\"");

    let e0403 = res.diagnostics.iter().find(|d| d.code == "E0403").unwrap();
    assert!(e0403.suggested_fixes[0].replacement.contains(".ok_or("));
}

#[test]
fn typeck_types_lambda_params() {
    let src = r#"
model Product {
  id: String
  category: String
}

fn bad_filter(items: List<Product>) -> List<Product> {
  items.filter((p) => p.categry == "x")
}
"#;
    let res = analyze("lambda_ty.ae", src);
    let e0110 = res
        .diagnostics
        .iter()
        .find(|d| d.code == "E0110")
        .expect("Expected E0110 on typo inside lambda param");
    assert_eq!(e0110.suggested_fixes[0].replacement, "category");
}

#[test]
fn typeck_is_silent_on_showcases() {
    for path in ["examples/tasks.smoke", "apps/todo.ae", "apps/shop.ae"] {
        let res = analyze_file(path).unwrap_or_else(|e| panic!("Failed to load {}: {}", path, e));
        assert!(
            res.diagnostics.is_empty(),
            "Expected 0 diagnostics on {}, got: {:#?}",
            path,
            res.diagnostics
        );
    }
}

// ---- Audit regression tests (Fable 5.2 v0.3 review) ----

#[test]
fn lowering_let_match_and_if_self_shadowing_works() {
    let src = r#"
enum Shape {
  Circle(Int)
  Square(Int)
}

fn unwrap_or_bail(r: Result<Int, String>) -> Result<Int, String> {
  let v = match r {
    Ok(v) => v
    Err(e) => return err(e)
  }
  ok(v + 1)
}

fn double_dim(s: Shape) -> Int {
  let r = match s {
    Shape.Circle(r) => r * 2
    Shape.Square(r) => r * 4
  }
  r
}

fn shadow_if(c: Bool, n: Int) -> Int {
  let x = if c {
    let x = n * 2
    x
  } else {
    0
  }
  x
}

test "lowered let-match and let-if with same inner binding name work" {
  assert unwrap_or_bail(ok(9)).unwrap() == 10
  assert unwrap_or_bail(err("no")).is_err()
  assert double_dim(Shape.Circle(5)) == 10
  assert double_dim(Shape.Square(3)) == 12
  assert shadow_if(true, 7) == 14
  assert shadow_if(false, 7) == 0
}
"#;
    let res = analyze("lower_shadow.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Lowered shadowing test failed:\n{}", output);
}

#[test]
fn same_scope_redeclaration_and_js_reserved_words_rejected() {
    let src = r#"
model Student {
  class: String
  new: Bool
}

fn bad(name: String) -> Int {
  let name = name.trim()
  let x = 1
  let x = 2
  let default = 3
  x + default + len(name)
}
"#;
    let res = analyze("reserved_redecl.ae", src);
    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(
        codes.iter().filter(|c| **c == "E0036").count() >= 3,
        "Expected >= 3 E0036 reserved-word errors, got {:?}",
        res.diagnostics
    );
    assert!(
        codes.iter().filter(|c| **c == "E0100").count() >= 2,
        "Expected >= 2 E0100 same-scope redeclaration errors, got {:?}",
        res.diagnostics
    );
}

#[test]
fn structural_equality_and_includes_on_enums_models_lists() {
    let src = r#"
enum Shape {
  Point
  Circle(Int)
}

model Box {
  id: String
  qty: Int
}

test "structural ==, !=, and .includes() work on payloads, options, models, and lists" {
  assert Shape.Circle(1) == Shape.Circle(1)
  assert Shape.Circle(1) != Shape.Circle(2)
  assert some(42) == some(42)
  assert some(42) != None
  assert Box(id: "a", qty: 2) == Box(id: "a", qty: 2)
  assert Box(id: "a", qty: 2) != Box(id: "a", qty: 3)
  assert [1, 2, 3] == [1, 2, 3]
  assert [1, 2] != [1, 3]
  assert [Shape.Circle(1), Shape.Point].includes(Shape.Circle(1))
  assert ![Shape.Circle(1)].includes(Shape.Circle(9))
  assert "hello world".includes("world")
}
"#;
    let res = analyze("struct_eq.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Structural equality test failed:\n{}", output);
}

#[test]
fn async_service_call_in_derived_or_render_rejected() {
    let src = r#"
service Api {
  fn count() -> Int uses [net] {
    42
  }
}

view BadApp uses [ui, net] {
  state n: Int = 0
  derived remote = Api.count()

  fn refresh() uses [net] {
    n = Api.count()
  }

  render {
    Page(title: "Test") {
      Text("{Api.count()}")
      Button(label: "Go", on_click: () => refresh())
    }
  }
}
"#;
    let res = analyze("sync_rpc.ae", src);
    let e0304_count = res.diagnostics.iter().filter(|d| d.code == "E0304").count();
    assert_eq!(
        e0304_count, 2,
        "Expected 2 E0304 errors (derived + render), got {:?}",
        res.diagnostics
    );
}

#[test]
fn parameterless_child_view_emits_and_recursion_rejected() {
    let valid_src = r#"
view Header() uses [ui] {
  render {
    Heading("Welcome")
  }
}

view MainApp() uses [ui] {
  render {
    Page(title: "Main") {
      Header()
    }
  }
}

route "/" -> MainApp
"#;
    let res = analyze("zero_arg_comp.ae", valid_src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_zero_comp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(web_js.contains("function __view_Header("));
    assert!(mobile_tsx.contains("function __view_Header("));
    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(check.status.success());
    let _ = std::fs::remove_dir_all(&out);

    let rec_src = r#"
view A() uses [ui] {
  render {
    B()
  }
}
view B() uses [ui] {
  render {
    A()
  }
}
route "/" -> A
"#;
    let rec_res = analyze("rec.ae", rec_src);
    assert!(
        rec_res.diagnostics.iter().any(|d| d.code == "E0135"),
        "Expected E0135 for cyclic views, got {:?}",
        rec_res.diagnostics
    );
}

#[test]
fn interpolation_escapes_trailing_tokens_and_negative_patterns() {
    let good_src = r#"
fn path_for(name: String) -> String {
  "C:\\{name}"
}

fn literal_brace() -> String {
  "literal \{name}"
}

fn sign(n: Int) -> String {
  match n {
    -1 => "minus one"
    0 => "zero"
    _ => "other"
  }
}

test "escaped backslash before interpolation, escaped brace, and negative match pattern" {
  assert path_for("Alice") == "C:\\Alice"
  let lb = literal_brace()
  assert lb == "literal \{name}"
  assert len(lb) == 14 && !lb.includes("\\")
  assert sign(-1) == "minus one"
  assert sign(0) == "zero"
  assert sign(5) == "other"
}
"#;
    let res = analyze("interp_neg.ae", good_src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Interp/neg test failed:\n{}", output);

    let bad_src = r#"
fn broken(a: Int, b: Int) -> String {
  "{a b}"
}
fn broken_json() -> String {
  "json: {\"k\": 1}"
}
"#;
    let bad_res = analyze("bad_interp.ae", bad_src);
    let e0020_count = bad_res
        .diagnostics
        .iter()
        .filter(|d| d.code == "E0020")
        .count();
    assert_eq!(
        e0020_count, 2,
        "Expected 2 E0020 errors for invalid interpolations, got {:?}",
        bad_res.diagnostics
    );
}

#[test]
fn typeck_catches_missing_return_pattern_mismatch_immut_push_and_ui_props() {
    let src = r#"
model Item {
  id: String
  qty: Int
}

fn missing_ret(n: Int) -> Int {
  let x = n + 1
}

fn bad_pattern(o: Option<Int>) -> Int {
  match o {
    Ok(v) => v
    Err(_) => 0
  }
}

fn bad_immut(xs: List<Int>, it: Item) {
  let ys: List<Int> = [1]
  ys.push(2)
  xs.push(3)
  it.qty = 5
}

view BadUi uses [ui] {
  state n: Int = 0

  fn inc(id: String) {
    n = n + len(id)
  }

  render {
    Page(title: "Bad") {
      Column(gap: "wide") {
        Input(value: bind n)
        Text(text: 5, muted: "yes")
        Button(label: "Bad1", on_click: n)
        Button(label: "Bad2", on_click: inc)
      }
    }
  }
}
"#;
    let res = analyze("typeck_strict.ae", src);
    let e0111 = res.diagnostics.iter().filter(|d| d.code == "E0111").count();
    let e0112 = res.diagnostics.iter().filter(|d| d.code == "E0112").count();
    assert!(
        e0111 >= 7,
        "Expected >= 7 E0111 errors (missing return, pattern mismatch, UI props & arity), got {}: {:?}",
        e0111,
        res.diagnostics
    );
    assert!(
        e0112 >= 3,
        "Expected >= 3 E0112 errors (immut push + param push + field mutation), got {}: {:?}",
        e0112,
        res.diagnostics
    );
}

#[test]
fn splash_modal_specrow_and_time_wait_compile_cleanly() {
    let src = r#"
view DemoOverlay uses [ui, time] {
  state splash_on: Bool = true
  state modal_on: Bool = false

  on_mount {
    time.wait(500)
    splash_on = false
  }

  fn close() {
    modal_on = false
  }

  render {
    Page(title: "Overlay Demo") {
      Splash(title: "Hello", subtitle: "Booting...", badge: "v0.3", visible: splash_on) {
        Button(label: "Skip", on_click: () => { splash_on = false })
      }
      Modal(open: modal_on, title: "Specs", subtitle: "Details", on_close: close) {
        SpecRow(label: "Weight", value: "245 g")
      }
    }
  }
}

route "/" -> DemoOverlay
"#;
    let res = analyze("overlay.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_overlay_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(web_js.contains("ae-splash"));
    assert!(web_js.contains("ae-modal-backdrop"));
    assert!(web_js.contains("ae-spec-row"));
    assert!(web_js.contains("await time.wait(500)"));
    assert!(mobile_tsx.contains("styles.splashOverlay"));
    assert!(mobile_tsx.contains("styles.specRow"));

    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(check.status.success());

    let _ = std::fs::remove_dir_all(&out);
}

// ---- v0.4 feature tests ----

#[test]
fn ui_match_if_let_and_math_builtins_compile_and_check_exhaustiveness() {
    let good_src = r#"
enum Mode {
  List
  Detail(String)
}

fn calc_whole(n: Int) -> Int {
  let a = floor(n / 10)
  let b = ceil(2.3)
  let c = round(2.6)
  max(min(abs(-a), 10), b + c - 6)
}

fn unwrap_greeting(opt: Option<String>) -> String {
  if let Some(name) = opt {
    "Hi {name}"
  } else {
    "Hi guest"
  }
}

view RenderControlFlow uses [ui] {
  state mode: Mode = Mode.List
  state picked: Option<String> = some("Aether")

  render {
    Page(title: "Control Flow") {
      match mode {
        Mode.List => {
          Text("Listing")
        }
        Mode.Detail(label) => {
          Heading(label)
        }
      }
      if let Some(name) = picked {
        Badge(text: name, tone: "accent")
      } else {
        Text("Nothing picked")
      }
    }
  }
}

route "/" -> RenderControlFlow

test "if let expressions and math builtins work at runtime" {
  assert unwrap_greeting(some("David")) == "Hi David"
  assert unwrap_greeting(None) == "Hi guest"
  assert calc_whole(49) == 4
  assert floor(3.9) == 3
  assert ceil(3.1) == 4
  assert round(3.5) == 4
  assert abs(-7) == 7
  assert min(3, 9) == 3
  assert max(3, 9) == 9
}
"#;
    let res = analyze("ui_cf.ae", good_src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Inline test failed:\n{}", output);

    let out = std::env::temp_dir().join(format!("aether_v04_cf_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(check.status.success(), "web/app.js failed node --check");
    let _ = std::fs::remove_dir_all(&out);

    let bad_src = r#"
enum Mode { A, B }
view BadRender uses [ui] {
  state m: Mode = Mode.A
  render {
    Page(title: "Bad") {
      match m {
        Mode.A => Text("only A")
      }
    }
  }
}
"#;
    let bad = analyze("bad_ui_match.ae", bad_src);
    assert!(
        bad.diagnostics.iter().any(|d| d.code == "E0120"),
        "Expected E0120 in render match, got: {:?}",
        bad.diagnostics
    );
}

#[test]
fn multi_file_imports_resolve_and_report_exact_file_errors() {
    let dir = std::env::temp_dir().join(format!("aether_v04_imports_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    std::fs::write(
        dir.join("models.ae"),
        "model User {\n  id: String\n  name: String\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("helpers.ae"),
        "import \"./models.ae\"\nfn greet_user(u: User) -> String {\n  \"Hello {u.name}\"\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.ae"),
        "import \"./models.ae\"\nimport \"./helpers.ae\"\ntest \"multi-file works\" {\n  let u = User(id: \"1\", name: \"Ada\")\n  assert greet_user(u) == \"Hello Ada\"\n}\n",
    )
    .unwrap();

    let res = analyze_file(dir.join("main.ae")).expect("analyze_file failed");
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    assert_eq!(res.files.entries.len(), 3);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("tests failed");
    assert!(ok, "Multi-file test failed:\n{}", output);

    std::fs::write(
        dir.join("broken_child.ae"),
        "fn oops() -> Int {\n  \"wrong type\"\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("entry_broken.ae"),
        "import \"./broken_child.ae\"\n",
    )
    .unwrap();
    let bad = analyze_file(dir.join("entry_broken.ae")).expect("analyze_file failed");
    assert!(bad.has_errors());
    let json = diagnostics_to_json_with_map(&bad.files, &bad.diagnostics);
    assert!(
        json.contains("broken_child.ae"),
        "Expected JSON diagnostic to point to broken_child.ae, got:\n{}",
        json
    );

    std::fs::write(dir.join("missing.ae"), "import \"./does_not_exist.ae\"\n").unwrap();
    let miss = analyze_file(dir.join("missing.ae")).expect("analyze_file failed");
    assert!(
        miss.diagnostics.iter().any(|d| d.code == "E0041"),
        "Expected E0041, got: {:?}",
        miss.diagnostics
    );

    std::fs::write(dir.join("cyc_a.ae"), "import \"./cyc_b.ae\"\n").unwrap();
    std::fs::write(dir.join("cyc_b.ae"), "import \"./cyc_a.ae\"\n").unwrap();
    let cyc = analyze_file(dir.join("cyc_a.ae")).expect("analyze_file failed");
    assert!(
        cyc.diagnostics.iter().any(|d| d.code == "E0040"),
        "Expected E0040, got: {:?}",
        cyc.diagnostics
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stateful_components_and_slot_children_build_web_and_mobile() {
    let src = r#"
view Frame(title: String) uses [ui] {
  render {
    Card(padding: 14) {
      Heading(title)
      Slot()
    }
  }
}

view CounterBox(label: String, on_change: Action) uses [ui] {
  state count: Int = 0
  state note: String = ""

  on_mount {
    count = 1
  }

  fn bump() uses [ui] {
    count = count + 1
    on_change()
  }

  render {
    Column(gap: 8) {
      Text("{label}: {count}")
      Input(value: bind note, placeholder: "Note")
      Button(label: "+1", on_click: bump)
    }
  }
}

view HostApp uses [ui] {
  state total: Int = 0

  fn on_child_bump() {
    total = total + 1
  }

  render {
    Page(title: "Stateful & Slot") {
      Frame(title: "Total bumps: {total}") {
        CounterBox(label: "Clicks", on_change: on_child_bump, key: "box-1")
      }
    }
  }
}

route "/" -> HostApp
"#;
    let res = analyze("stateful_slot.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_v04_slot_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web_js.contains("__compCtx.states"));
    assert!(web_js.contains("__p_safe.children"));

    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile_tsx.contains("function __view_CounterBox("));
    assert!(mobile_tsx.contains("<__Views.Frame"));
    assert!(mobile_tsx.contains("{children}"));

    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(check.status.success(), "web/app.js syntax error");

    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn multi_route_with_dynamic_params_builds_and_validates_params() {
    let src = r#"
view HomePage() uses [ui] {
  fn open_item() uses [ui] {
    ui.navigate("/item/42")
  }
  render {
    Page(title: "Home") {
      Button(label: "Open #42", on_click: open_item)
    }
  }
}

view ItemPage(id: String) uses [ui] {
  fn go_back() uses [ui] {
    ui.back()
  }
  render {
    Page(title: "Item {id}") {
      Heading("Item {id}")
      Button(label: "Back", on_click: go_back)
    }
  }
}

route "/" -> HomePage
route "/item/:id" -> ItemPage
"#;
    let res = analyze("multi_route.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_v04_route_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web_js.contains("__ae_routes"));
    assert!(web_js.contains("/item/:id"));
    assert!(web_js.contains("mount_ItemPage"));

    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile_tsx.contains("routeStack"));
    assert!(mobile_tsx.contains("/item/:id"));

    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(check.status.success(), "web/app.js syntax error");
    let _ = std::fs::remove_dir_all(&out);

    let bad_route = r#"
view Detail(slug: String) uses [ui] {
  render { Text(slug) }
}
route "/item/:id" -> Detail
"#;
    let bad = analyze("bad_route.ae", bad_route);
    assert!(
        bad.diagnostics.iter().any(|d| d.code == "E0132"),
        "Expected E0132 for mismatched route param, got: {:?}",
        bad.diagnostics
    );
}

#[test]
fn sqlite_and_hmac_auth_enforce_roles_and_block_client_secrets() {
    let bad_client = r#"
view Hacker uses [ui, secrets] {
  fn forge() uses [secrets] {
    let _t = auth.issue_token("x", "admin")
  }
  render { Text("nope") }
}
"#;
    let bad = analyze("bad_secret.ae", bad_client);
    assert!(
        bad.diagnostics.iter().any(|d| d.code == "E0301"),
        "Expected E0301 for secrets in view, got: {:?}",
        bad.diagnostics
    );

    let src = r#"
model Note {
  id: String
  text: String
}

service Vault {
  fn login(role: String) -> Result<String, String> uses [secrets, net] {
    ok(auth.issue_token("u-42", role))
  }

  fn whoami() -> Result<String, String> uses [auth.user, net] {
    ok("{auth.user.id}:{auth.user.role}")
  }

  fn add_secret(text: String) -> Result<Note, String> uses [db.write, auth.admin, net] {
    let n = Note(id: uid(), text: text)
    db.insert("Note", n)
    ok(n)
  }

  fn list_secrets() -> Result<List<Note>, String> uses [db.read, auth.user, net] {
    ok(db.all("Note"))
  }
}

test "auth.user, auth.admin, and HMAC token issue/verify work on SQLite" {
  assert Vault.whoami().is_err()
  assert Vault.add_secret("top").is_err()

  auth.act_as("u-1", "user")
  assert Vault.whoami().unwrap() == "u-1:user"
  assert Vault.add_secret("top").is_err()

  auth.act_as("a-1", "admin")
  assert Vault.whoami().unwrap() == "a-1:admin"
  let created = Vault.add_secret("classified").unwrap()
  assert created.text == "classified"
  assert len(Vault.list_secrets().unwrap()) == 1

  let tok = Vault.login("admin").unwrap()
  assert auth.verify_token(tok).is_some()
  assert auth.verify_token("tampered.token").is_none()
}
"#;
    let res = analyze("vault.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&res.program).expect("test failed");
    assert!(ok, "Vault test failed:\n{}", output);

    let out = std::env::temp_dir().join(format!("aether_v04_vault_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::Server, &out).expect("build server failed");
    let server_js = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(server_js.contains("AsyncLocalStorage"));
    assert!(server_js.contains("createSqliteDb"));
    assert!(server_js.contains("\"Vault.add_secret\": \"admin\""));
    assert!(server_js.contains("\"Vault.whoami\": \"user\""));
    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("server/server.mjs"))
        .output()
        .unwrap();
    assert!(check.status.success(), "server.mjs syntax error");
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn multi_file_outline_and_autofix_resolve_exact_files_and_lines() {
    let dir = std::env::temp_dir().join(format!("aether_v04_fix_outline_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // Child module has 2 auto-fixable issues (const + ===)
    std::fs::write(
        dir.join("child.ae"),
        "model Item {\n  id: String\n  name: String\n}\n\nfn is_same(a: Item, b: Item) -> Bool {\n  const ok_eq = a.id === b.id\n  ok_eq\n}\n",
    )
    .unwrap();
    // Main module imports child and has a UI typo
    std::fs::write(
        dir.join("main.ae"),
        "import \"./child.ae\"\n\nview App uses [ui] {\n  render {\n    Page(title: \"Demo\") {\n      Buton(label: \"Go\")\n    }\n  }\n}\n",
    )
    .unwrap();

    let report = apply_fixes_file(dir.join("main.ae")).expect("apply_fixes_file failed");
    assert_eq!(
        report.remaining_errors, 0,
        "Expected 0 remaining errors after multi-file fix, applied: {:?}",
        report.applied
    );
    assert_eq!(report.files_modified.len(), 2);

    let child_fixed = std::fs::read_to_string(dir.join("child.ae")).unwrap();
    assert!(child_fixed.contains("let ok_eq = a.id == b.id"));
    let main_fixed = std::fs::read_to_string(dir.join("main.ae")).unwrap();
    assert!(main_fixed.contains("Button(label: \"Go\")"));

    // Multi-file outline must report exact local file + line numbers (Item is lines 1..4 in child.ae)
    let res = analyze_file(dir.join("main.ae")).expect("analyze_file failed");
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);
    let outline = build_outline_json_with_map(&res.program, &res.files);
    assert!(
        outline.contains("child.ae"),
        "Outline missing child.ae:\n{}",
        outline
    );
    assert!(
        outline.contains("\"lines\": [\n        1,\n        4\n      ]"),
        "Expected Item to report lines [1, 4] in child.ae, got:\n{}",
        outline
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sequential_state_init_routed_child_view_and_storage_compile_cleanly() {
    let src = r#"
view SharedCard() uses [ui, storage.local] {
  state a: Int = 10
  state b: Int = a * 2
  state flag: String = storage.get("demo_flag")

  fn save() uses [storage.local] {
    storage.set("demo_flag", "{b}")
    flag = storage.get("demo_flag")
  }

  render {
    Card {
      Text("{a} -> {b} ({flag})")
      Button(label: "Save", on_click: save)
    }
  }
}

view Home() uses [ui, storage.local] {
  state x: Int = 3
  state y: Int = x + 4
  render {
    Page(title: "Home") {
      Text("{y}")
      SharedCard()
    }
  }
}

route "/" -> Home
route "/card" -> SharedCard
"#;
    let res = analyze("seq_state.ae", src);
    assert!(!res.has_errors(), "Errors: {:?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_v04_seq_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web_js.contains("state.a = 10;"));
    assert!(web_js.contains("state.b = (state.a * 2);"));
    assert!(web_js.contains("function __view_SharedCard("));
    assert!(web_js.contains("function mount_SharedCard("));

    let server_js = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(server_js.contains("WEB_DIR + path.sep"));

    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile_tsx.contains("state.a = 10;"));
    assert!(mobile_tsx.contains("state.b = (state.a * 2);"));

    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(check.status.success(), "web/app.js syntax error");

    let _ = std::fs::remove_dir_all(&out);
}

// =====================================================================================
// v0.5 Track A: Section 0 fixes, relational SQLite, external interop, module aliases
// =====================================================================================

fn v05_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("aether_v05_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn v05_count(res: &aether::CompileOutput, code: &str) -> usize {
    res.diagnostics.iter().filter(|d| d.code == code).count()
}

fn v05_assert_code(res: &aether::CompileOutput, code: &str, expected: usize) {
    assert_eq!(
        v05_count(res, code),
        expected,
        "Expected {} x {}, got: {:#?}",
        expected,
        code,
        res.diagnostics
    );
}

fn v05_cmd_ok(cmd: &str, args: &[&str]) -> bool {
    std::process::Command::new(cmd)
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// A JS runtime with a built-in SQLite driver (`node:sqlite` or `bun:sqlite`), if any.
fn v05_sqlite_runtime() -> Option<&'static str> {
    if v05_cmd_ok("node", &["-e", "require('node:sqlite')"]) {
        Some("node")
    } else if v05_cmd_ok("bun", &["--version"]) {
        Some("bun")
    } else {
        None
    }
}

/// Runs the inline tests on every storage driver / runtime available on this machine:
/// the auto-detected runtime (SQLite), the JSON driver, and `node:sqlite` + `bun:sqlite`
/// explicitly when installed.
fn v05_run_everywhere(program: &aether::ast::Program, expected_passed: usize) {
    let mut matrix: Vec<Vec<(&str, &str)>> = vec![vec![], vec![("AETHER_DB_DRIVER", "json")]];
    if v05_cmd_ok("node", &["-e", "require('node:sqlite')"]) {
        matrix.push(vec![("AETHER_TEST_RUNTIME", "node")]);
    }
    if v05_cmd_ok("bun", &["--version"]) {
        matrix.push(vec![("AETHER_TEST_RUNTIME", "bun")]);
        matrix.push(vec![
            ("AETHER_TEST_RUNTIME", "bun"),
            ("AETHER_DB_DRIVER", "json"),
        ]);
    }
    for env in matrix {
        let (ok, output) = test_runner::run_inline_tests_with_env(program, &env)
            .unwrap_or_else(|e| panic!("inline tests crashed with env {:?}:\n{}", env, e));
        assert!(ok, "Inline tests failed with env {:?}:\n{}", env, output);
        assert!(
            output.contains(&format!("\"passed\": {}", expected_passed)),
            "Expected {} passing tests with env {:?}:\n{}",
            expected_passed,
            env,
            output
        );
    }
}

/// A built `server.mjs` running on a random port (`PORT=0`), killed on drop.
struct V05Server {
    child: std::process::Child,
    port: u16,
    log: std::sync::Arc<std::sync::Mutex<String>>,
}

impl V05Server {
    /// Returns `Err(log)` when the process exits before it starts listening.
    fn start(
        runtime: &str,
        script: &std::path::Path,
        envs: &[(&str, &str)],
    ) -> Result<Self, String> {
        use std::io::BufRead;
        let mut cmd = std::process::Command::new(runtime);
        cmd.arg(script)
            .env("PORT", "0")
            // Bind to loopback so the OS never hands out a port that another local
            // program already holds on 127.0.0.1, where the requests below connect.
            .env("ORKALIO_HOST", "127.0.0.1")
            .env_remove("AETHER_DB_MEMORY")
            .env_remove("AETHER_DB_DRIVER")
            .env_remove("AETHER_DB_PATH")
            .env_remove("AETHER_DEV_HOOK")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("failed to spawn server runtime");
        let log = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        for stream in [
            Box::new(stdout) as Box<dyn std::io::Read + Send>,
            Box::new(stderr) as Box<dyn std::io::Read + Send>,
        ] {
            let sink = log.clone();
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(stream)
                    .lines()
                    .map_while(Result::ok)
                {
                    let mut guard = sink.lock().unwrap();
                    guard.push_str(&line);
                    guard.push('\n');
                }
            });
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let snapshot = log.lock().unwrap().clone();
            if let Some(idx) = snapshot.find("http://localhost:") {
                let digits: String = snapshot[idx + "http://localhost:".len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(port) = digits.parse::<u16>() {
                    return Ok(V05Server { child, port, log });
                }
            }
            if let Ok(Some(_)) = child.try_wait() {
                std::thread::sleep(std::time::Duration::from_millis(100));
                return Err(log.lock().unwrap().clone());
            }
            if std::time::Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "timeout waiting for server:\n{}",
                    log.lock().unwrap()
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn request(&self, method: &str, path: &str, body: &str) -> (u16, String) {
        use std::io::{Read, Write};
        let mut stream =
            std::net::TcpStream::connect(("localhost", self.port)).expect("connect to server");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(15)))
            .unwrap();
        let req = format!(
            "{} {} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            method,
            path,
            body.len(),
            body
        );
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let status = raw
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let body = raw
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default();
        (status, body)
    }

    fn rpc(&self, endpoint: &str, body: &str) -> (u16, String) {
        self.request("POST", &format!("/_aether/rpc/{}", endpoint), body)
    }

    fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }
}

impl Drop for V05Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn v05_build_server(src: &str, name: &str, out: &std::path::Path) -> std::path::PathBuf {
    let res = analyze(name, src);
    assert!(
        !res.has_errors(),
        "Errors in {}: {:#?}",
        name,
        res.diagnostics
    );
    let _ = std::fs::remove_dir_all(out);
    build_program(&res.program, BuildTarget::Server, out).expect("server build failed");
    out.join("server/server.mjs")
}

// ---- Section 0: async call-graph inference -------------------------------------------

#[test]
fn v05_async_inference_is_transitive_on_server_and_client() {
    let src = r#"
fn slow_double(x: Int) -> Int uses [time] {
  time.wait(1)
  x * 2
}

fn indirect(x: Int) -> Int uses [time] {
  slow_double(x) + 1
}

fn pure_add(a: Int, b: Int) -> Int {
  a + b
}

service Jobs {
  fn run(x: Int) -> Int uses [time] {
    indirect(x)
  }

  fn fast(x: Int) -> Int {
    pure_add(x, 1)
  }
}

view App uses [ui, net, time] {
  state n: Int = 0

  fn local_wait() uses [time] {
    n = indirect(n)
  }

  fn remote() uses [net] {
    n = Jobs.fast(n)
  }

  render {
    Page(title: "Async") {
      Text(text: "{n}")
      Button(label: "Local", on_click: () => local_wait())
      Button(label: "Remote", on_click: () => remote())
    }
  }
}

route "/" -> App

test "transitive async calls are awaited" {
  assert indirect(3) == 7
  assert Jobs.run(4) == 9
  assert Jobs.fast(1) == 2
  let mut total = 0
  for x in [1, 2, 3] {
    total = total + slow_double(x)
  }
  assert total == 12
  let picked = if slow_double(2) == 4 { indirect(1) } else { 0 }
  assert picked == 3
}
"#;
    let res = analyze("async_graph.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 1);

    let out = v05_dir("async_graph");
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    let server = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(
        server.contains("async function slow_double(x)"),
        "leaf fn must be async"
    );
    assert!(
        server.contains("async function indirect(x)"),
        "transitive fn must be async"
    );
    assert!(server.contains("(await slow_double(x))"));
    assert!(
        server.contains("async run(x)"),
        "service method calling async fn must be async"
    );
    assert!(server.contains("(await indirect(x))"));
    assert!(
        !server.contains("async function pure_add"),
        "sync fns stay sync"
    );
    assert!(
        !server.contains("async fast("),
        "sync service methods stay sync on the server"
    );
    assert!(!server.contains("await pure_add"));

    let web = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web.contains("async function indirect(x)"));
    assert!(web.contains("(await indirect(state.n))"));
    assert!(
        web.contains("(await Jobs.fast(state.n))"),
        "client RPC calls are always awaited"
    );
    assert!(!web.contains("async function pure_add"));

    let mobile = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile.contains("async function indirect(x)"));
    assert!(mobile.contains("(await indirect("));

    for file in ["server/server.mjs", "web/app.js"] {
        let check = std::process::Command::new("node")
            .arg("--check")
            .arg(out.join(file))
            .output()
            .unwrap();
        assert!(check.status.success(), "{} has a syntax error", file);
    }
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn v05_async_call_in_non_handler_lambda_is_rejected() {
    let src = r#"
fn slow(x: Int) -> Int uses [time] {
  time.wait(1)
  x
}

fn bad_map(xs: List<Int>) -> List<Int> uses [time] {
  xs.map((x) => slow(x))
}

fn good_loop(xs: List<Int>) -> List<Int> uses [time] {
  let mut out: List<Int> = []
  for x in xs {
    out.push(slow(x))
  }
  out
}

service Api {
  fn ping() -> Int {
    1
  }
}

view V uses [ui, time, net] {
  state n: Int = slow(1)
  state xs: List<Int> = []

  fn bad_remote() uses [net] {
    xs = xs.map((x) => Api.ping())
  }

  render {
    Page(title: "x") {
      Button(label: "ok", on_click: () => slow(2))
    }
  }
}

route "/" -> V
"#;
    let res = analyze("lambda_async.ae", src);
    v05_assert_code(&res, "E0305", 2);
    v05_assert_code(&res, "E0304", 1);
    let e0305 = res.diagnostics.iter().find(|d| d.code == "E0305").unwrap();
    let json = diagnostics_to_json(&res.file, std::slice::from_ref(e0305));
    assert!(
        json.contains("'for' loop"),
        "E0305 must hint at a for loop: {}",
        json
    );
    assert_eq!(
        res.diagnostics.len(),
        3,
        "Unexpected extra diagnostics: {:#?}",
        res.diagnostics
    );
}

// ---- Section 0: named argument reordering --------------------------------------------

#[test]
fn v05_named_arguments_are_reordered_to_declaration_order() {
    let src = r#"
model Log {
  id: String
  tag: String
}

fn sub(a: Int, b: Int) -> Int {
  a - b
}

fn mark(tag: String, v: Int) -> Int uses [db.write] {
  db.insert("Log", Log(id: uid(), tag: tag))
  v
}

service Arith {
  fn sub(a: Int, b: Int) -> Int {
    a - b
  }

  fn describe(name: String, qty: Int, unit: String) -> String {
    "{qty}{unit} of {name}"
  }
}

view Calc uses [ui, net] {
  state out: Int = 0

  fn apply(a: Int, b: Int) uses [net] {
    out = Arith.sub(b: b, a: a)
  }

  render {
    Page(title: "Calc") {
      Text(text: "{sub(b: 1, a: out)}")
      Button(label: "Go", on_click: () => apply(b: 2, a: 9))
    }
  }
}

route "/" -> Calc

test "named args bind by name" {
  assert sub(b: 1, a: 10) == 9
  assert sub(10, b: 1) == 9
  assert Arith.sub(b: 1, a: 10) == 9
  assert Arith.describe(unit: "kg", name: "rice", qty: 2) == "2kg of rice"
}

test "argument expressions still evaluate in source order" {
  let r = sub(b: mark("first", 1), a: mark("second", 10))
  assert r == 9
  let logs = db.all("Log")
  assert logs[0].tag == "first"
  assert logs[1].tag == "second"
}
"#;
    let res = analyze("named_args.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 2);

    let out = v05_dir("named_args");
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    let server = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(
        !server.contains("sub(1, 10)"),
        "named args must not be emitted positionally in source order"
    );
    let web = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(
        web.contains("sub(state.out, 1)"),
        "top-level fn call in render must be reordered"
    );
    assert!(
        web.contains("apply(9, 2)"),
        "view method call must be reordered"
    );
    assert!(
        web.contains("Arith.sub(a, b)"),
        "service call from the client must be reordered"
    );
    let _ = std::fs::remove_dir_all(&out);

    let bad = analyze(
        "named_bad.ae",
        r#"
fn sub(a: Int, b: Int) -> Int {
  a - b
}

fn unknown() -> Int {
  sub(b: 1, c: 2)
}

fn twice() -> Int {
  sub(1, a: 2)
}
"#,
    );
    v05_assert_code(&bad, "E0102", 2);
    let json = diagnostics_to_json(&bad.file, &bad.diagnostics);
    assert!(json.contains("has no parameter 'c'"));
    assert!(json.contains("more than once"));
}

// ---- Section 0: RPC argument decoders -------------------------------------------------

const V05_NOTES_APP: &str = r#"
enum Level { Low, High }

model Note {
  id: String
  title: String where len(title) > 0
  pinned: Bool = false
  tags: List<String> = []
  level: Level = Level.Low
  meta: Option<String> = none
}

service Notes {
  fn add(note: Note) -> Result<Note, String> uses [db.write] {
    db.insert("Note", note)
    ok(note)
  }

  fn list() -> List<Note> uses [db.read] {
    db.all("Note")
  }

  fn tag(id: String, tags: List<String>, level: Level, meta: Option<String>) -> Int {
    len(tags)
  }

  fn count_pinned(pinned: Bool) -> Int uses [db.read] {
    db.count("Note", pinned: pinned)
  }
}
"#;

#[test]
fn v05_rpc_arguments_are_decoded_and_validated_over_http() {
    let out = v05_dir("rpc_decoders");
    let script = v05_build_server(V05_NOTES_APP, "notes.ae", &out);
    let source = std::fs::read_to_string(&script).unwrap();
    assert!(source.contains("function __ae_decode_Note("));
    assert!(source.contains("function __ae_decode_Level("));
    assert!(source.contains("\"Notes.add\": { arity: 1, result: true"));
    assert!(source.contains("PRAGMA busy_timeout = 5000;"));
    assert!(source.contains("AETHER_DEV_HOOK"));

    let server = V05Server::start("node", &script, &[("AETHER_DB_MEMORY", "1")])
        .unwrap_or_else(|log| panic!("server failed to boot:\n{}", log));

    // Valid model payload: defaults applied, unknown keys stripped.
    let (status, body) = server.rpc(
        "Notes/add",
        r#"{"args":[{"id":"n1","title":"hello","extra":"zzz","__proto__":{"polluted":true}}]}"#,
    );
    assert_eq!(status, 200, "{}", body);
    assert!(body.contains("\"_tag\":\"Ok\""), "{}", body);
    assert!(
        body.contains("\"pinned\":false") && body.contains("\"level\":\"Low\""),
        "{}",
        body
    );
    assert!(
        !body.contains("zzz") && !body.contains("polluted"),
        "unknown keys must be stripped: {}",
        body
    );

    // Result-returning methods reject bad arguments with Err(...), not a crash.
    for (payload, needle) in [
        (
            r#"{"args":[{"id":"n2","title":""}]}"#,
            "Model constraint failed on Note.title",
        ),
        (
            r#"{"args":[{"id":"n2"}]}"#,
            "note.title: missing required field",
        ),
        (
            r#"{"args":[{"id":"n2","title":"t","pinned":"yes"}]}"#,
            "note.pinned: expected Bool, got String",
        ),
        (
            r#"{"args":[{"id":"n2","title":"t","tags":["a",1]}]}"#,
            "note.tags[1]: expected String, got Int",
        ),
        (
            r#"{"args":[{"id":"n2","title":"t","level":"Urgent"}]}"#,
            "'Urgent' is not a variant of Level",
        ),
        (
            r#"{"args":["not a note"]}"#,
            "expected Note object, got String",
        ),
        (r#"{"args":[]}"#, "expected 1 argument(s), got 0"),
    ] {
        let (status, body) = server.rpc("Notes/add", payload);
        assert_eq!(status, 200, "payload {} -> {}", payload, body);
        assert!(
            body.contains("\"_tag\":\"Err\""),
            "payload {} -> {}",
            payload,
            body
        );
        assert!(
            body.contains("Invalid RPC arguments for Notes.add"),
            "payload {} -> {}",
            payload,
            body
        );
        assert!(
            body.contains(needle),
            "payload {} should mention '{}': {}",
            payload,
            needle,
            body
        );
    }

    // Non-Result methods reject bad arguments with HTTP 400.
    for (endpoint, payload, needle) in [
        (
            "Notes/count_pinned",
            r#"{"args":[1]}"#,
            "pinned: expected Bool, got Int",
        ),
        (
            "Notes/count_pinned",
            r#"{"args":[true,false]}"#,
            "expected 1 argument(s), got 2",
        ),
        (
            "Notes/list",
            r#"{"args":["x"]}"#,
            "expected 0 argument(s), got 1",
        ),
        ("Notes/list", r#"{"args":"x"}"#, "'args' must be an array"),
        ("Notes/list", r#"[1,2]"#, "body must be a JSON object"),
        (
            "Notes/tag",
            r#"{"args":["n1",["a"],"Urgent",null]}"#,
            "is not a variant of Level",
        ),
        (
            "Notes/tag",
            r#"{"args":["n1","a","Low",null]}"#,
            "tags: expected List, got String",
        ),
        (
            "Notes/tag",
            r#"{"args":["n1",["a"],"Low",5]}"#,
            "meta: expected String, got Int",
        ),
        (
            "Notes/tag",
            r#"{"args":[1.5,["a"],"Low",null]}"#,
            "id: expected String, got Float",
        ),
    ] {
        let (status, body) = server.rpc(endpoint, payload);
        assert_eq!(status, 400, "{} {} -> {}", endpoint, payload, body);
        assert!(
            body.contains(needle),
            "{} {} should mention '{}': {}",
            endpoint,
            payload,
            needle,
            body
        );
    }
    let (status, body) = server.rpc("Notes/list", "{not json");
    assert_eq!(status, 400, "{}", body);
    assert!(body.contains("Invalid JSON body"));

    // Valid calls still work, with every Option wire form (including plain JSON value) accepted.
    for meta in [
        "null",
        r#"{"_tag":"None"}"#,
        r#"{"_tag":"Some","value":"m"}"#,
        r#""m""#,
    ] {
        let (status, body) = server.rpc(
            "Notes/tag",
            &format!(r#"{{"args":["n1",["a","b"],"High",{}]}}"#, meta),
        );
        assert_eq!((status, body.as_str()), (200, r#"{"result":2}"#));
    }
    let (status, body) = server.rpc("Notes/count_pinned", r#"{"args":[false]}"#);
    assert_eq!((status, body.as_str()), (200, r#"{"result":1}"#));
    let (status, body) = server.rpc("Notes/list", r#"{"args":[]}"#);
    assert_eq!(status, 200);
    assert!(
        body.contains("\"id\":\"n1\"") && !body.contains("n2"),
        "rejected calls must not write: {}",
        body
    );

    // Preserved v0.4 hardening: non-POST RPC -> 405, unknown endpoint -> 404.
    let (status, _) = server.request("GET", "/_aether/rpc/Notes/list", "");
    assert_eq!(status, 405);
    let (status, _) = server.rpc("Notes/nope", r#"{"args":[]}"#);
    assert_eq!(status, 404);

    drop(server);
    let _ = std::fs::remove_dir_all(&out);
}

// ---- Section 0: uid, strict insert, upsert, unknown db methods ------------------------

#[test]
fn v05_uid_is_64_bit_hex() {
    let src = r#"
test "uid shape" {
  let a = uid()
  let b = uid()
  assert len(a) == 16
  assert a != b
  let mut seen: List<String> = []
  for i in [1, 2, 3, 4, 5, 6, 7, 8] {
    let id = uid()
    assert !seen.includes(id)
    seen.push(id)
  }
}
"#;
    let res = analyze("uid.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 1);
    let harness = test_runner::emit_test_harness(&res.program);
    assert!(
        harness.contains("randomBytes(8)"),
        "uid must draw 64 random bits"
    );
}

#[test]
fn v05_insert_is_strict_and_upsert_replaces_on_both_drivers() {
    let model = r#"
model Item {
  id: String
  name: String
  qty: Int = 1
}
"#;
    let passing = format!(
        r#"{}
test "upsert inserts then replaces, keeping insertion order" {{
  db.insert("Item", Item(id: "a", name: "first"))
  db.insert("Item", Item(id: "b", name: "second"))
  let up = db.upsert("Item", Item(id: "a", name: "renamed", qty: 5))
  assert up.name == "renamed"
  db.upsert("Item", Item(id: "c", name: "third"))
  let all = db.all("Item")
  assert len(all) == 3
  assert all[0].id == "a"
  assert all[0].name == "renamed"
  assert all[0].qty == 5
  assert all[2].id == "c"
  assert db.delete("Item", "b")
  assert db.delete("Item", "b") == false
  assert db.count("Item") == 2
}}
"#,
        model
    );
    let res = analyze("upsert.ae", passing);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 1);

    let failing = format!(
        r#"{}
test "duplicate insert must fail" {{
  db.insert("Item", Item(id: "a", name: "first"))
  db.insert("Item", Item(id: "a", name: "clobber"))
}}

test "the original row survives" {{
  db.insert("Item", Item(id: "a", name: "first"))
  assert db.find("Item", "a").unwrap().name == "first"
}}
"#,
        model
    );
    let res = analyze("strict_insert.ae", failing);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    for env in [vec![], vec![("AETHER_DB_DRIVER", "json")]] {
        let (ok, output) =
            test_runner::run_inline_tests_with_env(&res.program, &env).expect("harness crashed");
        assert!(
            !ok,
            "duplicate insert must fail the test (env {:?}):\n{}",
            env, output
        );
        assert!(
            output.contains("duplicate id 'a' in table 'Item'"),
            "env {:?}:\n{}",
            env,
            output
        );
        assert!(
            output.contains("db.upsert"),
            "error should point to db.upsert:\n{}",
            output
        );
        assert!(
            output.contains("\"passed\": 1"),
            "env {:?}:\n{}",
            env,
            output
        );
        assert!(
            output.contains("\"failed\": 1"),
            "env {:?}:\n{}",
            env,
            output
        );
    }
}

#[test]
fn v05_unknown_db_methods_are_compile_errors_with_fixes() {
    let src = r#"
model Note {
  id: String
  title: String
}

service S {
  fn a() -> Option<Note> uses [db.read] {
    db.get("Note", "1")
  }

  fn b() -> List<Note> uses [db.read] {
    db.query("Note")
  }

  fn c() -> Note uses [db.write] {
    db.save("Note", Note(id: "1", title: "t"))
  }

  fn d() uses [db.write] {
    db.reset()
  }
}
"#;
    let res = analyze("db_methods.ae", src);
    v05_assert_code(&res, "E0114", 3);
    v05_assert_code(&res, "E0307", 1);
    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(json.contains("Unknown method 'db.get'"));
    assert!(json.contains("Did you mean 'db.find'?"));
    assert!(json.contains("Did you mean 'db.where'?"));
    assert!(json.contains("Did you mean 'db.upsert'?"));

    let report = apply_fixes("db_methods.ae", src);
    assert!(
        report.applied.len() >= 3,
        "expected the db method fixes to apply: {:?}",
        report.applied
    );
    assert!(report.source.contains("db.find(\"Note\", \"1\")"));
    assert!(report.source.contains("db.where(\"Note\")"));
    assert!(report.source.contains("db.upsert(\"Note\""));
}

// ---- Pillar 1: relational SQLite -------------------------------------------------------

#[test]
fn v05_db_model_and_filter_diagnostics() {
    let src = r#"
model Note {
  id: String
  title: String
  tags: List<String> = []
  rank: Int = 0
  owner: Option<String> = none
}

model Loose {
  name: String
}

model BadId {
  id: Int
  name: String
}

service S {
  fn no_id() -> List<Loose> uses [db.read] {
    db.all("Loose")
  }

  fn bad_id() -> List<BadId> uses [db.read] {
    db.all("BadId")
  }

  fn typo() -> List<Note> uses [db.read] {
    db.where("Note", titel: "x")
  }

  fn non_scalar() -> List<Note> uses [db.read] {
    db.where("Note", tags: ["a"])
  }

  fn dynamic(t: String) -> Int uses [db.read] {
    db.count(t)
  }

  fn wrong_type() -> Option<Note> uses [db.read] {
    db.first("Note", rank: "high")
  }

  fn positional() -> List<Note> uses [db.read] {
    db.where("Note", "x")
  }

  fn missing_effect() -> Int {
    db.count("Note", rank: 1)
  }

  fn fine() -> Int uses [db.read] {
    db.count("Note", owner: none, rank: 2) + db.count("Note", owner: "ada") + len(db.where("Note", title: "t"))
  }
}
"#;
    let res = analyze("db_diag.ae", src);
    v05_assert_code(&res, "E0116", 2);
    v05_assert_code(&res, "E0117", 1);
    v05_assert_code(&res, "E0118", 1);
    v05_assert_code(&res, "E0119", 1);
    v05_assert_code(&res, "E0111", 1);
    v05_assert_code(&res, "E0102", 1);
    v05_assert_code(&res, "E0201", 1);
    assert_eq!(
        res.diagnostics.len(),
        8,
        "Unexpected diagnostics: {:#?}",
        res.diagnostics
    );

    let fixed = apply_fixes("db_diag.ae", src).source;
    assert!(
        fixed.contains("db.where(\"Note\", title: \"x\")"),
        "E0117 autofix:\n{}",
        fixed
    );
    assert!(
        fixed.contains("model Loose {\n  id: String\n  name: String"),
        "E0116 autofix:\n{}",
        fixed
    );
    assert!(
        fixed.contains("fn missing_effect() -> Int uses [db.read]"),
        "E0201 autofix:\n{}",
        fixed
    );
}

#[test]
fn v05_relational_storage_roundtrips_every_column_kind() {
    let src = r#"
enum Status { Open, Done }

enum Shape {
  Circle(Int)
  Square(Int)
  Dot
}

model Address {
  city: String
  zip: String
}

model Order {
  id: String
  customer: String
  paid: Bool = false
  total: Float = 0.0
  qty: Int = 1
  status: Status = Status.Open
  shape: Shape = Shape.Dot
  tags: List<String> = []
  address: Option<Address> = none
  coupon: Option<String> = none
  priority: Option<Int> = none
}

service Orders {
  fn open_for(customer: String) -> List<Order> uses [db.read] {
    db.where("Order", customer: customer, status: Status.Open)
  }

  fn first_paid() -> Option<Order> uses [db.read] {
    db.first("Order", paid: true)
  }

  fn count_qty(qty: Int) -> Int uses [db.read] {
    db.count("Order", qty: qty)
  }
}

test "typed columns hydrate back to Aether values" {
  db.insert("Order", Order(id: "o1", customer: "ada", paid: true, total: 12.5, qty: 3, tags: ["a", "b"],
    address: some(Address(city: "Palma", zip: "07001")), coupon: some("SAVE"), shape: Shape.Circle(4)))
  db.insert("Order", Order(id: "o2", customer: "ada"))
  db.insert("Order", Order(id: "o3", customer: "bob", status: Status.Done, priority: some(0)))

  let o1 = db.find("Order", "o1").unwrap()
  assert o1.paid == true
  assert o1.total == 12.5
  assert o1.qty == 3
  assert o1.status == Status.Open
  assert o1.shape == Shape.Circle(4)
  assert o1.tags == ["a", "b"]
  assert o1.address.unwrap().city == "Palma"
  assert o1.coupon == some("SAVE")
  assert o1.priority.is_none()

  let o2 = db.find("Order", "o2").unwrap()
  assert o2.paid == false
  assert o2.shape == Shape.Dot
  assert len(o2.tags) == 0
  assert o2.address.is_none()
  assert o2.coupon.is_none()
  assert db.find("Order", "missing").is_none()
}

test "where / first / count are AND-equality filters" {
  db.insert("Order", Order(id: "o1", customer: "ada", paid: true, qty: 3, coupon: some("SAVE")))
  db.insert("Order", Order(id: "o2", customer: "ada"))
  db.insert("Order", Order(id: "o3", customer: "bob", status: Status.Done, priority: some(0)))
  db.insert("Order", Order(id: "o4", customer: "ada", status: Status.Done, total: 9.75))

  let open_ada = Orders.open_for("ada")
  assert len(open_ada) == 2
  assert open_ada[0].id == "o1"
  assert open_ada[1].id == "o2"
  assert len(Orders.open_for("nobody")) == 0

  assert Orders.first_paid().unwrap().id == "o1"
  assert db.first("Order", customer: "zed").is_none()
  assert db.first("Order", customer: "ada", status: Status.Done).unwrap().id == "o4"

  assert Orders.count_qty(1) == 3
  assert db.count("Order") == 4
  assert db.count("Order", paid: false) == 3
  assert db.count("Order", total: 9.75) == 1
  assert db.count("Order", coupon: none) == 3
  assert db.count("Order", coupon: "SAVE") == 1
  assert db.count("Order", coupon: some("SAVE")) == 1
  assert db.count("Order", priority: 0) == 1
  assert db.count("Order", priority: none, customer: "ada") == 3
  assert len(db.where("Order")) == 4
}

test "filter values are bound parameters, never SQL" {
  db.insert("Order", Order(id: "o1", customer: "x' OR '1'='1"))
  db.insert("Order", Order(id: "o2", customer: "plain"))
  assert db.count("Order", customer: "x' OR '1'='1") == 1
  assert db.count("Order", customer: "' OR 1=1 --") == 0
  assert len(db.where("Order", id: "o2\"; DROP TABLE \"Order\"; --")) == 0
  assert db.count("Order") == 2
}

test "update and delete keep rows relational" {
  db.insert("Order", Order(id: "o1", customer: "ada"))
  let o = db.find("Order", "o1").unwrap()
  db.update("Order", "o1", o.with(paid: true, tags: ["rush"], coupon: some("X")))
  let back = db.find("Order", "o1").unwrap()
  assert back.paid
  assert back.tags == ["rush"]
  assert back.coupon == some("X")
  assert db.count("Order", paid: true) == 1
  assert db.delete("Order", "o1")
  assert db.count("Order") == 0
}
"#;
    let res = analyze("relational.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 4);

    let out = v05_dir("relational");
    build_program(&res.program, BuildTarget::Server, &out).expect("build failed");
    let server = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(server.contains("CREATE TABLE IF NOT EXISTS"));
    assert!(server.contains("id TEXT PRIMARY KEY, _seq INTEGER NOT NULL"));
    for column in [
        r#"{ name: "customer", kind: "text", opt: false }"#,
        r#"{ name: "paid", kind: "bool", opt: false, def: () => (false) }"#,
        r#"{ name: "total", kind: "real", opt: false"#,
        r#"{ name: "qty", kind: "int", opt: false"#,
        r#"{ name: "status", kind: "text", opt: false"#,
        r#"{ name: "shape", kind: "json", opt: false"#,
        r#"{ name: "tags", kind: "json", opt: false"#,
        r#"{ name: "address", kind: "json", opt: true"#,
        r#"{ name: "coupon", kind: "text", opt: true"#,
        r#"{ name: "priority", kind: "int", opt: true"#,
    ] {
        assert!(
            server.contains(column),
            "schema descriptor missing {}",
            column
        );
    }
    assert!(
        !server.contains("\"Address\": { fields"),
        "models without an id are not tables"
    );
    assert!(server.contains(r#"db.where("Order", { customer: customer, status: Status.Open })"#));
    let _ = std::fs::remove_dir_all(&out);
}

const V05_EVOLVE_SERVICE: &str = r#"
service Notes {
  fn add(note: Note) -> Result<Note, String> uses [db.write] {
    db.insert("Note", note)
    ok(note)
  }

  fn list() -> List<Note> uses [db.read] {
    db.all("Note")
  }
}
"#;

#[test]
fn v05_schema_evolution_adds_columns_and_rejects_breaking_changes() {
    let Some(runtime) = v05_sqlite_runtime() else {
        eprintln!("skipping: no JS runtime with built-in SQLite available");
        return;
    };
    let dir = v05_dir("evolution");
    let db_path = dir.join("data.db");
    let db_env = [("AETHER_DB_PATH", db_path.to_str().unwrap())];
    let app = |fields: &str| {
        format!(
            "model Note {{\n  id: String\n  title: String\n{}}}\n{}",
            fields, V05_EVOLVE_SERVICE
        )
    };

    // v1: two columns, two rows.
    let v1 = v05_build_server(&app(""), "v1.ae", &dir.join("v1"));
    {
        let server = V05Server::start(runtime, &v1, &db_env)
            .unwrap_or_else(|l| panic!("v1 boot failed:\n{}", l));
        assert!(
            server.log().contains("db=sqlite"),
            "expected the SQLite driver:\n{}",
            server.log()
        );
        for id in ["a", "b"] {
            let (status, body) = server.rpc(
                "Notes/add",
                &format!(r#"{{"args":[{{"id":"{}","title":"note {}"}}]}}"#, id, id),
            );
            assert_eq!(status, 200, "{}", body);
        }
    }

    // v2: additive change -> ALTER TABLE ADD COLUMN + backfill of defaults, NULL for Option.
    let v2_fields = "  pinned: Bool = true\n  rank: Int = 7\n  score: Float = 1.5\n  tags: List<String> = [\"new\"]\n  meta: Option<String> = none\n";
    let v2 = v05_build_server(&app(v2_fields), "v2.ae", &dir.join("v2"));
    {
        let server = V05Server::start(runtime, &v2, &db_env)
            .unwrap_or_else(|l| panic!("v2 boot failed:\n{}", l));
        let (status, body) = server.rpc("Notes/list", r#"{"args":[]}"#);
        assert_eq!(status, 200, "{}", body);
        assert_eq!(
            body,
            concat!(
                r#"{"result":[{"id":"a","title":"note a","pinned":true,"rank":7,"score":1.5,"tags":["new"],"meta":{"_tag":"None"}},"#,
                r#"{"id":"b","title":"note b","pinned":true,"rank":7,"score":1.5,"tags":["new"],"meta":{"_tag":"None"}}]}"#
            ),
            "existing rows must be backfilled with the new defaults"
        );
        let (status, body) = server.rpc("Notes/add", r#"{"args":[{"id":"c","title":"note c","pinned":false,"meta":{"_tag":"Some","value":"m"}}]}"#);
        assert_eq!(status, 200, "{}", body);
    }

    // v3: a new required field without a default is a breaking change -> clean boot error.
    let v3 = v05_build_server(
        &app(&format!("{}  owner: String\n", v2_fields)),
        "v3.ae",
        &dir.join("v3"),
    );
    let log = match V05Server::start(runtime, &v3, &db_env) {
        Ok(server) => panic!(
            "v3 must refuse to boot, but it is listening:\n{}",
            server.log()
        ),
        Err(log) => log,
    };
    assert!(log.contains("Aether schema migration failed"), "{}", log);
    assert!(log.contains("added required field 'owner'"), "{}", log);
    assert!(log.contains("3 existing row(s)"), "{}", log);

    // v4: changing a column's storage type with data present is also rejected.
    let v4_fields = v2_fields.replace("rank: Int = 7", "rank: String = \"seven\"");
    let v4 = v05_build_server(&app(&v4_fields), "v4.ae", &dir.join("v4"));
    let log = match V05Server::start(runtime, &v4, &db_env) {
        Ok(server) => panic!(
            "v4 must refuse to boot, but it is listening:\n{}",
            server.log()
        ),
        Err(log) => log,
    };
    assert!(log.contains("Aether schema migration failed"), "{}", log);
    assert!(
        log.contains("'Note.rank' changed storage type from INTEGER to TEXT"),
        "{}",
        log
    );

    // Failed migrations roll back: v2 still boots and sees all three rows untouched.
    {
        let server = V05Server::start(runtime, &v2, &db_env)
            .unwrap_or_else(|l| panic!("v2 reboot failed:\n{}", l));
        let (status, body) = server.rpc("Notes/list", r#"{"args":[]}"#);
        assert_eq!(status, 200, "{}", body);
        assert_eq!(body.matches("\"id\":").count(), 3, "{}", body);
        assert!(body.contains(r#"{"id":"c","title":"note c","pinned":false,"rank":7,"score":1.5,"tags":["new"],"meta":{"_tag":"Some","value":"m"}}"#), "{}", body);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_legacy_json_records_migrate_into_relational_tables() {
    let Some(runtime) = v05_sqlite_runtime() else {
        eprintln!("skipping: no JS runtime with built-in SQLite available");
        return;
    };
    let dir = v05_dir("legacy");
    let db_path = dir.join("data.db");
    let db_env = [("AETHER_DB_PATH", db_path.to_str().unwrap())];

    let open_db = r#"
async function open(p) {
  if (typeof Bun !== "undefined") { const { Database } = await import("bun:sqlite"); return new Database(p); }
  const { DatabaseSync } = await import("node:sqlite");
  return new DatabaseSync(p);
}
"#;
    // Seed a v0.4 database: one JSON-blob table shared by every model.
    let seed = dir.join("seed.mjs");
    std::fs::write(
        &seed,
        format!(
            r#"{}
const db = await open(process.argv[2]);
db.exec(`CREATE TABLE aether_records (table_name TEXT NOT NULL, id TEXT NOT NULL, seq INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (table_name, id));
CREATE INDEX idx_aether_table_seq ON aether_records(table_name, seq);`);
const ins = db.prepare("INSERT INTO aether_records (table_name, id, seq, data) VALUES (?, ?, ?, ?)");
ins.run("Note", "b", 1, JSON.stringify({{ id: "b", title: "oldest", pinned: true, tags: ["x"], level: "High", meta: {{ _tag: "Some", value: "keep" }} }}));
ins.run("Note", "a", 2, JSON.stringify({{ id: "a", title: "newer" }}));
ins.run("Ghost", "g", 3, JSON.stringify({{ id: "g" }}));
db.close();
"#,
            open_db
        ),
    )
    .unwrap();
    let inspect = dir.join("inspect.mjs");
    std::fs::write(
        &inspect,
        format!(
            r#"{}
const db = await open(process.argv[2]);
const names = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name").all().map((r) => r.name);
const legacy = db.prepare("SELECT COUNT(*) AS c FROM aether_records_v04").get().c;
console.log(JSON.stringify({{ names, legacy: Number(legacy) }}));
db.close();
"#,
            open_db
        ),
    )
    .unwrap();
    let seeded = std::process::Command::new(runtime)
        .arg(&seed)
        .arg(&db_path)
        .output()
        .unwrap();
    assert!(
        seeded.status.success(),
        "seed failed: {}",
        String::from_utf8_lossy(&seeded.stderr)
    );

    let script = v05_build_server(V05_NOTES_APP, "notes.ae", &dir.join("build"));
    {
        let server = V05Server::start(runtime, &script, &db_env)
            .unwrap_or_else(|l| panic!("boot failed:\n{}", l));
        assert!(
            server.log().contains("Migrated 2 legacy record(s)"),
            "{}",
            server.log()
        );
        let (status, body) = server.rpc("Notes/list", r#"{"args":[]}"#);
        assert_eq!(status, 200, "{}", body);
        assert_eq!(
            body,
            concat!(
                r#"{"result":[{"id":"b","title":"oldest","pinned":true,"tags":["x"],"level":"High","meta":{"_tag":"Some","value":"keep"}},"#,
                r#"{"id":"a","title":"newer","pinned":false,"tags":[],"level":"Low","meta":{"_tag":"None"}}]}"#
            ),
            "legacy rows keep their order and gain defaults for missing fields"
        );
        // New writes continue after the migrated sequence.
        let (status, body) = server.rpc("Notes/add", r#"{"args":[{"id":"c","title":"fresh"}]}"#);
        assert_eq!(status, 200, "{}", body);
        let (_, body) = server.rpc("Notes/count_pinned", r#"{"args":[true]}"#);
        assert_eq!(body, r#"{"result":1}"#);
    }

    let inspected = std::process::Command::new(runtime)
        .arg(&inspect)
        .arg(&db_path)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&inspected.stdout).to_string();
    assert!(
        inspected.status.success(),
        "inspect failed: {}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    assert!(report.contains("\"Note\""), "{}", report);
    assert!(
        report.contains("\"aether_records_v04\""),
        "legacy table must be kept as a backup: {}",
        report
    );
    assert!(
        !report.contains("\"aether_records\""),
        "legacy table must be renamed: {}",
        report
    );
    assert!(
        report.contains("\"legacy\":3"),
        "backup keeps every legacy row: {}",
        report
    );

    // Second boot: nothing left to migrate, data intact and ordered.
    {
        let server = V05Server::start(runtime, &script, &db_env)
            .unwrap_or_else(|l| panic!("reboot failed:\n{}", l));
        assert!(
            !server.log().contains("Migrated"),
            "migration must run once:\n{}",
            server.log()
        );
        let (_, body) = server.rpc("Notes/list", r#"{"args":[]}"#);
        let order: Vec<usize> = ["\"id\":\"b\"", "\"id\":\"a\"", "\"id\":\"c\""]
            .iter()
            .map(|needle| {
                body.find(needle)
                    .unwrap_or_else(|| panic!("missing {} in {}", needle, body))
            })
            .collect();
        assert!(
            order[0] < order[1] && order[1] < order[2],
            "insertion order lost: {}",
            body
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_transactions_commit_roll_back_and_nest() {
    let src = r#"
model Account {
  id: String
  balance: Int where balance >= 0
}

service Bank {
  fn transfer(from: String, to: String, amount: Int) -> Result<Int, String> uses [db.read, db.write] {
    db.transaction(() => {
      let src = db.find("Account", from).ok_or("unknown source account")?
      let dst = db.find("Account", to).ok_or("unknown target account")?
      db.update("Account", dst.id, dst.with(balance: dst.balance + amount))
      if src.balance < amount {
        return err("insufficient funds")
      }
      db.update("Account", src.id, src.with(balance: src.balance - amount))
      ok(src.balance - amount)
    })
  }

  fn total() -> Int uses [db.read] {
    let mut sum = 0
    for a in db.all("Account") {
      sum = sum + a.balance
    }
    sum
  }
}

fn seed() uses [db.write] {
  db.insert("Account", Account(id: "a", balance: 100))
  db.insert("Account", Account(id: "b", balance: 10))
}

test "commit returns the callback's Ok value" {
  seed()
  let r = Bank.transfer("a", "b", 30)
  assert r.is_ok()
  assert r.unwrap() == 70
  assert db.find("Account", "a").unwrap().balance == 70
  assert db.find("Account", "b").unwrap().balance == 40
}

test "returning Err rolls back earlier writes" {
  seed()
  let r = Bank.transfer("b", "a", 500)
  assert r == err("insufficient funds")
  assert db.find("Account", "a").unwrap().balance == 100
  assert Bank.total() == 110
}

test "'?' inside the callback rolls back and returns the Err" {
  seed()
  let r = Bank.transfer("a", "ghost", 5)
  assert r == err("unknown target account")
  let r2 = db.transaction(() => {
    db.insert("Account", Account(id: "c", balance: 1))
    db.delete("Account", "a")
    let missing = db.find("Account", "nope").ok_or("gone")?
    ok(missing.balance)
  })
  assert r2 == err("gone")
  assert db.find("Account", "c").is_none()
  assert db.find("Account", "a").is_some()
  assert db.count("Account") == 2
}

test "nested transactions are savepoints" {
  seed()
  let outer = db.transaction(() => {
    db.insert("Account", Account(id: "c", balance: 1))
    let inner_fail = db.transaction(() => {
      db.insert("Account", Account(id: "d", balance: 2))
      db.update("Account", "c", Account(id: "c", balance: 99))
      err("inner failed")
    })
    assert inner_fail == err("inner failed")
    assert db.find("Account", "d").is_none()
    assert db.find("Account", "c").unwrap().balance == 1
    let inner_ok = db.transaction(() => {
      db.insert("Account", Account(id: "e", balance: 3))
      ok("kept")
    })
    assert inner_ok == ok("kept")
    ok(db.count("Account"))
  })
  assert outer == ok(4)
  assert db.find("Account", "e").is_some()

  let outer_fail = db.transaction(() => {
    let inner_ok = db.transaction(() => {
      db.insert("Account", Account(id: "f", balance: 4))
      ok(1)
    })
    assert inner_ok.is_ok()
    assert db.find("Account", "f").is_some()
    err("outer failed")
  })
  assert outer_fail == err("outer failed")
  assert db.find("Account", "f").is_none()
  assert db.count("Account") == 4
}

test "the database stays usable after rollbacks" {
  seed()
  assert Bank.transfer("a", "ghost", 1).is_err()
  assert Bank.transfer("a", "b", 1).is_ok()
  db.insert("Account", Account(id: "z", balance: 5))
  assert Bank.total() == 115
}
"#;
    let res = analyze("transactions.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 5);

    let harness = test_runner::emit_test_harness(&res.program);
    for needle in [
        "BEGIN IMMEDIATE",
        "COMMIT",
        "ROLLBACK",
        "SAVEPOINT ae_",
        "ROLLBACK TO SAVEPOINT",
        "__aeBail",
    ] {
        assert!(harness.contains(needle), "runtime must contain {}", needle);
    }

    // A thrown runtime error (model constraint) also rolls back before propagating.
    let throwing = analyze(
        "tx_throw.ae",
        r#"
model Account {
  id: String
  balance: Int where balance >= 0
}

test "setup then crash inside a transaction" {
  db.insert("Account", Account(id: "a", balance: 1))
  let r = db.transaction(() => {
    db.insert("Account", Account(id: "b", balance: 2))
    db.insert("Account", Account(id: "a", balance: 3))
    ok(1)
  })
  assert r.is_ok()
}
"#,
    );
    assert!(
        !throwing.has_errors(),
        "Errors: {:#?}",
        throwing.diagnostics
    );
    for env in [vec![], vec![("AETHER_DB_DRIVER", "json")]] {
        let (ok, output) = test_runner::run_inline_tests_with_env(&throwing.program, &env)
            .expect("harness crashed");
        assert!(
            !ok && output.contains("duplicate id 'a'"),
            "env {:?}:\n{}",
            env,
            output
        );
    }
}

#[test]
fn v05_transaction_rules_are_enforced_at_compile_time() {
    let src = r#"
model Acct {
  id: String
  balance: Int
}

fn slow() -> Int uses [time] {
  time.wait(1)
  1
}

service Bank {
  fn not_result() -> Result<Int, String> uses [db.write] {
    db.transaction(() => {
      db.insert("Acct", Acct(id: "a", balance: 1))
      5
    })
  }

  fn awaits_inside() -> Result<Int, String> uses [db.write, time, net] {
    db.transaction(() => {
      let x = slow()
      let page = net.get("https://example.test")?
      time.wait(1)
      ok(x)
    })
  }

  fn option_try() -> Result<Int, String> uses [db.read, db.write] {
    db.transaction(() => {
      let a = db.find("Acct", "a")?
      ok(a.balance)
    })
  }

  fn try_is_scoped_to_callback() -> Int uses [db.read, db.write] {
    let r = db.transaction(() => {
      let a = db.find("Acct", "a").ok_or("missing")?
      ok(a.balance)
    })
    match r {
      Ok(v) => v
      Err(_) => 0
    }
  }

  fn try_outside_still_rejected() -> Int uses [db.read] {
    let a = db.find("Acct", "a").ok_or("missing")?
    a.balance
  }

  fn not_a_lambda() -> Result<Int, String> uses [db.write] {
    db.transaction(5)
  }

  fn missing_write_effect() -> Result<Int, String> uses [db.read] {
    db.transaction(() => {
      ok(db.count("Acct"))
    })
  }
}
"#;
    let res = analyze("tx_rules.ae", src);
    v05_assert_code(&res, "E0405", 2);
    v05_assert_code(&res, "E0306", 3);
    v05_assert_code(&res, "E0403", 1);
    v05_assert_code(&res, "E0401", 1);
    v05_assert_code(&res, "E0201", 1);
    assert_eq!(
        res.diagnostics.len(),
        8,
        "Unexpected diagnostics: {:#?}",
        res.diagnostics
    );
    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(json.contains("callback must return Result, found 'Int'"));
    assert!(json.contains("Cannot call async 'net.get' inside a 'db.transaction' callback"));
}

// ---- Pillar 2: env / net / json / extern ----------------------------------------------

#[test]
fn v05_env_net_and_json_capabilities_work_and_are_mockable() {
    let src = r#"
model Quote {
  id: String
  symbol: String
  cents: Int where cents >= 0
  tags: List<String> = []
  note: Option<String> = none
}

service Market {
  fn api_key() -> Result<String, String> uses [env] {
    env.require("AETHER_V05_API_KEY")
  }

  fn region() -> String uses [env] {
    match env.get("AETHER_V05_REGION") {
      Some(r) => r
      None => "eu"
    }
  }

  fn fetch_quote(symbol: String) -> Result<Quote, String> uses [net, env] {
    let key = env.require("AETHER_V05_API_KEY")?
    let body = net.get("https://quotes.example.test/v1/{symbol}", timeout_ms: 250, auth: "Bearer {key}")?
    json.decode("Quote", body)
  }

  fn publish(q: Quote) -> Result<String, String> uses [net] {
    net.post("https://quotes.example.test/publish", json.encode(q), content_type: "application/json")
  }
}

test "env.get / env.require / env.set" {
  assert env.get("AETHER_V05_API_KEY").is_none()
  assert Market.api_key().is_err()
  assert Market.region() == "eu"
  env.set("AETHER_V05_API_KEY", "k-123")
  env.set("AETHER_V05_REGION", "us")
  assert Market.api_key() == ok("k-123")
  assert env.get("AETHER_V05_API_KEY") == some("k-123")
  assert Market.region() == "us"
}

test "env overrides are reset between tests" {
  assert env.get("AETHER_V05_API_KEY").is_none()
  assert Market.region() == "eu"
}

test "unmocked network calls fail safely inside tests" {
  env.set("AETHER_V05_API_KEY", "k")
  let r = Market.fetch_quote("ACME")
  assert r.is_err()
  let direct = net.get("https://quotes.example.test/v1/ACME")
  assert direct.is_err()
}

test "net.mock serves GET and POST, non-2xx becomes Err" {
  env.set("AETHER_V05_API_KEY", "k")
  net.mock("https://quotes.example.test/v1/*", 200, "\{\"id\": \"q1\", \"symbol\": \"ACME\", \"cents\": 1250, \"junk\": true}")
  net.mock("https://quotes.example.test/v1/DOWN", 503, "maintenance")
  net.mock("https://quotes.example.test/publish", 201, "published")

  let q = Market.fetch_quote("ACME").unwrap()
  assert q.symbol == "ACME"
  assert q.cents == 1250
  assert len(q.tags) == 0
  assert q.note.is_none()

  let down = Market.fetch_quote("DOWN")
  assert down == err("HTTP 503: maintenance")
  assert Market.publish(q) == ok("published")
  assert net.get("https://other.example.test/").is_err()
}

test "mocks are reset between tests" {
  assert net.get("https://quotes.example.test/v1/ACME").is_err()
}

test "json.encode / json.decode validate against the model" {
  let q = Quote(id: "q9", symbol: "AE", cents: 5, tags: ["x"], note: some("hi"))
  let text = json.encode(q)
  assert text.includes("\"symbol\":\"AE\"")
  assert json.decode("Quote", text) == ok(q)
  assert json.encode([1, 2, 3]) == "[1,2,3]"
  assert json.encode("a\"b") == "\"a\\\"b\""

  assert json.decode("Quote", "not json").is_err()
  assert json.decode("Quote", "[1]").is_err()
  assert json.decode("Quote", "\{\"id\": \"q\", \"symbol\": \"S\"}") == err("$.cents: missing required field")
  assert json.decode("Quote", "\{\"id\": \"q\", \"symbol\": 7, \"cents\": 1}") == err("$.symbol: expected String, got Int")
  let neg = json.decode("Quote", "\{\"id\": \"q\", \"symbol\": \"S\", \"cents\": -1}")
  assert neg.is_err()
}
"#;
    let res = analyze("interop.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 6);

    let out = v05_dir("interop");
    build_program(&res.program, BuildTarget::Server, &out).expect("build failed");
    let server = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(
        server.contains("async fetch_quote(symbol)"),
        "net.get makes the method async"
    );
    assert!(server.contains("(await net.get("));
    assert!(server.contains("{ timeout_ms: 250, auth: "));
    assert!(server.contains("__ae_json_decode(__ae_decode_Quote, body)"));
    assert!(
        !server.contains("async api_key("),
        "env access is synchronous"
    );
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn v05_capability_misuse_is_rejected() {
    let src = r#"
service S {
  fn no_env_effect() -> Option<String> {
    env.get("K")
  }

  fn set_outside_test() -> Result<String, String> uses [env] {
    env.set("K", "v")
    env.require("K")
  }

  fn mock_outside_test() -> Result<String, String> uses [net] {
    net.mock("*", 200, "x")
    net.get("http://x", timeout: 5)
  }

  fn no_net_effect() -> Result<String, String> {
    net.post("http://x", "b")
  }

  fn wrong_json() -> String {
    json.stringify(1)
  }

  fn dynamic_model(m: String) -> Int {
    json.decode(m, "x")
    1
  }

  fn unknown_model() -> Int {
    json.decode("Nope", "x")
    1
  }

  fn wrong_env() -> String uses [env] {
    env.read("K")
  }

  fn wrong_net() -> Result<String, String> uses [net] {
    net.fetch("u")
  }

  fn wrong_types() -> Result<String, String> uses [net] {
    net.get(5, timeout_ms: "x")
  }

  fn arity() -> Result<String, String> uses [net, env] {
    env.require()
    net.get()
  }
}

view V uses [ui] {
  state k: String = ""

  fn load() uses [env] {
    k = env.get("K").unwrap()
  }

  render {
    Page(title: "x") {
      Text(text: k)
    }
  }
}

route "/" -> V
"#;
    let res = analyze("caps.ae", src);
    v05_assert_code(&res, "E0307", 2);
    v05_assert_code(&res, "E0114", 3);
    v05_assert_code(&res, "E0119", 1);
    v05_assert_code(&res, "E0115", 1);
    v05_assert_code(&res, "E0201", 2);
    v05_assert_code(&res, "E0111", 2);
    v05_assert_code(&res, "E0102", 3);
    assert!(
        v05_count(&res, "E0301") >= 1,
        "env is server-only: {:#?}",
        res.diagnostics
    );
    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(json.contains("'net.get' has no option 'timeout'"));
    assert!(json.contains("Did you mean 'timeout_ms'?"));
    assert!(json.contains("Did you mean 'json.encode'?"));
    assert!(json.contains("'env.set' is test-only"));
    assert!(json.contains("'net.mock' is test-only"));
}

const V05_HOST_MODULE: &str = r#"
export function slugify(s) {
  return String(s).toLowerCase().replace(/[^a-z0-9]+/g, "-");
}
export async function charge(customer, cents) {
  if (cents <= 0) throw new Error("amount must be positive");
  return "ch_" + customer + "_" + cents;
}
export function lookup(code) {
  if (code === "explicit") return { _tag: "Err", error: "explicitly rejected" };
  if (code === "wrapped") return { _tag: "Ok", value: { id: "r1", label: "Wrapped", weight: 2 } };
  return { id: "r2", label: "Plain", weight: 1, ignored: true };
}
export function maybe(flag) {
  return flag ? "yes" : null;
}
export function wrong_type() {
  return 42;
}
export function fmt_money(cents) {
  return "$" + (cents / 100).toFixed(2);
}
"#;

#[test]
fn v05_extern_fn_interop_end_to_end() {
    let dir = v05_dir("extern");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib/host.mjs"), V05_HOST_MODULE).unwrap();
    std::fs::write(
        dir.join("main.ae"),
        r#"
model Rate {
  id: String
  label: String
  weight: Int = 0
}

extern fn slugify(s: String) -> String from "./lib/host.mjs"
extern fn charge(customer: String, cents: Int) -> Result<String, String> from "./lib/host.mjs" uses [server.payments]
extern fn lookup(code: String) -> Result<Rate, String> uses [server.rates] from "./lib/host.mjs"
extern fn maybe(flag: Bool) -> Option<String> from "./lib/host.mjs"
extern fn wrong_type() -> Result<String, String> from "./lib/host.mjs"
extern fn fmt_money(cents: Int) -> String from "./lib/host.mjs" uses [client.format]

service Billing {
  fn pay(customer: String, cents: Int) -> Result<String, String> uses [server.payments] {
    let id = charge(cents: cents, customer: slugify(customer))?
    ok("paid:{id}")
  }

  fn rate(code: String) -> Result<Rate, String> uses [server.rates] {
    lookup(code)
  }
}

view Checkout uses [ui, net, client.format] {
  state total: String = ""
  state receipt: String = ""

  fn refresh(cents: Int) uses [client.format] {
    total = fmt_money(cents)
  }

  fn pay() uses [net] {
    let r = Billing.pay("Ada Lovelace", 1250)
    receipt = match r {
      Ok(id) => id
      Err(e) => e
    }
  }

  on_mount {
    refresh(1250)
  }

  render {
    Page(title: "Check Out") {
      Text(text: total)
      Text(text: receipt)
      Button(label: "Pay", on_click: () => pay())
    }
  }
}

route "/" -> Checkout

test "shared extern is callable everywhere" {
  assert slugify("Hello World") == "hello-world"
}

test "server extern: named args, awaited, throw becomes Err" {
  assert Billing.pay("Ada Lovelace", 1250) == ok("paid:ch_ada-lovelace_1250")
  assert Billing.pay("Ada", 0) == err("amount must be positive")
  assert charge("x", -5).is_err()
}

test "extern return values are decoded into typed Aether values" {
  let plain = Billing.rate("plain").unwrap()
  assert plain.label == "Plain"
  assert plain.weight == 1
  assert Billing.rate("wrapped").unwrap().weight == 2
  assert Billing.rate("explicit") == err("explicitly rejected")
  assert maybe(true) == some("yes")
  assert maybe(false).is_none()
  let bad = wrong_type()
  assert bad.is_err()
}
"#,
    )
    .unwrap();

    let res = analyze_file(dir.join("main.ae")).expect("analyze_file failed");
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    v05_run_everywhere(&res.program, 3);
    let harness = test_runner::emit_test_harness(&res.program);
    assert!(
        harness.contains("file://"),
        "tests import host modules by absolute file:// URL"
    );

    let out = dir.join("dist");
    let artifacts =
        aether::codegen::build_program_with_files(&res.program, &res.files, BuildTarget::All, &out)
            .expect("build failed");
    for target in ["server", "web", "mobile"] {
        let copied = out.join(target).join("extern/lib/host.mjs");
        assert!(copied.exists(), "{} must ship the host module", target);
        assert_eq!(std::fs::read_to_string(&copied).unwrap(), V05_HOST_MODULE);
        assert!(
            artifacts.iter().any(|a| a.path == copied),
            "artifact list must include {:?}",
            copied
        );
    }
    assert_eq!(artifacts.len(), 12, "9 base artifacts + 3 extern copies");

    let server = std::fs::read_to_string(out.join("server/server.mjs")).unwrap();
    assert!(server.contains("await import(\"./extern/lib/host.mjs\")"));
    assert!(server.contains("async function charge(customer, cents)"));
    assert!(server.contains("async function slugify(s)"));
    assert!(
        !server.contains("function fmt_money"),
        "client-only extern must not reach the server"
    );
    assert!(server.contains("async pay(customer, cents)"));

    let web = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web.contains("await import(\"./extern/lib/host.mjs\")"));
    assert!(web.contains("async function fmt_money(cents)"));
    assert!(web.contains("(await fmt_money(cents))"));
    assert!(
        !web.contains("function charge("),
        "server-only extern must not reach the browser"
    );
    assert!(!web.contains("function lookup("));

    let mobile = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile.contains("fmt_money") && !mobile.contains("function charge("));

    for file in ["server/server.mjs", "web/app.js"] {
        let check = std::process::Command::new("node")
            .arg("--check")
            .arg(out.join(file))
            .output()
            .unwrap();
        assert!(check.status.success(), "{} has a syntax error", file);
    }

    // The plain `build_program` entry point keeps working (extern paths live on the AST).
    let out2 = dir.join("dist2");
    let artifacts2 = build_program(&res.program, BuildTarget::Server, &out2).expect("build failed");
    assert!(out2.join("server/extern/lib/host.mjs").exists());
    assert_eq!(artifacts2.len(), 2);

    // The built server really loads the copied module.
    let server_proc = V05Server::start(
        "node",
        &out.join("server/server.mjs"),
        &[("AETHER_DB_MEMORY", "1")],
    )
    .unwrap_or_else(|log| panic!("server failed to boot:\n{}", log));
    let (status, body) = server_proc.rpc("Billing/pay", r#"{"args":["Grace Hopper",990]}"#);
    assert_eq!(
        (status, body.as_str()),
        (
            200,
            r#"{"result":{"_tag":"Ok","value":"paid:ch_grace-hopper_990"}}"#
        )
    );
    let (status, body) = server_proc.rpc("Billing/rate", r#"{"args":["plain"]}"#);
    assert_eq!(
        (status, body.as_str()),
        (
            200,
            r#"{"result":{"_tag":"Ok","value":{"id":"r2","label":"Plain","weight":1}}}"#
        )
    );
    drop(server_proc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_extern_fn_rules_are_enforced() {
    let dir = v05_dir("extern_rules");
    std::fs::write(dir.join("host.mjs"), V05_HOST_MODULE).unwrap();
    std::fs::write(
        dir.join("main.ae"),
        r#"
model Acct {
  id: String
  balance: Int
}

extern fn slugify(s: String) -> String from "./host.mjs"
extern fn mixed(s: String) -> String from "./host.mjs" uses [server.a, client.b]
extern fn escape(s: String) -> String from "../../outside.mjs"
extern fn absolute(s: String) -> String from "/etc/passwd.mjs"
extern fn gone(s: String) -> String from "./missing.mjs"
extern fn charge(customer: String, cents: Int) -> Result<String, String> from "./host.mjs" uses [server.payments]
extern fn fmt_money(cents: Int) -> String from "./host.mjs" uses [client.format]

service S {
  fn in_tx() -> Result<Int, String> uses [db.write, server.payments] {
    db.transaction(() => {
      let c = charge("a", 1)?
      ok(1)
    })
  }

  fn undeclared_effect() -> Result<String, String> {
    charge("a", 2)
  }

  fn client_only_on_server() -> String uses [client.format] {
    fmt_money(1)
  }

  fn in_lambda(xs: List<String>) -> List<String> {
    xs.map((x) => slugify(x))
  }

  fn bad_named() -> Result<String, String> uses [server.payments] {
    charge(custmer: "a", cents: 1)
  }
}

view V uses [ui] {
  state k: String = slugify("init")

  fn load() uses [server.payments] {
    let r = charge("a", 1)
  }

  render {
    Page(title: "x") {
      Text(text: k)
    }
  }
}

route "/" -> V
"#,
    )
    .unwrap();
    let res = analyze_file(dir.join("main.ae")).expect("analyze_file failed");
    v05_assert_code(&res, "E0308", 1);
    v05_assert_code(&res, "E0043", 2);
    v05_assert_code(&res, "E0041", 1);
    v05_assert_code(&res, "E0306", 1);
    v05_assert_code(&res, "E0305", 1);
    v05_assert_code(&res, "E0304", 1);
    v05_assert_code(&res, "E0201", 1);
    v05_assert_code(&res, "E0102", 1);
    assert!(
        v05_count(&res, "E0301") >= 1,
        "server.* extern in a view: {:#?}",
        res.diagnostics
    );
    assert!(
        v05_count(&res, "E0302") + v05_count(&res, "E0303") + v05_count(&res, "E0301") >= 2,
        "client.* extern inside a service must be a boundary error: {:#?}",
        res.diagnostics
    );

    let syntax = analyze(
        "extern_syntax.ae",
        r#"
extern fn body(s: String) -> String from "./host.mjs" { s }
extern fn nofrom(s: String) -> String
"#,
    );
    v05_assert_code(&syntax, "E0021", 2);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Pillar 5: module aliases & selective imports --------------------------------------

#[test]
fn v05_module_aliases_and_selective_imports_resolve() {
    let dir = v05_dir("aliases");
    std::fs::write(
        dir.join("catalog.ae"),
        r#"
enum Status { Active, Retired }

model Product {
  id: String
  name: String
  price: Int
  status: Status = Status.Active
}

fn double(x: Int) -> Int {
  x * 2
}

service Catalog {
  fn add(p: Product) -> Product uses [db.write] {
    db.insert("Product", p)
  }

  fn active() -> List<Product> uses [db.read] {
    db.where("Product", status: Status.Active)
  }
}

view ProductChip(product: Product) uses [ui] {
  render {
    Text(text: product.name)
  }
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("main.ae"),
        r#"
import "./catalog.ae" as shop
import { Product as Item, Status as St, double, ProductChip as Chip } from "./catalog.ae"

fn total(items: List<shop.Product>) -> Int {
  let mut sum = 0
  for it in items {
    sum = sum + shop.double(it.price)
  }
  sum
}

fn label(s: St) -> String {
  match s {
    St.Active => "active"
    shop.Status.Retired => "retired"
  }
}

fn first_name(items: List<Item>) -> Option<String> {
  if len(items) == 0 {
    return none
  }
  some(items[0].name)
}

view Home uses [ui, net] {
  state items: List<Item> = []

  on_mount {
    items = shop.Catalog.active()
  }

  render {
    Page(title: "Shop") {
      for it in items {
        Chip(product: it, key: it.id)
        shop.ProductChip(product: it, key: "b-{it.id}")
      }
    }
  }
}

route "/" -> Home

test "aliases resolve to the canonical declarations" {
  let a = shop.Catalog.add(Item(id: "1", name: "Tea", price: 4))
  shop.Catalog.add(shop.Product(id: "2", name: "Old", price: 9, status: shop.Status.Retired))
  assert a.status == St.Active
  assert total(db.all("Product")) == 26
  assert double(x: 5) == 10
  assert label(St.Retired) == "retired"
  assert label(shop.Status.Active) == "active"
  assert first_name(shop.Catalog.active()) == some("Tea")
  assert len(St.values()) == 2
}
"#,
    )
    .unwrap();

    let res = analyze_file(dir.join("main.ae")).expect("analyze_file failed");
    assert!(
        res.diagnostics.is_empty(),
        "Expected a clean check, got: {:#?}",
        res.diagnostics
    );
    v05_run_everywhere(&res.program, 1);

    let out = dir.join("dist");
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    let web = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(
        web.contains("(await Catalog.active())"),
        "module-qualified service call resolves to the service"
    );
    assert!(
        web.contains("__view_ProductChip("),
        "aliased child view resolves to the declared view"
    );
    assert!(
        !web.contains("shop."),
        "module aliases must not leak into generated code"
    );
    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(check.status.success(), "web/app.js syntax error");

    // Bare imports keep working unchanged next to the new forms.
    std::fs::write(
        dir.join("bare.ae"),
        "import \"./catalog.ae\"\n\ntest \"bare import\" {\n  assert double(2) == 4\n  let p = Product(id: \"1\", name: \"n\", price: 1)\n  assert p.status == Status.Active\n}\n",
    )
    .unwrap();
    let bare = analyze_file(dir.join("bare.ae")).expect("analyze_file failed");
    assert!(bare.diagnostics.is_empty(), "{:#?}", bare.diagnostics);
    let (ok, output) = test_runner::run_inline_tests(&bare.program).expect("tests failed");
    assert!(ok, "{}", output);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_import_alias_errors_have_codes_and_fixes() {
    let dir = v05_dir("alias_errors");
    std::fs::write(
        dir.join("lib.ae"),
        "model Product {\n  id: String\n  name: String\n  price: Int\n}\n\nenum Status { Open, Done }\n\nfn double(x: Int) -> Int {\n  x * 2\n}\n",
    )
    .unwrap();
    let main = r#"import "./lib.ae" as lib
import { Prodct, Status as St, double as lib } from "./lib.ae"
import { Status as String } from "./lib.ae"
import { double as Product } from "./lib.ae"

fn a(p: lib.Product) -> Int {
  lib.double(p.price)
}

fn b() -> Int {
  lib.duble(1)
}

fn c(lib: Int) -> Int {
  lib
}

fn d(p: lib.Produkt) -> Int {
  1
}
"#;
    std::fs::write(dir.join("main.ae"), main).unwrap();
    let res = analyze_file(dir.join("main.ae")).expect("analyze_file failed");
    assert!(
        v05_count(&res, "E0042") >= 3,
        "unknown exports: {:#?}",
        res.diagnostics
    );
    assert!(
        v05_count(&res, "E0045") >= 4,
        "alias collisions: {:#?}",
        res.diagnostics
    );
    let json = diagnostics_to_json_with_map(&res.files, &res.diagnostics);
    assert!(json.contains("Module './lib.ae' does not declare 'Prodct'"));
    assert!(json.contains("Did you mean 'Product'?"));
    assert!(json.contains("does not declare 'duble'"));
    assert!(json.contains("does not declare 'Produkt'"));
    assert!(json.contains("Import alias 'lib' collides with another import alias"));
    assert!(json.contains("collides with the built-in name 'String'"));
    assert!(json.contains("Import alias 'Product' collides"));
    assert!(json.contains("Local binding 'lib' collides with import alias 'lib'"));

    // The did-you-mean fixes for unknown exports are machine-applicable.
    let only_typos = r#"import "./lib.ae" as lib
import { Prodct as Item } from "./lib.ae"

fn a(p: lib.Produkt, q: Item) -> Int {
  lib.duble(p.price) + q.price
}
"#;
    std::fs::write(dir.join("typos.ae"), only_typos).unwrap();
    let typos = analyze_file(dir.join("typos.ae")).expect("analyze_file failed");
    v05_assert_code(&typos, "E0042", 3);
    let report = apply_fixes_file(dir.join("typos.ae")).expect("apply_fixes_file failed");
    assert!(
        report.applied.len() >= 3,
        "expected 3 fixes, applied {:?}",
        report.applied
    );
    assert_eq!(report.remaining_errors, 0);
    let fixed = std::fs::read_to_string(dir.join("typos.ae")).unwrap();
    assert!(fixed.contains("import { Product as Item }"), "{}", fixed);
    assert!(
        fixed.contains("lib.Product") && fixed.contains("lib.double("),
        "{}",
        fixed
    );
    let healed = analyze_file(dir.join("typos.ae")).expect("analyze_file failed");
    assert!(
        healed.diagnostics.is_empty(),
        "fixed file must be clean: {:#?}",
        healed.diagnostics
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_net_performs_real_http_with_status_and_timeout_handling() {
    let dir = v05_dir("net_real");
    let notes = v05_build_server(V05_NOTES_APP, "notes.ae", &dir.join("notes"));
    let relay = v05_build_server(
        r#"
service Relay {
  fn fetch(url: String) -> Result<String, String> uses [net] {
    net.get(url, timeout_ms: 400)
  }

  fn send(url: String, body: String) -> Result<String, String> uses [net] {
    net.post(url, body)
  }
}
"#,
        "relay.ae",
        &dir.join("relay"),
    );
    let upstream = V05Server::start("node", &notes, &[("AETHER_DB_MEMORY", "1")])
        .unwrap_or_else(|log| panic!("upstream failed to boot:\n{}", log));
    let server = V05Server::start("node", &relay, &[("AETHER_DB_MEMORY", "1")])
        .unwrap_or_else(|log| panic!("relay failed to boot:\n{}", log));
    let list_url = format!("http://localhost:{}/_aether/rpc/Notes/list", upstream.port);

    // POST with the default JSON content type reaches the upstream RPC endpoint.
    let (status, body) = server.rpc(
        "Relay/send",
        &format!(r#"{{"args":["{}","{{\"args\":[]}}"]}}"#, list_url),
    );
    assert_eq!(status, 200, "{}", body);
    assert_eq!(
        body,
        r#"{"result":{"_tag":"Ok","value":"{\"result\":[]}"}}"#
    );

    // Non-2xx responses become Err("HTTP <status>: ...").
    let (status, body) = server.rpc("Relay/fetch", &format!(r#"{{"args":["{}"]}}"#, list_url));
    assert_eq!(status, 200, "{}", body);
    assert!(
        body.contains("\"_tag\":\"Err\"") && body.contains("HTTP 405: "),
        "{}",
        body
    );

    // A peer that never answers trips the timeout instead of hanging the request.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let silent_port = silent.local_addr().unwrap().port();
    let started = std::time::Instant::now();
    let (status, body) = server.rpc(
        "Relay/fetch",
        &format!(r#"{{"args":["http://127.0.0.1:{}/slow"]}}"#, silent_port),
    );
    assert_eq!(status, 200, "{}", body);
    assert!(body.contains("net.get timed out after 400ms"), "{}", body);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(8),
        "timeout must be enforced"
    );
    drop(silent);

    // Connection failures are values, not crashes.
    let (status, body) = server.rpc(
        "Relay/fetch",
        &format!(r#"{{"args":["http://127.0.0.1:{}/gone"]}}"#, silent_port),
    );
    assert_eq!(status, 200, "{}", body);
    assert!(body.contains("\"_tag\":\"Err\""), "{}", body);

    drop(server);
    drop(upstream);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_top_level_names_cannot_shadow_runtime_globals() {
    let src = r#"
model Order {
  id: String
}

service Math {
  fn add(a: Int, b: Int) -> Int {
    a + b
  }
}

fn process(x: Int) -> Int {
  x
}
"#;
    let res = analyze("shadow.ae", src);
    v05_assert_code(&res, "E0036", 2);
    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(json.contains("Service name 'Math' shadows a JavaScript runtime global"));
    assert!(json.contains("Function name 'process' shadows a JavaScript runtime global"));
}

#[test]
fn v05_json_decode_accepts_plain_option_values_and_rejects_wrong_types() {
    let src = r#"
model Profile {
  id: String
  nickname: Option<String>
  age: Option<Int>
}

test "json.decode handles standard JSON Option fields and tagged Option values" {
  let plain = json.decode("Profile", "\{\"id\":\"1\",\"nickname\":\"bob\",\"age\":30}")
  assert plain.is_ok()
  match plain {
    Ok(p) => {
      assert p.id == "1"
      assert p.nickname == some("bob")
      assert p.age == some(30)
    }
    Err(_) => { assert false }
  }

  let absent = json.decode("Profile", "\{\"id\":\"2\",\"nickname\":null}")
  assert absent.is_ok()
  match absent {
    Ok(p) => {
      assert p.nickname == None
      assert p.age == None
    }
    Err(_) => { assert false }
  }

  let tagged = json.decode("Profile", "\{\"id\":\"3\",\"nickname\":\{\"_tag\":\"Some\",\"value\":\"alice\"},\"age\":\{\"_tag\":\"None\"}}")
  assert tagged.is_ok()
  match tagged {
    Ok(p) => {
      assert p.nickname == some("alice")
      assert p.age == None
    }
    Err(_) => { assert false }
  }

  let bad_type = json.decode("Profile", "\{\"id\":\"4\",\"nickname\":123}")
  assert bad_type.is_err()
}
"#;
    let res = analyze("json_option_decode.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);
    let (ok, out) = test_runner::run_inline_tests(&res.program).expect("test runner failed");
    assert!(ok, "Tests failed:\n{}", out);
}

#[test]
fn v05_model_constraint_rejects_async_calls() {
    let src = r#"
fn slow_valid(x: Int) -> Bool uses [time] {
  time.wait(1)
  x > 0
}

model Item {
  id: String
  qty: Int where slow_valid(qty)
}
"#;
    let res = analyze("async_constraint.ae", src);
    v05_assert_code(&res, "E0304", 1);
    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(
        json.contains("model constraint"),
        "Expected model constraint message, got: {}",
        json
    );
}
