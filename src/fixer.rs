//! Deterministic auto-fixer (`aether fix <file.ae> [--json]`).
//! Applies non-overlapping `suggested_fixes` emitted by the compiler in reverse byte order.

use crate::analyze;
use crate::diagnostic::SuggestedFix;

#[derive(Debug, Clone)]
pub struct AppliedFix {
    pub title: String,
    pub replacement: String,
}

#[derive(Debug, Clone)]
pub struct FixReport {
    pub source: String,
    pub applied: Vec<AppliedFix>,
    pub remaining_errors: usize,
}

pub fn apply_fixes(file_name: &str, initial_source: &str) -> FixReport {
    let mut source = initial_source.to_string();
    let mut applied = Vec::new();

    // Run up to 4 passes so cascading fixes converge cleanly
    for _ in 0..4 {
        let res = analyze(file_name, source.clone());
        let mut fixes: Vec<SuggestedFix> = res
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
                    .filter(|d| d.severity == crate::diagnostic::Severity::Error)
                    .count(),
            };
        }

        // Deduplicate by identical span (keep the longest/most complete replacement, e.g., merged uses [...])
        fixes.sort_by(|a, b| {
            b.span
                .start
                .cmp(&a.span.start)
                .then_with(|| b.span.end.cmp(&a.span.end))
                .then_with(|| b.replacement.len().cmp(&a.replacement.len()))
        });

        let mut selected: Vec<SuggestedFix> = Vec::new();
        for fix in fixes {
            if fix.span.start > source.len() || fix.span.end > source.len() || fix.span.start > fix.span.end {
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

        if selected.is_empty() {
            break;
        }

        // Already sorted descending by start offset, so splicing preserves earlier offsets
        let mut changed = false;
        for fix in selected {
            let current = &source[fix.span.start..fix.span.end];
            if current != fix.replacement {
                source.replace_range(fix.span.start..fix.span.end, &fix.replacement);
                applied.push(AppliedFix {
                    title: fix.title,
                    replacement: fix.replacement,
                });
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let final_res = analyze(file_name, source.clone());
    let remaining_errors = final_res
        .diagnostics
        .iter()
        .filter(|d| d.severity == crate::diagnostic::Severity::Error)
        .count();

    FixReport {
        source,
        applied,
        remaining_errors,
    }
}
