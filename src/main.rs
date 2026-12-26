mod cli;

use aether::brand::Brand;
fn brand() -> Brand {
    match env!("CARGO_BIN_NAME") {
        "smoke" => Brand::Smoke,
        "onza" => Brand::Onza,
        "orkalio" => Brand::Orkalio,
        "toco" => Brand::Toco,
        _ => Brand::Aether,
    }
}

use cli::Args;
use std::env;
use std::path::{Path, PathBuf};
use std::process;
use std::time::Instant;

use aether::bench::{format_bench_human, format_bench_json, run_benchmark};
use aether::context::{build_context_json, build_context_markdown_for};
use aether::deploy::{format_deploy_json, generate_deploy_bundle_with_options};
use aether::dev::run_dev;
use aether::diagnostic::{diagnostics_to_json_with_map, print_diagnostics};
use aether::fixer::apply_fixes_file;
use aether::fmt::format_file;
use aether::json::Json;
use aether::lsp::run_lsp_for;
use aether::mcp::run_mcp_for;
use aether::migrate::{build_migration_with_dialect, migration_plan_json, SqlDialect};
use aether::openapi::build_openapi_json;
use aether::outline::{build_outline_json_with_map, render_outline_human_with_map};
use aether::package::{
    add_dependency, audit_project_with_lock, format_audit_json, install_dependencies, pack_package,
    DepSource, DepSpec,
};
use aether::scaffold::{plan_project_for, templates_json, ProjectTemplate};
use aether::sdk::{emit_sdk, SdkLang};
use aether::spec::AETHER_AGENT_SPEC;
use aether::style::Style;
use aether::{
    analyze_file,
    codegen::{build_program_with_options, test_runner, BuildOptions},
};

fn main() {
    // Settings written under a newer name also count under every earlier one.
    const NAMES: [&str; 4] = ["SMOKE_", "ONZA_", "ORKALIO_", "AETHER_"];
    for (index, prefix) in NAMES.iter().enumerate() {
        for (name, value) in env::vars() {
            let Some(rest) = name.strip_prefix(prefix) else {
                continue;
            };
            for earlier in &NAMES[index + 1..] {
                let old = format!("{earlier}{rest}");
                if env::var_os(&old).is_none() {
                    env::set_var(old, &value);
                }
            }
        }
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let parsed = match cli::parse(&args) {
        Ok(Some(args)) => args,
        Ok(None) => return,
        Err(error) => {
            let error = error.replace("'aether ", &format!("'{} ", brand().binary()));
            process::exit(command_error(args.iter().any(|arg| arg == "--json"), error));
        }
    };
    let rest = &parsed;
    let exit_code = match parsed.name {
        "spec" => {
            let text = if rest.has("--core") {
                aether::spec::core()
            } else if rest.has("--fullstack") {
                aether::spec::fullstack()
            } else if rest.has("--service") {
                aether::spec::service()
            } else if rest.has("--ui") {
                aether::spec::ui()
            } else {
                AETHER_AGENT_SPEC.to_string()
            };
            print!("{}", brand().text(&text));
            0
        }
        "check" => cmd_check(rest),
        "fix" => cmd_fix(rest),
        "outline" => cmd_outline(rest),
        "context" => cmd_context(rest),
        "build" | "video" => cmd_build(rest),
        "verify" | "generate" => cmd_workflow(rest),
        "test" => cmd_test(rest),
        "repl" => cmd_repl(),
        "dev" => cmd_dev(rest),
        "run" => cmd_run(rest),
        "new" => cmd_new(rest),
        "add" => cmd_add(rest),
        "install" => cmd_install(rest),
        "pkg audit" | "pkg pack" | "pkg publish" | "pkg search" | "pkg info" => cmd_pkg(rest),
        "migrate" => cmd_migrate(rest),
        "bench" => cmd_bench(rest),
        "deploy" => cmd_deploy(rest),
        "sdk" => cmd_sdk(rest),
        "fmt" => cmd_fmt(rest),
        "eject" => cmd_eject(rest),
        "openapi" => cmd_openapi(rest),
        "schema" => cmd_schema(rest),
        "doctor" => cmd_doctor(rest),
        "lsp" => run_lsp_for(brand()),
        "mcp" => run_mcp_for(brand()),
        _ => unreachable!("command missing from dispatch"),
    };
    process::exit(exit_code);
}

fn command_error(json: bool, message: impl Into<String>) -> i32 {
    let message = message.into();
    if json {
        println!(
            "{}",
            Json::obj(vec![("ok", Json::Bool(false)), ("error", Json::s(message))]).to_compact()
        );
    } else {
        eprintln!("{message}");
    }
    1
}

fn cmd_check(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");

    let start = Instant::now();
    let res = match aether::analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => return command_error(json_mode, e),
    };
    let elapsed_ms = start.elapsed().as_millis();

    if json_mode {
        println!(
            "{}",
            diagnostics_to_json_with_map(&res.files, &res.diagnostics)
        );
    } else if res.diagnostics.is_empty() {
        println!(
            "{} '{}' passed type, effect, and boundary checks in {}ms.",
            Style::stdout().strong("OK:"),
            file_path,
            elapsed_ms
        );
    } else {
        print_diagnostics(&res.files, &res.diagnostics);
    }

    if res.has_errors() {
        1
    } else {
        0
    }
}

