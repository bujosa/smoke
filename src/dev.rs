//! Live-reloading full-stack dev server (`aether dev <file.ae> [--port 3000]`).
//!
//! Features (zero external crates):
//! - Loads `.env` next to the entry file (or cwd) and reloads on edit
//! - Persists `.aether-dev/secret` so HMAC auth sessions survive restarts
//! - Polls mtimes of source files, CSS imports, externs and `.env` every 50ms
//! - Writes `.aether-dev/hmr.json` atomically and serves SSE `/_aether/hmr` via `AETHER_DEV_HOOK`
//! - Injects auto-reload + compile-error overlay into HTML only in dev mode
//! - Restarts backend child ONLY when `server.mjs` or `.env` changes; closes child cleanly on stdin EOF

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::analyze_file;
use crate::ast::{Item, Program};
use crate::checker::{effect_realm, EffectRealm};
use crate::codegen::{build_program_with_files, BuildTarget};
use crate::diagnostic::{print_diagnostics, Diagnostic};
use crate::json::Json;
use crate::lsp::path_to_uri;
use crate::span::FileMap;
use crate::style::Style;

pub fn parse_dotenv(content: &str) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        let mut val = v.trim().to_string();
        if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            val = val[1..val.len() - 1].to_string();
        }
        vars.push((key.to_string(), val));
    }
    vars
}

pub fn load_dotenv_for(entry_path: &Path) -> (Option<PathBuf>, Vec<(String, String)>) {
    let mut candidates = Vec::new();
    if let Some(parent) = entry_path.parent() {
        candidates.push(parent.join(".env"));
    }
    candidates.push(PathBuf::from(".env"));
    for cand in candidates {
        if cand.is_file() {
            if let Ok(raw) = fs::read_to_string(&cand) {
                return (Some(cand), parse_dotenv(&raw));
            }
        }
    }
    (None, Vec::new())
}

pub fn ensure_dev_secret(out_dir: &Path) -> Result<String, String> {
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let secret_path = out_dir.join("secret");
    if let Ok(existing) = fs::read_to_string(&secret_path) {
        let trimmed = existing.trim().to_string();
        if trimmed.len() >= 16 {
            return Ok(trimmed);
        }
    }
    let mut rnd = [0u8; 24];
    let got_urandom = fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut rnd))
        .is_ok();
    let secret = if got_urandom {
        let mut hex = String::from("aether-dev-");
        for b in rnd {
            hex.push_str(&format!("{:02x}", b));
        }
        hex
    } else {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        format!(
            "aether-dev-{:x}-{:x}-{:x}",
            nanos,
            pid,
            nanos ^ (pid as u128 * 0x9e3779b9)
        )
    };
    fs::write(&secret_path, &secret).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o600));
    }
    Ok(secret)
}

pub fn write_dev_hook(out_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let hook_path = out_dir.join("dev-hook.mjs");
    fs::write(&hook_path, DEV_HOOK_MJS).map_err(|e| e.to_string())?;
    Ok(fs::canonicalize(&hook_path).unwrap_or(hook_path))
}

pub fn write_hmr_state(
    out_dir: &Path,
    build_id: u64,
    ok: bool,
    files: Option<&FileMap>,
    diagnostics: &[Diagnostic],
) -> Result<(), String> {
    write_hmr_state_with_kind(
        out_dir,
        build_id,
        ok,
        if ok { "full" } else { "error" },
        files,
        diagnostics,
    )
}

pub fn write_hmr_state_with_kind(
    out_dir: &Path,
    build_id: u64,
    ok: bool,
    kind: &str,
    files: Option<&FileMap>,
    diagnostics: &[Diagnostic],
) -> Result<(), String> {
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let diags_json: Vec<Json> = diagnostics
        .iter()
        .map(|d| {
            let (file_name, line, col) = if let Some(fm) = files {
                let (sf, local) = fm.resolve(d.span);
                let lc = sf.line_col(local.start);
                (sf.name.clone(), lc.line, lc.col)
            } else {
                (String::new(), 1, 1)
            };
            Json::obj(vec![
                ("code", Json::s(&d.code)),
                ("file", Json::s(file_name)),
                ("line", Json::n(line)),
                ("col", Json::n(col)),
                ("message", Json::s(&d.message)),
                (
                    "hint",
                    match &d.hint {
                        Some(h) => Json::s(h),
                        None => Json::Null,
                    },
                ),
            ])
        })
        .collect();

    let payload = Json::obj(vec![
        ("build_id", Json::Num(build_id as i64)),
        ("ok", Json::Bool(ok)),
        ("kind", Json::s(kind)),
        ("diagnostics", Json::Arr(diags_json)),
    ])
    .to_pretty();

    let target = out_dir.join("hmr.json");
    let tmp = out_dir.join(format!(".hmr.{}.tmp", build_id));
    fs::write(&tmp, payload).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(())
}

