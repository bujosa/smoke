//! Where a target stopped and why. A backend gives up with one general text; the person
//! who reads it needs the line.

use std::cell::RefCell;

use crate::ast::Item;
use crate::span::{FileMap, Span};

#[derive(Debug, Clone)]
pub struct Refused {
    pub span: Span,
    /// Empty when the target just does not know this part of the language.
    pub why: String,
}

thread_local! {
    /// The first place the current build could not compile.
    static REFUSED: RefCell<Option<Refused>> = const { RefCell::new(None) };
}

/// The place where the last failed build stopped, when it was inside a function body.
pub fn take() -> Option<Refused> {
    REFUSED.take()
}

/// Remembers the innermost place that failed: it is the first one to be told.
pub(crate) fn watch<T, E>(span: Span, result: Result<T, E>) -> Result<T, E> {
    REFUSED.with_borrow_mut(|at| match (&result, &at) {
        (Err(_), None) => {
            *at = Some(Refused {
                span,
                why: String::new(),
            })
        }
        // The backend tried one way and found another.
        (Ok(_), Some(r)) if r.span.start >= span.start && r.span.end <= span.end => *at = None,
        _ => {}
    });
    result
}

pub(crate) fn because(span: Span, why: String) {
    REFUSED.set(Some(Refused { span, why }));
}

/// A whole declaration that a target cannot compile. Gives back `limit`, the general text.
pub(crate) fn item(item: &Item, limit: &'static str) -> &'static str {
    because(crate::resolve::item_span(item), String::new());
    limit
}

/// The error of a failed build with the line it is about, if it is about one.
pub fn explain(files: &FileMap, error: &str) -> String {
    let Some(refused) = take() else {
        return error.to_string();
    };
    let (file, local) = files.resolve(refused.span);
    let at = file.line_col(local.start);
    let why = match refused.why.as_str() {
        "" => "this target cannot compile this part yet",
        why => why,
    };
    format!(
        "{}:{}:{}: {why}\n  {}\nThe console and server targets run on Node.js and support the whole language.",
        file.name,
        at.line,
        at.col,
        file.line_text(at.line).trim()
    )
}
