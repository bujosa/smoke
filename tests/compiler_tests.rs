use aether::analyze;
use aether::codegen::{build_program, test_runner, BuildTarget};
use aether::diagnostic::diagnostics_to_json;
use aether::fixer::apply_fixes;
use aether::outline::build_outline_json;

#[test]
fn tasks_example_passes_all_checks_and_tests() {
    let src = include_str!("../examples/tasks.ae");
    let res = analyze("examples/tasks.ae", src);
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
    let src = include_str!("../examples/broken_boundary.ae");
    let res = analyze("examples/broken_boundary.ae", src);
    assert!(res.has_errors());

    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"E0201"), "Expected missing effect E0201, got {:?}", codes);
    assert!(codes.contains(&"E0301"), "Expected boundary error E0301, got {:?}", codes);
    assert!(codes.contains(&"E0108"), "Expected invalid bind E0108, got {:?}", codes);
    assert!(codes.contains(&"E0104"), "Expected unknown route view E0104, got {:?}", codes);

    let json = diagnostics_to_json(&res.file, &res.diagnostics);
    assert!(json.contains("\"suggested_fixes\""));
    assert!(json.contains("uses [db.write]"));
    assert!(json.contains("bind text"));
    assert!(json.contains("BrokenView"));
}

#[test]
fn builds_all_three_targets_cleanly() {
    let src = include_str!("../examples/tasks.ae");
    let res = analyze("examples/tasks.ae", src);
    assert!(!res.has_errors());

    let out = std::env::temp_dir().join(format!("aether_build_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let artifacts = build_program(&res.program, BuildTarget::All, &out).expect("build failed");
    assert_eq!(artifacts.len(), 5); // server.mjs, index.html, app.js, styles.css, App.tsx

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
  state local: Int = 0
  on_mount {
    local = 1
  }
  fn nope() -> Int {
    local
  }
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
    assert!(codes.contains(&"E0133"), "Expected E0133, got {:?}", codes);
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
    let e0110 = res.diagnostics.iter().find(|d| d.code == "E0110" && d.message.contains("titel")).unwrap();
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
    for (name, src) in [
        ("examples/tasks.ae", include_str!("../examples/tasks.ae")),
        ("apps/todo.ae", include_str!("../apps/todo.ae")),
        ("apps/shop.ae", include_str!("../apps/shop.ae")),
    ] {
        let res = analyze(name, src);
        assert!(
            res.diagnostics.is_empty(),
            "Expected 0 diagnostics on {}, got: {:#?}",
            name,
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
    let e0020_count = bad_res.diagnostics.iter().filter(|d| d.code == "E0020").count();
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








