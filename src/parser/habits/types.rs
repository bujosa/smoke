//! Types: `String?`, `Int[]`, `T | null`, and the order of a name and its type.

use super::*;

impl Parser {
    /// A type that starts with a bracket, a parenthesis or 'fn' in other languages.
    pub(in crate::parser) fn foreign_type_start(&mut self) -> Option<Option<TypeExpr>> {
        let start = self.peek().span;
        match self.peek_kind() {
            TokenKind::LBracket => {
                self.advance();
                let Some(item) = self.parse_type() else {
                    return Some(None);
                };
                let value = if self.eat(&TokenKind::Colon).is_some() {
                    match self.parse_type() {
                        Some(value) => Some(value),
                        None => return Some(None),
                    }
                } else {
                    None
                };
                let Some(end) = self.expect(&TokenKind::RBracket, "']'") else {
                    return Some(None);
                };
                let span = start.merge(end.span);
                let name = if value.is_some() { "Map" } else { "List" };
                let inner = item
                    .span
                    .merge(value.as_ref().map_or(item.span, |v| v.span));
                let fix = self
                    .raw_text(inner)
                    .map(|text| (span, format!("{name}<{}>", text.replace(':', ","))));
                self.habit(
                    format!("The type is written {name}<...>"),
                    span,
                    "Write List<String> for a list and Map<String, Int> for a map.",
                    fix,
                );
                Some(Some(TypeExpr {
                    name: name.into(),
                    args: std::iter::once(item).chain(value).collect(),
                    span,
                }))
            }
            TokenKind::LParen => {
                let close = self.closing(0)?;
                let span = start.merge(self.peek_nth(close).span);
                if matches!(
                    self.peek_nth(close + 1).kind,
                    TokenKind::Arrow | TokenKind::FatArrow
                ) {
                    self.advance_past(close + 1);
                    self.function_type(span);
                    return Some(self.parse_type());
                }
                self.advance_past(close);
                if close == 1 {
                    self.habit(
                        "A function that gives nothing back has no '->'",
                        span,
                        "Remove it, or write Void.",
                        Some((span, "Void".into())),
                    );
                    return Some(Some(TypeExpr {
                        name: "Void".into(),
                        args: Vec::new(),
                        span,
                    }));
                }
                self.habit(
                    "There are no tuples",
                    span,
                    "Give each value a name in a model: 'model Pair { count: Int  name: String }', and return Pair(count: 1, name: \"a\").",
                    None,
                );
                Some(None)
            }
            TokenKind::Fn => {
                self.advance();
                if self.check(&TokenKind::LParen) {
                    if let Some(close) = self.closing(0) {
                        self.advance_past(close);
                    }
                }
                self.function_type(start);
                if self.eat(&TokenKind::Arrow).is_some() {
                    self.parse_type();
                }
                Some(None)
            }
            TokenKind::StringLit(_) => {
                self.advance();
                while self.eat(&TokenKind::Pipe).is_some() {
                    self.advance();
                }
                self.habit(
                    "A type is a name, not a text",
                    start,
                    "Declare the options with 'enum Size { Small  Large }' and use Size as the type.",
                    None,
                );
                Some(None)
            }
            _ => None,
        }
    }

    fn function_type(&mut self, span: Span) {
        self.habit(
            "There is no type for a function",
            span,
            "The event of a view is an Action: 'on_save: Action' or 'on_save: Action<String>'. Elsewhere, call the function by its name.",
            None,
        );
    }