fn cmd_fix(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");
    let report = match apply_fixes_file(file_path) {
        Ok(r) => r,
        Err(e) => return command_error(json_mode, e),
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
        let files_json = report.files_modified.iter().map(Json::s).collect();
        println!(
            "{}",
            Json::obj(vec![
                ("ok", Json::Bool(report.remaining_errors == 0)),
                ("file", Json::s(file_path)),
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
        // Show what is left, so that no second command is needed to read it.
        if report.remaining_errors > 0 {
            if let Ok(left) = aether::analyze_file(file_path) {
                print_diagnostics(&left.files, &left.diagnostics);
            }
        }
    }

    if report.remaining_errors == 0 {
        0
    } else {
        1
    }
}

fn cmd_outline(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");

    let res = match analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => return command_error(json_mode, e),
    };
    if json_mode {
        println!("{}", build_outline_json_with_map(&res.program, &res.files));
    } else {
        print!(
            "{}",
            render_outline_human_with_map(&res.program, &res.files)
        );
    }
    0
}

fn workflow(args: &Args) -> Result<String, String> {
    if args.name == "generate" {
        let project = aether::project::discover(std::path::Path::new("."), brand())?;
        return aether::generate::generate(
            &project.file,
            args.generator.as_deref().ok_or("Missing generator")?,
            &args.input,
            args.has("--dry-run"),
        )
        .map(|value| value.to_pretty());
    }
    let target = (!args.package || args.has("--target")).then_some(args.target);
    aether::project::run_build_with_mode(
        std::path::Path::new(&args.input),
        target,
        std::path::Path::new(args.value("--out").unwrap_or("dist")),
        args.has("--minify"),
        true,
        false,
    )
}

fn cmd_workflow(args: &Args) -> i32 {
    let json = args.has("--json");
    match workflow(args) {
        Ok(report) if json => println!("{report}"),
        Ok(report) => {
            let value = aether::json_parse::parse_json(&report).expect("workflow response");
            if args.name == "generate" {
                let file = value
                    .get("module")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let entry = value
                    .get("entry")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let import = value
                    .get("import")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                if let Some(source) = value.get("source").and_then(|v| v.as_str()) {
                    println!(
                        "Preview {file}\n{source}\nAdd to {entry}: {import}\nNo files written."
                    );
                } else {
                    println!(
                        "Created {file} and added its import to {entry}.\n  {} verify",
                        brand().binary()
                    );
                }
            } else {
                let n = value
                    .get("tests_passed")
                    .and_then(|v| v.as_u32())
                    .unwrap_or(0);
                let label = if n == 1 { "test" } else { "tests" };
                let mood = if n > 0 {
                    Style::stdout().smoke(true) + " "
                } else {
                    String::new()
                };
                println!("{mood}Checks passed. {n} {label} passed.");
                for artifact in value
                    .get("artifacts")
                    .and_then(|v| v.as_arr())
                    .unwrap_or_default()
                {
                    println!(
                        "  {}",
                        artifact
                            .get("path")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                    );
                }
            }
        }
        Err(e) => {
            if json && aether::json_parse::parse_json(&e).is_ok() {
                println!("{e}");
            } else if json {
                println!(
                    "{}",
                    Json::obj(vec![("ok", Json::Bool(false)), ("error", Json::s(e))]).to_compact()
                );
            } else {
                explain_failure(args, &e);
            }
            return 1;
        }
    }
    0
}

/// `verify` answers with the report an agent would read. A person gets the
/// same text as from `check` or `test`.
fn explain_failure(args: &Args, report: &str) {
    if let Some(results) = cli::human_results(report, Style::stderr()) {
        eprintln!("{results}");
        return;
    }
    let is_report = aether::json_parse::parse_json(report)
        .is_ok_and(|report| report.get("diagnostics").is_some());
    if is_report {
        let checked = aether::analyze_file_with_mode(Path::new(&args.input), args.has("--strict"));
        if let Ok(res) = checked {
            return print_diagnostics(&res.files, &res.diagnostics);
        }
    }
    eprintln!("{report}");
}

fn cmd_build(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");
    let minify = args.has("--minify");
    let out_dir = PathBuf::from(args.value("--out").unwrap_or("dist"));
    let start = Instant::now();
    let res = match aether::analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => return command_error(json_mode, e),
    };
    if res.has_errors() {
        if json_mode {
            println!(
                "{}",
                diagnostics_to_json_with_map(&res.files, &res.diagnostics)
            );
        } else {
            print_diagnostics(&res.files, &res.diagnostics);
        }
        return 1;
    }

    if args.name == "video" {
        let file = std::path::Path::new(args.value("--out").unwrap_or("dist/video.mp4"));
        let audio = args.value("--audio").map(std::path::Path::new);
        return match aether::codegen::film::export_with_audio(&res.program, file, audio) {
            Ok(info) => {
                if json_mode {
                    println!("{info}");
                } else if let Some(audio) = audio {
                    println!("MP4 · {} · audio {}", file.display(), audio.display());
                } else {
                    println!("MP4 · {}", file.display());
                }
                0
            }
            Err(message) => command_error(json_mode, message),
        };
    }
    match build_program_with_options(
        &res.program,
        Some(&res.files),
        args.target,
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
                let style = Style::stdout();
                println!("{} '{}' in {}ms:", style.strong("Built"), file_path, ms);
                for a in &artifacts {
                    let target = style.faint(&format!("[{}]", a.target));
                    println!("  {target} {}", a.path.display());
                }
                if let Some(note) = experimental(args.target, &res.program) {
                    println!("  {}", style.faint(note));
                }
            }
            0
        }
        Err(e) => {
            let why = aether::codegen::refused::explain(&res.files, &e);
            command_error(json_mode, format!("Build failed: {why}"))
        }
    }
}

