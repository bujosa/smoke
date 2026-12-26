//! Console entry points are explicit in the entry module. Imports never start an app.
use crate::ast::{Expr, ExprKind, FnDecl, Item, Program, Stmt};
use crate::checker::{effect_realm, EffectRealm};
use std::io::Write;
use std::process::{Command, Stdio};

/// Runs the program. A failed `?`, `unwrap` or `assert` ends it with one clear line
/// and exit code 1. `SMOKE_DEBUG=1` adds the JavaScript trace.
pub(super) const NO_MAIN: &str =
    "Add print(\"Hello, world!\") or fn main() { ... } to the entry file.";
const TOO_DEEP: &str =
    "too many calls inside one another. Does a function call itself without an end?";

const ENTRY_JS: &str = r#"
try {
  await main();
} catch (__e) {
  const __bail = __e && __e.__aeBail === true;
  if (!__bail && !(__e instanceof Error)) throw __e;
  const __why = __e instanceof RangeError && /call stack/.test(__e.message) ? "TOO_DEEP"
    : !__bail ? __e.message
    : __e.v && __e.v._tag === "Err" ? __ae_show(__e.v.error, false)
    : "a value is missing (none)";
  console.error("error: " + __why);
  if (!__bail && (process.env.SMOKE_DEBUG || process.env.ONZA_DEBUG || process.env.ORKALIO_DEBUG)) console.error(__e.stack);
  process.exitCode = 1;
}
"#;

pub fn entry(program: &Program) -> Option<&FnDecl> {
    let root = program.modules.first();
    program.items.iter().find_map(|item| match item {
        Item::Fn(f)
            if f.name == "main"
                && root.map_or(true, |m| {
                    (m.span.start..m.span.end).contains(&f.name_span.start)
                }) =>
        {
            Some(f.as_ref())
        }
        _ => None,
    })
}

pub fn is_console(program: &Program) -> bool {
    entry(program).is_some()
        && !program
            .items
            .iter()
            .any(|i| matches!(i, Item::View(_) | Item::Service(_)))
}

// A program made solely of literal print calls has no runtime dependencies.
// Restrict this fast path to the whole program so it cannot skip any contracts.
fn literal_lines(program: &Program) -> Option<Vec<&str>> {
    let f = entry(program)?;
    if program.items.len() != 1
        || !f.params.is_empty()
        || f.extern_from.is_some()
        || !f.uses.is_empty()
        || !f.requires.is_empty()
        || !f.ensures.is_empty()
        || f.body.stmts.is_empty()
    {
        return None;
    }
    f.body
        .stmts
        .iter()
        .map(|stmt| {
            let Stmt::Expr(Expr {
                kind: ExprKind::Call { callee, args },
                ..
            }) = stmt
            else {
                return None;
            };
            if !matches!(&callee.kind, ExprKind::Ident(name) if name=="print") || args.len() != 1 {
                return None;
            }
            match &args[0].value.kind {
                ExprKind::Str(s) => Some(s.as_str()),
                _ => None,
            }
        })
        .collect()
}

pub fn emit(program: &Program, local: bool) -> Result<String, String> {
    if let Some(lines) = literal_lines(program) {
        let mut source = String::new();
        for line in lines {
            source.push_str("console.log(");
            source.push_str(&crate::json::escape_str(line));
            source.push_str(");\n");
        }
        return Ok(source);
    }
    let main = entry(program).ok_or(NO_MAIN)?;
    if !main.params.is_empty() || main.extern_from.is_some() {
        return Err("Console entry must be a local fn main() with no parameters.".to_string());
    }
    if main.uses.iter().any(|e| {
        matches!(
            effect_realm(&e.name),
            EffectRealm::ClientOnly | EffectRealm::MobileOnly
        )
    }) {
        return Err("A console entry cannot use browser or mobile capabilities.".into());
    }
    use super::js_expr::*;
    let ctx = EmitCtx {
        extern_file_urls: local,
        ..EmitCtx::from_program(program)
    };
    let mut code = if program.items.iter().any(|i| {
        matches!(i, Item::Service(_))
            || matches!(i, Item::Fn(f) if f.uses.iter().any(|e| e.name=="server.tasks" || !e.name.starts_with("server.")))
    }) {
        super::test_runner::emit_module(program, &ctx)
    } else {
        let mut source = emit_core_runtime_for(program, true);
        source.push_str(&emit_enums_js(program));
        source.push_str(&emit_models_js(program, &ctx));
        source.push_str(&emit_shared_fns_js(program, &ctx));
        source
    };
    code.push_str(&ENTRY_JS.replace("TOO_DEEP", TOO_DEEP));
    Ok(code)
}

