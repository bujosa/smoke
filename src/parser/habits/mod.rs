//! Forms carried over from other languages.
//!
//! Each one gives a single error that says how Smoke writes it. Where the meaning is
//! clear, the parser reads the form as the Smoke code it stands for and goes on, so one
//! mistake gives one message, and `smoke fix` can write the change.

mod decl;
mod expr;
mod stmt;
mod types;
mod view;

use super::Parser;
use crate::ast::*;
use crate::diagnostic::Diagnostic;
use crate::lexer::TokenKind;
use crate::span::Span;

pub(crate) use view::foreign_component;

const CODE: &str = "E0037";

fn call(object: Expr, method: &str, args: Vec<Expr>, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Call {
            callee: Box::new(Expr {
                span: object.span,
                kind: ExprKind::Field {
                    object: Box::new(object),
                    field: method.into(),
                },
            }),
            args: args
                .into_iter()
                .map(|value| CallArg {
                    name: None,
                    name_span: None,
                    span: value.span,
                    value,
                })
                .collect(),
        },
        span,
    }
}

fn block_of(expr: Expr) -> Block {
    Block {
        span: expr.span,
        stmts: vec![Stmt::Expr(expr)],
    }
}

/// Whether a method can follow this expression without parentheses.
fn takes_a_method(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Ident(_)
            | ExprKind::Field { .. }
            | ExprKind::Call { .. }
            | ExprKind::Index { .. }
            | ExprKind::Str(_)
            | ExprKind::Template(_)
            | ExprKind::List(_)
    )
}

/// The Smoke name of a type from another language.
pub(crate) fn foreign_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "string" | "str" | "char" | "Char" | "text" | "Text" | "varchar" => "String",
        "int" | "integer" | "Integer" | "long" | "Long" | "short" | "byte" | "BigInt"
        | "bigint" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "isize"
        | "usize" | "int32" | "int64" | "uint" => "Int",
        "float" | "double" | "Double" | "f32" | "f64" | "float32" | "float64" | "decimal"
        | "Decimal" => "Float",
        "bool" | "boolean" | "Boolean" => "Bool",
        "Array" | "array" | "Vec" | "vec" | "list" | "ArrayList" | "Set" | "set" => "List",
        "Dict" | "dict" | "HashMap" | "BTreeMap" | "Record" | "map" | "Dictionary" => "Map",
        "Optional" | "Maybe" | "optional" => "Option",
        "void" | "Unit" | "unit" | "None" => "Void",
        _ => return None,
    })
}

/// What to do about a type that has no counterpart of the same shape.
pub(crate) fn foreign_type_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "number" | "Number" => "Write Int for whole numbers or Float for numbers with decimals.",
        "any" | "Any" | "unknown" | "object" | "Object" | "interface" | "dynamic" => {
            "Every value has a known type. Declare its fields with 'model Name { field: Type }', or its options with 'enum'."
        }
        "Date" | "DateTime" | "Time" | "datetime" | "Timestamp" => {
            "Keep a date as an Int of milliseconds, from time.now(), or as an ISO text, from time.iso()."
        }
        "Promise" | "Future" | "Task" => {
            "Calls wait for their result, so write the type of the result, without Promise."
        }
        "Function" | "Callback" | "Fn" | "Func" => {
            "The event of a view is an Action: 'on_save: Action' or 'on_save: Action<String>'."
        }
        "Error" | "Exception" | "error" => {
            "A function that can fail returns Result<T, String>. Give the reason with err(\"...\")."
        }
        _ => return None,
    })
}

impl Parser {
    /// Reports a form from another language and how Smoke writes it.
    fn habit(
        &mut self,
        message: impl Into<String>,
        span: Span,
        hint: impl Into<String>,
        fix: Option<(Span, String)>,
    ) {
        let mut diagnostic =
            Diagnostic::error(CODE, "ai-habit", message, span).with_hint(hint.into());
        if let Some((at, text)) = fix {
            let at = self.balanced(at);
            let shown = text.trim();
            let title = if shown.is_empty() {
                format!("Remove '{}'", self.text_of(at))
            } else {
                format!(
                    "Write '{}'",
                    shown.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            };
            diagnostic = diagnostic.with_fix(title, at, text);
        }
        self.diagnostics.push(diagnostic);
    }

    /// A span that also covers the parentheses it cuts. The span of `(a + b) * c`
    /// starts at `a`, because a group has the span of the value inside it.
    fn balanced(&self, span: Span) -> Span {
        let from = self.tokens.partition_point(|t| t.span.start < span.start);
        let to = self.tokens.partition_point(|t| t.span.end <= span.end);
        let (mut open, mut missing) = (0usize, 0usize);
        for token in self.tokens.get(from..to).unwrap_or_default() {
            match token.kind {
                TokenKind::LParen => open += 1,
                TokenKind::RParen if open > 0 => open -= 1,
                TokenKind::RParen => missing += 1,
                _ => {}
            }
        }
        let mut span = span;
        for token in self.tokens[..from].iter().rev().take(missing) {
            if token.kind != TokenKind::LParen {
                break;
            }
            span = token.span.merge(span);
        }
        for token in self.tokens[to.max(from)..].iter().take(open) {
            if token.kind != TokenKind::RParen {
                break;
            }
            span = span.merge(token.span);
        }
        span
    }

    /// The source text of a span, exactly as written.
    fn raw_text(&self, span: Span) -> Option<String> {
        let span = self.balanced(span);
        let start = span.start.checked_sub(self.base_offset)?;
        let end = span.end.checked_sub(self.base_offset)?;
        self.source
            .get(start..end)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    }

    fn word_at(&self, offset: usize) -> Option<&str> {
        match &self.peek_nth(offset).kind {
            TokenKind::Ident(word) => Some(word),
            _ => None,
        }
    }

    /// The tokens at these two offsets touch each other.
    fn touching(&self, first: usize, second: usize) -> bool {
        self.peek_nth(first).span.end == self.peek_nth(second).span.start
    }

    fn same_line(&self, offset: usize) -> bool {
        !self.peek_nth(offset).newline_before
    }

    /// The offset of the bracket that closes the one at `open`.
    fn closing(&self, open: usize) -> Option<usize> {
        let mut depth = 0usize;
        for offset in open..self.tokens.len().saturating_sub(self.pos) {
            match self.peek_nth(offset).kind {
                TokenKind::LParen | TokenKind::LBrace | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBrace | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(offset);
                    }
                }
                TokenKind::Eof => return None,
                _ => {}
            }
        }
        None
    }

    fn advance_past(&mut self, offset: usize) {
        for _ in 0..=offset {
            self.advance();
        }
    }

    /// Whether the token at `offset` can begin a value.
    fn begins_value(&self, offset: usize) -> bool {
        matches!(
            self.peek_nth(offset).kind,
            TokenKind::Ident(_)
                | TokenKind::IntLit(_)
                | TokenKind::FloatLit(_)
                | TokenKind::StringLit(_)
                | TokenKind::RawStringLit(_)
                | TokenKind::True
                | TokenKind::False
        )
    }

    // ---- Expressions ----
}
