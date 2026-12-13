use std::io::Write;
use std::process::{Command, Stdio};

use aether::analyze;
use aether::codegen::{edge, test_runner};
use aether::json_parse::{parse_json, JsonVal};
use aether::mcp::McpServer;
use aether::openapi::build_openapi_json;
use aether::schema::ModelSchemas;
use aether::sdk::{emit_sdk, SdkLang};

const EXAMPLE: &str = r#"
model InternalOnly { note: String }
enum Status { Ready, Flagged(Detail) }
model Detail {
  message: String where len(message) >= 1
  priority: Int where 1 <= priority && priority <= 5
  confidence: Float where confidence > -0.25 && confidence <= 1.0
}
model Report {
  status: Status
  counts: Map<Int>
  notes: Map<String, Detail>
  labels: List<String> where len(labels) > 0 && labels.len() < 4
  parent: Option<Report>
  category: String = "private-default"
}
service Reports {
  @post "/extract"
  fn read(text: String) -> Result<Report, String> uses [ai] {
    ai.extract("Report", text, system: "Classify.")
  }
}
"#;

fn program(src: &str) -> aether::ast::Program {
    let res = analyze("demo.ae", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    res.program
}

fn at<'a>(value: &'a JsonVal, path: &str) -> &'a JsonVal {
    path.split('.').fold(value, |val, key| {
        val.get(key)
            .unwrap_or_else(|| panic!("missing {key} in {path}: {val:?}"))
    })
}

#[test]
fn schema_follows_recursive_refs_and_preserves_wire_types() {
    let p = program(EXAMPLE);
    let catalog = ModelSchemas::new(&p);
    let compact = catalog.document("Report").unwrap().to_compact();
    assert!(!compact.contains("InternalOnly") && !compact.contains("private-default"));
    let doc = parse_json(&compact).unwrap();
    assert_eq!(at(&doc, "$ref").as_str(), Some("#/$defs/Report"));
    assert_eq!(at(&doc, "$defs").as_obj().unwrap().len(), 3);
    let report = at(&doc, "$defs.Report");
    let required = at(report, "required")
        .as_arr()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(required, ["status", "counts", "notes", "labels"]);
    let props = at(report, "properties");
    let parent = at(props, "parent.anyOf").as_arr().unwrap();
    assert_eq!(at(&parent[0], "$ref").as_str(), Some("#/$defs/Report"));
    assert_eq!(at(&parent[1], "type").as_str(), Some("null"));
    assert_eq!(
        at(props, "counts.additionalProperties.type").as_str(),
        Some("integer")
    );
    assert_eq!(
        at(props, "notes.additionalProperties.$ref").as_str(),
        Some("#/$defs/Detail")
    );
    assert_eq!(at(props, "labels.minItems").as_i64(), Some(1));
    assert_eq!(at(props, "labels.maxItems").as_i64(), Some(3));
    let variants = at(&doc, "$defs.Status.oneOf").as_arr().unwrap();
    assert_eq!(
        at(&variants[0], "enum").as_arr().unwrap()[0].as_str(),
        Some("Ready")
    );
    assert_eq!(
        at(&variants[1], "properties.value.$ref").as_str(),
        Some("#/$defs/Detail")
    );
    let detail = at(&doc, "$defs.Detail.properties");
    assert_eq!(at(detail, "priority.minimum").as_i64(), Some(1));
    assert_eq!(at(detail, "priority.maximum").as_i64(), Some(5));
    assert_eq!(
        at(detail, "confidence.exclusiveMinimum"),
        &JsonVal::Num(-0.25)
    );
    assert_eq!(at(detail, "message.minLength").as_i64(), Some(1));

    let api = parse_json(&build_openapi_json(&p)).unwrap();
    assert_eq!(at(&api, "components.schemas.Detail.properties"), detail);
    assert_eq!(
        at(
            &api,
            "components.schemas.Report.properties.notes.additionalProperties.$ref"
        )
        .as_str(),
        Some("#/components/schemas/Detail")
    );
    assert_eq!(
        at(
            &api,
            "paths./extract.post.responses.200.content.application/json.schema.$ref"
        )
        .as_str(),
        Some("#/components/schemas/Report")
    );
    assert!(emit_sdk(&p, SdkLang::TypeScript).contains("counts: Record<string, number>"));
    assert!(emit_sdk(&p, SdkLang::Python).contains("counts: dict[str, int]"));
}