    /// `T?`, `T[]` and `T | null`, after a complete type.
    pub(in crate::parser) fn foreign_type_end(&mut self, mut ty: TypeExpr) -> TypeExpr {
        loop {
            let list = self.check(&TokenKind::LBracket)
                && self.peek_nth(1).kind == TokenKind::RBracket
                && ty.span.end == self.peek().span.start;
            let option = self.check(&TokenKind::Question) && ty.span.end == self.peek().span.start;
            if list || option {
                let name = if list { "List" } else { "Option" };
                let mut end = self.advance().span;
                if list {
                    end = self.advance().span;
                }
                let inner = ty.span;
                let span = inner.merge(end);
                let fix = self
                    .raw_text(inner)
                    .map(|text| (span, format!("{name}<{text}>")));
                self.habit(
                    format!("The type is written {name}<...>"),
                    span,
                    if list {
                        "Write List<String> for a list of texts."
                    } else {
                        "A value that may be missing has type Option<T>. It holds some(value) or none."
                    },
                    fix,
                );
                ty = TypeExpr {
                    name: name.into(),
                    args: vec![ty],
                    span,
                };
                continue;
            }
            if self.check(&TokenKind::Pipe) {
                let mut end = ty.span;
                let mut missing = false;
                let mut others = 0;
                while self.eat(&TokenKind::Pipe).is_some() {
                    let token = self.advance();
                    end = token.span;
                    if matches!(&token.kind, TokenKind::Ident(w) if w == "None" || w == "none") {
                        missing = true;
                    } else {
                        others += 1;
                    }
                }
                let span = ty.span.merge(end);
                self.superseded.push(span);
                let fix = self
                    .raw_text(ty.span)
                    .filter(|_| missing && others == 0)
                    .map(|text| (span, format!("Option<{text}>")));
                self.habit(
                    "A value has one type",
                    span,
                    if missing && others == 0 {
                        "A value that may be missing has type Option<T>. It holds some(value) or none."
                    } else {
                        "Declare the forms it can take with an enum: 'enum Id { Number(Int)  Text(String) }'."
                    },
                    fix,
                );
                if missing && others == 0 {
                    ty = TypeExpr {
                        name: "Option".into(),
                        args: vec![ty],
                        span,
                    };
                }
                continue;
            }
            return ty;
        }
    }

    /// The type of a parameter or a field, after its name. Accepts `name?: Type` and
    /// `Type name` with one message each.
    pub(in crate::parser) fn type_after_name(
        &mut self,
        name: &mut String,
        span: &mut Span,
    ) -> Option<TypeExpr> {
        // name?: Type
        if self.check(&TokenKind::Question) && self.peek_nth(1).kind == TokenKind::Colon {
            let mark = self.advance().span;
            self.advance();
            let ty = self.parse_type()?;
            let whole = mark.merge(ty.span);
            let fix = self
                .raw_text(ty.span)
                .map(|text| (whole, format!(": Option<{text}>")));
            self.habit(
                format!("'{name}' may be missing, so its type is Option<...>"),
                mark,
                "Write 'name: Option<String>'. It holds some(value) or none.",
                fix,
            );
            return Some(TypeExpr {
                name: "Option".into(),
                span: ty.span,
                args: vec![ty],
            });
        }
        // Type name, and name Type
        if self.word_at(0).is_some() && self.same_line(0) {
            let is_type =
                |word: &str| word.starts_with(char::is_uppercase) || foreign_type(word).is_some();
            let first = TypeExpr {
                name: name.clone(),
                args: Vec::new(),
                span: *span,
            };
            let second = self.word_at(0).unwrap_or_default().to_owned();
            if is_type(&first.name) && !is_type(&second) {
                let name_span = self.advance().span;
                let known = foreign_type(name).unwrap_or(name).to_owned();
                self.habit(
                    "The name goes before the type",
                    span.merge(name_span),
                    "Write 'name: Type'.",
                    Some((span.merge(name_span), format!("{second}: {known}"))),
                );
                *name = second;
                *span = name_span;
                return Some(TypeExpr {
                    name: known,
                    ..first
                });
            }
            if is_type(&second) {
                let gap = Span::new(span.end, self.peek().span.start);
                let ty = self.parse_type()?;
                self.habit(
                    "A ':' goes between the name and the type",
                    span.merge(ty.span),
                    "Write 'name: Type'.",
                    Some((gap, ": ".into())),
                );
                return Some(ty);
            }
        }
        self.expect(&TokenKind::Colon, "':'")?;
        self.parse_type()
    }

    /// The type a function gives back, after its parameters.
    pub(in crate::parser) fn return_type(&mut self) -> Option<Option<TypeExpr>> {
        if self.eat(&TokenKind::Arrow).is_some() {
            return self.parse_type().map(Some);
        }
        if self.check(&TokenKind::Colon) && self.same_line(1) && self.word_at(1).is_some() {
            let colon = self.advance().span;
            let gap = Span::new(colon.start, self.peek().span.start);
            self.habit(
                "Use '->' before the type a function gives back",
                colon,
                "Write 'fn name(a: Int) -> Int { ... }'.",
                Some((gap, " -> ".into())),
            );
            return self.parse_type().map(Some);
        }
        // fn add(a: Int) Int {
        if self.word_at(0).is_some()
            && self.same_line(0)
            && self.peek_nth(1).kind == TokenKind::LBrace
        {
            let span = self.peek().span;
            let at = Span::new(span.start, span.start);
            self.habit(
                "Use '->' before the type a function gives back",
                span,
                "Write 'fn name(a: Int) -> Int { ... }'.",
                Some((at, "-> ".into())),
            );
            return self.parse_type().map(Some);
        }
        Some(None)
    }
}