fn run_test_once(
    file_path: &str,
    filter: Option<&str>,
    json_mode: bool,
    target: aether::codegen::BuildTarget,
) -> (i32, Vec<PathBuf>) {
    let res = match aether::analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => return (command_error(json_mode, e), vec![PathBuf::from(file_path)]),
    };
    let tracked: Vec<PathBuf> = res
        .files
        .entries
        .iter()
        .filter_map(|e| e.abs_path.clone())
        .collect();
    if res.has_errors() {
        if json_mode {
            println!(
                "{}",
                diagnostics_to_json_with_map(&res.files, &res.diagnostics)
            );
        } else {
            print_diagnostics(&res.files, &res.diagnostics);
        }
        return (1, tracked);
    }

    let code = match test_runner::run_for_target(&res.program, &res.files, Some(target), filter) {
        Ok((ok, output)) => {
            let summary = if json_mode {
                None
            } else {
                cli::human_results(output.trim(), Style::stdout())
            };
            println!("{}", summary.as_deref().unwrap_or(output.trim()));
            if ok {
                0
            } else {
                1
            }
        }
        Err(e) => command_error(json_mode, format!("Test execution failed: {e}")),
    };
    (code, tracked)
}

fn file_mtimes(paths: &[PathBuf]) -> Vec<(PathBuf, Option<(std::time::SystemTime, u64)>)> {
    paths
        .iter()
        .map(|p| {
            let meta = std::fs::metadata(p)
                .ok()
                .map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
            (p.clone(), meta)
        })
        .collect()
}

fn cmd_test(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");
    let filter = args.value("--filter");
    let watch = args.has("--watch");

    let (code, mut tracked) = run_test_once(file_path, filter, json_mode, args.target);
    if !watch {
        return code;
    }
    if tracked.is_empty() {
        tracked.push(PathBuf::from(file_path));
    }
    if !json_mode {
        let filter_note = filter
            .map(|f| format!(" (filter: '{f}')"))
            .unwrap_or_default();
        eprintln!(
            "Watching {} file(s) for changes{filter_note}... Press Ctrl+C to stop.",
            tracked.len()
        );
    }
    let mut prev = file_mtimes(&tracked);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let cur = file_mtimes(&tracked);
        if cur != prev {
            if !json_mode {
                eprintln!("\n--- File changed, re-running tests ---");
            }
            let (_, next_tracked) = run_test_once(file_path, filter, json_mode, args.target);
            if !next_tracked.is_empty() {
                tracked = next_tracked;
            }
            prev = file_mtimes(&tracked);
        }
    }
}

fn repl_is_balanced(src: &str) -> bool {
    let mut depth: i32 = 0;
    let mut in_str = false;
    let mut escaped = false;
    for ch in src.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    !in_str && depth <= 0
}

fn repl_is_decl(src: &str) -> bool {
    let first = src.split_whitespace().next().unwrap_or("");
    matches!(
        first,
        "model" | "enum" | "impl" | "fn" | "service" | "view" | "route" | "import" | "theme"
    ) || first.starts_with('@')
}

fn repl_assemble(decls: &[String], stmts: &[String], extra: Option<&str>) -> String {
    let mut buf = String::new();
    for d in decls {
        buf.push_str(d);
        buf.push('\n');
    }
    for s in stmts {
        buf.push_str(s);
        buf.push('\n');
    }
    if let Some(ex) = extra {
        buf.push_str(ex);
        buf.push('\n');
    }
    buf
}

