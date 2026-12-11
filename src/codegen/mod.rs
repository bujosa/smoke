pub mod backend;
pub mod edge;
pub mod js_expr;
pub mod minify;
pub mod mobile;
pub mod test_runner;
pub mod web;

use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Item, Program, ViewDecl};
use crate::checker::{effect_realm, EffectRealm};
use crate::span::FileMap;

pub fn find_root_view(program: &Program) -> Option<&ViewDecl> {
    for item in &program.items {
        if let Item::Route(r) = item {
            if r.path == "/" {
                for v_item in &program.items {
                    if let Item::View(v) = v_item {
                        if v.name == r.view_name {
                            return Some(v);
                        }
                    }
                }
            }
        }
    }
    for item in &program.items {
        if let Item::View(v) = item {
            if v.params.is_empty() {
                return Some(v);
            }
        }
    }
    for item in &program.items {
        if let Item::View(v) = item {
            return Some(v);
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildTarget {
    All,
    Server,
    Web,
    Mobile,
    Edge,
}

#[derive(Debug, Clone)]
pub struct BuildArtifact {
    pub target: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BuildOptions {
    pub minify: bool,
}

pub fn build_program(
    program: &Program,
    target: BuildTarget,
    out_dir: &Path,
) -> Result<Vec<BuildArtifact>, String> {
    build_program_inner(program, None, target, out_dir, BuildOptions::default())
}

/// Same as [`build_program`], but also uses the project `FileMap` to locate `extern fn` host
/// modules whose absolute path was not recorded on the AST (resolved relative to the declaring
/// `.ae` file). Extern modules are copied next to each target under `extern/`.
pub fn build_program_with_files(
    program: &Program,
    files: &FileMap,
    target: BuildTarget,
    out_dir: &Path,
) -> Result<Vec<BuildArtifact>, String> {
    build_program_inner(program, Some(files), target, out_dir, BuildOptions::default())
}

pub fn build_program_with_options(
    program: &Program,
    files: Option<&FileMap>,
    target: BuildTarget,
    out_dir: &Path,
    options: BuildOptions,
) -> Result<Vec<BuildArtifact>, String> {
    build_program_inner(program, files, target, out_dir, options)
}

fn build_program_inner(
    program: &Program,
    files: Option<&FileMap>,
    target: BuildTarget,
    out_dir: &Path,
    options: BuildOptions,
) -> Result<Vec<BuildArtifact>, String> {
    let mut artifacts = Vec::new();

    if matches!(target, BuildTarget::All | BuildTarget::Server) {
        let server_dir = out_dir.join("server");
        fs::create_dir_all(&server_dir).map_err(|e| e.to_string())?;
        let server_path = server_dir.join("server.mjs");
        let mut code = backend::emit_server(program);
        if options.minify {
            code = minify::minify_js(&code);
        }
        fs::write(&server_path, code).map_err(|e| e.to_string())?;
        artifacts.push(BuildArtifact {
            target: "server".to_string(),
            path: server_path,
        });
        copy_extern_modules(program, files, &server_dir, "server", &mut artifacts)?;
    }

    if matches!(target, BuildTarget::All | BuildTarget::Web) {
        let web_dir = out_dir.join("web");
        fs::create_dir_all(&web_dir).map_err(|e| e.to_string())?;
        let bundle = web::emit_web(program);
        let html_path = web_dir.join("index.html");
        let js_path = web_dir.join("app.js");
        let css_path = web_dir.join("styles.css");
        let js_out = if options.minify {
            minify::minify_js(&bundle.js)
        } else {
            bundle.js
        };
        let css_out = if options.minify {
            minify::minify_css(&bundle.css)
        } else {
            bundle.css
        };
        fs::write(&html_path, bundle.html).map_err(|e| e.to_string())?;
        fs::write(&js_path, js_out).map_err(|e| e.to_string())?;
        fs::write(&css_path, css_out).map_err(|e| e.to_string())?;
        artifacts.push(BuildArtifact {
            target: "web".to_string(),
            path: html_path,
        });
        artifacts.push(BuildArtifact {
            target: "web".to_string(),
            path: js_path,
        });
        artifacts.push(BuildArtifact {
            target: "web".to_string(),
            path: css_path,
        });
        copy_extern_modules(program, files, &web_dir, "web", &mut artifacts)?;
    }

    if matches!(target, BuildTarget::All | BuildTarget::Mobile) {
        let mobile_dir = out_dir.join("mobile");
        fs::create_dir_all(&mobile_dir).map_err(|e| e.to_string())?;
        let app_path = mobile_dir.join("App.tsx");
        let mut code = mobile::emit_mobile(program);
        if options.minify {
            code = minify::minify_js(&code);
        }
        fs::write(&app_path, code).map_err(|e| e.to_string())?;
        let pkg_path = mobile_dir.join("package.json");
        fs::write(&pkg_path, mobile::emit_mobile_package_json(program))
            .map_err(|e| e.to_string())?;
        let expo_cfg_path = mobile_dir.join("app.json");
        fs::write(&expo_cfg_path, mobile::emit_mobile_app_json(program))
            .map_err(|e| e.to_string())?;
        artifacts.push(BuildArtifact {
            target: "mobile".to_string(),
            path: app_path,
        });
        artifacts.push(BuildArtifact {
            target: "mobile".to_string(),
            path: pkg_path,
        });
        artifacts.push(BuildArtifact {
            target: "mobile".to_string(),
            path: expo_cfg_path,
        });
        copy_extern_modules(program, files, &mobile_dir, "mobile", &mut artifacts)?;
    }

    if matches!(target, BuildTarget::Edge) {
        let edge_dir = out_dir.join("edge");
        fs::create_dir_all(&edge_dir).map_err(|e| e.to_string())?;
        let worker_path = edge_dir.join("worker.mjs");
        let mut code = edge::emit_edge_worker(program);
        if options.minify {
            code = minify::minify_js(&code);
        }
        fs::write(&worker_path, code).map_err(|e| e.to_string())?;
        let wrangler_path = edge_dir.join("wrangler.toml");
        fs::write(&wrangler_path, edge::emit_edge_wrangler_toml(program))
            .map_err(|e| e.to_string())?;
        artifacts.push(BuildArtifact {
            target: "edge".to_string(),
            path: worker_path,
        });
        artifacts.push(BuildArtifact {
            target: "edge".to_string(),
            path: wrangler_path,
        });
        copy_extern_modules(program, files, &edge_dir, "server", &mut artifacts)?;
    }

    Ok(artifacts)
}

/// Copies `extern fn` host modules into `<target_dir>/extern/<out_rel>` according to their realm:
/// `server.*` modules ship only with the server, `client.*` only with web/mobile, and
/// `shared.*` / effect-free modules ship with every target.
fn copy_extern_modules(
    program: &Program,
    files: Option<&FileMap>,
    target_dir: &Path,
    target: &str,
    artifacts: &mut Vec<BuildArtifact>,
) -> Result<(), String> {
    let mut copied: Vec<PathBuf> = Vec::new();
    for item in &program.items {
        let Item::Fn(f) = item else { continue };
        let Some(ext) = &f.extern_from else { continue };
        let server_only = f
            .uses
            .iter()
            .any(|e| effect_realm(&e.name) == EffectRealm::ServerOnly);
        let client_only = f.uses.iter().any(|e| {
            matches!(
                effect_realm(&e.name),
                EffectRealm::ClientOnly | EffectRealm::MobileOnly
            )
        });
        let wanted = match target {
            "server" => !client_only,
            _ => !server_only,
        };
        if !wanted {
            continue;
        }
        let source = ext.abs_path.clone().or_else(|| {
            let files = files?;
            let (entry, _) = files.resolve_entry(ext.path_span);
            let dir = entry.abs_path.as_ref()?.parent()?;
            Some(dir.join(&ext.path))
        });
        let Some(source) = source else {
            return Err(format!(
                "Cannot locate extern module '{}' for fn '{}' (build from a file on disk so the module path can be resolved)",
                ext.path, f.name
            ));
        };
        let dest = target_dir.join("extern").join(&ext.out_rel);
        if copied.contains(&dest) {
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&source, &dest).map_err(|e| {
            format!(
                "Failed copying extern module '{}' to '{}': {}",
                source.display(),
                dest.display(),
                e
            )
        })?;
        copied.push(dest.clone());
        artifacts.push(BuildArtifact {
            target: target.to_string(),
            path: dest,
        });
    }
    Ok(())
}