pub fn run(program: &Program) -> Result<i32, String> {
    if let Some(lines) = literal_lines(program) {
        let mut stdout = std::io::stdout().lock();
        for line in lines {
            writeln!(stdout, "{line}").map_err(|e| e.to_string())?;
        }
        return Ok(0);
    }
    // Ultra-fast native path: compile directly to machine code in ~1-2 ms with zero JS runtime.
    if std::env::var_os("AETHER_RUN_JS").is_none() {
        if let Ok(arch) = super::direct_native::NativeArch::host() {
            if let Ok(bytes) = super::direct_native::emit_executable(program, arch) {
                if let Ok(code) = run_native_bytes(&bytes, arch.exe_name()) {
                    return Ok(code);
                }
            }
        }
        // Select a standalone compiler before starting the program. The C
        // runtime uses POSIX headers, including on the console path.
        if is_console(program)
            && !program.native_calls.is_empty()
            && program
                .items
                .iter()
                .all(|i| !matches!(i, Item::Fn(f) if f.extern_from.is_some() || !f.uses.is_empty()))
        {
            let available = |cc: &str| {
                Command::new(cc)
                    .arg("--version")
                    .output()
                    .is_ok_and(|o| o.status.success())
            };
            if cfg!(unix)
                && super::c_backend::can_compile(program)
                && (available("clang") || available("cc"))
            {
                return run_compiled(program, super::BuildTarget::C);
            }
            if super::native::emit(program).is_ok() && available("rustc") {
                return run_compiled(program, super::BuildTarget::Native);
            }
        }
    }
    let source = emit(program, true)?;
    let mut cmd = if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let mut node = Command::new("node");
        node.arg("--input-type=module");
        node
    } else {
        Command::new("bun")
    };
    // The program is Smoke. Keep Node's notices about its own experimental
    // modules out of the output unless the caller asked for them.
    if std::env::var_os("NODE_NO_WARNINGS").is_none() {
        cmd.env("NODE_NO_WARNINGS", "1");
    }
    let mut child = cmd
        .arg("-")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start Node.js or Bun: {e}"))?;
    let sent = child.stdin.take().unwrap().write_all(source.as_bytes());
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        sent.map_err(|e| e.to_string())?;
    }
    Ok(status.code().unwrap_or(1))
}

fn run_native_bytes(bytes: &[u8], exe_name: &str) -> Result<i32, String> {
    // Content-addressed cache avoids macOS amfid re-verification (~100ms) on repeated runs.
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for &b in bytes {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 = h2.wrapping_mul(0x9e3779b97f4a7c15) ^ (b as u64);
    }
    let cache_dir = std::env::temp_dir().join("smoke-run-cache");
    let _ = std::fs::create_dir_all(&cache_dir);
    let ext = if exe_name.ends_with(".exe") {
        ".exe"
    } else {
        ""
    };
    let path = cache_dir.join(format!("bin_{h1:016x}_{h2:016x}{ext}"));
    if !path.exists() {
        let tmp = cache_dir.join(format!("tmp_{}_{h1:016x}{ext}", std::process::id()));
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::rename(&tmp, &path);
        let _ = std::fs::remove_file(&tmp);
    }
    let status = Command::new(&path).status().map_err(|e| e.to_string())?;
    Ok(exit_code(status))
}

/// A compiled program that uses all its stack is killed without a word.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    let no_stack = {
        use std::os::unix::process::ExitStatusExt;
        // SIGSEGV, and SIGBUS on macOS.
        matches!(status.signal(), Some(11))
            || cfg!(target_os = "macos") && status.signal() == Some(10)
    };
    #[cfg(not(unix))]
    let no_stack = status.code() == Some(0xC000_00FD_u32 as i32);
    if no_stack {
        eprintln!("error: {TOO_DEEP}");
        return 1;
    }
    status.code().unwrap_or(1)
}

/// An explicit native run never starts a JavaScript runtime, even on a build error.
pub fn run_compiled(program: &Program, target: super::BuildTarget) -> Result<i32, String> {
    use super::BuildTarget::{Bin, Native, C};
    if !matches!(target, Bin | C | Native) {
        return Err("Use run --target bin, c or native.".into());
    }
    let dir = std::env::temp_dir().join(format!("smoke-console-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let result = (|| {
        let artifacts = super::build_program(program, target, &dir)?;
        let exe = artifacts
            .iter()
            .find(|a| {
                a.path.file_stem() == Some("main".as_ref())
                    && a.path.extension().unwrap_or_default() == std::env::consts::EXE_EXTENSION
            })
            .ok_or("No executable produced. Install a C compiler (clang or cc).")?;
        let status = Command::new(&exe.path)
            .status()
            .map_err(|e| e.to_string())?;
        Ok(exit_code(status))
    })();
    let _ = std::fs::remove_dir_all(dir);
    result
}