fn snapshot_mtimes(paths: &[PathBuf]) -> BTreeMap<PathBuf, Option<SystemTime>> {
    let mut map = BTreeMap::new();
    for p in paths {
        let mtime = fs::metadata(p).and_then(|m| m.modified()).ok();
        map.insert(p.clone(), mtime);
    }
    map
}

fn collect_watch_paths(
    program: &Program,
    files: &FileMap,
    dotenv_path: Option<&Path>,
    entry_path: &Path,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    paths.extend(program.stylesheets.iter().map(|sheet| sheet.path.clone()));
    for fe in &files.entries {
        if let Some(abs) = &fe.abs_path {
            paths.push(abs.clone());
        } else {
            paths.push(PathBuf::from(&fe.file.name));
        }
    }
    for item in &program.items {
        if let Item::Fn(f) = item {
            if let Some(ext) = &f.extern_from {
                if let Some(abs) = &ext.abs_path {
                    paths.push(abs.clone());
                }
            }
        }
    }
    if let Some(env_p) = dotenv_path {
        paths.push(env_p.to_path_buf());
    } else if let Some(parent) = entry_path.parent() {
        paths.push(parent.join(".env"));
    }
    paths
}

#[cfg(test)]
#[test]
fn watches_local_stylesheets_alongside_the_entry_point() {
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/luna/app.smoke");
    let app = analyze_file(&entry).unwrap();
    assert!(!app.has_errors(), "{:?}", app.diagnostics);
    let watched = collect_watch_paths(&app.program, &app.files, None, &entry);
    assert!(watched.contains(&entry.with_file_name("tema.css").canonicalize().unwrap()));
}

fn detect_runtime() -> &'static str {
    if Command::new("bun").arg("--version").output().is_ok() {
        "bun"
    } else {
        "node"
    }
}

/// Compute a content fingerprint covering `server.mjs` plus all server-realm `extern`
/// host modules so editing an external `.mjs` module triggers a backend restart.
pub fn server_fingerprint(program: &Program, server_path: &Path) -> String {
    let mut fp = fs::read_to_string(server_path).unwrap_or_default();
    let server_dir = server_path.parent().unwrap_or_else(|| Path::new("."));
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for item in &program.items {
        if let Item::Fn(f) = item {
            let Some(ext) = &f.extern_from else {
                continue;
            };
            if crate::checker::extern_is_package_spec(&ext.path) {
                continue;
            }
            let client_only = f.uses.iter().any(|e| {
                matches!(
                    effect_realm(&e.name),
                    EffectRealm::ClientOnly | EffectRealm::MobileOnly
                )
            });
            if client_only {
                continue;
            }
            let target_path = server_dir.join("extern").join(&ext.out_rel);
            let content = fs::read_to_string(&target_path)
                .or_else(|_| {
                    ext.abs_path
                        .as_ref()
                        .map(fs::read_to_string)
                        .unwrap_or_else(|| Ok(String::new()))
                })
                .unwrap_or_default();
            seen.insert(ext.out_rel.clone(), content);
        }
    }
    for (rel, content) in seen {
        fp.push_str("\n---EXTERN:");
        fp.push_str(&rel);
        fp.push_str("---\n");
        fp.push_str(&content);
    }
    fp
}

