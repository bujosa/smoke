//! Declarations: functions, models, enums and tests.

use super::*;

impl Parser {
    /// `=> value` or `= value` where the body of a function should open.
    pub(in crate::parser) fn foreign_body(&mut self) -> Option<Block> {
        if !matches!(self.peek_kind(), TokenKind::FatArrow | TokenKind::Eq) {
            return None;
        }
        let mark = self.advance().span;
        if self.check(&TokenKind::LBrace) {
            let gap = Span::new(mark.start, self.peek().span.start);
            self.habit(
                "The body of a function goes right after its header",
                mark,
                "Write 'fn double(n: Int) -> Int { n * 2 }'.",
                Some((gap, String::new())),
            );
            return None;
        }
        let value = self.parse_expr()?;
        let whole = mark.merge(value.span);
        let fix = self
            .raw_text(value.span)
            .map(|text| (whole, format!("{{ {text} }}")));
        self.habit(
            "The body of a function goes between braces",
            mark,
            "Write 'fn double(n: Int) -> Int { n * 2 }'.",
            fix,
        );
        Some(block_of(value))
    }

    // ---- Declarations ----

    /// `pub`, `export`, `static`... before a declaration. Everything can be imported.
    pub(in crate::parser) fn skip_modifiers(&mut self) {
        while let Some(word) = self.word_at(0).map(str::to_owned) {
            let declares = matches!(
                self.peek_nth(1).kind,
                TokenKind::Fn
                    | TokenKind::Model
                    | TokenKind::Enum
                    | TokenKind::Service
                    | TokenKind::View
                    | TokenKind::Let
                    | TokenKind::Test
                    | TokenKind::Ident(_)
            );
            if !matches!(
                word.as_str(),
                "pub"
                    | "public"
                    | "export"
                    | "private"
                    | "protected"
                    | "internal"
                    | "static"
                    | "override"
                    | "default"
            ) || !declares
                || !self.same_line(1)
                || self.peek_nth(2).kind == TokenKind::Eq
            {
                return;
            }
            let span = self.advance().span;
            let gap = Span::new(span.start, self.peek().span.start);
            self.habit(
                format!("There is no '{word}'"),
                span,
                "Another file can import every declaration at the top level.",
                Some((gap, String::new())),
            );
        }
    }

