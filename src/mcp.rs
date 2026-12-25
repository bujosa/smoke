//! Zero-dependency Model Context Protocol (MCP) server over stdio (`aether mcp`).
//!
//! Speaks newline-delimited JSON-RPC 2.0 (MCP `2024-11-05`) so any AI agent host
//! (Claude, Cursor, T3 Code, Codex, Antigravity) can call compiler primitives directly:
//! - `aether_spec`    — compact 1-page language reference
//! - `aether_check`   — multi-file type/effect/boundary check with `suggested_fixes`
//! - `aether_fix`     — apply deterministic auto-fixes in place across imported modules
//! - `aether_outline` — semantic map with exact file & line ranges
//! - `aether_test`    — run inline tests in isolated SQLite `:memory:`
//! - `aether_build`   — build Server / Web / Mobile targets
//! - `aether_symbol`  — inspect exact source snippet & signature of a single symbol
//! - `aether_schema`  — export the JSON Schema of a model or enum
//! - `aether_fmt`     — canonically format an `.ae` source file

use std::io::{self, BufRead, BufReader, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;

use crate::analyze_file;
use crate::ast::Item;
use crate::bench::{format_bench_json, run_benchmark};
use crate::brand::Brand;
use crate::codegen::test_runner;
mod workflow;
use crate::context::build_context_json;
use crate::deploy::{format_deploy_json, generate_deploy_bundle_with_options};
use crate::diagnostic::diagnostics_to_json_with_map;
use crate::fixer::apply_fixes_file;
use crate::fmt::format_file;
use crate::json::Json;
use crate::json_parse::{parse_json, JsonVal};
use crate::openapi::build_openapi_json;
use crate::outline::build_outline_json_with_map;
use crate::sdk::{emit_sdk, SdkLang};
use crate::spec::AETHER_AGENT_SPEC;
use crate::symbols::SymbolIndex;

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Default)]
pub struct McpServer {
    initialized: bool,
    brand: Brand,
}

impl McpServer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Handle a single parsed JSON-RPC 2.0 request/notification.
    /// Returns `Some(compact_json_line)` for requests, or `None` for notifications.
    pub fn handle_message(&mut self, msg: &JsonVal) -> Option<String> {
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = msg.get("id");
        let params = msg.get("params");

        match method {
            "initialize" => {
                let result = Json::obj(vec![
                    ("protocolVersion", Json::s(MCP_PROTOCOL_VERSION)),
                    (
                        "capabilities",
                        Json::obj(vec![("tools", Json::obj(vec![]))]),
                    ),
                    (
                        "serverInfo",
                        Json::obj(vec![
                            ("name", Json::s(format!("{}-mcp", self.brand.binary()))),
                            ("version", Json::s(env!("CARGO_PKG_VERSION"))),
                        ]),
                    ),
                ]);
                Some(rpc_ok(id, result))
            }
            "notifications/initialized" | "initialized" => {
                self.initialized = true;
                None
            }
            "ping" => Some(rpc_ok(id, Json::obj(vec![]))),
            "tools/list" => Some(rpc_ok(
                id,
                Json::obj(vec![("tools", tools_manifest(self.brand))]),
            )),
            "tools/call" => {
                let name = params
                    .and_then(|p| p.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let arguments = params.and_then(|p| p.get("arguments"));
                let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
                    dispatch_tool(name, arguments, self.brand)
                }));
                let (text, is_error) = match outcome {
                    Ok(Ok(t)) => (t, false),
                    Ok(Err(e)) => (e, true),
                    Err(_) => (
                        "Internal compiler panic while executing tool".to_string(),
                        true,
                    ),
                };
                let result = Json::obj(vec![
                    (
                        "content",
                        Json::Arr(vec![Json::obj(vec![
                            ("type", Json::s("text")),
                            ("text", Json::s(text)),
                        ])]),
                    ),
                    ("isError", Json::Bool(is_error)),
                ]);
                Some(rpc_ok(id, result))
            }
            _ => id.map(|_| rpc_err(id, -32601, &format!("Method not found: '{}'", method))),
        }
    }
}

