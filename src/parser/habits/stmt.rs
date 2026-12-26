//! Statements: loops, conditions, assignments and matches.

use super::*;

impl Parser {
    /// Whether a statement starts with a form from another language.
    pub(in crate::parser) fn at_foreign_stmt(&self) -> bool {
        let Some(word) = self.word_at(0) else {
            return false;
        };
        if !self.same_line(1) {
            return false;
        }
        let next = &self.peek_nth(1).kind;
        match word {
            "loop" | "do" => *next == TokenKind::LBrace,
            "throw" | "raise" => self.begins_value(1),
            "print" | "println" | "echo" | "puts" => {
                matches!(next, TokenKind::StringLit(_) | TokenKind::IntLit(_))
            }
            "assert_eq" | "assertEquals" | "assertEqual" | "assert_equal" | "expect" => {
                *next == TokenKind::LParen
            }
            // name: Type = value, and name := value
            _ if *next == TokenKind::Colon => true,
            // Type name = value
            _ => {
                self.word_at(1).is_some()
                    && self.same_line(2)
                    && self.peek_nth(2).kind == TokenKind::Eq
            }
        }
    }

    pub(in crate::parser) fn foreign_stmt(&mut self) -> Option<Stmt> {
        let word = self.word_at(0)?.to_owned();
        let first = self.peek().span;
        match word.as_str() {
            "loop" if self.peek_nth(1).kind == TokenKind::LBrace => {
                self.habit(
                    "There is no 'loop'",
                    first,
                    "Write 'while true { ... }' and leave it with 'break'.",
                    Some((first, "while true".into())),
                );
                self.advance();
                let body = self.parse_block()?;
                Some(Stmt::While {
                    cond: Expr {
                        kind: ExprKind::Bool(true),
                        span: first,
                    },
                    span: first.merge(body.span),
                    body,
                })
            }
            "do" if self.peek_nth(1).kind == TokenKind::LBrace => {
                self.habit(
                    "There is no 'do'",
                    first,
                    "Write 'while condition { ... }'. To run it at least once, write 'while true { ... }' and leave it with 'break'.",
                    None,
                );
                let close = self.closing(1)?;
                self.advance_past(close);
                None
            }
            "throw" | "raise" if self.begins_value(1) => {
                self.advance();
                let mut value = if self.word_at(0) == Some("new") && self.word_at(1).is_some() {
                    self.advance();
                    self.parse_primary()
                        .and_then(|name| self.parse_postfix_of(name))?
                } else {
                    self.parse_expr()?
                };
                let span = first.merge(value.span);
                // throw Error("reason")
                if let ExprKind::Call { callee, args } = &value.kind {
                    if let (ExprKind::Ident(name), [reason]) = (&callee.kind, args.as_slice()) {
                        if name.ends_with("Error") || name.ends_with("Exception") {
                            value = reason.value.clone();
                        }
                    }
                }
                let fix = self
                    .raw_text(value.span)
                    .map(|text| (span, format!("return err({text})")));
                self.habit(
                    format!("There are no exceptions, so there is no '{word}'"),
                    first,
                    "Return the reason with 'return err(\"...\")' from a function that gives a Result<T, String>.",
                    fix,
                );
                Some(Stmt::Return {
                    value: Some(Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(Expr {
                                kind: ExprKind::Ident("err".into()),
                                span: first,
                            }),
                            args: vec![CallArg {
                                name: None,
                                name_span: None,
                                span: value.span,
                                value,
                            }],
                        },
                        span,
                    }),
                    span,
                })
            }
            "print" | "println" | "echo" | "puts" if self.begins_value(1) => {
                self.advance();
                let value = self.parse_expr()?;
                let span = first.merge(value.span);
                let fix = self
                    .raw_text(value.span)
                    .map(|text| (span, format!("print({text})")));
                self.habit(
                    "A call needs parentheses",
                    first,
                    "Write print(value). Several values: print(a, b).",
                    fix,
                );
                Some(Stmt::Expr(Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(Expr {
                            kind: ExprKind::Ident("print".into()),
                            span: first,
                        }),
                        args: vec![CallArg {
                            name: None,
                            name_span: None,
                            span: value.span,
                            value,
                        }],
                    },
                    span,
                }))
            }
            "assert_eq" | "assertEquals" | "assertEqual" | "assert_equal" | "expect"
                if self.peek_nth(1).kind == TokenKind::LParen =>
            {
                let from = self.pos;
                let whole = self.parse_expr()?;
                let ExprKind::Call { callee, args } = &whole.kind else {
                    return Some(Stmt::Expr(whole));
                };
                let sides = match &callee.kind {
                    ExprKind::Ident(_) if args.len() >= 2 => {
                        Some((args[0].value.clone(), args[1].value.clone()))
                    }
                    // expect(a).toBe(b)
                    ExprKind::Field { object, field }
                        if matches!(
                            field.as_str(),
                            "toBe" | "toEqual" | "to_be" | "to_equal" | "toStrictEqual" | "to_eq"
                        ) =>
                    {
                        match (&object.kind, args.as_slice()) {
                            (ExprKind::Call { args: value, .. }, [other]) if value.len() == 1 => {
                                Some((value[0].value.clone(), other.value.clone()))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let Some((left, right)) = sides else {
                    return Some(Stmt::Expr(whole));
                };
                let fix = self
                    .raw_text(left.span)
                    .zip(self.raw_text(right.span))
                    .map(|(l, r)| (whole.span, format!("assert {l} == {r}")));
                self.habit(
                    format!("There is no '{word}'"),
                    self.tokens[from].span,
                    "Write 'assert add(1, 2) == 3'.",
                    fix,
                );
                let span = whole.span;
                Some(Stmt::Assert {
                    text: self.text_of(span),
                    cond: Expr {
                        kind: ExprKind::Binary {
                            left: Box::new(left),
                            op: BinaryOp::Eq,
                            right: Box::new(right),
                        },
                        span,
                    },
                    message: None,
                    span,
                })
            }
            // name: Type = value, and name := value
            _ if self.peek_nth(1).kind == TokenKind::Colon => {
                self.advance();
                let colon = self.advance().span;
                let walrus = self.check(&TokenKind::Eq);
                let ty = if walrus {
                    None
                } else {
                    Some(self.parse_type()?)
                };
                let eq = self.expect(&TokenKind::Eq, "'='")?.span;
                let value = self.parse_expr()?;
                let span = first.merge(value.span);
                let (at, text) = if walrus {
                    (first.merge(eq), format!("let {word} ="))
                } else {
                    (first, format!("let {word}"))
                };
                self.habit(
                    "A new variable starts with 'let'",
                    if walrus { first.merge(colon) } else { first },
                    "Write 'let name = value'. Write 'let mut' for one that changes later.",
                    Some((at, text)),
                );
                Some(Stmt::Let {
                    mutable: false,
                    name: word,
                    name_span: first,
                    ty,
                    value,
                    span,
                })
            }
            // Type name = value
            _ => {
                self.advance();
                let (name, name_span) = self.expect_ident("variable name")?;
                self.expect(&TokenKind::Eq, "'='")?;
                let value = self.parse_expr()?;
                let known = foreign_type(&word).unwrap_or(&word).to_owned();
                let typed = known.starts_with(char::is_uppercase);
                let (kind, text) = if typed {
                    (
                        Some(TypeExpr {
                            name: known.clone(),
                            args: Vec::new(),
                            span: first,
                        }),
                        format!("let {name}: {known}"),
                    )
                } else {
                    (None, format!("let {name}"))
                };
                self.habit(
                    "A new variable starts with 'let'",
                    first.merge(name_span),
                    "Write 'let name = value'. The type goes after the name when you need it: 'let total: Float = 0'.",
                    Some((first.merge(name_span), text)),
                );
                Some(Stmt::Let {
                    mutable: false,
                    name,
                    name_span,
                    ty: kind,
                    span: first.merge(value.span),
                    value,
                })
            }
        }
    }

    /// `let { a, b } = value`, `let [a, b] = ...` and `let (a, b) = ...`, at the pattern.
    pub(in crate::parser) fn foreign_destructuring(&mut self) -> bool {
        let brackets = matches!(
            self.peek_kind(),
            TokenKind::LBrace | TokenKind::LBracket | TokenKind::LParen
        );
        if !brackets {
            return false;
        }
        let Some(close) = self.closing(0) else {
            return false;
        };
        let span = self.peek().span.merge(self.peek_nth(close).span);
        // const [count, setCount] = useState(0)
        let state = (close..close + 5).any(|i| self.word_at(i) == Some("useState"));
        self.superseded.push(span);
        self.habit(
            "A 'let' names one value",
            span,
            if state {
                "Declare the state of a view with 'state count: Int = 0', change it with 'count = 1' and it draws again."
            } else {
                "Read each part on its own: 'let name = user.name'."
            },
            None,
        );
        true
    }

    /// The head of a loop written as in C, JavaScript, Go or Python, after 'for'.
    pub(in crate::parser) fn foreign_loop(&mut self) -> bool {
        let hint = "Write 'for item in items { ... }' or 'for i in 0..n { ... }'.";
        if self.check(&TokenKind::LParen) {
            let open = self.peek().span;
            let Some(close) = self.closing(0) else {
                return false;
            };
            // (item of items), with or without 'const'
            let mut at = 1;
            while matches!(self.peek_nth(at).kind, TokenKind::Let | TokenKind::Mut) {
                self.superseded.push(self.peek_nth(at).span);
                at += 1;
            }
            let over =
                self.peek_nth(at + 1).kind == TokenKind::In || self.word_at(at + 1) == Some("of");
            let whole = open.merge(self.peek_nth(close).span);
            let fix = self
                .word_at(at)
                .filter(|_| over && close > at + 2)
                .map(str::to_owned)
                .zip(
                    self.raw_text(
                        self.peek_nth(at + 2)
                            .span
                            .merge(self.peek_nth(close - 1).span),
                    ),
                )
                .map(|(name, items)| (whole, format!("{name} in {items}")));
            let fix = fix.or_else(|| self.counted_loop(at, close).map(|text| (whole, text)));
            let mut diagnostic = Diagnostic::error(
                "E0011",
                "syntax",
                "A 'for' loop goes over a list or a range, without parentheses",
                open,
            )
            .with_hint(hint);
            if let Some((span, text)) = fix {
                diagnostic = diagnostic.with_fix(format!("Write '{text}'"), span, text);
            }
            self.diagnostics.push(diagnostic);
            return true;
        }
        if self.word_at(0).is_none() {
            return false;
        }
        let next = self.peek_nth(1).span;
        match &self.peek_nth(1).kind {
            TokenKind::Ident(word) if word == "of" => {
                self.habit(
                    "Use 'in' instead of 'of'",
                    next,
                    hint,
                    Some((next, "in".into())),
                );
                true
            }
            TokenKind::Comma => {
                self.habit(
                    "A 'for' loop names one value",
                    next,
                    "To have the position too, go over the positions: 'for i in 0..items.len() { let item = items[i] ... }'.",
                    None,
                );
                true
            }
            TokenKind::Eq => {
                let head = self.peek().span;
                let open = (1..self.tokens.len() - self.pos)
                    .take_while(|&i| self.same_line(i))
                    .find(|&i| self.peek_nth(i).kind == TokenKind::LBrace);
                let fix = open.and_then(|open| {
                    let text = self.counted_loop(0, open)?;
                    Some((head.merge(self.peek_nth(open - 1).span), text))
                });
                self.habit("A 'for' loop goes over a list or a range", next, hint, fix);
                true
            }
            _ => false,
        }
    }

    /// `i = 0; i < n; i++` as `i in 0..n`. `name` is where 'i' first appears.
    fn counted_loop(&self, name: usize, close: usize) -> Option<String> {
        let semis: Vec<usize> = (name..close)
            .filter(|&i| self.peek_nth(i).kind == TokenKind::Semi)
            .collect();
        let &[first, second] = semis.as_slice() else {
            return None;
        };
        let variable = self.word_at(name)?;
        let dots = match self.peek_nth(first + 2).kind {
            TokenKind::Lt => "..",
            TokenKind::LtEq => "..=",
            _ => return None,
        };
        let steps = self.word_at(first + 1) == Some(variable)
            && self.word_at(second + 1) == Some(variable)
            && self.peek_nth(second + 2).kind == TokenKind::Plus
            && self.peek_nth(second + 3).kind == TokenKind::Plus
            && second + 4 == close;
        if !steps || self.peek_nth(name + 1).kind != TokenKind::Eq {
            return None;
        }
        let from = self.raw_text(
            self.peek_nth(name + 2)
                .span
                .merge(self.peek_nth(first - 1).span),
        )?;
        let to = self.raw_text(
            self.peek_nth(first + 3)
                .span
                .merge(self.peek_nth(second - 1).span),
        )?;
        Some(format!("{variable} in {from}{dots}{to}"))
    }

    /// `range(n)` as what a loop goes over, unless the program declares its own.
    pub(in crate::parser) fn foreign_range(&mut self, iter: Expr) -> Expr {
        let ExprKind::Call { callee, args } = &iter.kind else {
            return iter;
        };
        if !matches!(&callee.kind, ExprKind::Ident(name) if name == "range")
            || args.is_empty()
            || args.len() > 2
            || self.tokens.windows(2).any(|pair| {
                pair[0].kind == TokenKind::Fn
                    && matches!(&pair[1].kind, TokenKind::Ident(n) if n == "range")
            })
        {
            return iter;
        }
        let zero = Expr {
            kind: ExprKind::Int(0),
            span: callee.span,
        };
        let (from, to) = match args.as_slice() {
            [to] => (zero, to.value.clone()),
            [from, to] => (from.value.clone(), to.value.clone()),
            _ => return iter,
        };
        let start = if args.len() == 1 {
            Some("0".to_owned())
        } else {
            self.raw_text(from.span)
        };
        let fix = start
            .zip(self.raw_text(to.span))
            .map(|(a, b)| (iter.span, format!("{a}..{b}")));
        self.habit(
            "A range is written with two dots",
            iter.span,
            "Write 'for i in 0..n { ... }'. Use 0..=n to include n.",
            fix,
        );
        Expr {
            kind: ExprKind::Binary {
                left: Box::new(from),
                op: BinaryOp::Range,
                right: Box::new(to),
            },
            span: iter.span,
        }
    }

    /// The arrow of a match arm. Kotlin and Rust closures write '->'.
    pub(in crate::parser) fn match_arrow(&mut self) -> Option<()> {
        if self.check(&TokenKind::Arrow) {
            let span = self.advance().span;
            self.habit(
                "Use '=>' instead of '->' in a match",
                span,
                "Write 'match value { 1 => a  _ => b }'.",
                Some((span, "=>".into())),
            );
            return Some(());
        }
        if self.check(&TokenKind::Pipe) {
            let span = self.peek().span;
            self.habit(
                "An arm of a match has one pattern",
                span,
                "Write one arm for each value: 1 => a  2 => a.",
                None,
            );
            return None;
        }
        self.expect(&TokenKind::FatArrow, "'=>'").map(|_| ())
    }

    /// `elif condition {` after the block of an if. Leaves the parser at the condition's
    /// 'if', as in 'else if'.
    pub(in crate::parser) fn foreign_elif(&mut self) -> Option<Span> {
        let word = self.word_at(0)?.to_owned();
        if !matches!(word.as_str(), "elif" | "elsif" | "elseif") || !self.begins_condition(1) {
            return None;
        }
        let span = self.advance().span;
        self.habit(
            format!("Use 'else if' instead of '{word}'"),
            span,
            "Write if a { ... } else if b { ... } else { ... }.",
            Some((span, "else if".into())),
        );
        Some(span)
    }

    pub(super) fn begins_condition(&self, offset: usize) -> bool {
        self.begins_value(offset)
            || matches!(
                self.peek_nth(offset).kind,
                TokenKind::LParen | TokenKind::Bang | TokenKind::Minus
            )
    }

    /// 'else' inside a block that is still open.
    pub(in crate::parser) fn missing_brace_before_else(&mut self) {
        let span = self.peek().span;
        let at = Span::new(span.start, span.start);
        self.diagnostics.push(
            Diagnostic::error("E0010", "syntax", "Expected '}' before 'else'", span)
                .with_hint("Close the block of the 'if' first: if a { ... } else { ... }.")
                .with_fix("Add '}'", at, "} "),
        );
    }

    /// `:` where a block should open, as in Python.
    pub(in crate::parser) fn foreign_block_colon(&mut self) -> bool {
        if !self.check(&TokenKind::Colon) || !self.peek_nth(1).newline_before {
            return false;
        }
        let span = self.advance().span;
        self.habit(
            "A block goes between braces",
            span,
            "Write '{' here and '}' after the last line of the block.",
            None,
        );
        self.skip_indented(span);
        true
    }

    /// Skips the lines indented further than the one at `from`: the body of a block
    /// written without braces.
    fn skip_indented(&mut self, from: Span) {
        let base = self.indentation(from.start);
        while !self.check(&TokenKind::Eof) {
            let token = self.peek();
            if token.newline_before && self.indentation(token.span.start) <= base {
                break;
            }
            self.skipped = true;
            self.advance();
        }
    }

    fn indentation(&self, offset: usize) -> usize {
        let at = offset
            .saturating_sub(self.base_offset)
            .min(self.source.len());
        let line = self
            .source
            .get(..at)
            .and_then(|text| text.rfind('\n'))
            .map_or(0, |newline| newline + 1);
        self.source.get(line..).map_or(0, |text| {
            text.len() - text.trim_start_matches([' ', '\t']).len()
        })
    }

    // ---- Types ----
}