fn cmd_repl() -> i32 {
    use std::io::{self, BufRead, IsTerminal, Write};

    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let bin = brand().binary();
    if interactive {
        println!(
            "{} {} REPL — type expressions, models, impls, or :help (:quit to exit)",
            brand().title(),
            env!("CARGO_PKG_VERSION")
        );
    }

    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    let mut decls: Vec<String> = Vec::new();
    let mut stmts: Vec<String> = Vec::new();
    let mut pending = String::new();

    loop {
        if interactive {
            let prompt = if pending.is_empty() {
                format!("{bin}> ")
            } else {
                "... ".to_string()
            };
            print!("{prompt}");
            let _ = io::stdout().flush();
        }
        let Some(Ok(line)) = lines.next() else {
            break;
        };
        let trimmed_line = line.trim();
        if pending.is_empty() {
            if trimmed_line.is_empty() {
                continue;
            }
            match trimmed_line {
                ":quit" | ":exit" | ":q" => break,
                ":help" | ":h" => {
                    println!("REPL commands:");
                    println!("  :help   Show this help");
                    println!("  :list   Show defined declarations and bindings");
                    println!("  :reset  Clear session state");
                    println!("  :quit   Exit the REPL");
                    continue;
                }
                ":reset" | ":clear" => {
                    decls.clear();
                    stmts.clear();
                    println!("Session reset.");
                    continue;
                }
                ":list" => {
                    if decls.is_empty() && stmts.is_empty() {
                        println!("(empty session)");
                    } else {
                        for d in &decls {
                            println!("{d}");
                        }
                        for s in &stmts {
                            println!("{s}");
                        }
                    }
                    continue;
                }
                _ => {}
            }
        }
        if !pending.is_empty() {
            pending.push('\n');
        }
        pending.push_str(&line);
        if !repl_is_balanced(&pending) {
            continue;
        }
        let input = std::mem::take(&mut pending);
        let trimmed = input.trim();
        if trimmed.is_empty() {
            continue;
        }

        if repl_is_decl(trimmed) {
            let mut next_decls = decls.clone();
            next_decls.push(trimmed.to_string());
            let source = repl_assemble(&next_decls, &stmts, None);
            let res = aether::analyze("<repl>", &source);
            if res.has_errors() {
                print_diagnostics(&res.files, &res.diagnostics);
            } else {
                decls = next_decls;
            }
            continue;
        }

        if trimmed.starts_with("let ") {
            let mut next_stmts = stmts.clone();
            next_stmts.push(trimmed.to_string());
            let source = repl_assemble(&decls, &next_stmts, None);
            let res = aether::analyze("<repl>", &source);
            if res.has_errors() {
                print_diagnostics(&res.files, &res.diagnostics);
            } else {
                stmts = next_stmts;
            }
            continue;
        }

        let is_stmt = trimmed.starts_with("print(")
            || trimmed.starts_with("assert ")
            || trimmed.starts_with("for ")
            || trimmed.starts_with("while ")
            || trimmed.starts_with("return ");

        let wrapped = if is_stmt {
            trimmed.to_string()
        } else {
            format!("print({trimmed})")
        };

        let mut source = repl_assemble(&decls, &stmts, Some(&wrapped));
        let mut res = aether::analyze("<repl>", &source);
        if !is_stmt && res.has_errors() {
            let raw_source = repl_assemble(&decls, &stmts, Some(trimmed));
            let raw_res = aether::analyze("<repl>", &raw_source);
            if !raw_res.has_errors() {
                source = raw_source;
                res = raw_res;
            }
        }
        let _ = source;
        if res.has_errors() {
            print_diagnostics(&res.files, &res.diagnostics);
            continue;
        }
        if aether::codegen::console::entry(&res.program).is_some() {
            if let Err(e) = aether::codegen::console::run(&res.program) {
                eprintln!("{e}");
            }
        }
    }
    0
}

/// What to know about a target whose output is not compared with the other ones.
fn experimental(
    target: aether::codegen::BuildTarget,
    program: &aether::ast::Program,
) -> Option<&'static str> {
    use aether::codegen::BuildTarget;
    let serves = || {
        let service = |i: &_| matches!(i, aether::ast::Item::Service(_));
        program.items.iter().any(service)
    };
    match target {
        BuildTarget::Zig => Some(
            "Experimental: the zig target can give another result. Use --target c for a binary.",
        ),
        BuildTarget::Native if serves() => {
            Some("Experimental: use --target c for a service that other people reach.")
        }
        _ => None,
    }
}