fn tool_schema(
    brand: Brand,
    name: &str,
    description: &str,
    properties: Vec<(&str, Json)>,
    required: Vec<&str>,
) -> Json {
    Json::obj(vec![
        ("name", Json::s(brand.text(name))),
        ("description", Json::s(brand.text(description))),
        (
            "inputSchema",
            Json::obj(vec![
                ("type", Json::s("object")),
                (
                    "properties",
                    Json::obj(
                        properties
                            .into_iter()
                            .map(|(key, mut prop)| {
                                if let Json::Obj(fields) = &mut prop {
                                    for (name, value) in fields.iter_mut() {
                                        if name == "description" {
                                            if let Json::Str(text) = value {
                                                *text = brand.text(text);
                                            }
                                        }
                                    }
                                }
                                (key, prop)
                            })
                            .collect(),
                    ),
                ),
                (
                    "required",
                    Json::Arr(required.into_iter().map(Json::s).collect()),
                ),
            ]),
        ),
    ])
}

fn str_prop(desc: &str) -> Json {
    Json::obj(vec![
        ("type", Json::s("string")),
        ("description", Json::s(desc)),
    ])
}

fn bool_prop(desc: &str) -> Json {
    Json::obj(vec![
        ("type", Json::s("boolean")),
        ("description", Json::s(desc)),
    ])
}