#[test]
fn schema_keeps_runtime_only_rules_and_intersections_sound() {
    let p = program(
        r#"
model Bounds {
  n: Int where n >= 1 && n >= 3 && n >= 5
  q: Int where q <= 1 || q >= 3
  name: String where len(name) >= 2
  result: Result<Int, String>
}
"#,
    );
    let doc = parse_json(
        &ModelSchemas::new(&p)
            .document("Bounds")
            .unwrap()
            .to_pretty(),
    )
    .unwrap();
    let props = at(&doc, "$defs.Bounds.properties");
    assert_eq!(at(props, "n.minimum").as_i64(), Some(1));
    assert_eq!(at(props, "n.allOf").as_arr().unwrap().len(), 2);
    assert_eq!(at(props, "q.x-aether-runtime-check").as_bool(), Some(true));
    assert!(at(props, "q").get("maximum").is_none());
    assert_eq!(at(props, "name.minLength").as_i64(), Some(1));
    assert_eq!(
        at(props, "name.x-aether-runtime-check").as_bool(),
        Some(true)
    );
    let result = at(props, "result.oneOf").as_arr().unwrap();
    assert_eq!(
        at(&result[1], "properties.error.type").as_str(),
        Some("string")
    );
}

#[test]
fn extraction_validates_maps_nested_constraints_and_defaults() {
    let p = program(&format!(
        "{}{}",
        EXAMPLE,
        r##"
test "typed maps and variants" {
  ai.mock("valid", r#"{"status":"Ready","counts":{"a":1},"notes":{},"labels":["x"]}"#)
  let success = Reports.read("valid").unwrap()
  assert success.category == "private-default"
  ai.mock("wrong count", r#"{"status":"Ready","counts":{"a":"oops"},"notes":{},"labels":["x"]}"#)
  assert Reports.read("wrong count").is_err()
  ai.mock("bad nested", r#"{"status":"Ready","counts":{},"notes":{"k":{"message":"m","priority":6,"confidence":0.7}},"labels":["x"]}"#)
  assert Reports.read("bad nested").is_err()
  ai.mock("bad variant", r#"{"status":{"_tag":"Flagged","value":{"message":"","priority":2,"confidence":0.5}},"counts":{},"notes":{},"labels":["x"]}"#)
  assert Reports.read("bad variant").is_err()
}
"##
    ));
    let (ok, output) = test_runner::run_inline_tests(&p).unwrap();
    assert!(ok, "{output}");
    let res = analyze(
        "dynamic.ae",
        EXAMPLE.replace("ai.extract(\"Report\"", "ai.extract(text"),
    );
    assert!(res.diagnostics.iter().any(|d| d.code == "E0119"));
}

#[test]
fn offline_provider_receives_only_the_exported_schema() {
    let p = program(EXAMPLE);
    let schema = ModelSchemas::new(&p)
        .document("Report")
        .unwrap()
        .to_compact();
    // Import the worker as a module. Running it as Bun's entry point starts a listener.
    let dir = std::env::temp_dir().join(format!("aether_schema_{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("worker.mjs");
    std::fs::write(&path, edge::emit_edge_worker(&p)).unwrap();
    let js = format!(
        "import worker from {};\nconst expected = {};\n{}",
        aether::json::escape_str(path.to_str().unwrap()),
        aether::json::escape_str(&schema),
        r#"
let calls = 0;
globalThis.fetch = async (_, init) => {
  calls++;
  const body = JSON.parse(init.body);
  const system = body.messages[0].content;
  if (!system.startsWith("Classify.") || !system.includes(expected) || system.includes("InternalOnly")) {
    throw new Error("unexpected provider contract");
  }
  const content = JSON.stringify({status:"Ready", counts:{a:1}, notes:{}, labels:["x"]});
  return Response.json({choices:[{message:{content}}]});
};
const response = await worker.fetch(new Request("https://example.invalid/extract", {
  method: "POST", body: JSON.stringify({text:"example"})
}), {AI_BASE_URL:"http://localhost", AI_MODEL:"offline"});
const value = await response.json();
if (calls !== 1 || !response.ok || value.status !== "Ready") throw new Error(JSON.stringify(value));
"#
    );
    let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".into());
    let mut child = Command::new(&runtime);
    if runtime == "node" {
        child.arg("--input-type=module");
    }
    let mut child = child
        .arg("-")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(js.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn cli_and_mcp_export_the_same_document_and_reject_unknown_types() {
    let cli = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_aether"))
            .args(["schema", "apps/ai-studio.ae", "--model", name])
            .output()
            .unwrap()
    };
    let mut mcp = McpServer::new();
    let manifest = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let listed = parse_json(&mcp.handle_message(&manifest).unwrap()).unwrap();
    assert!(at(&listed, "result.tools")
        .as_arr()
        .unwrap()
        .iter()
        .any(|t| at(t, "name").as_str() == Some("aether_schema")));
    let mut call = |name: &str| {
        let msg = parse_json(&r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"aether_schema","arguments":{"file":"apps/ai-studio.ae","model":"TYPE"}}}"#.replace("TYPE",name)).unwrap();
        parse_json(&mcp.handle_message(&msg).unwrap()).unwrap()
    };
    let output = cli("Insight");
    assert!(output.status.success());
    let answer = call("Insight");
    let text = at(&answer, "result.content").as_arr().unwrap()[0]
        .get("text")
        .unwrap()
        .as_str()
        .unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), text);
    assert_eq!(
        at(
            &parse_json(text).unwrap(),
            "$defs.Insight.properties.priority.maximum"
        )
        .as_i64(),
        Some(5)
    );
    let bad = cli("Missing");
    assert!(!bad.status.success() && bad.stdout.is_empty());
    assert_eq!(at(&call("Missing"), "result.isError").as_bool(), Some(true));
}

#[test]
fn cli_writes_only_after_successful_analysis_and_schema_selection() {
    let dir = std::env::temp_dir().join(format!("aether_schema_cli_{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("model.ae");
    let out = dir.join("model.json");
    let run = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_aether"))
            .arg("schema")
            .arg("--out")
            .arg(&out)
            .arg(&file)
            .args(["--model", name])
            .output()
            .unwrap()
    };
    std::fs::write(&file, "enum Empty {}").unwrap();
    assert!(run("Empty").status.success());
    let text = std::fs::read_to_string(&out).unwrap();
    assert_eq!(
        at(&parse_json(&text).unwrap(), "$defs.Empty").as_bool(),
        Some(false)
    );
    assert!(!run("Unknown").status.success());
    std::fs::write(&file, "model Incomplete {").unwrap();
    assert!(!run("Incomplete").status.success());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), text);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_file(out).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn generic_schemas_specialize_nested_fields_and_rpc_arguments() {
    let result = analyze(
        "test.oki",
        r#"
model Caja<T> { valor: T }
model Lote { cajas: List<Caja<Int>> }
service Api { fn texto(caja: Caja<String>) -> String { caja.valor } }
"#,
    );
    assert!(!result.has_errors());
    let p = &result.program;
    let schemas = ModelSchemas::new(p);
    let doc = schemas.document("Lote").unwrap().to_pretty();
    assert!(doc.contains("#/$defs/Caja.1.Int"));
    assert!(doc.contains("integer"));
    assert!(!doc.contains("Caja.1.String"));
    assert!(schemas.document("Caja").is_err());
    let api = build_openapi_json(p);
    assert!(api.contains("#/components/schemas/Caja.1.String"));
}