/// Build the environment map for the dev server child process.
/// Precedence: persistent dev secret (default) < `.env` variables < CLI `--port` and dev-hook vars.
pub fn build_server_env(
    port: &str,
    hook_url: &str,
    hmr_path: &Path,
    secret: &str,
    dotenv_vars: &[(String, String)],
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("AETHER_AUTH_SECRET".to_string(), secret.to_string());
    for (k, v) in dotenv_vars {
        env.insert(k.clone(), v.clone());
    }
    // CLI --port and internal dev-hook variables always take precedence over .env
    env.insert("PORT".to_string(), port.to_string());
    env.insert("AETHER_DEV_HOOK".to_string(), hook_url.to_string());
    env.insert(
        "AETHER_HMR_PATH".to_string(),
        hmr_path.to_string_lossy().to_string(),
    );
    env
}

fn spawn_server(
    runtime: &str,
    server_path: &Path,
    port: &str,
    hook_url: &str,
    hmr_path: &Path,
    secret: &str,
    dotenv_vars: &[(String, String)],
) -> Result<Child, String> {
    let mut cmd = Command::new(runtime);
    cmd.arg(server_path).stdin(Stdio::piped());
    for (k, v) in build_server_env(port, hook_url, hmr_path, secret, dotenv_vars) {
        cmd.env(k, v);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to launch {} dev server: {}", runtime, e))
}

fn stop_child(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        // Closing stdin signals the dev-hook to shut down gracefully
        drop(c.stdin.take());
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = c.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// Build only the targets actually served in dev mode (`server` + `web` when views exist).
/// Never emits Expo/mobile files during `dev`, keeping `.aether-dev/` ultralight and fast.
pub fn build_dev_targets(
    program: &Program,
    files: &FileMap,
    out_dir: &Path,
) -> Result<bool, String> {
    build_program_with_files(program, files, BuildTarget::Server, out_dir)?;
    let has_web = crate::codegen::find_root_view(program).is_some();
    if has_web {
        build_program_with_files(program, files, BuildTarget::Web, out_dir)?;
    } else {
        let web_dir = out_dir.join("web");
        if web_dir.exists() {
            let _ = fs::remove_dir_all(&web_dir);
        }
    }
    let mobile_dir = out_dir.join("mobile");
    if mobile_dir.exists() {
        let _ = fs::remove_dir_all(&mobile_dir);
    }
    Ok(has_web)
}

#[derive(Default, PartialEq, Eq)]
struct WebSnapshot {
    html: String,
    js: String,
    css: String,
}

fn read_web_snapshot(out_dir: &Path) -> WebSnapshot {
    let web_dir = out_dir.join("web");
    WebSnapshot {
        html: fs::read_to_string(web_dir.join("index.html")).unwrap_or_default(),
        js: fs::read_to_string(web_dir.join("app.js")).unwrap_or_default(),
        css: fs::read_to_string(web_dir.join("styles.css")).unwrap_or_default(),
    }
}

// Only advertise a directly usable example when the API has one public,
// argument-free GET. Keep the API explorer available for all other cases.
fn single_get(program: &Program) -> Option<&str> {
    let mut routes = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Service(s) => Some(&s.methods),
            _ => None,
        })
        .flatten()
        .filter_map(|method| Some((method, method.http_route.as_ref()?)));
    let (method, route) = routes.next()?;
    if routes.next().is_some()
        || route.method != "GET"
        || !method.params.is_empty()
        || !method.uses.is_empty()
        || !route
            .path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
    {
        return None;
    }
    Some(&route.path)
}

#[test]
fn dev_links_only_unambiguous_get_examples() {
    let greeting = crate::analyze("hello.oki", include_str!("../examples/hello.smoke"));
    assert_eq!(single_get(&greeting.program), Some("/hello"));
    for method in [
        r#"@get "/hello/:name" fn hi(name: String) -> String { name }"#,
        r#"@post "/hello" fn hi() -> String { "ok" }"#,
        r#"@get "/hello" fn hi() -> String uses [auth.user] { "ok" }"#,
        r#"@get "/a" fn a() -> Int { 1 } @get "/b" fn b() -> Int { 2 }"#,
    ] {
        let api = crate::analyze("service.oki", format!("service Demo {{ {method} }}"));
        assert!(!api.has_errors(), "{:?}", api.diagnostics);
        assert_eq!(single_get(&api.program), None);
    }
}

