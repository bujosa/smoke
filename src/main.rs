use std::env;
use std::path::PathBuf;
use std::process;
use std::time::Instant;

use aether::{analyze_file, codegen::{build_program_with_files, test_runner, BuildTarget}};
use aether::dev::run_dev;
use aether::diagnostic::diagnostics_to_json_with_map;
use aether::fixer::apply_fixes_file;
use aether::fmt::format_file;
use aether::json::Json;
use aether::lsp::run_lsp_stdio;
use aether::mcp::run_mcp_stdio;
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
        "build" => cmd_build(rest),
        "test" => cmd_test(rest),
        "dev" => cmd_dev(rest),
        "new" => cmd_new(rest),
        "fmt" => cmd_fmt(rest),
        "lsp" => run_lsp_stdio(),
        "mcp" => run_mcp_stdio(),
        "--version" | "-v" => {
            println!("aether 0.6.1");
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
        r#"Aether Compiler v0.6.1 — AI-Agent-First Full-Stack Language (Backend, Web, Mobile)

USAGE:
  aether spec                                                 Print compact 1-page AI-agent language reference
  aether check   <file.ae> [--json]                           Check syntax, types, effects & server/client boundaries
  aether fix     <file.ae> [--json]                           Auto-apply deterministic compiler fixes in-place
  aether fmt     <file.ae> [--write] [--check]                Format .ae source canonically (2-space, comment-preserving)
  aether outline <file.ae> [--json]                           Print compact semantic map (models, RPCs, views, effects)
  aether build   <file.ae> [--target all|web|server|mobile] [--out dist] [--json]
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

    match build_program_with_files(&res.program, &res.files, target, &out_dir) {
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
