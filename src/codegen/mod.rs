pub mod backend;
/// A setting written `SMOKE_*` also counts under the names the project had before,
/// unless that earlier name is already set. Generated code may read any of them.
pub(crate) const ENV_ALIAS_JS: &str = r#"const __envNames = ["SMOKE_", "ONZA_", "ORKALIO_", "AETHER_"];
__envNames.forEach((__prefix, __i) => {
  for (const __k of Object.keys(process.env)) {
    if (!__k.startsWith(__prefix)) continue;
    for (const __old of __envNames.slice(__i + 1)) {
      const __name = __old + __k.slice(__prefix.length);
      if (process.env[__name] === undefined) process.env[__name] = process.env[__k];
    }
  }
});
"#;

/// The page that lists the routes of a program and sends requests to them. It
/// reads the `openapi.json` next to it, so every server can use the same file.
pub(crate) fn api_page(program: &crate::ast::Program) -> String {
    let title = format!("{} API", crate::brand::Brand::for_program(program).title());
    include_str!("api_page.html").replace("{{title}}", &title)
}

/// The same page as a JavaScript constant. It keeps its lines, because Node.js
/// prints the whole line of a startup error and minified code has few of them.
pub(crate) fn api_page_js(program: &crate::ast::Program) -> String {
    let text = api_page(program)
        .replace('\\', "\\\\")
        .replace('`', "\\`")
        .replace("${", "\\${");
    format!("const __aeApiPage = `{text}`;\n")
}

mod aliases;
mod appkit;
pub mod c_backend;
pub(crate) mod c_generics;
pub mod console;
mod desktop;
pub mod direct_native;
pub mod edge;
pub(crate) mod field;
pub mod film;
pub mod gzip;
pub mod js_expr;
pub mod minify;
pub mod mobile;
pub mod native;
pub mod optimize;
pub mod refused;
pub mod sourcemap;
pub mod test_runner;
mod themes;
pub mod wasm;
pub mod web;
mod whole;
pub mod zig_backend;

const LANDSCAPE_ENGINE: &str = concat!(
    include_str!("landscape.js"),
    include_str!("landscape_player.js")
);

use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Item, Program, UiNode, ViewDecl};
use crate::checker::{effect_realm, EffectRealm};
use crate::span::FileMap;

fn visit_ui_tags(
    nodes: &[UiNode],
    in_canvas: bool,
    visit: &mut impl FnMut(&str, &[crate::ast::UiProp]),
) {
    for node in nodes {
        match node {
            UiNode::Element {
                tag,
                props,
                children,
                ..
            } => {
                // Canvas paths are rasterized by Path2D. Do not pull in the
                // independent SVG runtime or its native dependency for those.
                if !(in_canvas && tag == "Shape") {
                    visit(tag, props);
                }
                visit_ui_tags(children, in_canvas || tag == "Canvas", visit);
            }
            UiNode::If {
                then_nodes,
                else_nodes,
                ..
            }
            | UiNode::IfLet {
                then_nodes,
                else_nodes,
                ..
            } => {
                visit_ui_tags(then_nodes, in_canvas, visit);
                visit_ui_tags(else_nodes, in_canvas, visit);
            }
            UiNode::Match { arms, .. } => {
                for arm in arms {
                    visit_ui_tags(&arm.body, in_canvas, visit);
                }
            }
            UiNode::For { body, .. } => {
                visit_ui_tags(body, in_canvas, visit);
            }
        }
    }
}

fn uses_ui(program: &Program, tags: &[&str]) -> bool {
    program.items.iter().any(|item| {
        let Item::View(view) = item else {
            return false;
        };
        let mut found = false;
        visit_ui_tags(&view.render, false, &mut |tag, _| {
            found |= tags.contains(&tag)
        });
        found
    })
}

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
    Console,
    Native,
    C,
    Zig,
    Wasm,
    Bin,
    Auto,
    Desktop,
    AppKit,
    Html,
    Postgres,
    Mysql,
    Mongo,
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
    build_program_inner(
        program,
        Some(files),
        target,
        out_dir,
        BuildOptions::default(),
    )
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

fn write_if_changed(path: &Path, contents: &str) -> Result<(), String> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == contents {
            return Ok(());
        }
    }
    fs::write(path, contents).map_err(|e| e.to_string())
}