pub fn run_dev(file_path: &str, port: &str) -> i32 {
    let brand =
        crate::brand::Brand::from_source(std::path::Path::new(file_path)).unwrap_or_default();
    let bin = brand.binary();
    let entry_path = PathBuf::from(file_path);
    let out_dir = PathBuf::from(".aether-dev");

    let secret = match ensure_dev_secret(&out_dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Failed initializing .aether-dev/secret: {}", e);
            return 1;
        }
    };
    let hook_path = match write_dev_hook(&out_dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed writing dev hook: {}", e);
            return 1;
        }
    };
    let hook_url = path_to_uri(&hook_path);
    let hmr_path = fs::canonicalize(&out_dir)
        .unwrap_or_else(|_| out_dir.clone())
        .join("hmr.json");

    let start = Instant::now();
    let initial = match analyze_file(&entry_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if initial.has_errors() {
        print_diagnostics(&initial.files, &initial.diagnostics);
        return 1;
    }

    if crate::codegen::console::is_console(&initial.program) {
        eprintln!("Console program detected. Use '{bin} run' instead.");
        return 1;
    }
    let stale_mobile = out_dir.join("mobile");
    if stale_mobile.exists() {
        let _ = fs::remove_dir_all(&stale_mobile);
    }
    let has_web = match build_dev_targets(&initial.program, &initial.files, &out_dir) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Build failed: {}", e);
            return 1;
        }
    };

    let mut build_id: u64 = 1;
    let _ = write_hmr_state_with_kind(&out_dir, build_id, true, "full", Some(&initial.files), &[]);

    let server_path = out_dir.join("server").join("server.mjs");
    let mut last_server_fp = server_fingerprint(&initial.program, &server_path);
    let mut last_web = if has_web {
        read_web_snapshot(&out_dir)
    } else {
        WebSnapshot::default()
    };
    let mut pending_env_restart = false;
    let (mut dotenv_path, mut dotenv_vars) = load_dotenv_for(&entry_path);
    let mut watched_paths = collect_watch_paths(
        &initial.program,
        &initial.files,
        dotenv_path.as_deref(),
        &entry_path,
    );
    let mut last_mtimes = snapshot_mtimes(&watched_paths);

    let runtime = detect_runtime();
    let mode_label = if has_web {
        "server + web"
    } else {
        "server only"
    };
    let files = initial.files.entries.len() + initial.program.stylesheets.len();
    let ms = start.elapsed().as_millis();
    let preview = if has_web {
        String::new()
    } else {
        format!("{}docs", brand.routes())
    };
    let url = format!("http://localhost:{port}{preview}");
    let style = Style::stdout();
    if style.is_plain() || brand != crate::brand::Brand::Smoke {
        println!("[{bin}] Ready '{file_path}' ({files} file(s), {mode_label}) in {ms}ms");
        println!("[{bin}] Watching for changes — live dev server ({runtime}) at {url}");
    } else {
        let title = format!("{} {}", brand.title(), env!("CARGO_PKG_VERSION"));
        let lines = [
            style.strong(&title),
            style.ember(&url),
            style.faint(&format!(
                "{file_path}, {files} file(s), {mode_label}, {runtime}, {ms}ms"
            )),
            style.faint("Watching for changes. Stop with Ctrl+C."),
        ];
        println!("{}", style.mark(&lines));
    }

    if !preview.is_empty() {
        if let Some(path) = single_get(&initial.program) {
            println!("[{bin}] GET http://localhost:{port}{path}");
        }
    }

    let mut child = match spawn_server(
        runtime,
        &server_path,
        port,
        &hook_url,
        &hmr_path,
        &secret,
        &dotenv_vars,
    ) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };

    loop {
        thread::sleep(Duration::from_millis(50));

        // Check if child exited unexpectedly
        if let Some(c) = child.as_mut() {
            if let Ok(Some(status)) = c.try_wait() {
                if !status.success() {
                    eprintln!(
                        "[{bin}] Dev server exited with {}. Waiting for next edit...",
                        status
                    );
                }
                child = None;
            }
        }

        let current_mtimes = snapshot_mtimes(&watched_paths);
        if current_mtimes == last_mtimes {
            continue;
        }
        last_mtimes = current_mtimes;

        let rebuild_start = Instant::now();
        let (new_dotenv_path, new_dotenv_vars) = load_dotenv_for(&entry_path);
        if new_dotenv_vars != dotenv_vars {
            pending_env_restart = true;
        }
        dotenv_path = new_dotenv_path;
        dotenv_vars = new_dotenv_vars;

        match analyze_file(&entry_path) {
            Ok(res) => {
                watched_paths = collect_watch_paths(
                    &res.program,
                    &res.files,
                    dotenv_path.as_deref(),
                    &entry_path,
                );
                last_mtimes = snapshot_mtimes(&watched_paths);
                build_id += 1;

                if res.has_errors() {
                    eprintln!("\n[{bin}] Compile error(s) detected:");
                    print_diagnostics(&res.files, &res.diagnostics);
                    let _ = write_hmr_state_with_kind(
                        &out_dir,
                        build_id,
                        false,
                        "error",
                        Some(&res.files),
                        &res.diagnostics,
                    );
                    continue;
                }

                if crate::codegen::console::is_console(&res.program) {
                    eprintln!("[{bin}] The entry is a console program. Use '{bin} run'.");
                    continue;
                }
                let rebuilt_web = match build_dev_targets(&res.program, &res.files, &out_dir) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("[{bin}] Build failed: {}", e);
                        continue;
                    }
                };

                let new_server_fp = server_fingerprint(&res.program, &server_path);
                let server_changed =
                    new_server_fp != last_server_fp || pending_env_restart || child.is_none();
                last_server_fp = new_server_fp;

                let new_web = if rebuilt_web {
                    read_web_snapshot(&out_dir)
                } else {
                    WebSnapshot::default()
                };
                let css_only = !server_changed
                    && rebuilt_web
                    && new_web.css != last_web.css
                    && new_web.js == last_web.js
                    && new_web.html == last_web.html;
                last_web = new_web;

                let hmr_kind = if server_changed {
                    "full"
                } else if css_only {
                    "css"
                } else {
                    "web"
                };

                let _ = write_hmr_state_with_kind(
                    &out_dir,
                    build_id,
                    true,
                    hmr_kind,
                    Some(&res.files),
                    &[],
                );

                if server_changed {
                    stop_child(&mut child);
                    match spawn_server(
                        runtime,
                        &server_path,
                        port,
                        &hook_url,
                        &hmr_path,
                        &secret,
                        &dotenv_vars,
                    ) {
                        Ok(c) => {
                            child = Some(c);
                            pending_env_restart = false;
                            println!(
                                "[{bin}] Backend restarted in {}ms — reloading browser...",
                                rebuild_start.elapsed().as_millis()
                            );
                        }
                        Err(e) => eprintln!("{}", e),
                    }
                } else if css_only {
                    println!(
                        "[{bin}] CSS hot-swapped in {}ms (zero reload)",
                        rebuild_start.elapsed().as_millis()
                    );
                } else {
                    println!(
                        "[{bin}] UI hot-reloaded in {}ms (no server restart)",
                        rebuild_start.elapsed().as_millis()
                    );
                }
            }
            Err(e) => {
                eprintln!("[{bin}] Read error: {}", e);
            }
        }
    }
}

