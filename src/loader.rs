//! Multi-file `.ae` module loader (`import "./path.ae"`).
//!
//! Resolves relative imports recursively, deduplicates diamond imports,
//! detects circular imports (`E0040`) and missing files (`E0041`), and assigns
//! non-overlapping virtual byte offsets (`FileMap`) so every diagnostic maps
//! back to its exact file, line, column, and local span.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Item, ModuleImport, ModuleInfo, PackageOrigin, Program};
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
        root_dir: None,
    };
    loader.load_entry(entry_path)?;
    Ok((
        Program {
            items: loader.items,
            modules: loader.modules,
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
    /// Directory of the entry file: the project root used to place `extern` modules in build output.
    root_dir: Option<PathBuf>,
}

impl<'a> Loader<'a> {
    fn read_file_source(&self, canonical: &Path, raw: &Path) -> Result<String, String> {
        if let Some(s) = self.overlay.get(canonical).or_else(|| self.overlay.get(raw)) {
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

        let parent_dir = canonical
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));

        let mut own_items = Vec::new();
        for item in prog.items {
            match item {
                Item::Import(imp) => {
                    let is_relative = imp.path.starts_with("./")
                        || imp.path.starts_with("../")
                        || imp.path.starts_with('/');

                    let (target_path, child_pkg_origin) = if is_relative {
                        let rel = if imp.path.ends_with(".ae") {
                            imp.path.clone()
                        } else {
                            format!("{}.ae", imp.path)
                        };
                        (parent_dir.join(&rel), pkg_origin.clone())
                    } else {
                        match package::resolve_package_import(&imp.path, &parent_dir) {
                            Ok(resolved) => (resolved.file_path, Some(resolved.origin)),
                            Err(msg) => {
                                let pkg_head = imp.path.split('/').next().unwrap_or(&imp.path);
                                self.diagnostics.push(
                                    Diagnostic::error("E0046", "package", msg, imp.path_span)
                                        .with_hint(format!(
                                            "Add '{}' via `aether add {} --path <dir>` or `aether add {} --git <url>` (or use `./{}` for a local file).",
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
        if !crate::checker::extern_path_is_safe(&ext.path) {
            return;
        }
        let target = parent_dir.join(&ext.path);
        if !target.is_file() {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0041",
                    "module",
                    format!("Cannot resolve extern module '{}': file not found", ext.path),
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
