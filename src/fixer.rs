//! Deterministic auto-fixer (`aether fix <file.ae> [--json]`).
//! Applies non-overlapping `suggested_fixes` emitted by the compiler in reverse byte order,
//! supporting both single-file buffers and multi-file projects with `import "./..."`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::diagnostic::{Severity, SuggestedFix};
use crate::{analyze, analyze_file};

#[derive(Debug, Clone)]
pub struct AppliedFix {
    pub title: String,
    pub replacement: String,
}

#[derive(Debug, Clone)]
pub struct AppliedProjectFix {
    pub file: String,
    pub title: String,
    pub replacement: String,
}

#[derive(Debug, Clone)]
pub struct FixReport {
    pub source: String,
    pub applied: Vec<AppliedFix>,
    pub remaining_errors: usize,
}

#[derive(Debug, Clone)]
pub struct ProjectFixReport {
    pub files_modified: Vec<String>,
    pub applied: Vec<AppliedProjectFix>,
    pub remaining_errors: usize,
}

fn apply_non_overlapping(source: &mut String, mut fixes: Vec<SuggestedFix>) -> Vec<AppliedFix> {
    fixes.sort_by(|a, b| {
        b.span
            .start
            .cmp(&a.span.start)
            .then_with(|| b.span.end.cmp(&a.span.end))
            .then_with(|| b.replacement.len().cmp(&a.replacement.len()))
    });

    let mut selected: Vec<SuggestedFix> = Vec::new();
    for fix in fixes {
        if fix.span.start > source.len()
            || fix.span.end > source.len()
            || fix.span.start > fix.span.end
        {
            continue;
        }
        let overlaps = selected.iter().any(|existing| {
            !(fix.span.end <= existing.span.start || fix.span.start >= existing.span.end)
                || (fix.span.start == existing.span.start && fix.span.end == existing.span.end)
        });
        if !overlaps {
            selected.push(fix);
        }
    }

    let mut applied = Vec::new();
    for fix in selected {
        let current = &source[fix.span.start..fix.span.end];
        if current != fix.replacement {
            source.replace_range(fix.span.start..fix.span.end, &fix.replacement);
            applied.push(AppliedFix {
                title: fix.title,
                replacement: fix.replacement,
            });
        }
    }
    applied
}

pub fn apply_fixes(file_name: &str, initial_source: &str) -> FixReport {
    let mut source = initial_source.to_string();
    let mut applied = Vec::new();

    // Run up to 4 passes so cascading fixes converge cleanly
    for _ in 0..4 {
        let res = analyze(file_name, source.clone());
        let fixes: Vec<SuggestedFix> = res
            .diagnostics
            .iter()
            .filter_map(|d| d.suggested_fixes.first().cloned())
            .collect();

        if fixes.is_empty() {
            return FixReport {
                source,
                applied,
                remaining_errors: res
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .count(),
            };
        }

        let pass_applied = apply_non_overlapping(&mut source, fixes);
        if pass_applied.is_empty() {
            break;
        }
        applied.extend(pass_applied);
    }

    let final_res = analyze(file_name, source.clone());
    let remaining_errors = final_res
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();

    FixReport {
        source,
        applied,
        remaining_errors,
    }
}

pub fn apply_fixes_file(entry_path: impl AsRef<Path>) -> Result<ProjectFixReport, String> {
    let entry = entry_path.as_ref();
    let mut applied = Vec::new();
    let mut modified: BTreeSet<String> = BTreeSet::new();

    for _ in 0..4 {
        let res = analyze_file(entry)?;
        let mut by_file: BTreeMap<String, (String, Vec<SuggestedFix>)> = BTreeMap::new();
        for d in &res.diagnostics {
            if let Some(fix) = d.suggested_fixes.first() {
                let (entry_ref, local_span) = res.files.resolve_entry(fix.span);
                let disk_path = entry_ref
                    .abs_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| entry_ref.file.name.clone());
                let entry_buf = by_file
                    .entry(disk_path)
                    .or_insert_with(|| (entry_ref.file.source.clone(), Vec::new()));
                entry_buf.1.push(SuggestedFix {
                    title: fix.title.clone(),
                    span: local_span,
                    replacement: fix.replacement.clone(),
                });
            }
        }

        if by_file.is_empty() {
            let remaining_errors = res
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .count();
            return Ok(ProjectFixReport {
                files_modified: modified.into_iter().collect(),
                applied,
                remaining_errors,
            });
        }

        let mut changed = false;
        for (file_path, (mut src, fixes)) in by_file {
            let pass_applied = apply_non_overlapping(&mut src, fixes);
            if !pass_applied.is_empty() {
                fs::write(&file_path, &src)
                    .map_err(|e| format!("Failed writing '{}': {}", file_path, e))?;
                modified.insert(file_path.clone());
                for f in pass_applied {
                    applied.push(AppliedProjectFix {
                        file: file_path.clone(),
                        title: f.title,
                        replacement: f.replacement,
                    });
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let final_res = analyze_file(entry)?;
    let remaining_errors = final_res
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();

    Ok(ProjectFixReport {
        files_modified: modified.into_iter().collect(),
        applied,
        remaining_errors,
    })
}