fn cmd_run(args: &Args) -> i32 {
    let checked = match aether::analyze_file(&args.input) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if checked.has_errors() {
        print_diagnostics(&checked.files, &checked.diagnostics);
        return 1;
    }
    let p = &checked.program;
    if args.has("--target") {
        if args.has("--port") || !aether::codegen::console::is_console(p) {
            eprintln!("Use run --target only with a console program and no --port.");
            return 1;
        }
        return aether::codegen::console::run_compiled(p, args.target).unwrap_or_else(|e| {
            eprintln!("{}", aether::codegen::refused::explain(&checked.files, &e));
            1
        });
    }
    if aether::codegen::console::entry(p).is_none()
        && p.items.iter().any(|i| {
            matches!(
                i,
                aether::ast::Item::View(_) | aether::ast::Item::Service(_)
            )
        })
    {
        return cmd_dev(args);
    }
    if args.has("--port") {
        eprintln!("Use --port with a web app or API.");
        return 1;
    }
    aether::codegen::console::run(p).unwrap_or_else(|e| {
        eprintln!("{e}");
        1
    })
}

fn cmd_dev(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let port = args.value("--port").unwrap_or("3000");
    run_dev(file_path, port)
}

fn cmd_new(args: &Args) -> i32 {
    let json = args.has("--json");
    let language = usize::from(args.has("--es"));
    if args.has("--list") {
        if json {
            println!(
                "{}",
                Json::obj(vec![
                    ("ok", Json::Bool(true)),
                    ("default", Json::s("fullstack")),
                    ("templates", templates_json(language, brand())),
                ])
                .to_pretty()
            );
        } else {
            cli::print_templates(language);
        }
        return 0;
    }
    match create_project(args, language) {
        Ok(()) => 0,
        Err(error) => {
            if json {
                println!(
                    "{}",
                    Json::obj(vec![("ok", Json::Bool(false)), ("error", Json::s(error))])
                        .to_compact()
                );
            } else {
                eprintln!("{error}");
            }
            1
        }
    }
}

fn create_project(args: &Args, language: usize) -> Result<(), String> {
    let name = args.input.as_str();
    let spanish = args.has("--es");
    let template =
        ProjectTemplate::parse_localized(args.value("--template").unwrap_or("fullstack"), spanish)?;
    let starter = template.starter();
    let dir = PathBuf::from(name);
    let resolved = if dir == std::path::Path::new(".") {
        std::env::current_dir().map_err(|e| e.to_string())?
    } else {
        dir.clone()
    };
    let label = resolved
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Choose a project folder.")?;
    let plan = plan_project_for(&dir, label, template, spanish, brand())?;
    let preview = args.has("--dry-run");
    if !preview {
        plan.write()?;
    }
    if args.has("--json") {
        println!("{}", plan.report(preview).to_pretty());
        return Ok(());
    }
    if preview {
        println!(
            "{} {name} ({})",
            ["Preview", "Vista previa"][language],
            starter.name
        );
        for path in plan.paths() {
            println!("  {path}");
        }
        println!(
            "{}",
            ["No files written.", "No se escribió ningún archivo."][language]
        );
        return Ok(());
    }
    println!(
        "{} {name} ({})\n",
        ["Created", "Proyecto creado"][language],
        starter.name
    );
    if name != "." {
        let folder = if name
            .chars()
            .all(|c| c.is_alphanumeric() || "/._-".contains(c))
        {
            name.to_owned()
        } else {
            format!("'{}'", name.replace('\'', "'\\''"))
        };
        println!("  cd {folder}");
    }
    for command in starter.next_steps() {
        println!("  {}", brand().text(command));
    }
    println!(
        "\n{} {}",
        ["Edit", "Edita"][language],
        brand().text(starter.edit)
    );
    if let Some(path) = starter.preview {
        if template == ProjectTemplate::Animation {
            println!("{} {path}", ["Open", "Abre"][language]);
        } else if template == ProjectTemplate::Mobile {
            println!(
                "{}",
                brand().text(
                    [
                        "For a browser preview, run 'aether dev' in the project root.",
                        "Para verlo en el navegador, ejecuta 'aether dev' en la raíz del proyecto."
                    ][language]
                )
            );
        } else {
            println!("{} http://localhost:3000{path}", ["Open", "Abre"][language]);
        }
    }
    Ok(())
}