/// Write `ssr.mjs`, the page renderer that a generated `server.mjs` loads from
/// its own directory. A program with no view has none, and a stale one is removed.
fn write_ssr_module(program: &Program, dir: &Path, minify: bool) -> Result<(), String> {
    let path = dir.join("ssr.mjs");
    match web::emit_ssr_module(program) {
        Some(code) if minify => write_if_changed(&path, &minify::minify_js(&code)),
        Some(code) => write_if_changed(&path, &code),
        None => {
            let _ = fs::remove_file(&path);
            Ok(())
        }
    }
}

/// Write or remove the map that belongs to a generated file.
fn write_source_map(path: &Path, map: Option<String>) -> Result<(), String> {
    match map {
        Some(json) => write_if_changed(path, &json),
        None => {
            let _ = fs::remove_file(path);
            Ok(())
        }
    }
}

fn has_swift_bindings(program: &Program) -> bool {
    program.items.iter().any(|i| {
        matches!(i, Item::Fn(f) if f.extern_from.as_ref().is_some_and(|ext| ext.path.ends_with(".swift")))
    })
}

fn build_program_inner(
    program: &Program,
    files: Option<&FileMap>,
    target: BuildTarget,
    out_dir: &Path,
    options: BuildOptions,
) -> Result<Vec<BuildArtifact>, String> {
    let swift_binding = has_swift_bindings(program);
    if target == BuildTarget::AppKit || (swift_binding && target == BuildTarget::Auto) {
        return appkit::build(program, files, out_dir);
    }
    if swift_binding {
        return Err("Local Swift bindings require --target appkit.".into());
    }
    let inline_small = options.minify
        || matches!(
            target,
            BuildTarget::Native
                | BuildTarget::C
                | BuildTarget::Zig
                | BuildTarget::Wasm
                | BuildTarget::Bin
                | BuildTarget::Auto
        );
    let optimized = optimize::optimize_program(program, inline_small);
    let program = &optimized;
    let mut artifacts = Vec::new();

    if target == BuildTarget::Desktop {
        return desktop::build(program, files, out_dir, options.minify);
    }
    if let Some(effect) = desktop::required_capability(program) {
        if target == BuildTarget::Auto {
            return desktop::build(program, files, out_dir, options.minify);
        }
        return Err(format!(
            "'{effect}' requires macOS. Build with --target desktop."
        ));
    }
    if target == BuildTarget::Html {
        let root = find_root_view(program)
            .ok_or_else(|| "HTML requires a view with no parameters.".to_string())?;
        let unsupported = program.items.iter().any(|item| match item {
            Item::Service(_) => true,
            Item::Route(r) => r.path != "/",
            Item::Fn(f) => f.extern_from.is_some() || f.uses.iter().any(|e| e.name != "ui"),
            Item::View(v) => v
                .uses
                .iter()
                .chain(v.methods.iter().flat_map(|m| m.uses.iter()))
                .any(|e| e.name != "ui"),
            _ => false,
        });
        if unsupported || !root.params.is_empty() {
            return Err("HTML supports a single local page with UI effects. Use web for services, storage, externs or additional routes.".into());
        }
        let mut bundle = web::emit_bundle(program, options.minify);
        bundle.html = bundle.html.replacen("<head>",r#"<head><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline' data:; script-src data:; img-src data:; font-src data:">"#,1);
        let dir = out_dir.join("html");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("index.html");
        fs::write(&path, web::standalone_document(bundle)).map_err(|e| e.to_string())?;
        return Ok(vec![BuildArtifact {
            target: "html".into(),
            path,
        }]);
    }
    if target == BuildTarget::Native {
        let path = native::compile(program, out_dir)?;
        return Ok(vec![BuildArtifact {
            target: "native".into(),
            path,
        }]);
    }
    if target == BuildTarget::C {
        let paths = c_backend::build_c(program, out_dir)?;
        return Ok(paths
            .into_iter()
            .map(|path| BuildArtifact {
                target: "c".into(),
                path,
            })
            .collect());
    }
    if target == BuildTarget::Zig {
        let paths = zig_backend::build_zig(program, out_dir)?;
        return Ok(paths
            .into_iter()
            .map(|path| BuildArtifact {
                target: "zig".into(),
                path,
            })
            .collect());
    }
    if target == BuildTarget::Bin {
        let path = direct_native::build_bin(program, out_dir)?;
        return Ok(vec![BuildArtifact {
            target: "bin".into(),
            path,
        }]);
    }
    if target == BuildTarget::Auto {
        let has_views = program.items.iter().any(|i| matches!(i, Item::View(_)));
        if !has_views && console::is_console(program) && direct_native::can_compile(program) {
            let path = direct_native::build_bin(program, out_dir)?;
            return Ok(vec![BuildArtifact {
                target: "auto:bin".into(),
                path,
            }]);
        }
        if c_backend::can_compile(program) {
            let paths = c_backend::build_c(program, out_dir)?;
            return Ok(paths
                .into_iter()
                .map(|path| BuildArtifact {
                    target: "auto:c".into(),
                    path,
                })
                .collect());
        }
        let fallback = if has_views {
            BuildTarget::All
        } else if console::is_console(program) {
            BuildTarget::Console
        } else {
            BuildTarget::Server
        };
        return build_program_inner(program, files, fallback, out_dir, options);
    }
    if target == BuildTarget::Wasm {
        let paths = wasm::build_wasm(program, out_dir)?;
        return Ok(paths
            .into_iter()
            .map(|path| BuildArtifact {
                target: "wasm".into(),
                path,
            })
            .collect());
    }
    if target == BuildTarget::Console
        || (target == BuildTarget::All && console::is_console(program))
    {
        let dir = out_dir.join("console");
        let mut source = console::emit(program, false)?;
        if options.minify {
            source = minify::minify_js(&source);
        }
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("main.mjs");
        fs::write(&path, source).map_err(|e| e.to_string())?;
        artifacts.push(BuildArtifact {
            target: "console".into(),
            path,
        });
        copy_extern_modules(program, files, &dir, "console", &mut artifacts)?;
        return Ok(artifacts);
    }
    if target == BuildTarget::Postgres {
        use crate::migrate::{build_migration_with_dialect, SqlDialect};
        let dir = out_dir.join("postgres");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let migration = build_migration_with_dialect(program, SqlDialect::Postgres);
        let mut sql = migration
            .sql
            .replace("-- Schema Fingerprint:", "-- Model schema fingerprint:");
        for table in migration.tables {
            sql.push_str(&format!(
                "\nALTER TABLE \"{table}\" ADD COLUMN IF NOT EXISTS \"_seq\" BIGINT GENERATED BY DEFAULT AS IDENTITY;\n"
            ));
        }
        sql.push_str(include_str!("postgres_queue.sql"));
        let mut server = backend::emit_postgres_server(program);
        if options.minify {
            server = minify::minify_js(&server);
        }
        let manifest = r#"{"private":true,"type":"module","dependencies":{"pg":"8.23.1"}}"#;
        for (name, contents) in [
            ("schema.sql", sql),
            ("server.mjs", server),
            ("package.json", manifest.to_string()),
        ] {
            let path = dir.join(name);
            fs::write(&path, contents).map_err(|e| e.to_string())?;
            artifacts.push(BuildArtifact {
                target: "postgres".to_string(),
                path,
            });
        }
        write_ssr_module(program, &dir, options.minify)?;
        copy_extern_modules(program, files, &dir, "postgres", &mut artifacts)?;
    }
    if target == BuildTarget::Mysql {
        use crate::migrate::{build_migration_with_dialect, SqlDialect};
        let dir = out_dir.join("mysql");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let migration = build_migration_with_dialect(program, SqlDialect::Mysql);
        let mut sql = migration
            .sql
            .replace("-- Schema Fingerprint:", "-- Model schema fingerprint:");
        sql.push_str(include_str!("mysql_queue.sql"));
        let mut server = backend::emit_mysql_server(program);
        if options.minify {
            server = minify::minify_js(&server);
        }
        let manifest = r#"{"private":true,"type":"module","dependencies":{"mysql2":"^3.11.5"}}"#;
        for (name, contents) in [
            ("schema.sql", sql),
            ("server.mjs", server),
            ("package.json", manifest.to_string()),
        ] {
            let path = dir.join(name);
            fs::write(&path, contents).map_err(|e| e.to_string())?;
            artifacts.push(BuildArtifact {
                target: "mysql".to_string(),
                path,
            });
        }
        write_ssr_module(program, &dir, options.minify)?;
        copy_extern_modules(program, files, &dir, "mysql", &mut artifacts)?;
    }
    if target == BuildTarget::Mongo {
        use crate::migrate::{build_migration_with_dialect, SqlDialect};
        let dir = out_dir.join("mongo");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let migration = build_migration_with_dialect(program, SqlDialect::Mongo);
        let mut server = backend::emit_mongo_server(program);
        if options.minify {
            server = minify::minify_js(&server);
        }
        let manifest = r#"{"private":true,"type":"module","dependencies":{"mongodb":"^6.12.0"}}"#;
        for (name, contents) in [
            ("schema.mongosh.js", migration.sql),
            ("server.mjs", server),
            ("package.json", manifest.to_string()),
        ] {
            let path = dir.join(name);
            fs::write(&path, contents).map_err(|e| e.to_string())?;
            artifacts.push(BuildArtifact {
                target: "mongo".to_string(),
                path,
            });
        }
        write_ssr_module(program, &dir, options.minify)?;
        copy_extern_modules(program, files, &dir, "mongo", &mut artifacts)?;
    }
    if matches!(target, BuildTarget::All | BuildTarget::Server) {
        let server_dir = out_dir.join("server");
        fs::create_dir_all(&server_dir).map_err(|e| e.to_string())?;
        let server_path = server_dir.join("server.mjs");
        let (code, map) = backend::emit_server_mapped(program, options.minify, files, &server_dir);
        write_if_changed(&server_path, &code)?;
        write_source_map(&server_dir.join("server.mjs.map"), map)?;
        write_ssr_module(program, &server_dir, options.minify)?;
        artifacts.push(BuildArtifact {
            target: "server".to_string(),
            path: server_path,
        });
        copy_extern_modules(program, files, &server_dir, "server", &mut artifacts)?;
    }

    if matches!(target, BuildTarget::All | BuildTarget::Web) {
        let web_dir = out_dir.join("web");
        fs::create_dir_all(&web_dir).map_err(|e| e.to_string())?;
        let (bundle, map) = web::emit_bundle_mapped(program, options.minify, files, &web_dir);
        let html_path = web_dir.join("index.html");
        let js_path = web_dir.join("app.js");
        let css_path = web_dir.join("styles.css");
        write_if_changed(&html_path, &bundle.html)?;
        write_if_changed(&js_path, &bundle.js)?;
        write_source_map(&web_dir.join("app.js.map"), map)?;
        write_if_changed(&css_path, &bundle.css)?;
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
        let runtime_path = mobile_dir.join("smoke-runtime.js");
        let mut runtime = mobile::emit_mobile_runtime();
        if options.minify {
            runtime = minify::minify_js(&runtime);
        }
        fs::write(&runtime_path, runtime).map_err(|e| e.to_string())?;
        let pkg_path = mobile_dir.join("package.json");
        fs::write(&pkg_path, mobile::emit_mobile_package_json(program))
            .map_err(|e| e.to_string())?;
        let tsconfig_path = mobile_dir.join("tsconfig.json");
        fs::write(
            &tsconfig_path,
            "{\n  \"extends\": \"expo/tsconfig.base\"\n}\n",
        )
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
            path: runtime_path,
        });
        artifacts.push(BuildArtifact {
            target: "mobile".to_string(),
            path: pkg_path,
        });
        artifacts.push(BuildArtifact {
            target: "mobile".to_string(),
            path: expo_cfg_path,
        });
        artifacts.push(BuildArtifact {
            target: "mobile".to_string(),
            path: tsconfig_path,
        });
        copy_extern_modules(program, files, &mobile_dir, "mobile", &mut artifacts)?;
    }

    if matches!(target, BuildTarget::Edge) {
        if program.items.iter().any(|item| match item {
            Item::Fn(f) => f.uses.iter().any(|e| e.name == "server.tasks"),
            Item::Service(s) => s
                .methods
                .iter()
                .any(|m| m.uses.iter().any(|e| e.name == "server.tasks")),
            _ => false,
        }) {
            return Err(
                "parallel operations require a console or server runtime with server.tasks".into(),
            );
        }
        // Workers have no scrypt, so these would only fail on the first request.
        for call in ["auth.hash_password", "auth.verify_password"] {
            if let Some(function) = js_expr::server_fn_using(program, call) {
                return Err(format!(
                    "'{call}' in '{function}' does not run on edge workers. Build with --target server or --target c, or let another service store the passwords."
                ));
            }
        }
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
        if crate::checker::extern_is_package_spec(&ext.path) {
            continue;
        }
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
            "server" | "console" | "postgres" => !client_only,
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
