use std::env;
use std::path::PathBuf;
use std::process;
use std::time::Instant;

use aether::{analyze_file, codegen::{build_program_with_options, test_runner, BuildOptions, BuildTarget}};
use aether::context::{build_context_json, build_context_markdown};
use aether::dev::run_dev;
use aether::diagnostic::diagnostics_to_json_with_map;
use aether::fixer::apply_fixes_file;
use aether::fmt::format_file;
use aether::json::Json;
use aether::lsp::run_lsp_stdio;
use aether::mcp::run_mcp_stdio;
use aether::openapi::build_openapi_json;
use aether::outline::{build_outline_json_with_map, render_outline_human_with_map};
use aether::scaffold::{scaffold_project, ProjectTemplate};
use aether::spec::AETHER_AGENT_SPEC;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return;
    }

    let cmd = args[0].as_str();
    let rest = &args[1..];

    let exit_code = match cmd {
        "spec" => {
            print!("{}", AETHER_AGENT_SPEC);
            0
        }
        "check" => cmd_check(rest),
        "fix" => cmd_fix(rest),
        "outline" => cmd_outline(rest),
        "context" => cmd_context(rest),
        "build" => cmd_build(rest),
        "test" => cmd_test(rest),
        "dev" => cmd_dev(rest),
        "new" => cmd_new(rest),
        "fmt" => cmd_fmt(rest),
        "openapi" => cmd_openapi(rest),
        "doctor" => cmd_doctor(rest),
        "lsp" => run_lsp_stdio(),
        "mcp" => run_mcp_stdio(),
        "--version" | "-v" => {
            println!("aether 0.9.0");
            0
        }
        other => {
            eprintln!("Unknown command '{}'. Run 'aether --help' for usage.", other);
            1
        }
    };

    process::exit(exit_code);
}

fn print_help() {
    println!(
        r#"Aether Compiler v0.9.0 — AI-Agent-First Full-Stack Language (Backend, Web, Mobile)

USAGE:
  aether spec                                                 Print compact 1-page AI-agent language reference
  aether context <file.ae> [--json]                           Single-call ultra-compact project snapshot for AI agents
  aether check   <file.ae> [--json]                           Check syntax, types, effects & server/client boundaries
  aether fix     <file.ae> [--json]                           Auto-apply deterministic compiler fixes in-place
  aether fmt     <file.ae> [--write] [--check]                Format .ae source canonically (2-space, comment-preserving)
  aether outline <file.ae> [--json]                           Print compact semantic map (models, RPCs, views, effects)
  aether openapi <file.ae> [--out openapi.json]               Generate OpenAPI 3.1.0 JSON schema for all REST & RPC routes
  aether doctor  [--json]                                     Check local Bun/Node/SQLite runtime readiness
  aether build   <file.ae> [--target all|web|server|mobile] [--out dist] [--minify] [--json]
                                                              Compile to Backend (Node/Bun), Web (DOM), Mobile (React Native)
  aether test    <file.ae> [--json]                           Run inline 'test' blocks
  aether dev     <file.ae> [--port 3000]                      Live-reloading full-stack dev server (watch + SSE HMR)
  aether new     <name> [--template fullstack|api|minimal]    Scaffold a new Aether project
  aether lsp                                                  Start Language Server Protocol (stdio) for VS Code / editors
  aether mcp                                                  Start Model Context Protocol (MCP) server (stdio) for AI agents"#
    );
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn get_opt(args: &[String], key: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == key {
            return args.get(i + 1).cloned();
        }
        i += 1;
    }
    None
}

fn first_positional(args: &[String]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--target" || a == "--out" || a == "--port" || a == "--template" {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        return Some(a.clone());
    }
    None
}

