//! Live-reloading full-stack dev server (`aether dev <file.ae> [--port 3000]`).
//!
//! Features (zero external crates):
//! - Loads `.env` next to the entry file (or cwd) and reloads on edit
//! - Persists `.aether-dev/secret` so HMAC auth sessions survive restarts
//! - Polls mtimes of all files in `FileMap` + `.env` every 200ms
//! - Writes `.aether-dev/hmr.json` atomically and serves SSE `/_aether/hmr` via `AETHER_DEV_HOOK`
//! - Injects auto-reload + compile-error overlay into HTML only in dev mode
//! - Restarts backend child ONLY when `server.mjs` or `.env` changes; closes child cleanly on stdin EOF

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::analyze_file;
use crate::codegen::{build_program, BuildTarget};
use crate::diagnostic::Diagnostic;
use crate::json::Json;
use crate::span::FileMap;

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
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let secret = format!("aether-dev-{:x}-{:x}-{:x}", nanos, pid, nanos ^ (pid as u128 * 0x9e3779b9));
    fs::write(&secret_path, &secret).map_err(|e| e.to_string())?;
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

fn collect_watch_paths(files: &FileMap, dotenv_path: Option<&Path>, entry_path: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for fe in &files.entries {
        if let Some(abs) = &fe.abs_path {
            paths.push(abs.clone());
        } else {
            paths.push(PathBuf::from(&fe.file.name));
        }
    }
    if let Some(env_p) = dotenv_path {
        paths.push(env_p.to_path_buf());
    } else if let Some(parent) = entry_path.parent() {
        paths.push(parent.join(".env"));
    }
    paths
}

fn detect_runtime() -> &'static str {
    if Command::new("bun").arg("--version").output().is_ok() {
        "bun"
    } else {
        "node"
    }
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
    cmd.arg(server_path)
        .env("PORT", port)
        .env("AETHER_DEV_HOOK", hook_url)
        .env("AETHER_HMR_PATH", hmr_path)
        .env("AETHER_AUTH_SECRET", secret)
        .stdin(Stdio::piped());
    for (k, v) in dotenv_vars {
        cmd.env(k, v);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to launch {} dev server: {}", runtime, e))
}

fn stop_child(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        // Closing stdin signals the dev-hook to shut down gracefully
        drop(c.stdin.take());
        let deadline = Instant::now() + Duration::from_millis(800);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = c.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(40));
        }
        let _ = c.kill();
        let _ = c.wait();
    }
}

pub fn run_dev(file_path: &str, port: &str) -> i32 {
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
    let hook_url = format!(
        "file://{}",
        hook_path.to_string_lossy().replace('\\', "/")
    );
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
        for d in &initial.diagnostics {
            eprint!("{}", d.render_human_with_map(&initial.files));
        }
        return 1;
    }

    if let Err(e) = build_program(&initial.program, BuildTarget::All, &out_dir) {
        eprintln!("Build failed: {}", e);
        return 1;
    }

    let mut build_id: u64 = 1;
    let _ = write_hmr_state(&out_dir, build_id, true, Some(&initial.files), &[]);

    let server_path = out_dir.join("server").join("server.mjs");
    let mut last_server_src = fs::read_to_string(&server_path).unwrap_or_default();
    let (mut dotenv_path, mut dotenv_vars) = load_dotenv_for(&entry_path);
    let mut watched_paths = collect_watch_paths(&initial.files, dotenv_path.as_deref(), &entry_path);
    let mut last_mtimes = snapshot_mtimes(&watched_paths);

    let runtime = detect_runtime();
    println!(
        "[aether] Compiled '{}' ({} file(s)) in {}ms",
        file_path,
        initial.files.entries.len(),
        start.elapsed().as_millis()
    );
    println!(
        "[aether] Watching for changes — live dev server ({}) at http://localhost:{}",
        runtime, port
    );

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
        thread::sleep(Duration::from_millis(200));

        // Check if child exited unexpectedly
        if let Some(c) = child.as_mut() {
            if let Ok(Some(status)) = c.try_wait() {
                if !status.success() {
                    eprintln!("[aether] Dev server exited with {}. Waiting for next edit...", status);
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
        let env_changed = new_dotenv_vars != dotenv_vars;
        dotenv_path = new_dotenv_path;
        dotenv_vars = new_dotenv_vars;

        match analyze_file(&entry_path) {
            Ok(res) => {
                watched_paths = collect_watch_paths(&res.files, dotenv_path.as_deref(), &entry_path);
                last_mtimes = snapshot_mtimes(&watched_paths);
                build_id += 1;

                if res.has_errors() {
                    eprintln!("\n[aether] Compile error(s) detected:");
                    for d in &res.diagnostics {
                        eprint!("{}", d.render_human_with_map(&res.files));
                    }
                    let _ = write_hmr_state(
                        &out_dir,
                        build_id,
                        false,
                        Some(&res.files),
                        &res.diagnostics,
                    );
                    continue;
                }

                if let Err(e) = build_program(&res.program, BuildTarget::All, &out_dir) {
                    eprintln!("[aether] Build failed: {}", e);
                    continue;
                }

                let new_server_src = fs::read_to_string(&server_path).unwrap_or_default();
                let server_changed = new_server_src != last_server_src || env_changed || child.is_none();
                last_server_src = new_server_src;

                let _ = write_hmr_state(&out_dir, build_id, true, Some(&res.files), &[]);

                if server_changed {
                    println!(
                        "[aether] Rebuilt in {}ms — restarting backend & reloading browser...",
                        rebuild_start.elapsed().as_millis()
                    );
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
                        Ok(c) => child = Some(c),
                        Err(e) => eprintln!("{}", e),
                    }
                } else {
                    println!(
                        "[aether] Rebuilt UI in {}ms — hot-reloading browser...",
                        rebuild_start.elapsed().as_millis()
                    );
                }
            }
            Err(e) => {
                eprintln!("[aether] Read error: {}", e);
            }
        }
    }
}

