//! What Smoke answers to code written as in another language, or with the slips of a
//! first day. `tests/fixtures/first_mistakes.txt` holds each program, the errors it
//! gives and the program `smoke fix` leaves. Some programs only look like a mistake:
//! they are right, and must stay without errors.
//!
//! After a deliberate change in a message, write the file again and read the diff:
//!
//!     UPDATE_MISTAKES=1 cargo test --test first_mistakes_tests

use aether::analyze;
use aether::diagnostic::{Diagnostic, Severity};
use aether::fixer::apply_fixes;

const FILE: &str = "tests/fixtures/first_mistakes.txt";
const CASE: &str = "######## ";
const ANSWER: &str = ">>>>>>>> says\n";
const RIGHT: &str = "it is right\n";
const FIXED: &str = ">>>>>>>> smoke fix\n";

fn errors(source: &str) -> Vec<Diagnostic> {
    let mut found = analyze("mistake.smoke", source).diagnostics;
    found.retain(|d| d.severity == Severity::Error);
    found
}

/// The recorded answer of one program: its errors, and the code after `smoke fix`.
fn answer(source: &str) -> String {
    let mut text = String::from(ANSWER);
    let found = errors(source);
    if found.is_empty() {
        return text + RIGHT;
    }
    for error in found {
        let line = source[..error.span.start.min(source.len())]
            .matches('\n')
            .count()
            + 1;
        text += &format!("{line}: {} {}\n", error.code, error.message);
        if let Some(hint) = &error.hint {
            text += &format!("   {hint}\n");
        }
    }
    let fixed = apply_fixes("mistake.smoke", source);
    if !fixed.applied.is_empty() {
        text += FIXED;
        text += &fixed.source;
        if fixed.remaining_errors > 0 {
            text += "(another error is left)\n";
        }
    }
    text
}

#[test]
fn every_first_mistake_says_what_to_write() {
    let recorded = std::fs::read_to_string(FILE).unwrap();
    let mut now = String::new();
    let mut wrong = Vec::new();
    let mut count = 0;
    for case in recorded.split(CASE).skip(1) {
        let (name, rest) = case.split_once('\n').unwrap();
        let source = rest.split(ANSWER).next().unwrap();
        let block = format!("{CASE}{name}\n{source}{}", answer(source).trim_end());
        count += 1;
        for error in errors(source) {
            // A hint is what a person reads next, so an error without one is a dead end.
            if error.hint.is_none() {
                wrong.push(format!("{name}: no hint for \"{}\"", error.message));
            }
        }
        if block != format!("{CASE}{}", case.trim_end()) {
            wrong.push(format!("{name}: the answer changed"));
        }
        now += &block;
        now += "\n\n";
    }
    if std::env::var_os("UPDATE_MISTAKES").is_some() {
        std::fs::write(FILE, format!("{}\n", now.trim_end())).unwrap();
        return;
    }
    assert!(count > 240, "only {count} programs were read from {FILE}");
    assert!(
        wrong.is_empty(),
        "{} of {count}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