    /// `struct User {` and similar, which declare a model, and `component App(`, a view.
    pub(in crate::parser) fn foreign_declaration(&mut self) -> bool {
        let Some(word) = self.word_at(0).map(str::to_owned) else {
            return false;
        };
        let span = self.peek().span;
        let named = self.word_at(1).is_some() && self.same_line(1);
        let next = &self.peek_nth(2).kind;
        // type User = { name: String }
        let alias = word == "type"
            && named
            && *next == TokenKind::Eq
            && self.peek_nth(3).kind == TokenKind::LBrace;
        let record = matches!(
            word.as_str(),
            "struct" | "class" | "record" | "data" | "interface" | "type" | "table" | "schema"
        ) && named
            && *next == TokenKind::LBrace;
        if alias || record {
            let methods = self
                .closing(if alias { 3 } else { 2 })
                .is_some_and(|close| (0..close).any(|i| self.peek_nth(i).kind == TokenKind::Fn));
            let mut diagnostic = Diagnostic::error(
                "E0012",
                "syntax",
                format!("Unexpected '{word}' at the top level"),
                span,
            );
            if methods {
                diagnostic = diagnostic.with_hint(
                    "Declare the data with 'model Name { field: Type }' and its functions apart, with 'impl Name { fn describe(self) -> String { ... } }'.",
                );
                self.diagnostics.push(diagnostic);
                self.skipped = true;
                self.advance();
                return true;
            }
            diagnostic = diagnostic.with_hint("Declare data with 'model Name { field: Type }'.");
            if alias {
                let name = self.word_at(1).unwrap_or_default().to_owned();
                diagnostic = diagnostic.with_fix(
                    format!("Write 'model {name}'"),
                    span.merge(self.peek_nth(2).span),
                    format!("model {name}"),
                );
                // Read it as 'model Name {'.
                self.tokens.remove(self.pos + 2);
            } else {
                diagnostic =
                    diagnostic.with_fix(format!("Replace '{word}' with 'model'"), span, "model");
            }
            self.diagnostics.push(diagnostic);
            self.tokens[self.pos].kind = TokenKind::Model;
            return true;
        }
        if matches!(word.as_str(), "class" | "interface" | "struct")
            && named
            && (matches!(next, TokenKind::Colon | TokenKind::LParen)
                || matches!(next, TokenKind::Ident(w) if w == "extends" || w == "implements"))
        {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0012",
                    "syntax",
                    format!("Unexpected '{word}' at the top level"),
                    span,
                )
                .with_hint(
                    "Declare data with 'model Name { field: Type }'. There is no inheritance: a model can have another as a field, and a 'trait' names functions that several models share.",
                ),
            );
            self.skipped = true;
            self.advance();
            return true;
        }
        if matches!(
            word.as_str(),
            "component" | "screen" | "widget" | "Component"
        ) && named
            && matches!(next, TokenKind::LParen | TokenKind::LBrace)
        {
            self.habit(
                format!("Use 'view' instead of '{word}'"),
                span,
                "Declare a piece of the interface with 'view Name() { render { ... } }'.",
                Some((span, "view".into())),
            );
            self.tokens[self.pos].kind = TokenKind::View;
            return true;
        }
        false
    }

    /// `total(self) -> Int { ... }` in a service or an impl, without its 'fn'.
    pub(in crate::parser) fn foreign_method(&mut self) {
        if self.word_at(0).is_none()
            || self.peek_nth(1).kind != TokenKind::LParen
            || !self.touching(0, 1)
        {
            return;
        }
        let follows = self.closing(1).map(|close| &self.peek_nth(close + 1).kind);
        if !matches!(
            follows,
            Some(TokenKind::LBrace | TokenKind::Arrow | TokenKind::Colon | TokenKind::Uses)
        ) {
            return;
        }
        let name = self.peek().clone();
        let at = Span::new(name.span.start, name.span.start);
        self.habit(
            "A function starts with 'fn'",
            name.span,
            "Write 'fn total(self) -> Int { ... }'.",
            Some((at, "fn ".into())),
        );
        self.tokens.insert(
            self.pos,
            crate::lexer::Token {
                kind: TokenKind::Fn,
                span: at,
                newline_before: name.newline_before,
                has_escapes: false,
            },
        );
        self.tokens[self.pos + 1].newline_before = false;
    }

    /// A function in the body of a model, where only fields go.
    pub(in crate::parser) fn function_in_model(&mut self, model: &str) -> bool {
        self.skip_modifiers();
        if !self.check(&TokenKind::Fn) {
            return false;
        }
        let span = self.peek().span;
        self.habit(
            "A model has fields only",
            span,
            format!(
                "Put its functions in 'impl {model} {{ fn describe(self) -> String {{ ... }} }}', after the model."
            ),
            None,
        );
        self.skip_line();
        true
    }

    /// What some languages put in an enum: `case`, a value for each option, and texts.
    pub(in crate::parser) fn foreign_enum_item(&mut self) -> bool {
        let token = self.peek().clone();
        match &token.kind {
            TokenKind::Ident(word)
                if word == "case" && self.word_at(1).is_some() && self.same_line(1) =>
            {
                self.advance();
                let gap = Span::new(token.span.start, self.peek().span.start);
                self.habit(
                    "An option of an enum has no 'case'",
                    token.span,
                    "Write 'enum Shape { Circle  Square }'.",
                    Some((gap, String::new())),
                );
                false
            }
            TokenKind::StringLit(text) => {
                let name: String = text
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|part| !part.is_empty())
                    .map(|part| part[..1].to_uppercase() + &part[1..])
                    .collect();
                self.advance();
                self.eat(&TokenKind::Comma);
                self.eat(&TokenKind::Pipe);
                let valid = name.starts_with(|c: char| c.is_ascii_alphabetic());
                self.habit(
                    "The options of an enum are names, not texts",
                    token.span,
                    "Write 'enum Size { Small  Large }'.",
                    valid.then_some((token.span, name)),
                );
                true
            }
            _ => false,
        }
    }

    /// `Circle = 1`, after the name of an option.
    pub(in crate::parser) fn foreign_enum_value(&mut self) {
        if !self.check(&TokenKind::Eq) {
            return;
        }
        let start = self
            .tokens
            .get(self.pos.wrapping_sub(1))
            .map_or(self.peek().span.start, |t| t.span.end);
        let mark = self.advance().span;
        let end = self.advance().span.end;
        self.habit(
            "An option of an enum has no value",
            mark,
            "Write 'enum Shape { Circle  Square }'. To get a number or a text from it, use a function with 'match'.",
            Some((Span::new(start, end), String::new())),
        );
    }

    /// The error just given covers the rest of the line.
    pub(in crate::parser) fn supersede_line(&mut self) {
        let from = self.peek().span;
        let mut last = 0;
        while self.peek_nth(last).kind != TokenKind::Eof && !self.peek_nth(last + 1).newline_before
        {
            last += 1;
        }
        self.superseded.push(from.merge(self.peek_nth(last).span));
    }

    /// A line that brings in or names a file in other languages.
    pub(in crate::parser) fn foreign_header_hint(word: &str) -> Option<&'static str> {
        Some(match word {
            "use" | "using" | "include" | "require" | "from" | "mod" => {
                "Bring in another file with 'import \"./prices\"', or some of its names with 'import { total } from \"./prices\"'."
            }
            "package" | "namespace" | "module" => "A file needs no header. Delete this line.",
            _ => return None,
        })
    }

    /// `test("name") {` and `test("name", () => {`.
    pub(in crate::parser) fn foreign_test(&mut self) -> Option<String> {
        if !self.check(&TokenKind::LParen) {
            return None;
        }
        let TokenKind::StringLit(name) = self.peek_nth(1).kind.clone() else {
            return None;
        };
        let open = self.peek().span;
        let close = self.closing(0)?;
        let label = self.raw_text(self.peek_nth(1).span);
        // test("name", () => { ... })
        let body = (self.peek_nth(2).kind == TokenKind::Comma
            && self.peek_nth(3).kind == TokenKind::LParen
            && self.peek_nth(4).kind == TokenKind::RParen
            && self.peek_nth(5).kind == TokenKind::FatArrow
            && self.peek_nth(6).kind == TokenKind::LBrace
            && self.closing(6) == Some(close - 1))
        .then(|| self.peek_nth(6).span.merge(self.peek_nth(close - 1).span));
        if close != 2 && body.is_none() {
            return None;
        }
        let whole = open.merge(self.peek_nth(close).span);
        let gap = if self.pos > 0 && self.tokens[self.pos - 1].span.end == open.start {
            " "
        } else {
            ""
        };
        let fix = match body {
            Some(body) => label
                .zip(self.raw_text(body))
                .map(|(label, body)| (whole, format!("{gap}{label} {body}"))),
            None => label.map(|label| (whole, format!("{gap}{label}"))),
        };
        self.habit(
            "A test is written without parentheses",
            open,
            "Write 'test \"adds two numbers\" { assert add(1, 2) == 3 }'.",
            fix,
        );
        if body.is_some() {
            self.tokens.remove(self.pos + close);
            self.advance_past(5);
        } else {
            self.advance_past(close);
        }
        Some(name)
    }

    /// `it("adds", ...)`, for `test`.
    pub(in crate::parser) fn foreign_it(&mut self) {
        let span = self.peek().span;
        self.habit(
            "Use 'test' instead of 'it'",
            span,
            "Write 'test \"adds two numbers\" { assert add(1, 2) == 3 }'.",
            Some((span, "test".into())),
        );
        self.tokens[self.pos].kind = TokenKind::Test;
    }
}