fn cmd_fmt(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let write = args.has("--write") || args.has("-w");
    let check = args.has("--check");
    match format_file(std::path::Path::new(file_path), write && !check) {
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

fn cmd_eject(args: &Args) -> i32 {
    let entry = std::path::Path::new(&args.input);
    let ejected = match aether::smokestack::eject(entry) {
        Ok(ejected) => ejected,
        Err(e) => return command_error(false, e),
    };
    if !args.has("--write") {
        print!("{}", ejected.source);
        return 0;
    }
    match ejected.write(entry) {
        Ok(css) => {
            println!("Updated '{}'.", ejected.file.display());
            println!("Created '{}'.", css.display());
            0
        }
        Err(e) => command_error(false, e),
    }
}

fn cmd_context(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");
    let res = match analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => return command_error(json_mode, e),
    };
    if json_mode {
        println!(
            "{}",
            build_context_json(&res.program, &res.files, &res.diagnostics)
        );
    } else {
        print!(
            "{}",
            build_context_markdown_for(&res.program, &res.files, &res.diagnostics, brand())
        );
    }
    if res.has_errors() {
        1
    } else {
        0
    }
}

fn cmd_schema(args: &Args) -> i32 {
    let file = args.input.as_str();
    let model = args.value("--model").expect("required model");
    let out = args.value("--out");
    let schema = match aether::schema::export_schema(file, model) {
        Ok(schema) => schema,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    if let Some(path) = out {
        if let Err(err) = std::fs::write(path, schema) {
            eprintln!("Failed writing '{path}': {err}");
            return 1;
        }
    } else {
        println!("{schema}");
    }
    0
}

fn cmd_openapi(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let res = match analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        eprintln!(
            "Cannot emit OpenAPI spec: '{}' has compile errors. Run '{} check {}' first.",
            file_path,
            brand().binary(),
            file_path
        );
        return 1;
    }
    let spec = build_openapi_json(&res.program);
    if let Some(out_path) = args.owned("--out") {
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

fn cmd_doctor(args: &Args) -> i32 {
    let json_mode = args.has("--json");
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
                ("compiler_version", Json::s(env!("CARGO_PKG_VERSION"))),
                ("bun", bun_ver.as_deref().map(Json::s).unwrap_or(Json::Null)),
                (
                    "node",
                    node_ver.as_deref().map(Json::s).unwrap_or(Json::Null)
                ),
                ("sqlite_bun", Json::Bool(bun_sqlite)),
                ("sqlite_node", Json::Bool(node_sqlite)),
                ("sqlite_ready", Json::Bool(has_sqlite)),
            ])
            .to_pretty()
        );
    } else if args.has("--es") {
        println!(
            "{} · Diagnóstico v{}",
            brand().title(),
            env!("CARGO_PKG_VERSION")
        );
        for (runtime, version, sqlite) in [
            ("Bun", bun_ver, bun_sqlite),
            ("Node", node_ver, node_sqlite),
        ] {
            let status = if sqlite {
                "SQLite disponible"
            } else {
                "SQLite no disponible"
            };
            println!(
                "  {runtime} {} · {status}",
                version.as_deref().unwrap_or("sin instalar")
            );
        }
        if !has_runtime {
            println!("Instala Node.js o Bun para ejecutar aplicaciones y pruebas.");
        } else if !has_sqlite {
            println!("Los datos se guardarán en JSON. Usa Node 24 o Bun para activar SQLite.");
        }
    } else {
        println!(
            "{} Doctor (v{})",
            brand().title(),
            env!("CARGO_PKG_VERSION")
        );
        println!(
            "  Bun runtime:   {}",
            bun_ver.as_deref().unwrap_or("not found")
        );
        println!(
            "  Node runtime:  {}",
            node_ver.as_deref().unwrap_or("not found")
        );
        println!(
            "  SQLite (Bun):  {}",
            if bun_sqlite { "ready" } else { "unavailable" }
        );
        println!(
            "  SQLite (Node): {}",
            if node_sqlite { "ready" } else { "unavailable" }
        );
        println!(
            "  Status:        {}",
            if has_runtime && has_sqlite {
                "OK — ready for full-stack SQLite, HTTP/REST, Live SSE, and tests"
            } else if has_runtime {
                "OK — runtime ready (JSON fallback DB; upgrade Node >= 22.5 or install Bun for SQLite)"
            } else {
                "Install Bun or Node.js (>= 20) to run servers and tests"
            }
        );
    }
    if has_runtime {
        0
    } else {
        1
    }
}

