use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{self, Command};
use std::time::Instant;

use aether::analyze;
use aether::codegen::{build_program, test_runner, BuildTarget};
use aether::diagnostic::diagnostics_to_json;
use aether::fixer::apply_fixes;
use aether::json::Json;
use aether::outline::{build_outline_json, render_outline_human};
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
        "--version" | "-v" => {
            println!("aether 0.2.0");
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
        r#"Aether Compiler v0.2.0 — AI-Agent-First Full-Stack Language (Backend, Web, Mobile)

USAGE:
  aether spec                                                 Print compact 1-page AI-agent language reference
  aether check   <file.ae> [--json]                           Check syntax, types, effects & server/client boundaries
  aether fix     <file.ae> [--json]                           Auto-apply deterministic compiler fixes in-place
  aether outline <file.ae> [--json]                           Print compact semantic map (models, RPCs, views, effects)
  aether build   <file.ae> [--target all|web|server|mobile] [--out dist] [--json]
                                                              Compile to Backend (Node/Bun), Web (DOM), Mobile (React Native)
  aether test    <file.ae> [--json]                           Run inline 'test' blocks
  aether dev     <file.ae> [--port 3000]                      Compile and start live full-stack Backend + Web server"#
    );
}

fn load_source(file_arg: &str) -> Result<String, String> {
    fs::read_to_string(file_arg).map_err(|e| format!("Could not read '{}': {}", file_arg, e))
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
        if a == "--target" || a == "--out" || a == "--port" {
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
    let source = match load_source(&file_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    let start = Instant::now();
    let res = analyze(&file_path, source);
    let elapsed_ms = start.elapsed().as_millis();

    if json_mode {
        println!("{}", diagnostics_to_json(&res.file, &res.diagnostics));
    } else if res.diagnostics.is_empty() {
        println!(
            "OK: '{}' passed type, effect, and boundary checks in {}ms.",
            file_path, elapsed_ms
        );
    } else {
        for d in &res.diagnostics {
            eprint!("{}", d.render_human(&res.file));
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
    let source = match load_source(&file_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    let report = apply_fixes(&file_path, &source);
    if !report.applied.is_empty() {
        if let Err(e) = fs::write(&file_path, &report.source) {
            eprintln!("Failed writing '{}': {}", file_path, e);
            return 1;
        }
    }

    if json_mode {
        let applied_json = report
            .applied
            .iter()
            .map(|f| {
                Json::obj(vec![
                    ("title", Json::s(&f.title)),
                    ("replacement", Json::s(&f.replacement)),
                ])
            })
            .collect();
        println!(
            "{}",
            Json::obj(vec![
                ("ok", Json::Bool(report.remaining_errors == 0)),
                ("file", Json::s(&file_path)),
                ("fixes_applied", Json::n(report.applied.len())),
                ("remaining_errors", Json::n(report.remaining_errors)),
                ("applied", Json::Arr(applied_json)),
            ])
            .to_pretty()
        );
    } else {
        println!(
            "Applied {} fix(es) to '{}'. Remaining errors: {}.",
            report.applied.len(),
            file_path,
            report.remaining_errors
        );
        for f in &report.applied {
            println!("  - {}", f.title);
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
    let source = match load_source(&file_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    let res = analyze(&file_path, source);
    if json_mode {
        println!("{}", build_outline_json(&res.program, &res.file));
    } else {
        print!("{}", render_outline_human(&res.program, &res.file));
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

    let source = match load_source(&file_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    let start = Instant::now();
    let res = analyze(&file_path, source);
    if res.has_errors() {
        if json_mode {
            println!("{}", diagnostics_to_json(&res.file, &res.diagnostics));
        } else {
            for d in &res.diagnostics {
                eprint!("{}", d.render_human(&res.file));
            }
        }
        return 1;
    }

    match build_program(&res.program, target, &out_dir) {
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
    let source = match load_source(&file_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    let res = analyze(&file_path, source);
    if res.has_errors() {
        if json_mode {
            println!("{}", diagnostics_to_json(&res.file, &res.diagnostics));
        } else {
            for d in &res.diagnostics {
                eprint!("{}", d.render_human(&res.file));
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
    let out_dir = PathBuf::from(".aether-dev");

    let source = match load_source(&file_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    let start = Instant::now();
    let res = analyze(&file_path, source);
    if res.has_errors() {
        for d in &res.diagnostics {
            eprint!("{}", d.render_human(&res.file));
        }
        return 1;
    }

    if let Err(e) = build_program(&res.program, BuildTarget::All, &out_dir) {
        eprintln!("Build failed: {}", e);
        return 1;
    }
    println!(
        "[aether] Compiled '{}' (server + web + mobile) in {}ms",
        file_path,
        start.elapsed().as_millis()
    );

    let server_path = out_dir.join("server").join("server.mjs");
    let runtime = if Command::new("bun").arg("--version").output().is_ok() {
        "bun"
    } else {
        "node"
    };

    println!("[aether] Starting {} on http://localhost:{}", runtime, port);
    let status = Command::new(runtime)
        .arg(&server_path)
        .env("PORT", &port)
        .status();

    match status {
        Ok(s) => s.code().unwrap_or(0),
        Err(e) => {
            eprintln!("Failed to launch dev server: {}", e);
            1
        }
    }
}