const DEV_HOOK_MJS: &str = r##"// Smoke Ultralight Dev HMR Hook (only loaded by `smoke dev`, never in production builds)
import fs from "node:fs";
import path from "node:path";

const HMR_PATH = process.env.AETHER_HMR_PATH || "";
const clients = new Set();
let lastRaw = "";

function readHmrRaw() {
  if (!HMR_PATH || !fs.existsSync(HMR_PATH)) {
    return JSON.stringify({ build_id: 0, ok: true, kind: "full", diagnostics: [] });
  }
  try {
    return fs.readFileSync(HMR_PATH, "utf8");
  } catch (_) {
    return lastRaw || JSON.stringify({ build_id: 0, ok: true, kind: "full", diagnostics: [] });
  }
}

function broadcastIfChanged() {
  const raw = readHmrRaw();
  if (raw && raw !== lastRaw) {
    lastRaw = raw;
    const msg = `data: ${raw.replace(/\n/g, " ")}\n\n`;
    for (const res of clients) {
      try { res.write(msg); } catch (_) { clients.delete(res); }
    }
  }
}

if (HMR_PATH) {
  try {
    const dir = path.dirname(HMR_PATH);
    const watcher = fs.watch(dir, { persistent: false }, (_ev, name) => {
      const f = name ? String(name) : "";
      if (!f || f === path.basename(HMR_PATH) || f.startsWith(".hmr.")) broadcastIfChanged();
    });
    if (typeof watcher.unref === "function") watcher.unref();
  } catch (_) {}
}
setInterval(broadcastIfChanged, 1000).unref();