fn cmd_add(args: &Args) -> i32 {
    let pkg_name = args.input.as_str();
    let project_dir = args
        .value("--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let perms = args.value("--permissions").map(|s| {
        if s.trim().is_empty() || s.trim() == "none" {
            Vec::new()
        } else {
            s.split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect()
        }
    });
    let source = if let Some(registry) = args.value("--registry") {
        match aether::package::registry::resolve_any(
            registry,
            pkg_name,
            args.value("--version").unwrap(),
        ) {
            Ok(source) => source,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    } else if let Some(p) = args.owned("--path") {
        DepSource::Path(p)
    } else if let Some(url) = args.owned("--git") {
        DepSource::Git {
            url,
            rev: args.owned("--rev"),
            tag: args.owned("--tag"),
            branch: args.owned("--branch"),
        }
    } else {
        eprintln!(
            "Say where '{}' comes from: --path <dir>, --git <url> or --registry <dir|url> --version x.y.z.",
            pkg_name
        );
        return 1;
    };
    let spec = DepSpec {
        source,
        permissions: perms,
    };
    match add_dependency(&project_dir, pkg_name, spec) {
        Ok((manifest, note)) => {
            let path = aether::package::manifest_path(&manifest.dir);
            println!(
                "Added package {note} and updated {} + {}.",
                path.display(),
                path.with_extension("lock").display()
            );
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn cmd_install(args: &Args) -> i32 {
    let dir = PathBuf::from(&args.input);
    match install_dependencies(&dir) {
        Ok(list) => {
            if list.is_empty() {
                println!("No dependencies declared in the project manifest.");
            } else {
                println!(
                    "Installed {} package(s) and refreshed the lockfile:",
                    list.len()
                );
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

fn cmd_pkg(args: &Args) -> i32 {
    let dir = PathBuf::from(&args.input);
    match args.name {
        "pkg search" => {
            let registry = args
                .value("--registry")
                .map(str::to_string)
                .unwrap_or_else(aether::package::registry::default_registry_source);
            let json_mode = args.has("--json");
            match aether::package::registry::search(&registry, &args.input) {
                Ok(pkgs) => {
                    if json_mode {
                        let arr: Vec<Json> = pkgs
                            .iter()
                            .map(aether::package::registry::package_info_to_json)
                            .collect();
                        println!(
                            "{}",
                            Json::obj(vec![
                                ("ok", Json::Bool(true)),
                                ("registry", Json::s(&registry)),
                                ("query", Json::s(&args.input)),
                                ("packages", Json::Arr(arr)),
                            ])
                            .to_pretty()
                        );
                    } else if pkgs.is_empty() {
                        println!(
                            "No packages matched '{}' in registry '{}'.",
                            args.input, registry
                        );
                    } else {
                        println!(
                            "{} Packages ({} found in {}):",
                            brand().title(),
                            pkgs.len(),
                            registry
                        );
                        for p in &pkgs {
                            let perms = if p.permissions.is_empty() {
                                "pure []".to_string()
                            } else {
                                format!("[{}]", p.permissions.join(", "))
                            };
                            println!("  {}@{}  ({})", p.name, p.version, perms);
                            if !p.description.is_empty() {
                                println!("    {}", p.description);
                            }
                        }
                    }
                    0
                }
                Err(e) => {
                    if json_mode {
                        println!(
                            "{}",
                            Json::obj(vec![("ok", Json::Bool(false)), ("error", Json::s(e))])
                                .to_compact()
                        );
                    } else {
                        eprintln!("{e}");
                    }
                    1
                }
            }
        }
        "pkg info" => {
            let registry = args
                .value("--registry")
                .map(str::to_string)
                .unwrap_or_else(aether::package::registry::default_registry_source);
            let json_mode = args.has("--json");
            match aether::package::registry::info(&registry, &args.input) {
                Ok(p) => {
                    if json_mode {
                        println!(
                            "{}",
                            aether::package::registry::package_info_to_json(&p).to_pretty()
                        );
                    } else {
                        let perms = if p.permissions.is_empty() {
                            "pure [] (zero side effects)".to_string()
                        } else {
                            format!("[{}]", p.permissions.join(", "))
                        };
                        println!("{} {}@{}", brand().title(), p.name, p.version);
                        if !p.description.is_empty() {
                            println!("  Description: {}", p.description);
                        }
                        println!("  License:     {}", p.license);
                        println!("  Permissions: {}", perms);
                        println!("  Versions:    {}", p.versions.join(", "));
                        if !p.integrity.is_empty() {
                            println!("  Integrity:   {}", p.integrity);
                        }
                        if !p.dependencies.is_empty() {
                            println!("  Deps:        {}", p.dependencies.join(", "));
                        }
                        println!(
                            "  Install:     smoke add {} --registry {} --version {}",
                            p.name, registry, p.version
                        );
                    }
                    0
                }
                Err(e) => {
                    if json_mode {
                        println!(
                            "{}",
                            Json::obj(vec![("ok", Json::Bool(false)), ("error", Json::s(e))])
                                .to_compact()
                        );
                    } else {
                        eprintln!("{e}");
                    }
                    1
                }
            }
        }
        "pkg audit" => {
            let json_mode = args.has("--json");
            match audit_project_with_lock(&dir, args.has("--locked")) {
                Ok((manifest, entries)) => {
                    let ok = entries.iter().all(|e| e.violations.is_empty());
                    if json_mode {
                        println!("{}", format_audit_json(&manifest, &entries));
                    } else if entries.is_empty() {
                        println!(
                            "{} Package Audit ({}): 0 dependencies.",
                            brand().title(),
                            manifest.name
                        );
                    } else {
                        println!(
                            "{} Package Audit ({} — {} dep(s)):",
                            brand().title(),
                            manifest.name,
                            entries.len()
                        );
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
                            let status = if e.violations.is_empty() {
                                "OK"
                            } else {
                                "VIOLATION"
                            };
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
                    if ok {
                        0
                    } else {
                        1
                    }
                }
                Err(e) => {
                    if json_mode {
                        println!(
                            "{}",
                            Json::obj(vec![("ok", Json::Bool(false)), ("error", Json::s(e))])
                                .to_compact()
                        );
                    } else {
                        eprintln!("{e}");
                    }
                    1
                }
            }
        }
        "pkg publish" => {
            let registry = std::path::Path::new(args.value("--registry").unwrap());
            match aether::package::registry::publish(&dir, registry) {
                Ok(path) => {
                    println!("Stored local snapshot in {}", path.display());
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        "pkg pack" => {
            if args.has("--dry-run") {
                return match aether::package::preview_package(&dir) {
                    Ok(plan) => {
                        println!("{}", plan.to_pretty());
                        0
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        1
                    }
                };
            }
            let out_opt = args.value("--out").map(PathBuf::from);
            match pack_package(&dir, out_opt.as_deref()) {
                Ok((archive, digest, count)) if args.has("--json") => {
                    println!(
                        "{}",
                        Json::obj(vec![
                            ("ok", Json::Bool(true)),
                            ("dry_run", Json::Bool(false)),
                            ("archive", Json::s(archive.display().to_string())),
                            ("integrity", Json::s(digest)),
                            ("file_count", Json::n(count)),
                        ])
                        .to_pretty()
                    );
                    0
                }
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
        _ => unreachable!(),
    }
}

fn cmd_migrate(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let from = args.value("--from");
    let out = args.value("--out");
    let dialect = args.value("--dialect");
    let json_mode = args.has("--json");
    let dialect = match dialect.unwrap_or("sqlite").parse::<SqlDialect>() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if let Some(previous) = from {
        let plan = match aether::migrate::plan_delta(previous, file_path, dialect) {
            Ok(plan) => plan,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        };
        if !plan.sql.is_empty() {
            if let Some(out) = out {
                let mut target = PathBuf::from(out);
                if !out.ends_with(".sql") {
                    target.push(format!(
                        "delta_{}_{}_{}.sql",
                        dialect.as_str(),
                        &plan.from_fingerprint[7..19],
                        &plan.fingerprint[7..19],
                    ));
                }
                if let Err(e) = write_new_migration(&target, &plan.sql) {
                    eprintln!("Failed writing '{}': {e}", target.display());
                    return 1;
                }
                if !json_mode {
                    println!("Wrote incremental migration to '{}'.", target.display());
                }
            } else if !json_mode {
                print!("{}", plan.sql);
            }
        } else if !json_mode {
            if plan.blockers.is_empty() {
                eprintln!("No database changes.");
            }
            for reason in &plan.blockers {
                eprintln!("Migration blocked: {reason}");
            }
        }
        if json_mode {
            println!("{}", plan.to_json());
        }
        return i32::from(!plan.blockers.is_empty());
    }
    let res = match analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        eprintln!("Cannot generate migration: '{file_path}' has compile errors.");
        return 1;
    }
    let plan = build_migration_with_dialect(&res.program, dialect);
    if let Some(out) = out {
        let p = PathBuf::from(out);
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

fn write_new_migration(path: &std::path::Path, sql: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::File::create_new(path)?.write_all(sql.as_bytes())
}

fn cmd_deploy(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");
    let native_c = args.has("--native");
    let out_dir = PathBuf::from(args.value("--out").unwrap_or("deploy"));
    let app_name = args.value("--name");
    let res = match analyze_file(file_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if res.has_errors() {
        eprintln!(
            "Cannot generate deploy bundle: '{}' has compile errors.",
            file_path
        );
        return 1;
    }
    match generate_deploy_bundle_with_options(
        &res.program,
        &res.files,
        &out_dir,
        app_name,
        native_c,
    ) {
        Ok(plan) => {
            if json_mode {
                println!("{}", format_deploy_json(&plan));
            } else if plan.native_c {
                println!(
                    "Generated native single-binary deploy bundle '{}' ({} files) in '{}':\n  - Dockerfile (multi-stage Alpine native C11 binary ~10 MB + /_aether/health)\n  - docker-compose.yml + fly.toml (Fly.io) + render.yaml (Render)\n  - migrations/0001_sqlite.sql + migrations/0001_postgres.sql\n  - dist/c/main.c (self-contained full-stack native server + embedded Web SPA)",
                    plan.app_name,
                    plan.files_written.len(),
                    plan.out_dir.display()
                );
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

fn cmd_bench(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let json_mode = args.has("--json");
    let iterations = args
        .value("--iterations")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10);
    match run_benchmark(file_path, iterations) {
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

fn cmd_sdk(args: &Args) -> i32 {
    let file_path = args.input.as_str();
    let lang = match args.value("--lang") {
        Some(l) => match l.parse::<SdkLang>() {
            Ok(parsed) => parsed,
            Err(e) => {
                eprintln!("{}", e);
                return 1;
            }
        },
        None => SdkLang::TypeScript,
    };
    let res = match analyze_file(file_path) {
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
    if let Some(out) = args.owned("--out") {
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
