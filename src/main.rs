use std::env;
use std::path::PathBuf;
use std::process;
use std::time::Instant;

use aether::{analyze_file, codegen::{build_program_with_options, test_runner, BuildOptions, BuildTarget}};
use aether::bench::{format_bench_human, format_bench_json, run_benchmark};
use aether::context::{build_context_json, build_context_markdown};
use aether::deploy::{format_deploy_json, generate_deploy_bundle};
use aether::dev::run_dev;
use aether::diagnostic::diagnostics_to_json_with_map;
use aether::fixer::apply_fixes_file;
use aether::fmt::format_file;
use aether::json::Json;
use aether::lsp::run_lsp_stdio;
use aether::mcp::run_mcp_stdio;
use aether::migrate::{build_migration_with_dialect, migration_plan_json, SqlDialect};
use aether::openapi::build_openapi_json;
use aether::outline::{build_outline_json_with_map, render_outline_human_with_map};
use aether::package::{
    add_dependency, audit_project, format_audit_json, install_dependencies, pack_package,
    DepSource, DepSpec,
};
use aether::scaffold::{scaffold_project, ProjectTemplate};
use aether::sdk::{emit_sdk, SdkLang};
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
        "add" => cmd_add(rest),
        "install" => cmd_install(rest),
        "pkg" => cmd_pkg(rest),
        "migrate" => cmd_migrate(rest),
        "bench" => cmd_bench(rest),
        "deploy" => cmd_deploy(rest),
        "sdk" => cmd_sdk(rest),
        "fmt" => cmd_fmt(rest),
        "openapi" => cmd_openapi(rest),
        "doctor" => cmd_doctor(rest),
        "lsp" => run_lsp_stdio(),
        "mcp" => run_mcp_stdio(),
        "--version" | "-v" => {
            println!("aether 1.3.0");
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
        r#"Aether Compiler v1.3.0 — AI-Agent-First Full-Stack Language (Backend, Web, Mobile, Edge)

USAGE:
  aether spec                                                 Print compact 1-page AI-agent language reference
  aether context <file.ae> [--json]                           Single-call ultra-compact project snapshot for AI agents
  aether check   <file.ae> [--json]                           Check syntax, types, effects & server/client boundaries
  aether fix     <file.ae> [--json]                           Auto-apply deterministic compiler fixes in-place
  aether fmt     <file.ae> [--write] [--check]                Format .ae source canonically (2-space, comment-preserving)
  aether outline <file.ae> [--json]                           Print compact semantic map (models, RPCs, views, effects)
  aether openapi <file.ae> [--out openapi.json]               Generate OpenAPI 3.1.0 JSON schema for all REST & RPC routes
  aether migrate <file.ae> [--dialect sqlite|postgres] [--out migrations/] [--json]
                                                              Generate deterministic SQLite/PostgreSQL DDL + SHA-256 hash
  aether sdk     <file.ae> [--lang ts|python] [--out sdk/]    Generate zero-dep typed TypeScript or Python client SDK
  aether bench   <file.ae> [--iterations 10] [--json]         Benchmark compile speed (KLOC/s), 4-target emit & bundle sizes
  aether deploy  <file.ae> [--out deploy] [--name app] [--json]
                                                              Generate Dockerfile, docker-compose, fly.toml, render.yaml, Edge & SQL
  aether doctor  [--json]                                     Check local Bun/Node/SQLite runtime readiness
  aether build   <file.ae> [--target all|web|server|mobile|edge] [--out dist] [--minify] [--json]
                                                              Compile to Backend, Web, Mobile (Expo), or Edge Worker
  aether test    <file.ae> [--json]                           Run inline 'test' blocks
  aether dev     <file.ae> [--port 3000]                      Live-reloading full-stack dev server (watch + SSE HMR)
  aether new     <name> [--template fullstack|api|minimal|package]
                                                              Scaffold a new Aether app or reusable package
  aether add     <pkg> (--path <dir> | --git <url>) [--rev|--tag|--branch <ref>] [--permissions a,b]
                                                              Add a capability-sandboxed package to aether.json & aether.lock
  aether install [dir]                                        Install/restore all dependencies from aether.json
  aether pkg     audit [dir] [--json] | pack [dir] [--out f]  Audit dependency capabilities or pack a .tar.gz release
  aether lsp                                                  Start Language Server Protocol (stdio) for VS Code / editors
  aether mcp                                                  Start Model Context Protocol (MCP) server (15 AI-agent tools)"#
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
        if matches!(
            a.as_str(),
            "--target"
                | "--out"
                | "--port"
                | "--template"
                | "--path"
                | "--git"
                | "--rev"
                | "--tag"
                | "--branch"
                | "--permissions"
                | "--dir"
                | "--iterations"
                | "--dialect"
                | "--name"
                | "--lang"
        ) {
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
        "edge" => BuildTarget::Edge,
        other => {
            eprintln!("Unknown target '{}'. Expected all, server, web, mobile, or edge.", other);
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
        eprintln!("Usage: aether new <name> [--template fullstack|api|minimal|package]");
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
            if template == ProjectTemplate::Package {
                println!("  aether check src/lib.ae");
                println!("  aether test src/lib.ae");
                println!("  aether pkg pack");
            } else {
                println!("  aether check app.ae");
                println!("  aether test app.ae");
                println!("  aether dev app.ae --port 3000");
            }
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
                ("compiler_version", Json::s("1.0.0")),
                ("bun", bun_ver.as_deref().map(Json::s).unwrap_or(Json::Null)),
                ("node", node_ver.as_deref().map(Json::s).unwrap_or(Json::Null)),
                ("sqlite_bun", Json::Bool(bun_sqlite)),
                ("sqlite_node", Json::Bool(node_sqlite)),
                ("sqlite_ready", Json::Bool(has_sqlite)),
            ])
            .to_pretty()
        );
    } else {
        println!("Aether Doctor (v1.0.0)");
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

fn cmd_add(args: &[String]) -> i32 {
    let Some(pkg_name) = first_positional(args) else {
        eprintln!("Usage: aether add <pkg> (--path <dir> | --git <url>) [--rev|--tag|--branch <ref>] [--permissions a,b] [--dir <project>]");
        return 1;
    };
    let project_dir = get_opt(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let perms = get_opt(args, "--permissions").map(|s| {
        if s.trim().is_empty() || s.trim() == "none" {
            Vec::new()
        } else {
            s.split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect()
        }
    });
    let source = if let Some(p) = get_opt(args, "--path") {
        DepSource::Path(p)
    } else if let Some(url) = get_opt(args, "--git") {
        DepSource::Git {
            url,
            rev: get_opt(args, "--rev"),
            tag: get_opt(args, "--tag"),
            branch: get_opt(args, "--branch"),
        }
    } else {
        eprintln!("Specify either --path <dir> or --git <url> when adding '{}'.", pkg_name);
        return 1;
    };
    let spec = DepSpec {
        source,
        permissions: perms,
    };
    match add_dependency(&project_dir, &pkg_name, spec) {
        Ok((_manifest, note)) => {
            println!("Added package {} and updated aether.json + aether.lock.", note);
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn cmd_install(args: &[String]) -> i32 {
    let dir = first_positional(args)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    match install_dependencies(&dir) {
        Ok(list) => {
            if list.is_empty() {
                println!("No dependencies declared in aether.json.");
            } else {
                println!("Installed {} package(s) and refreshed aether.lock:", list.len());
                for item in list {
                    println!("  + {}", item);
                }
            }
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn cmd_pkg(args: &[String]) -> i32 {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        eprintln!("Usage:\n  aether pkg audit [dir] [--json]\n  aether pkg pack [dir] [--out <file.tar.gz>]");
        return 1;
    };
    let rest = &args[1..];
    match sub {
        "audit" => {
            let dir = first_positional(rest)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let json_mode = has_flag(rest, "--json");
            match audit_project(&dir) {
                Ok((manifest, entries)) => {
                    let ok = entries.iter().all(|e| e.violations.is_empty());
                    if json_mode {
                        println!("{}", format_audit_json(&manifest, &entries));
                    } else if entries.is_empty() {
                        println!("Aether Package Audit ({}): 0 dependencies.", manifest.name);
                    } else {
                        println!("Aether Package Audit ({} — {} dep(s)):", manifest.name, entries.len());
                        for e in &entries {
                            let perm_str = match &e.declared_permissions {
                                Some(ps) if ps.is_empty() => "pure ([])".to_string(),
                                Some(ps) => ps.join(", "),
                                None => "unrestricted".to_string(),
                            };
                            let eff_str = if e.actual_effects.is_empty() {
                                "pure".to_string()
                            } else {
                                e.actual_effects.join(", ")
                            };
                            let status = if e.violations.is_empty() { "OK" } else { "VIOLATION" };
                            println!(
                                "  [{}] {}@{} ({}) · perms: [{}] · uses: [{}] · {}",
                                status,
                                e.name,
                                e.version,
                                e.source,
                                perm_str,
                                eff_str,
                                &e.integrity[..e.integrity.len().min(19)]
                            );
                            for v in &e.violations {
                                println!("        ! {}", v);
                            }
                        }
                    }
                    if ok { 0 } else { 1 }
                }
                Err(e) => {
                    eprintln!("{}", e);
                    1
                }
            }
        }
        "pack" => {
            let dir = first_positional(rest)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let out_opt = get_opt(rest, "--out").map(PathBuf::from);
            match pack_package(&dir, out_opt.as_deref()) {
                Ok((archive, digest, count)) => {
                    println!(
                        "Packed {} file(s) -> '{}' ({})",
                        count,
                        archive.display(),
                        digest
                    );
                    0
                }
                Err(e) => {
                    eprintln!("{}", e);
                    1
                }
            }
        }
        other => {
            eprintln!("Unknown 'aether pkg' subcommand '{}'. Expected 'audit' or 'pack'.", other);
            1
        }
    }
}

fn cmd_migrate(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether migrate <file.ae> [--dialect sqlite|postgres] [--out <migrations_dir|file.sql>] [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");
    let dialect = match get_opt(args, "--dialect") {
        Some(d) => match SqlDialect::from_str(&d) {
            Ok(parsed) => parsed,
            Err(e) => {
                eprintln!("{}", e);
                return 1;
            }
        },
        None => SqlDialect::Sqlite,
    };
    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        eprintln!("Cannot generate migration: '{}' has compile errors.", file_path);
        return 1;
    }
    let plan = build_migration_with_dialect(&res.program, dialect);
    if let Some(out) = get_opt(args, "--out") {
        let p = PathBuf::from(&out);
        let target = if out.ends_with(".sql") {
            if let Some(parent) = p.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            p
        } else {
            let _ = std::fs::create_dir_all(&p);
            p.join(format!("0001_{}.sql", dialect.as_str()))
        };
        if let Err(e) = std::fs::write(&target, &plan.sql) {
            eprintln!("Failed writing '{}': {}", target.display(), e);
            return 1;
        }
        if json_mode {
            println!("{}", migration_plan_json(&plan));
        } else {
            println!(
                "Wrote {} migration ({} tables, {} indexes, {} FKs) -> '{}' [{}]",
                dialect.as_str(),
                plan.tables.len(),
                plan.indexes,
                plan.foreign_keys,
                target.display(),
                &plan.fingerprint[..19]
            );
        }
    } else if json_mode {
        println!("{}", migration_plan_json(&plan));
    } else {
        print!("{}", plan.sql);
    }
    0
}

fn cmd_deploy(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether deploy <file.ae> [--out deploy] [--name app] [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");
    let out_dir = PathBuf::from(get_opt(args, "--out").unwrap_or_else(|| "deploy".to_string()));
    let app_name = get_opt(args, "--name");
    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        eprintln!("Cannot generate deploy bundle: '{}' has compile errors.", file_path);
        return 1;
    }
    match generate_deploy_bundle(&res.program, &res.files, &out_dir, app_name.as_deref()) {
        Ok(plan) => {
            if json_mode {
                println!("{}", format_deploy_json(&plan));
            } else {
                println!(
                    "Generated production deploy bundle '{}' ({} files) in '{}':\n  - Dockerfile + docker-compose.yml (Bun slim + /_aether/health)\n  - fly.toml (Fly.io) + render.yaml (Render) + wrangler.toml (Cloudflare Edge)\n  - migrations/0001_sqlite.sql + migrations/0001_postgres.sql\n  - dist/ (minified Server, Web, Mobile & Edge)",
                    plan.app_name,
                    plan.files_written.len(),
                    plan.out_dir.display()
                );
            }
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn cmd_bench(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether bench <file.ae> [--iterations 10] [--json]");
        return 1;
    };
    let json_mode = has_flag(args, "--json");
    let iterations = get_opt(args, "--iterations")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10);
    match run_benchmark(&file_path, iterations) {
        Ok(report) => {
            if json_mode {
                println!("{}", format_bench_json(&report));
            } else {
                print!("{}", format_bench_human(&report));
            }
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn cmd_sdk(args: &[String]) -> i32 {
    let Some(file_path) = first_positional(args) else {
        eprintln!("Usage: aether sdk <file.ae> [--lang ts|python] [--out <dir|file>]");
        return 1;
    };
    let lang = match get_opt(args, "--lang") {
        Some(l) => match SdkLang::from_str(&l) {
            Ok(parsed) => parsed,
            Err(e) => {
                eprintln!("{}", e);
                return 1;
            }
        },
        None => SdkLang::TypeScript,
    };
    let res = match analyze_file(&file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        eprintln!("Cannot generate SDK: '{}' has compile errors.", file_path);
        return 1;
    }
    let code = emit_sdk(&res.program, lang);
    if let Some(out) = get_opt(args, "--out") {
        let p = PathBuf::from(&out);
        let target = if out.ends_with(".ts") || out.ends_with(".py") {
            if let Some(parent) = p.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            p
        } else {
            let _ = std::fs::create_dir_all(&p);
            p.join(lang.filename())
        };
        if let Err(e) = std::fs::write(&target, &code) {
            eprintln!("Failed writing '{}': {}", target.display(), e);
            return 1;
        }
        println!(
            "Generated {} SDK ({} bytes) -> '{}'",
            lang.as_str(),
            code.len(),
            target.display()
        );
    } else {
        print!("{}", code);
    }
    0
}
