//! Multi-file `.ae` module loader (`import "./path.ae"`).
//!
//! Resolves relative imports recursively, deduplicates diamond imports,
//! detects circular imports (`E0040`) and missing files (`E0041`), and assigns
//! non-overlapping virtual byte offsets (`FileMap`) so every diagnostic maps
//! back to its exact file, line, column, and local span.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{ImportDecl, Item, ModuleImport, ModuleInfo, PackageOrigin, Program, Stylesheet};
use crate::diagnostic::Diagnostic;
use crate::package;
use crate::parser;
use crate::span::{FileEntry, FileMap, SourceFile, Span};

pub fn load_project(entry_path: &Path) -> Result<(Program, FileMap, Vec<Diagnostic>), String> {
    load_project_with_overlay(entry_path, &HashMap::new())
}

pub fn load_project_with_overlay(
    entry_path: &Path,
    overlay: &HashMap<PathBuf, String>,
) -> Result<(Program, FileMap, Vec<Diagnostic>), String> {
    let mut loader = Loader {
        entries: Vec::new(),
        items: Vec::new(),
        diagnostics: Vec::new(),
        visited: HashSet::new(),
        visiting: HashSet::new(),
        overlay,
        next_offset: 0,
        modules: Vec::new(),
        module_index: HashMap::new(),
        stylesheets: Vec::new(),
        themes: Vec::new(),
        apps: Vec::new(),
        unparsed: false,
        seen_styles: HashSet::new(),
        root_dir: None,
    };
    loader.load_entry(entry_path)?;
    Ok((
        Program {
            items: loader.items,
            modules: loader.modules,
            stylesheets: loader.stylesheets,
            themes: loader.themes,
            apps: loader.apps,
            unparsed: loader.unparsed,
            ..Program::default()
        },
        FileMap {
            entries: loader.entries,
        },
        loader.diagnostics,
    ))
}

struct Loader<'a> {
    entries: Vec<FileEntry>,
    items: Vec<Item>,
    diagnostics: Vec<Diagnostic>,
    visited: HashSet<PathBuf>,
    visiting: HashSet<PathBuf>,
    overlay: &'a HashMap<PathBuf, String>,
    next_offset: usize,
    modules: Vec<ModuleInfo>,
    module_index: HashMap<PathBuf, usize>,
    stylesheets: Vec<Stylesheet>,
    themes: Vec<crate::theme::Theme>,
    apps: Vec<crate::ast::AppDecl>,
    unparsed: bool,
    seen_styles: HashSet<PathBuf>,
    /// Directory of the entry file: the project root used to place `extern` modules in build output.
    root_dir: Option<PathBuf>,
}

impl<'a> Loader<'a> {
    fn read_file_source(&self, canonical: &Path, raw: &Path) -> Result<String, String> {
        if let Some(s) = self
            .overlay
            .get(canonical)
            .or_else(|| self.overlay.get(raw))
        {
            return Ok(s.clone());
        }
        fs::read_to_string(canonical)
            .map_err(|e| format!("Could not read '{}': {}", raw.display(), e))
    }

    fn load_entry(&mut self, path: &Path) -> Result<(), String> {
        let display = path.display().to_string();
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let source = self.read_file_source(&canonical, path)?;
        self.root_dir = canonical.parent().map(|p| p.to_path_buf());
        self.process_file(canonical, display, source, None);
        Ok(())
    }

