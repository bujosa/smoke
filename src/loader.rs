//! Multi-file `.ae` module loader (`import "./path.ae"`).
//!
//! Resolves relative imports recursively, deduplicates diamond imports,
//! detects circular imports (`E0040`) and missing files (`E0041`), and assigns
//! non-overlapping virtual byte offsets (`FileMap`) so every diagnostic maps
//! back to its exact file, line, column, and local span.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Item, Program};
use crate::diagnostic::Diagnostic;
use crate::parser;
use crate::span::{FileEntry, FileMap, SourceFile};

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
    };
    loader.load_entry(entry_path)?;
    Ok((
        Program {
            items: loader.items,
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
        self.process_file(canonical, display, source);
        Ok(())
    }

    fn process_file(&mut self, canonical: PathBuf, display: String, source: String) {
        if self.visited.contains(&canonical) {
            return;
        }
        self.visiting.insert(canonical.clone());

        let base_offset = self.next_offset;
        self.next_offset += source.len() + 2;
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
                    let rel = if imp.path.ends_with(".ae") {
                        imp.path.clone()
                    } else {
                        format!("{}.ae", imp.path)
                    };
                    let target_path = parent_dir.join(&rel);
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
                                rel, display
                            )),
                        );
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
                        continue;
                    }
                    if self.visited.contains(&target_canon) {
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
                            self.process_file(target_canon, child_display, child_src);
                        }
                        Err(e) => {
                            self.diagnostics.push(Diagnostic::error(
                                "E0041",
                                "module",
                                format!("Failed reading import '{}': {}", imp.path, e),
                                imp.path_span,
                            ));
                        }
                    }
                }
                other => own_items.push(other),
            }
        }

        self.items.extend(own_items);
        self.visiting.remove(&canonical);
        self.visited.insert(canonical);
    }
}
