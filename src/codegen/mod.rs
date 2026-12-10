pub mod backend;
pub mod js_expr;
pub mod mobile;
pub mod test_runner;
pub mod web;

use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Item, Program, ViewDecl};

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
}

#[derive(Debug, Clone)]
pub struct BuildArtifact {
    pub target: String,
    pub path: PathBuf,
}

pub fn build_program(
    program: &Program,
    target: BuildTarget,
    out_dir: &Path,
) -> Result<Vec<BuildArtifact>, String> {
    let mut artifacts = Vec::new();

    if matches!(target, BuildTarget::All | BuildTarget::Server) {
        let server_dir = out_dir.join("server");
        fs::create_dir_all(&server_dir).map_err(|e| e.to_string())?;
        let server_path = server_dir.join("server.mjs");
        let code = backend::emit_server(program);
        fs::write(&server_path, code).map_err(|e| e.to_string())?;
        artifacts.push(BuildArtifact {
            target: "server".to_string(),
            path: server_path,
        });
    }

    if matches!(target, BuildTarget::All | BuildTarget::Web) {
        let web_dir = out_dir.join("web");
        fs::create_dir_all(&web_dir).map_err(|e| e.to_string())?;
        let bundle = web::emit_web(program);
        let html_path = web_dir.join("index.html");
        let js_path = web_dir.join("app.js");
        let css_path = web_dir.join("styles.css");
        fs::write(&html_path, bundle.html).map_err(|e| e.to_string())?;
        fs::write(&js_path, bundle.js).map_err(|e| e.to_string())?;
        fs::write(&css_path, bundle.css).map_err(|e| e.to_string())?;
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
    }

    if matches!(target, BuildTarget::All | BuildTarget::Mobile) {
        let mobile_dir = out_dir.join("mobile");
        fs::create_dir_all(&mobile_dir).map_err(|e| e.to_string())?;
        let app_path = mobile_dir.join("App.tsx");
        let code = mobile::emit_mobile(program);
        fs::write(&app_path, code).map_err(|e| e.to_string())?;
        artifacts.push(BuildArtifact {
            target: "mobile".to_string(),
            path: app_path,
        });
    }

    Ok(artifacts)
}