    fn load_stylesheet(&mut self, imp: &ImportDecl, parent: &Path, from_package: bool) {
        let relative = imp.path.starts_with("./") || imp.path.starts_with("../");
        if !relative
            || imp.path.contains('\\')
            || imp.alias.is_some()
            || imp.names.is_some()
            || from_package
        {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0047",
                    "module",
                    "Expected a local CSS import in an application module",
                    imp.path_span,
                )
                .with_hint(r#"Use import "./styles.css" without names or aliases in your app."#),
            );
            return;
        }
        let raw = parent.join(&imp.path);
        // If a stylesheet was just deleted, normalize its parent as well.
        // An import like "../theme.css" from a child module remains watchable.
        let canonical = fs::canonicalize(&raw).ok();
        let path = canonical
            .clone()
            .or_else(|| Some(fs::canonicalize(raw.parent()?).ok()?.join(raw.file_name()?)))
            .unwrap_or_else(|| raw.clone());
        let root = self
            .root_dir
            .as_deref()
            .expect("set before processing imports");
        if !path.starts_with(root)
            || path.extension().and_then(|e| e.to_str()) != Some("css")
            || path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
        {
            self.diagnostics.push(
                Diagnostic::error("E0047", "module", "CSS imports must stay inside the application directory and point to a .css file", imp.path_span)
                    .with_hint(format!("Place the stylesheet under '{}'.", root.display())),
            );
            return;
        }
        if !self.seen_styles.insert(path.clone()) {
            return;
        }
        let source = if let Some(text) = self.overlay.get(&path).or_else(|| self.overlay.get(&raw))
        {
            Ok(text.clone())
        } else if canonical.is_some() && path.is_file() {
            fs::read_to_string(&path).map_err(|e| e.to_string())
        } else {
            Err("file not found or not a regular file".to_string())
        };
        // Keep the path on an unsuccessful rebuild so dev can recover on save.
        self.stylesheets.push(Stylesheet {
            path,
            source: source.unwrap_or_else(|reason| {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0041",
                        "module",
                        format!("Cannot read stylesheet '{}': {reason}", imp.path),
                        imp.path_span,
                    )
                    .with_hint(
                        "Check the path relative to this module and save the file as UTF-8.",
                    ),
                );
                String::new()
            }),
        });
    }

    fn process_file(
        &mut self,
        canonical: PathBuf,
        display: String,
        source: String,
        pkg_origin: Option<PackageOrigin>,
    ) {
        if self.visited.contains(&canonical) {
            return;
        }
        self.visiting.insert(canonical.clone());

        let base_offset = self.next_offset;
        self.next_offset += source.len() + 2;
        let module_idx = self.modules.len();
        self.modules.push(ModuleInfo {
            name: display.clone(),
            span: Span::new(base_offset, base_offset + source.len() + 1),
            imports: Vec::new(),
            package: pkg_origin.clone(),
        });
        self.module_index.insert(canonical.clone(), module_idx);
        self.entries.push(FileEntry {
            base_offset,
            abs_path: Some(canonical.clone()),
            file: SourceFile::new(display.clone(), source.clone()),
        });

        let (prog, diags) = parser::parse_with_offset(&source, base_offset);
        self.diagnostics.extend(diags);
        self.themes.extend(prog.themes);
        self.apps.extend(prog.apps);
        self.unparsed |= prog.unparsed;

        let parent_dir = canonical
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));

        let mut own_items = Vec::new();
        for item in prog.items {
            match item {
                // Only the file being run has a starting point.
                Item::Fn(function) if module_idx != 0 && function.is_script() => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0048",
                            "module",
                            format!("'{display}' is imported, so its statements outside functions never run"),
                            function.name_span,
                        )
                        .with_hint("Move these statements into a function and call it from the file you run."),
                    );
                }
                Item::Import(imp) if imp.path.ends_with(".css") => {
                    self.load_stylesheet(&imp, &parent_dir, pkg_origin.is_some());
                }
                Item::Import(imp) => {
                    let is_relative = imp.path.starts_with("./")
                        || imp.path.starts_with("../")
                        || imp.path.starts_with('/');

                    let (target_path, child_pkg_origin) = if is_relative {
                        let names = package::module_candidates(&imp.path, &canonical);
                        let target = names
                            .iter()
                            .map(|name| parent_dir.join(name))
                            .find(|p| p.is_file() || self.overlay.contains_key(p))
                            .unwrap_or_else(|| parent_dir.join(&names[0]));
                        (target, pkg_origin.clone())
                    } else {
                        match package::resolve_package_import(&imp.path, &parent_dir) {
                            Ok(resolved) => (resolved.file_path, Some(resolved.origin)),
                            Err(msg) => {
                                let pkg_head = imp.path.split('/').next().unwrap_or(&imp.path);
                                let cli = crate::brand::Brand::from_source(&canonical)
                                    .unwrap_or(crate::brand::Brand::Orkalio)
                                    .binary();
                                self.diagnostics.push(
                                    Diagnostic::error("E0046", "package", msg, imp.path_span)
                                        .with_hint(format!(
                                            "Add '{}' via `{cli} add {} --path <dir>` or `{cli} add {} --git <url>` (or use `./{}` for a local file or folder).",
                                            pkg_head, pkg_head, pkg_head, imp.path
                                        )),
                                );
                                self.modules[module_idx].imports.push(ModuleImport {
                                    decl: imp,
                                    target: None,
                                });
                                continue;
                            }
                        }
                    };

                    let target_canon =
                        fs::canonicalize(&target_path).unwrap_or_else(|_| target_path.clone());
                    let exists = target_path.exists()
                        || self.overlay.contains_key(&target_canon)
                        || self.overlay.contains_key(&target_path);
                    if !exists {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0041",
                                "module",
                                format!("Cannot resolve import '{}': file not found", imp.path),
                                imp.path_span,
                            )
                            .with_hint(format!(
                                "Check that '{}' exists relative to '{}'.",
                                imp.path, display
                            )),
                        );
                        self.modules[module_idx].imports.push(ModuleImport {
                            decl: imp,
                            target: None,
                        });
                        continue;
                    }
                    if self.visiting.contains(&target_canon) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0040",
                                "module",
                                format!("Circular import detected involving '{}'", imp.path),
                                imp.path_span,
                            )
                            .with_hint(
                                "Extract shared models or enums into a separate file to break the cycle.",
                            ),
                        );
                        self.modules[module_idx].imports.push(ModuleImport {
                            decl: imp,
                            target: None,
                        });
                        continue;
                    }
                    if self.visited.contains(&target_canon) {
                        let target = self.module_index.get(&target_canon).copied();
                        self.modules[module_idx]
                            .imports
                            .push(ModuleImport { decl: imp, target });
                        continue;
                    }
                    match self.read_file_source(&target_canon, &target_path) {
                        Ok(child_src) => {
                            let child_display = std::env::current_dir()
                                .ok()
                                .and_then(|cwd| fs::canonicalize(cwd).ok())
                                .and_then(|cwd| {
                                    target_canon
                                        .strip_prefix(&cwd)
                                        .ok()
                                        .map(|p| p.display().to_string())
                                })
                                .unwrap_or_else(|| target_canon.display().to_string());
                            self.process_file(
                                target_canon.clone(),
                                child_display,
                                child_src,
                                child_pkg_origin,
                            );
                            let target = self.module_index.get(&target_canon).copied();
                            self.modules[module_idx]
                                .imports
                                .push(ModuleImport { decl: imp, target });
                        }
                        Err(e) => {
                            self.diagnostics.push(Diagnostic::error(
                                "E0041",
                                "module",
                                format!("Failed reading import '{}': {}", imp.path, e),
                                imp.path_span,
                            ));
                            self.modules[module_idx].imports.push(ModuleImport {
                                decl: imp,
                                target: None,
                            });
                        }
                    }
                }
                Item::Fn(mut f) => {
                    if let Some(ext) = f.extern_from.as_mut() {
                        self.resolve_extern(ext, &parent_dir, &display);
                    }
                    own_items.push(Item::Fn(f));
                }
                Item::Test(_) if pkg_origin.is_some() => {
                    // Do not execute dependency packages' internal unit tests when running the consumer's `aether test`
                }
                other => own_items.push(other),
            }
        }

        self.items.extend(own_items);
        self.visiting.remove(&canonical);
        self.visited.insert(canonical);
    }

    /// Resolves `extern fn ... from "./mod.mjs"` to an absolute module path and a stable
    /// project-relative output path. Path-shape validation (`E0043`) lives in the checker so it
    /// also applies to in-memory sources; here we only report missing files (`E0041`).
    fn resolve_extern(
        &mut self,
        ext: &mut crate::ast::ExternSource,
        parent_dir: &Path,
        display: &str,
    ) {
        if !crate::checker::extern_path_is_safe(&ext.path)
            || crate::checker::extern_is_package_spec(&ext.path)
        {
            return;
        }
        let target = parent_dir.join(&ext.path);
        if !target.is_file() {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0041",
                    "module",
                    format!(
                        "Cannot resolve extern module '{}': file not found",
                        ext.path
                    ),
                    ext.path_span,
                )
                .with_hint(format!(
                    "Check that '{}' exists relative to '{}'.",
                    ext.path, display
                )),
            );
            return;
        }
        let canon = fs::canonicalize(&target).unwrap_or(target);
        let rel = self
            .root_dir
            .as_ref()
            .and_then(|root| canon.strip_prefix(root).ok())
            .map(|p| {
                p.components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/")
            });
        ext.out_rel = match rel {
            Some(r) if !r.is_empty() => r,
            // Module lives outside the entry directory (imported from a sibling tree): flatten it.
            _ => format!(
                "_shared/{}",
                canon
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "module.mjs".to_string())
            ),
        };
        ext.abs_path = Some(canon);
    }
}