fn tools_manifest(brand: Brand) -> Json {
    Json::Arr(vec![
        tool_schema(brand,
            "aether_spec",
            "Read the Aether language rules and the CLI and MCP workflow for agents. Pass section ('core', 'fullstack', 'service', 'ui', or 'full') or core: true for a smaller slice.",
            vec![
                ("core", bool_prop("Return only the language: syntax, rules, lambdas and concurrency")),
                ("section", str_prop("Optional slice: 'core', 'fullstack', 'service', 'ui', or 'full'")),
            ],
            vec![],
        ),
        tool_schema(brand,
            "aether_check",
            "Check types, effects and server/client boundaries. Return diagnostics and suggested_fixes.",
            vec![("file", str_prop("Path to the entry .ae file"))],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_fix",
            "Automatically apply all deterministic compiler suggested_fixes in place across the project.",
            vec![("file", str_prop("Path to the entry .ae file"))],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_outline",
            "Return a compact multi-file semantic outline (models, enums, services, views, routes, functions, line ranges).",
            vec![("file", str_prop("Path to the entry .ae file"))],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_test",
            "Run inline tests with an isolated SQLite in-memory database.",
            vec![("file", str_prop("Path to the entry .ae file"))],
            vec!["file"],
        ),
        workflow::build_schema(brand,false),
        workflow::build_schema(brand,true),
        tool_schema(brand,"aether_examples","List the starter catalog or read a complete example with template. Does not create files.",
            vec![("template",workflow::templates()),("es",bool_prop("Spanish descriptions and localized starter screens where available"))],vec![]),
        tool_schema(brand,"aether_ui","List built-in UI components or inspect the accepted properties of a component.",
            vec![("component",str_prop("Optional component name, e.g. Button"))],vec![]),
        tool_schema(brand,"aether_new","Create a starter in an empty project folder. Set dry_run=true to preview.",
            vec![("name",str_prop("New project directory relative to the workspace")),("template",workflow::templates()),("es",bool_prop("Spanish project guide and localized starter screens where available")),("dry_run",bool_prop("Preview only"))],vec!["name"]),
        tool_schema(brand,"aether_generate","Add one checked module and its import. CRUD creates public REST example routes. Set dry_run=true to preview.",
            vec![("name",str_prop("PascalCase name, e.g. Product")),("kind",workflow::kinds()),("dir",str_prop("Project folder, default .")),("dry_run",bool_prop("Preview only"))],vec!["kind","name"]),
        tool_schema(brand,"aether_plan","Preview without writing. Provide a project name and optional template, or kind and a module name for an existing project.",
            vec![("name",str_prop("Project folder or PascalCase module name")),("template",workflow::templates()),("es",bool_prop("Preview a Spanish project guide, for starters only")),("kind",workflow::kinds()),("dir",str_prop("Existing project for a module"))],vec!["name"]),
        tool_schema(brand,
            "aether_symbol",
            "Inspect a single symbol (Model, Enum, Service, Service.method, View, or fn) and return its exact file, line range, signature, and source snippet.",
            vec![
                ("file", str_prop("Path to the entry .ae file")),
                (
                    "symbol",
                    str_prop("Symbol name, e.g. 'Product', 'Store.checkout', or 'ShopApp'"),
                ),
            ],
            vec!["file", "symbol"],
        ),
        tool_schema(brand,
            "aether_fmt",
            "Format the source file (2-space indentation, comment-preserving, idempotent).",
            vec![
                ("file", str_prop("Path to the .ae file to format")),
                (
                    "write",
                    bool_prop("If true, write formatted output back to disk in place (default: false)"),
                ),
            ],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_schema",
            "Export JSON Schema for one Aether model or enum, including reachable types and supported where constraints.",
            vec![
                ("file", str_prop("Path to the entry .ae file")),
                ("model", str_prop("Declared model or enum name")),
            ],
            vec!["file", "model"],
        ),
        tool_schema(brand,
            "aether_openapi",
            "Generate an OpenAPI 3.1.0 JSON specification from the project's models, enums, HTTP routes, and RPC endpoints.",
            vec![("file", str_prop("Path to the entry .ae file"))],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_context",
            "Single-call ultra-compact project snapshot (files, packages, health/errors, models + FKs, services + REST/cache/rate_limit/cron, views + routes, tests) designed for instant AI-agent onboarding.",
            vec![("file", str_prop("Path to the entry .ae file"))],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_pkg_preview",
            "Preview the files, declared permissions and SHA-256 content digest of a package. Does not create an archive or publish anything.",
            vec![("dir", str_prop("Workspace-relative package directory. Defaults to the current directory."))],
            vec![],
        ),
        tool_schema(brand,
            "aether_pkg_audit",
            "Check dependency permissions, compilation, extern bindings and SHA-256 integrity. Set locked=true to compare installed direct dependencies with aether.lock.",
            vec![
                ("dir", str_prop("Project directory containing aether.json (default: '.')")),
                ("locked", bool_prop("Also compare direct dependencies with the lockfile without modifying it")),
            ],
            vec![],
        ),
        tool_schema(brand,
            "aether_migrate",
            "Generate full SQLite or PostgreSQL DDL, or pass from to plan an additive migration. A blocked plan reports blockers and returns no SQL. Never executes SQL.",
            vec![
                ("file", str_prop("Path to the entry .ae file")),
                ("from", str_prop("Optional previous .ae entry file for a schema comparison")),
                ("dialect", str_prop("Database dialect: 'sqlite' (default), 'postgres', 'mysql', 'mariadb', or 'mongo'")),
            ],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_bench",
            "Benchmark Aether compiler pipeline latency (analyze + Server/Web/Mobile/Edge emit in microseconds, KLOC/s) and output bundle/AI-context sizes.",
            vec![
                ("file", str_prop("Path to the entry .ae file")),
                (
                    "iterations",
                    Json::obj(vec![
                        ("type", Json::s("integer")),
                        (
                            "description",
                            Json::s("Number of benchmark iterations (default: 5, max: 200)"),
                        ),
                    ]),
                ),
            ],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_deploy",
            "Generate a complete zero-dependency production deployment bundle (Dockerfile, docker-compose.yml, fly.toml, render.yaml, wrangler.toml, SQLite+PostgreSQL migrations, and minified builds). Set native=true for a ~10 MB single-binary Alpine C11 container.",
            vec![
                ("file", str_prop("Path to the entry .smoke file (.oz, .oki and .ae also work)")),
                ("out", str_prop("Output directory (default: 'deploy')")),
                ("name", str_prop("Optional application slug override")),
                ("native", bool_prop("Build a ~10 MB single-binary Alpine native C11 container instead of Bun/JS (default false)")),
            ],
            vec!["file"],
        ),
        tool_schema(brand,
            "aether_sdk",
            "Generate a zero-dependency typed TypeScript or Python client SDK directly from the project's models, enums, and services.",
            vec![
                ("file", str_prop("Path to the entry .ae file")),
                ("lang", str_prop("Target SDK language: 'ts' (default) or 'python'")),
            ],
            vec!["file"],
        ),
    ])
}