fn cmd_check(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether check <file.ae> [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");

    let start = Instant::now();
    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    let elapsed_ms = start.elapsed().as_millis();

    if json_mode {
        println!("{}", diagnostics_to_json_with_map(&res.files, &res.diagnostics));
    } else if res.diagnostics.is_empty() {
        println!(
            "OK: '{}' passed type, effect, and boundary checks in {}ms.",
            file_path, elapsed_ms
        );
    } else {
        for d in &res.diagnostics {
            eprint!("{}", d.render_human_with_map(&res.files));
        }
    }

    if res.has_errors() { 1 } else { 0 }
}

fn cmd_fix(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether fix <file.ae> [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");
    let report = match apply_fixes_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    if json_mode {
        let applied_json = report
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
        let files_json = report
            .files_modified
            .iter()
            .map(|f| Json::s(f))
            .collect();
        println!(
            "{}",
            Json::obj(vec![
                ("ok", Json::Bool(report.remaining_errors == 0)),
                ("file", Json::s(&file_path)),
                ("files_modified", Json::Arr(files_json)),
                ("fixes_applied", Json::n(report.applied.len())),
                ("remaining_errors", Json::n(report.remaining_errors)),
                ("applied", Json::Arr(applied_json)),
            ])
            .to_pretty()
        );
    } else {
        println!(
            "Applied {} fix(es) across {} file(s). Remaining errors: {}.",
            report.applied.len(),
            report.files_modified.len(),
            report.remaining_errors
        );
        for f in &report.applied {
            println!("  - [{}] {}", f.file, f.title);
        }
    }

    if report.remaining_errors == 0 { 0 } else { 1 }
}

fn cmd_outline(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether outline <file.ae> [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");

    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if json_mode {
        println!("{}", build_outline_json_with_map(&res.program, &res.files));
    } else {
        print!("{}", render_outline_human_with_map(&res.program, &res.files));
    }
    0
}

fn cmd_build(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether build <file.ae> [--target all|web|server|mobile] [--out dist] [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");
    let minify = has_flag(args, "--minify");
    let out_dir = PathBuf::from(get_opt(args, "--out").unwrap_or_else(|| "dist".to_string()));
    let target = match get_opt(args, "--target")
        .unwrap_or_else(|| "all".to_string())
        .as_str()
    {
        "all" => BuildTarget::All,
        "server" | "backend" => BuildTarget::Server,
        "web" | "frontend" => BuildTarget::Web,
        "mobile" => BuildTarget::Mobile,
        other => {
            eprintln!("Unknown target '{}'. Expected all, server, web, or mobile.", other);
            return 1;
        }
    };

    let start = Instant::now();
    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        if json_mode {
            println!("{}", diagnostics_to_json_with_map(&res.files, &res.diagnostics));
        } else {
            for d in &res.diagnostics {
                eprint!("{}", d.render_human_with_map(&res.files));
            }
        }
        return 1;
    }

    match build_program_with_options(
        &res.program,
        Some(&res.files),
        target,
        &out_dir,
        BuildOptions { minify },
    ) {
        Ok(artifacts) => {
            let ms = start.elapsed().as_millis();
            if json_mode {
                let items = artifacts
                    .iter()
                    .map(|a| {
                        Json::obj(vec![
                            ("target", Json::s(&a.target)),
                            ("path", Json::s(a.path.display().to_string())),
                        ])
                    })
                    .collect();
                println!(
                    "{}",
                    Json::obj(vec![
                        ("ok", Json::Bool(true)),
                        ("duration_ms", Json::n(ms as usize)),
                        ("artifacts", Json::Arr(items)),
                    ])
                    .to_pretty()
                );
            } else {
                println!("Built '{}' in {}ms:", file_path, ms);
                for a in &artifacts {
                    println!("  [{}] {}", a.target, a.path.display());
                }
            }
            0
        }
        Err(e) => {
            eprintln!("Build failed: {}", e);
            1
        }
    }
}

fn cmd_test(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether test <file.ae> [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");

    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        if json_mode {
            println!("{}", diagnostics_to_json_with_map(&res.files, &res.diagnostics));
        } else {
            for d in &res.diagnostics {
                eprint!("{}", d.render_human_with_map(&res.files));
            }
        }
        return 1;
    }

    match test_runner::run_inline_tests(&res.program) {
        Ok((ok, output)) => {
            if json_mode {
                println!("{}", output.trim());
            } else {
                println!("{}", output.trim());
            }
            if ok { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("Test execution failed: {}", e);
            1
        }
    }
}

fn cmd_dev(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether dev <file.ae> [--port 3000]");
        return 1;
    };
    let port = get_opt(args, "--port").unwrap_or_else(|| "3000".to_string());
    run_dev(&file_path, &port)
}

fn cmd_new(args: &[String]) -> i32 {
    let Some(name) = first_positional(args) else {
        eprintln!("Usage: aether new <name> [--template fullstack|api|minimal]");
        return 1;
    };
    let tmpl_name = get_opt(args, "--template").unwrap_or_else(|| "fullstack".to_string());
    let template = match ProjectTemplate::parse(&tmpl_name) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    let target_dir = PathBuf::from(&name);
    let project_label = target_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&name);
    match scaffold_project(&target_dir, project_label, template) {
        Ok(files) => {
            println!(
                "Created Aether ({}) project '{}' ({} files):",
                tmpl_name,
                name,
                files.len()
            );
            for f in &files {
                println!("  + {}", f.display());
            }
            println!("\nNext steps:");
            println!("  cd {}", name);
            println!("  aether check app.ae");
            println!("  aether test app.ae");
            println!("  aether dev app.ae --port 3000");
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn cmd_fmt(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether fmt <file.ae> [--write|-w] [--check]");
        return 1;
    };
    let write = has_flag(args, "--write") || has_flag(args, "-w");
    let check = has_flag(args, "--check");
    match format_file(std::path::Path::new(&file_path), write && !check) {
        Ok(res) => {
            if check {
                if res.changed {
                    eprintln!("Needs formatting: {}", file_path);
                    1
                } else {
                    0
                }
            } else if write {
                if res.changed {
                    println!("Formatted '{}'.", file_path);
                } else {
                    println!("Already formatted: '{}'.", file_path);
                }
                0
            } else {
                print!("{}", res.formatted);
                0
            }
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn cmd_context(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether context <file.ae> [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");
    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if json_mode {
        println!("{}", build_context_json(&res.program, &res.files, &res.diagnostics));
    } else {
        print!("{}", build_context_markdown(&res.program, &res.files, &res.diagnostics));
    }
    if res.has_errors() { 1 } else { 0 }
}

fn cmd_openapi(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether openapi <file.ae> [--out openapi.json]");
        return 1;
    };
    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        eprintln!("Cannot emit OpenAPI spec: '{}' has compile errors. Run 'aether check {}' first.", file_path, file_path);
        return 1;
    }
    let spec = build_openapi_json(&res.program);
    if let Some(out_path) = get_opt(args, "--out") {
        if let Err(e) = std::fs::write(&out_path, &spec) {
            eprintln!("Failed writing '{}': {}", out_path, e);
            return 1;
        }
        println!("Wrote OpenAPI 3.1.0 spec to '{}'.", out_path);
    } else {
        println!("{}", spec);
    }
    0
}

fn probe_cmd(bin: &str, args: &[&str]) -> Option<String> {
    std::process::Command::new(bin)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn cmd_doctor(args: &[String]) -> i32 {
    let json_mode = has_flag(args, "--json");
    let bun_ver = probe_cmd("bun", &["--version"]);
    let node_ver = probe_cmd("node", &["--version"]);
    let bun_sqlite = bun_ver.is_some()
        && probe_cmd("bun", &["-e", "import { Database } from 'bun:sqlite'; new Database(':memory:'); console.log('ok')"])
            .as_deref()
            == Some("ok");
    let node_sqlite = node_ver.is_some()
        && probe_cmd("node", &["-e", "import('node:sqlite').then(m => { new m.DatabaseSync(':memory:'); console.log('ok'); })"])
            .as_deref()
            == Some("ok");
    let has_runtime = bun_ver.is_some() || node_ver.is_some();
    let has_sqlite = bun_sqlite || node_sqlite;

    if json_mode {
        println!(
            "{}",
            Json::obj(vec![
                ("ok", Json::Bool(has_runtime)),
                ("compiler_version", Json::s("0.9.0")),
                ("bun", bun_ver.as_deref().map(Json::s).unwrap_or(Json::Null)),
                ("node", node_ver.as_deref().map(Json::s).unwrap_or(Json::Null)),
                ("sqlite_bun", Json::Bool(bun_sqlite)),
                ("sqlite_node", Json::Bool(node_sqlite)),
                ("sqlite_ready", Json::Bool(has_sqlite)),
            ])
            .to_pretty()
        );
    } else {
        println!("Aether Doctor (v0.9.0)");
        println!("  Bun runtime:   {}", bun_ver.as_deref().unwrap_or("not found"));
        println!("  Node runtime:  {}", node_ver.as_deref().unwrap_or("not found"));
        println!("  SQLite (Bun):  {}", if bun_sqlite { "ready" } else { "unavailable" });
        println!("  SQLite (Node): {}", if node_sqlite { "ready" } else { "unavailable" });
        println!(
            "  Status:        {}",
            if has_runtime && has_sqlite {
                "OK — ready for full-stack SQLite, HTTP/REST, Live SSE, and tests"
            } else if has_runtime {
                "OK — runtime ready (JSON fallback DB; upgrade Node >= 22.5 or install Bun for SQLite)"
            } else {
                "ERROR — install Bun or Node.js (>= 20) to run Aether servers and tests"
            }
        );
    }
    if has_runtime { 0 } else { 1 }
}