const DEV_HOOK_MJS: &str = r##"// Aether v0.5 Dev HMR Hook (only loaded by `aether dev`, never in production builds)
import fs from "node:fs";

const HMR_PATH = process.env.AETHER_HMR_PATH || "";
const clients = new Set();
let lastRaw = "";

function readHmrRaw() {
  if (!HMR_PATH || !fs.existsSync(HMR_PATH)) {
    return JSON.stringify({ build_id: 0, ok: true, diagnostics: [] });
  }
  try {
    return fs.readFileSync(HMR_PATH, "utf8");
  } catch (_) {
    return lastRaw || JSON.stringify({ build_id: 0, ok: true, diagnostics: [] });
  }
}

setInterval(() => {
  const raw = readHmrRaw();
  if (raw && raw !== lastRaw) {
    lastRaw = raw;
    const msg = `data: ${raw.replace(/\n/g, " ")}\n\n`;
    for (const res of clients) {
      try { res.write(msg); } catch (_) { clients.delete(res); }
    }
  }
}, 150).unref();

const CLIENT_SNIPPET = `
<script>
(() => {
  let baseBuildId = null;
  let overlay = null;
  function showOverlay(diags) {
    if (!overlay) {
      overlay = document.createElement("div");
      overlay.id = "__ae_hmr_overlay";
      overlay.style.cssText = "position:fixed;inset:0;z-index:99999;background:rgba(15,23,42,0.92);color:#f8fafc;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;padding:32px;overflow:auto;";
      document.body.appendChild(overlay);
    }
    const items = (diags || []).map((d) =>
      '<div style="background:#1e293b;border-left:4px solid #ef4444;padding:14px 16px;border-radius:8px;margin-bottom:12px;">' +
      '<div style="color:#fca5a5;font-weight:700;margin-bottom:4px;">[' + (d.code || "ERR") + '] ' + (d.file || "") + ':' + (d.line || 1) + ':' + (d.col || 1) + '</div>' +
      '<div style="color:#f8fafc;">' + String(d.message || "").replace(/</g, "&lt;") + '</div>' +
      (d.hint ? '<div style="color:#93c5fd;margin-top:6px;font-size:13px;">Hint: ' + String(d.hint).replace(/</g, "&lt;") + '</div>' : '') +
      '</div>'
    ).join("");
    overlay.innerHTML = '<div style="max-width:860px;margin:0 auto;"><h2 style="color:#f87171;margin:0 0 16px;">Aether Compile Error</h2>' + items + '</div>';
  }
  function clearOverlay() { if (overlay) { overlay.remove(); overlay = null; } }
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
          window.location.reload();
        }
      } catch (_) {}
    };
    es.onerror = () => {
      es.close();
      setTimeout(connect, 450);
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