fn req_str<'a>(args: Option<&'a JsonVal>, key: &str) -> Result<&'a str, String> {
    args.and_then(|a| a.get(key))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing required string argument '{}'", key))
}

fn dispatch_tool(name: &str, args: Option<&JsonVal>, brand: Brand) -> Result<String, String> {
    let normalized;
    let name = if let Some(suffix) = name
        .strip_prefix(brand.binary())
        .and_then(|s| s.strip_prefix('_'))
    {
        normalized = format!("aether_{suffix}");
        normalized.as_str()
    } else {
        name
    };
    match name {
        "aether_examples" | "aether_new" | "aether_plan" | "aether_generate" | "aether_ui"
        | "aether_build" | "aether_verify" => workflow::run(name, args, brand),
        "aether_spec" => {
            let text = if workflow::flag(args, "core")? {
                crate::spec::core()
            } else {
                match args.and_then(|v| v.get("section")).and_then(|v| v.as_str()) {
                    None | Some("full") => AETHER_AGENT_SPEC.to_string(),
                    Some("core") => crate::spec::core(),
                    Some("fullstack") => crate::spec::fullstack(),
                    Some("service") => crate::spec::service(),
                    Some("ui") => crate::spec::ui(),
                    Some(other) => {
                        return Err(format!(
                            "Unknown spec section '{other}'. Choose core, fullstack, service, ui, or full."
                        ));
                    }
                }
            };
            Ok(brand.text(&text))
        }
        "aether_check" => {
            let file = req_str(args, "file")?;
            let res = crate::analyze_file_with_mode(file, workflow::flag(args, "strict")?)?;
            Ok(diagnostics_to_json_with_map(&res.files, &res.diagnostics))
        }
        "aether_fix" => {
            let file = req_str(args, "file")?;
            let report = apply_fixes_file(file)?;
            let applied = report
                .applied
                .iter()
                .map(|f| {
                    Json::obj(vec![
                        ("file", Json::s(&f.file)),
                        ("title", Json::s(&f.title)),
                        ("replacement", Json::s(&f.replacement)),
                    ])
                })
                .collect();
            let modified = report.files_modified.iter().map(Json::s).collect();
            Ok(Json::obj(vec![
                ("ok", Json::Bool(report.remaining_errors == 0)),
                ("file", Json::s(file)),
                ("files_modified", Json::Arr(modified)),
                ("fixes_applied", Json::n(report.applied.len())),
                ("remaining_errors", Json::n(report.remaining_errors)),
                ("applied", Json::Arr(applied)),
            ])
            .to_pretty())
        }
        "aether_outline" => {
            let file = req_str(args, "file")?;
            let res = analyze_file(file)?;
            Ok(build_outline_json_with_map(&res.program, &res.files))
        }
        "aether_test" => {
            let file = req_str(args, "file")?;
            let res = crate::analyze_file_with_mode(file, workflow::flag(args, "strict")?)?;
            if res.has_errors() {
                return Err(diagnostics_to_json_with_map(&res.files, &res.diagnostics));
            }
            let (ok, output) = test_runner::run_for_target(&res.program, &res.files, None, None)?;
            if ok {
                Ok(output.trim().to_string())
            } else {
                Err(output.trim().to_string())
            }
        }
        "aether_symbol" => {
            let file = req_str(args, "file")?;
            let symbol = req_str(args, "symbol")?;
            let res = analyze_file(file)?;
            let (qualifier, ident) = match symbol.split_once('.') {
                Some((q, i)) => (Some(q), i),
                None => (None, symbol),
            };
            let idx = SymbolIndex::build(&res.program, &res.files);
            let Some(sym) = idx.lookup(qualifier, ident) else {
                return Err(format!("Symbol '{}' not found in '{}'", symbol, file));
            };

            // Locate the full item span for exact source extraction
            let full_span = find_symbol_span(&res.program, qualifier, ident);
            let (file_name, start_line, end_line, source_snippet) = if let Some(sp) = full_span {
                let (fe, local) = res.files.resolve_entry(sp);
                let sl = fe.file.line_col(local.start).line;
                let el = fe.file.line_col(local.end).line;
                let snip = fe
                    .file
                    .source
                    .get(local.start..local.end.min(fe.file.source.len()))
                    .unwrap_or("")
                    .to_string();
                (fe.file.name.clone(), sl, el, snip)
            } else {
                (
                    sym.location.file_name.clone(),
                    sym.location.start_line as usize + 1,
                    sym.location.end_line as usize + 1,
                    String::new(),
                )
            };

            Ok(Json::obj(vec![
                ("symbol", Json::s(symbol)),
                ("kind", Json::s(sym.kind)),
                ("file", Json::s(file_name)),
                ("start_line", Json::n(start_line)),
                ("end_line", Json::n(end_line)),
                ("signature", Json::s(&sym.hover_md)),
                ("source", Json::s(source_snippet)),
            ])
            .to_pretty())
        }
        "aether_fmt" => {
            let file = req_str(args, "file")?;
            let write = args
                .and_then(|a| a.get("write"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let res = format_file(std::path::Path::new(file), write)?;
            Ok(Json::obj(vec![
                ("file", Json::s(file)),
                ("changed", Json::Bool(res.changed)),
                ("written", Json::Bool(write && res.changed)),
                ("formatted", Json::s(res.formatted)),
            ])
            .to_pretty())
        }
        "aether_schema" => {
            crate::schema::export_schema(req_str(args, "file")?, req_str(args, "model")?)
        }
        "aether_openapi" => {
            let file = req_str(args, "file")?;
            let res = analyze_file(file)?;
            if res.has_errors() {
                return Err(format!(
                    "Cannot generate OpenAPI spec: '{}' has compile errors",
                    file
                ));
            }
            Ok(build_openapi_json(&res.program))
        }
        "aether_context" => {
            let file = req_str(args, "file")?;
            let res = analyze_file(file)?;
            Ok(build_context_json(
                &res.program,
                &res.files,
                &res.diagnostics,
            ))
        }
        "aether_pkg_preview" => {
            let dir = if args.and_then(|a| a.get("dir")).is_some() {
                req_str(args, "dir")?
            } else {
                "."
            };
            Ok(crate::package::preview_package(workflow::local_path(dir)?)?.to_pretty())
        }
        "aether_pkg_audit" => {
            let dir = args
                .and_then(|a| a.get("dir"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(".");
            let locked = workflow::flag(args, "locked")?;
            let (manifest, entries) =
                crate::package::audit_project_with_lock(std::path::Path::new(dir), locked)?;
            Ok(crate::package::format_audit_json(&manifest, &entries))
        }
        "aether_migrate" => {
            let file = req_str(args, "file")?;
            let dialect = match args.and_then(|a| a.get("dialect")).and_then(|v| v.as_str()) {
                Some(d) => d.parse::<crate::migrate::SqlDialect>()?,
                None => crate::migrate::SqlDialect::Sqlite,
            };
            if args.and_then(|a| a.get("from")).is_some() {
                let from = req_str(args, "from")?;
                let delta = crate::migrate::plan_delta(from, file, dialect)?;
                return if delta.blockers.is_empty() {
                    Ok(delta.to_json())
                } else {
                    Err(delta.to_json())
                };
            }
            let res = analyze_file(file)?;
            if res.has_errors() {
                return Err(format!(
                    "Cannot generate migration: '{}' has compile errors",
                    file
                ));
            }
            let plan = crate::migrate::build_migration_with_dialect(&res.program, dialect);
            Ok(crate::migrate::migration_plan_json(&plan))
        }
        "aether_bench" => {
            let file = req_str(args, "file")?;
            let iters = args
                .and_then(|a| a.get("iterations"))
                .and_then(|v| v.as_i64())
                .map(|n| n.max(1) as usize)
                .unwrap_or(5);
            let report = run_benchmark(file, iters)?;
            Ok(format_bench_json(&report))
        }
        "aether_deploy" => {
            let file = req_str(args, "file")?;
            let out = PathBuf::from(
                args.and_then(|a| a.get("out"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("deploy"),
            );
            let app_name = args
                .and_then(|a| a.get("name"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty());
            let res = analyze_file(file)?;
            if res.has_errors() {
                return Err(format!(
                    "Cannot generate deploy bundle: '{}' has compile errors",
                    file
                ));
            }
            let native_c = workflow::flag(args, "native")?;
            let plan = generate_deploy_bundle_with_options(
                &res.program,
                &res.files,
                &out,
                app_name,
                native_c,
            )?;
            Ok(format_deploy_json(&plan))
        }
        "aether_sdk" => {
            let file = req_str(args, "file")?;
            let lang = match args.and_then(|a| a.get("lang")).and_then(|v| v.as_str()) {
                Some(l) => l.parse::<SdkLang>()?,
                None => SdkLang::TypeScript,
            };
            let res = analyze_file(file)?;
            if res.has_errors() {
                return Err(format!(
                    "Cannot generate SDK: '{}' has compile errors",
                    file
                ));
            }
            Ok(emit_sdk(&res.program, lang))
        }
        other => Err(format!("Unknown MCP tool '{}'", other)),
    }
}

fn find_symbol_span(
    program: &crate::ast::Program,
    qualifier: Option<&str>,
    ident: &str,
) -> Option<crate::span::Span> {
    for item in &program.items {
        match item {
            Item::Model(m) => {
                if qualifier.is_none() && m.name == ident {
                    return Some(m.span);
                }
                if qualifier == Some(m.name.as_str()) {
                    if let Some(f) = m.fields.iter().find(|f| f.name == ident) {
                        return Some(f.span);
                    }
                }
            }
            Item::Enum(e) => {
                if qualifier.is_none() && e.name == ident {
                    return Some(e.span);
                }
                if qualifier == Some(e.name.as_str()) {
                    if let Some(v) = e.variants.iter().find(|v| v.name == ident) {
                        return Some(v.span);
                    }
                }
            }
            Item::Service(s) => {
                if qualifier.is_none() && s.name == ident {
                    return Some(s.span);
                }
                if qualifier == Some(s.name.as_str()) {
                    if let Some(m) = s.methods.iter().find(|m| m.name == ident) {
                        return Some(m.span);
                    }
                }
            }
            Item::View(v) if qualifier.is_none() && v.name == ident => return Some(v.span),
            Item::Fn(f) if qualifier.is_none() && f.name == ident => return Some(f.span),
            _ => {}
        }
    }
    None
}

fn id_to_json(id: Option<&JsonVal>) -> Json {
    match id {
        Some(JsonVal::Num(n)) => Json::Num(*n as i64),
        Some(JsonVal::Str(s)) => Json::s(s),
        _ => Json::Null,
    }
}

fn rpc_ok(id: Option<&JsonVal>, result: Json) -> String {
    Json::obj(vec![
        ("jsonrpc", Json::s("2.0")),
        ("id", id_to_json(id)),
        ("result", result),
    ])
    .to_compact()
}

fn rpc_err(id: Option<&JsonVal>, code: i64, message: &str) -> String {
    Json::obj(vec![
        ("jsonrpc", Json::s("2.0")),
        ("id", id_to_json(id)),
        (
            "error",
            Json::obj(vec![
                ("code", Json::Num(code)),
                ("message", Json::s(message)),
            ]),
        ),
    ])
    .to_compact()
}

pub fn run_mcp_stdio() -> i32 {
    run_mcp_for(Brand::Aether)
}

pub fn run_mcp_for(brand: Brand) -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = McpServer {
        brand,
        ..McpServer::new()
    };

    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return 0,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match parse_json(trimmed) {
                    Ok(msg) => {
                        if let Some(resp) = server.handle_message(&msg) {
                            if writeln!(writer, "{}", resp).is_err() || writer.flush().is_err() {
                                return 1;
                            }
                        }
                    }
                    Err(e) => {
                        let resp = rpc_err(None, -32700, &format!("Parse error: {}", e));
                        if writeln!(writer, "{}", resp).is_err() || writer.flush().is_err() {
                            return 1;
                        }
                    }
                }
            }
            Err(_) => return 1,
        }
    }
}
