//! A macOS app is one local view with an explicit set of native permissions.
use super::{copy_extern_modules, find_root_view, web, write_if_changed, BuildArtifact};
use crate::ast::{EffectRef, ExternSource, Item, Program};
use crate::span::FileMap;
use std::collections::BTreeSet;
use std::path::Path;

fn native(effect: &str) -> bool {
    matches!(
        effect,
        "desktop.menubar" | "clipboard.read" | "clipboard.write"
    )
}

pub(super) fn effects(item: &Item) -> impl Iterator<Item = &EffectRef> {
    let (declared, methods) = match item {
        Item::View(v) => (v.uses.as_slice(), v.methods.as_slice()),
        Item::Fn(f) => (f.uses.as_slice(), &[][..]),
        _ => (&[][..], &[][..]),
    };
    declared.iter().chain(methods.iter().flat_map(|m| &m.uses))
}

pub(super) fn required_capability(program: &Program) -> Option<&str> {
    program
        .items
        .iter()
        .flat_map(effects)
        .map(|e| e.name.as_str())
        .find(|e| native(e))
}

// Only project files with stable, URL-safe names become script resources.
// Shell commands and the native resource table use exactly the same paths.
fn module_path(ext: &ExternSource, files: Option<&FileMap>) -> Result<String, String> {
    let relative = &ext.out_rel;
    if !ext.path.starts_with("./")
        || !relative.ends_with(".mjs") && !relative.ends_with(".js")
        || relative.split('/').any(|s| {
            s.is_empty()
                || s.starts_with('.')
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err(format!(
            "Desktop requires a local .js or .mjs module with simple file names. Check '{}'.",
            ext.path
        ));
    }
    let root = files
        .and_then(|f| f.entries.first())
        .and_then(|f| f.abs_path.as_ref())
        .and_then(|f| f.parent());
    if let (Some(root), Some(path)) = (root, &ext.abs_path) {
        if !path.starts_with(root) {
            return Err(format!(
                "Desktop module '{}' must stay inside the entry directory.",
                ext.path
            ));
        }
    }
    Ok(format!("extern/{relative}"))
}

pub(super) fn build(
    program: &Program,
    files: Option<&FileMap>,
    out: &Path,
    minify: bool,
) -> Result<Vec<BuildArtifact>, String> {
    let root = find_root_view(program)
        .filter(|v| v.params.is_empty())
        .ok_or_else(|| "Desktop requires a view with no parameters.".to_string())?;
    let declares = |name: &str| root.uses.iter().any(|e| e.name == name);
    let mut modules = BTreeSet::new();
    for item in &program.items {
        match item {
            Item::Service(_) => return Err(
                "Desktop cannot run backend services. Use --target web with a separate backend."
                    .into(),
            ),
            Item::Route(route) if route.path != "/" => {
                return Err("Desktop supports one local page at '/'.".into())
            }
            Item::Fn(f) => {
                if let Some(ext) = &f.extern_from {
                    if !f.uses.iter().any(|e| e.name.starts_with("client.")) {
                        return Err(format!(
                            "Desktop extern '{}' must declare a client.* capability.",
                            f.name
                        ));
                    }
                    modules.insert(module_path(ext, files)?);
                }
            }
            _ => {}
        }
        for effect in effects(item) {
            let name = effect.name.as_str();
            if native(name) {
                if !declares(name) {
                    return Err(format!(
                        "Declare '{name}' on the root view '{}' to enable it in the macOS app.",
                        root.name
                    ));
                }
            } else if !matches!(name, "ui" | "storage.local" | "time")
                && !name.starts_with("client.")
            {
                return Err(format!(
                    "Desktop cannot use '{name}'. Use a local UI or choose another target."
                ));
            }
        }
    }
    let mut bundle = web::emit_bundle(program, minify);
    bundle.html = bundle.html.replacen("<head>",r#"<head><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline' onza:; script-src onza:; img-src data:; font-src data:; base-uri 'none'; form-action 'none'">"#,1);
    let name: String = root
        .name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let name = if name.is_empty() { "Smoke" } else { &name };
    let mut flags = Vec::new();
    let mut plist = String::new();
    if declares("desktop.menubar") {
        flags.push("-D SMOKE_MENUBAR");
        plist.push_str("<key>LSUIElement</key><true/>\n");
    }
    if declares("clipboard.read") {
        flags.push("-D SMOKE_CLIPBOARD_READ");
        plist.push_str("<key>NSPasteboardUsageDescription</key><string>This app reads clipboard text when requested.</string>\n");
    }
    if declares("clipboard.write") {
        flags.push("-D SMOKE_CLIPBOARD_WRITE");
    }
    let mut entries = String::new();
    let mut copies = String::new();
    for path in modules {
        entries.push_str(&format!("        \"/{path}\": \"text/javascript\",\n"));
        let parent = path.rsplit_once('/').unwrap().0;
        copies.push_str(&format!("mkdir -p \"$contents/Resources/{parent}\"\ncp '{path}' \"$contents/Resources/{path}\"\n"));
    }
    let mut source =
        include_str!("desktop.swift").replace("        // __MODULES__", entries.trim_end());
    if declares("clipboard.read") || declares("clipboard.write") {
        source.push_str(include_str!("desktop_clipboard.swift"));
    }
    let script = include_str!("desktop.sh")
        .replace("__APP__", name)
        .replace("__FLAGS__", &flags.join(" "))
        .replace("__PLIST__", plist.trim_end())
        .replace("__MODULES__", copies.trim_end());
    let dir = out.join("desktop");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut artifacts = Vec::new();
    for (file, contents) in [
        ("index.html", bundle.html),
        ("styles.css", bundle.css),
        ("app.js", bundle.js),
        ("Host.swift", source),
        ("main.swift", include_str!("desktop_main.swift").to_owned()),
        ("build.sh", script),
    ] {
        let path = dir.join(file);
        write_if_changed(&path, &contents)?;
        artifacts.push(BuildArtifact {
            target: "desktop".into(),
            path,
        });
    }
    copy_extern_modules(program, files, &dir, "desktop", &mut artifacts)?;
    Ok(artifacts)
}