const CLIENT_SNIPPET = `
<script>
(() => {
  let baseBuildId = null;
  let overlay = null;
  function showOverlay(diags) {
    if (!overlay) {
      overlay = document.createElement("div");
      overlay.id = "__ae_hmr_overlay";
      overlay.style.cssText = "position:fixed;inset:0;z-index:99999;background:rgba(15,23,42,0.92);backdrop-filter:blur(6px);color:#f8fafc;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;padding:32px;overflow:auto;";
      document.body.appendChild(overlay);
    }
    const items = (diags || []).map((d) =>
      '<div style="background:#1e293b;border-left:4px solid #ef4444;padding:14px 16px;border-radius:8px;margin-bottom:12px;">' +
      '<div style="color:#fca5a5;font-weight:700;margin-bottom:4px;">[' + (d.code || "ERR") + '] ' + (d.file || "") + ':' + (d.line || 1) + ':' + (d.col || 1) + '</div>' +
      '<div style="color:#f8fafc;">' + String(d.message || "").replace(/</g, "&lt;") + '</div>' +
      (d.hint ? '<div style="color:#93c5fd;margin-top:6px;font-size:13px;">Hint: ' + String(d.hint).replace(/</g, "&lt;") + '</div>' : '') +
      '</div>'
    ).join("");
    overlay.innerHTML = '<div style="max-width:860px;margin:0 auto;"><h2 style="color:#f87171;margin:0 0 16px;">Smoke Compile Error</h2>' + items + '</div>';
  }
  function clearOverlay() { if (overlay) { overlay.remove(); overlay = null; } }
  function swapCss(buildId) {
    let swapped = false;
    for (const link of document.querySelectorAll('link[rel="stylesheet"]')) {
      const href = link.getAttribute("href") || "";
      if (!href || href.startsWith("http://") || href.startsWith("https://")) continue;
      const clean = href.split("?")[0];
      link.setAttribute("href", clean + "?t=" + buildId);
      swapped = true;
    }
    return swapped;
  }
  function connect() {
    const es = new EventSource("/_aether/hmr");
    es.onmessage = (ev) => {
      try {
        const data = JSON.parse(ev.data);
        if (!data.ok) {
          showOverlay(data.diagnostics);
          return;
        }
        clearOverlay();
        if (baseBuildId === null) {
          baseBuildId = data.build_id;
        } else if (data.build_id !== baseBuildId) {
          baseBuildId = data.build_id;
          if (data.kind === "css" && swapCss(data.build_id)) return;
          window.location.reload();
        }
      } catch (_) {}
    };
    es.onerror = () => {
      es.close();
      setTimeout(connect, 100);
    };
  }
  connect();
})();
</script>
`;

export default {
  async handleRequest(req, res, url) {
    if (req.method === "GET" && url.pathname === "/_aether/hmr") {
      res.writeHead(200, {
        "Content-Type": "text/event-stream",
        "Cache-Control": "no-cache",
        "Connection": "keep-alive",
        "Access-Control-Allow-Origin": "*",
      });
      const raw = readHmrRaw();
      lastRaw = raw;
      res.write(`data: ${raw.replace(/\n/g, " ")}\n\n`);
      clients.add(res);
      req.on("close", () => clients.delete(res));
      return true;
    }
    return false;
  },
  transformHtml(html) {
    if (html.includes("</body>")) {
      return html.replace("</body>", CLIENT_SNIPPET + "</body>");
    }
    return html + CLIENT_SNIPPET;
  },
  attachServer(server, db) {
    // Exit cleanly when parent Rust watcher closes stdin (Ctrl-C)
    try {
      process.stdin.resume();
      process.stdin.on("end", () => {
        try { if (typeof server.closeAllConnections === "function") server.closeAllConnections(); } catch (_) {}
        try { if (db && typeof db.close === "function") db.close(); } catch (_) {}
        process.exit(0);
      });
    } catch (_) {}
  },
};
"##;
