//! Operators and values: `a ? b : c`, `??`, `|x| x + 1`, `[...items]`, `items[1:3]`.

use super::*;

impl Parser {
    /// `??`, written as two touching question marks.
    pub(in crate::parser) fn at_nullish(&self) -> bool {
        self.check(&TokenKind::Question)
            && self.peek_nth(1).kind == TokenKind::Question
            && self.touching(0, 1)
    }

    /// `cond ? a : b`. A lone `?` passes an error on, so only a ':' further along the
    /// same expression tells them apart.
    pub(in crate::parser) fn at_ternary(&self) -> bool {
        if !self.check(&TokenKind::Question) || self.at_nullish() {
            return false;
        }
        let mut depth = 0usize;
        for offset in 1..self.tokens.len().saturating_sub(self.pos) {
            let token = self.peek_nth(offset);
            if depth == 0 {
                if token.kind == TokenKind::Colon {
                    return offset > 1;
                }
                if token.newline_before
                    || matches!(
                        token.kind,
                        TokenKind::Comma
                            | TokenKind::Semi
                            | TokenKind::FatArrow
                            | TokenKind::RParen
                            | TokenKind::RBrace
                            | TokenKind::RBracket
                            | TokenKind::Let
                            | TokenKind::State
                            | TokenKind::Eof
                    )
                    || (offset == 1 && matches!(token.kind, TokenKind::Dot | TokenKind::LBrace))
                {
                    return false;
                }
            }
            match token.kind {
                TokenKind::LParen | TokenKind::LBrace | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBrace | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1)
                }
                TokenKind::Eof => return false,
                _ => {}
            }
        }
        false
    }

    /// The loosest operators of other languages, after a complete expression.
    pub(in crate::parser) fn foreign_operators(&mut self, mut left: Expr) -> Option<Expr> {
        while self.at_nullish() {
            let operator = self.advance().span.merge(self.advance().span);
            let right = self.parse_or()?;
            let span = left.span.merge(right.span);
            let fix = if self.at_nullish() || !takes_a_method(&left) {
                None
            } else {
                self.raw_text(left.span)
                    .zip(self.raw_text(right.span))
                    .map(|(l, r)| (span, format!("{l}.unwrap_or({r})")))
            };
            self.habit(
                "There is no '??' operator",
                operator,
                "Give the value to use when there is none: value.unwrap_or(other).",
                fix,
            );
            left = call(left, "unwrap_or", vec![right], span);
        }
        if self.at_ternary() {
            let operator = self.advance().span;
            let then = self.parse_expr()?;
            self.expect(&TokenKind::Colon, "':'")?;
            let other = self.parse_expr()?;
            let span = left.span.merge(other.span);
            let fix = self
                .raw_text(left.span)
                .zip(self.raw_text(then.span))
                .zip(self.raw_text(other.span))
                .map(|((c, a), b)| (span, format!("if {c} {{ {a} }} else {{ {b} }}")));
            self.habit(
                "There is no 'condition ? a : b'",
                operator,
                "An if gives a value: if condition { a } else { b }.",
                fix,
            );
            left = Expr {
                kind: ExprKind::If {
                    cond: Box::new(left),
                    then_block: block_of(then),
                    else_block: Some(block_of(other)),
                },
                span,
            };
        }
        Some(left)
    }

    /// `and` and `or` between two values, for `&&` and `||`.
    pub(in crate::parser) fn foreign_word(&mut self, word: &str, operator: &str) -> bool {
        if self.word_at(0) != Some(word) || !self.same_line(1) || !self.begins_condition(1) {
            return false;
        }
        let span = self.advance().span;
        self.habit(
            format!("Use '{operator}' instead of '{word}'"),
            span,
            "Conditions are joined with && and ||, and turned around with !.",
            Some((span, operator.into())),
        );
        true
    }

    /// `x is y` and `x is not y`.
    pub(in crate::parser) fn foreign_is(&mut self) -> Option<BinaryOp> {
        if self.word_at(0) != Some("is") || !self.same_line(0) || !self.begins_condition(1) {
            return None;
        }
        let mut span = self.advance().span;
        let negated = self.word_at(0) == Some("not");
        if negated {
            span = span.merge(self.advance().span);
        }
        let operator = if negated { "!=" } else { "==" };
        self.habit(
            format!("Use '{operator}' instead of '{}'", self.text_of(span)),
            span,
            "Compare with == and !=. For a value that may be missing there are is_some() and is_none().",
            Some((span, operator.into())),
        );
        Some(if negated { BinaryOp::Neq } else { BinaryOp::Eq })
    }

    /// `not done`, for `!done`. The word becomes the operator.
    pub(in crate::parser) fn foreign_not(&mut self) {
        let applies = self.word_at(0) == Some("not")
            && self.same_line(1)
            && self.begins_condition(1)
            && !self.touching(0, 1);
        if !applies {
            return;
        }
        let span = self.peek().span;
        let gap = Span::new(span.start, self.peek_nth(1).span.start);
        self.habit(
            "Use '!' instead of 'not'",
            span,
            "Conditions are joined with && and ||, and turned around with !.",
            Some((gap, "!".into())),
        );
        self.tokens[self.pos].kind = TokenKind::Bang;
    }

    /// `x in items`, which asks whether a list has a value.
    pub(in crate::parser) fn foreign_in(&mut self, left: Expr) -> Option<Expr> {
        if !self.check(&TokenKind::In) {
            return Some(left);
        }
        let operator = self.advance().span;
        let right = self.parse_range()?;
        let span = left.span.merge(right.span);
        let fix = self
            .raw_text(left.span)
            .zip(self.raw_text(right.span))
            .filter(|_| takes_a_method(&right))
            .map(|(l, r)| (span, format!("{r}.contains({l})")));
        self.habit(
            "'in' only goes in a 'for' loop",
            operator,
            "Ask a list with items.contains(value), and a map with map.has(key).",
            fix,
        );
        Some(call(right, "contains", vec![left], span))
    }

    /// `a ** b`, after the first star.
    pub(in crate::parser) fn foreign_power(&mut self, left: Expr, star: Span) -> Option<Expr> {
        let operator = star.merge(self.advance().span);
        let right = self.parse_unary()?;
        let span = left.span.merge(right.span);
        let fix = match (&left.kind, &right.kind) {
            (ExprKind::Ident(name), ExprKind::Int(n @ 2..=4)) => {
                Some((span, vec![name.as_str(); *n as usize].join(" * ")))
            }
            _ => None,
        };
        self.habit(
            "There is no '**' operator",
            operator,
            "Multiply the value by itself: n * n.",
            fix,
        );
        Some(Expr {
            kind: ExprKind::Binary {
                left: Box::new(left.clone()),
                op: BinaryOp::Mul,
                right: Box::new(left),
            },
            span,
        })
    }

    /// Reads what follows an expression in other languages: casts and macros.
    pub(in crate::parser) fn foreign_postfix(&mut self, expr: &mut Expr) -> bool {
        // value as Type
        if self.word_at(0) == Some("as") && self.same_line(0) && self.same_line(1) {
            if let Some(name) = self.word_at(1).map(str::to_owned) {
                let word = self.advance().span;
                let from = Span::new(expr.span.end, word.end);
                let Some(ty) = self.parse_type() else {
                    return false;
                };
                let whole = from.merge(ty.span);
                let (hint, fix) = match foreign_type(&name).unwrap_or(&name) {
                    "String" => (
                        "Turn a value into text with value.to_string(), or write it inside a text: \"total: {value}\".",
                        Some((whole, ".to_string()".to_owned())),
                    ),
                    "Float" => (
                        "An Int already works where a Float goes. Read a Float from text with text.parse_float().",
                        None,
                    ),
                    "Int" => (
                        "Use round(value), floor(value) or ceil(value). Read an Int from text with text.parse_int().",
                        self.raw_text(expr.span)
                            .map(|text| (expr.span.merge(ty.span), format!("floor({text})"))),
                    ),
                    _ => (
                        "A value keeps its type. Read a model from text with json.decode(\"Model\", text).",
                        None,
                    ),
                };
                self.habit(
                    "There is no 'as' to change the type of a value",
                    word,
                    hint,
                    fix,
                );
                let span = expr.span.merge(ty.span);
                let value = std::mem::replace(
                    expr,
                    Expr {
                        kind: ExprKind::Int(0),
                        span,
                    },
                );
                *expr = match foreign_type(&name).unwrap_or(&name) {
                    "String" => call(value, "to_string", Vec::new(), span),
                    "Int" => Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(Expr {
                                kind: ExprKind::Ident("floor".into()),
                                span: word,
                            }),
                            args: vec![CallArg {
                                name: None,
                                name_span: None,
                                span: value.span,
                                value,
                            }],
                        },
                        span,
                    },
                    _ => value,
                };
                return true;
            }
        }
        // println!(...)
        if matches!(expr.kind, ExprKind::Ident(_))
            && self.check(&TokenKind::Bang)
            && self.same_line(0)
            && expr.span.end == self.peek().span.start
            && matches!(
                self.peek_nth(1).kind,
                TokenKind::LParen | TokenKind::LBracket
            )
            && self.touching(0, 1)
        {
            let bang = self.advance().span;
            self.habit(
                "There are no macros",
                bang,
                "Call the function without '!'.",
                Some((bang, String::new())),
            );
            return true;
        }
        false
    }

    /// `items[1:3]`, after the first index.
    pub(in crate::parser) fn foreign_slice(
        &mut self,
        object: &Expr,
        first: Option<Expr>,
        open: Span,
    ) -> Option<Expr> {
        let colon = self.advance().span;
        let last = if self.check(&TokenKind::RBracket) {
            None
        } else {
            Some(self.parse_expr()?)
        };
        let end = self.expect(&TokenKind::RBracket, "']'")?.span;
        let start = first.unwrap_or(Expr {
            kind: ExprKind::Int(0),
            span: colon,
        });
        let from = match start.kind {
            ExprKind::Int(0) => Some("0".to_owned()),
            _ => self.raw_text(start.span),
        };
        let to = match &last {
            Some(last) => self.raw_text(last.span).map(|text| format!(", {text}")),
            None => Some(String::new()),
        };
        let fix = from
            .zip(to)
            .map(|(from, to)| (open.merge(end), format!(".slice({from}{to})")));
        self.habit(
            "There is no 'items[from:to]'",
            open.merge(end),
            "Take a part with items.slice(from, to). It works on lists and on text.",
            fix,
        );
        let mut args = vec![start];
        args.extend(last);
        Some(call(object.clone(), "slice", args, object.span.merge(end)))
    }

    /// Whether the next item is `...value`.
    pub(in crate::parser) fn at_spread(&self) -> bool {
        self.check(&TokenKind::DotDot)
            && self.peek_nth(1).kind == TokenKind::Dot
            && self.touching(0, 1)
    }

    /// `[...a, b]`, once the list is known to have a spread. `items` are the values
    /// before it.
    pub(in crate::parser) fn foreign_list_spread(
        &mut self,
        open: Span,
        items: Vec<Expr>,
    ) -> Option<Expr> {
        let mark = self.peek().span.merge(self.peek_nth(1).span);
        // Each part is a list: the ones spread and the runs of values between them.
        let mut parts: Vec<Expr> = Vec::new();
        let mut run = items;
        let flush = |run: &mut Vec<Expr>, parts: &mut Vec<Expr>| {
            if let (Some(first), Some(last)) = (run.first(), run.last()) {
                let span = first.span.merge(last.span);
                parts.push(Expr {
                    kind: ExprKind::List(std::mem::take(run)),
                    span,
                });
            }
        };
        while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
            if self.at_spread() {
                self.advance_past(1);
                flush(&mut run, &mut parts);
                parts.push(self.parse_expr()?);
            } else {
                run.push(self.parse_expr()?);
            }
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        flush(&mut run, &mut parts);
        let end = self.expect(&TokenKind::RBracket, "']'")?.span;
        let span = open.merge(end);
        let mut text = String::new();
        let mut known = true;
        for (index, part) in parts.iter().enumerate() {
            let Some(raw) = self.raw_text(part.span) else {
                known = false;
                break;
            };
            // A list written here is a run of values; one that was spread already
            // carries its own brackets.
            let raw = if matches!(part.kind, ExprKind::List(_)) && !raw.starts_with('[') {
                format!("[{raw}]")
            } else {
                raw
            };
            if index == 0 {
                known = takes_a_method(part);
                text = raw;
            } else {
                text = format!("{text}.concat({raw})");
            }
        }
        self.habit(
            "There is no '...' to spread a list",
            mark,
            "Join lists with first.concat(second). A single value goes in brackets: items.concat([value]).",
            known.then_some((span, text)),
        );
        let mut parts = parts.into_iter();
        let first = parts.next()?;
        Some(parts.fold(first, |all, part| call(all, "concat", vec![part], span)))
    }

    /// `{a: 1, b: 2}` with its keys in quotes.
    pub(in crate::parser) fn quote_map_keys(&self) -> Option<(Span, String)> {
        let close = self.closing(0)?;
        let whole = self.peek().span.merge(self.peek_nth(close).span);
        let mut text = self.raw_text(whole)?;
        let mut depth = 0usize;
        let mut keys = Vec::new();
        for offset in 0..close {
            match self.peek_nth(offset).kind {
                TokenKind::LParen | TokenKind::LBrace | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBrace | TokenKind::RBracket => depth -= 1,
                _ => {}
            }
            let starts_entry = matches!(
                self.peek_nth(offset).kind,
                TokenKind::LBrace | TokenKind::Comma
            );
            if depth == 1
                && starts_entry
                && self.word_at(offset + 1).is_some()
                && self.peek_nth(offset + 2).kind == TokenKind::Colon
            {
                keys.push(self.peek_nth(offset + 1).span);
            }
        }
        for key in keys.iter().rev() {
            text.insert(key.end - whole.start, '"');
            text.insert(key.start - whole.start, '"');
        }
        Some((whole, text))
    }

    /// `{ ...user, name: "Ana" }`: a copy of a record with some fields changed.
    pub(in crate::parser) fn foreign_record_spread(&mut self) -> Option<Expr> {
        let open = self.advance().span;
        let mark = self.peek().span.merge(self.peek_nth(1).span);
        self.advance_past(1);
        let record = self.parse_expr()?;
        self.eat(&TokenKind::Comma);
        let first = self.peek().span;
        let mut args = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            let (name, name_span) = self.expect_ident("field name")?;
            self.expect(&TokenKind::Colon, "':'")?;
            let value = self.parse_expr()?;
            args.push(CallArg {
                name: Some(name),
                name_span: Some(name_span),
                span: name_span.merge(value.span),
                value,
            });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        let span = open.merge(end);
        let fix = args.last().and_then(|last| {
            let fields = self.raw_text(first.merge(last.span))?;
            let record = self.raw_text(record.span)?;
            Some((span, format!("{record}.with({fields})")))
        });
        self.habit(
            "There is no '...' to copy a record",
            mark,
            "Copy it and change some fields with record.with(field: value).",
            fix,
        );
        Some(Expr {
            kind: ExprKind::Call {
                callee: Box::new(Expr {
                    span: record.span,
                    kind: ExprKind::Field {
                        object: Box::new(record),
                        field: "with".into(),
                    },
                }),
                args,
            },
            span,
        })
    }

    /// A function value written as in Rust, Python, Go, PHP or Swift.
    pub(in crate::parser) fn foreign_lambda(&mut self) -> Option<Option<Expr>> {
        let start = self.peek().span;
        let mut names: Vec<String> = Vec::new();
        match self.peek_kind() {
            // |a, b| value
            TokenKind::OrOr => {
                self.advance();
            }
            TokenKind::Pipe => {
                self.advance();
                while !self.check(&TokenKind::Pipe) {
                    let name = self.word_at(0)?.to_owned();
                    self.advance();
                    names.push(name);
                    if self.eat(&TokenKind::Colon).is_some() && self.parse_type().is_none() {
                        return Some(None);
                    }
                    if self.eat(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                if self.expect(&TokenKind::Pipe, "'|'").is_none() {
                    return Some(None);
                }
            }
            // fn(a) { value }, and (a: Int) => value
            TokenKind::Fn | TokenKind::LParen => {
                let typed = self.check(&TokenKind::LParen);
                let open = usize::from(!typed);
                if self.peek_nth(open).kind != TokenKind::LParen {
                    return None;
                }
                let close = self.closing(open)?;
                if typed
                    && !(self.peek_nth(close + 1).kind == TokenKind::FatArrow
                        && self.word_at(1).is_some()
                        && self.peek_nth(2).kind == TokenKind::Colon)
                {
                    return None;
                }
                self.advance_past(open);
                while !self.check(&TokenKind::RParen) {
                    let Some(name) = self.word_at(0).map(str::to_owned) else {
                        self.expect_ident("parameter name");
                        return Some(None);
                    };
                    self.advance();
                    names.push(name);
                    if (self.eat(&TokenKind::Colon).is_some() || self.word_at(0).is_some())
                        && self.parse_type().is_none()
                    {
                        return Some(None);
                    }
                    if self.eat(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen, "')'")?;
                if self.eat(&TokenKind::Arrow).is_some() && self.parse_type().is_none() {
                    return Some(None);
                }
                self.eat(&TokenKind::FatArrow);
            }
            // lambda a, b: value
            TokenKind::Ident(word)
                if word == "lambda"
                    && matches!(
                        self.peek_nth(1).kind,
                        TokenKind::Ident(_) | TokenKind::Colon
                    ) =>
            {
                self.advance();
                while let Some(name) = self.word_at(0).map(str::to_owned) {
                    self.advance();
                    names.push(name);
                    if self.eat(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                if self.expect(&TokenKind::Colon, "':'").is_none() {
                    return Some(None);
                }
            }
            // { a in value }
            TokenKind::LBrace
                if self.word_at(1).is_some()
                    && matches!(self.peek_nth(2).kind, TokenKind::In | TokenKind::Arrow) =>
            {
                let name = self.word_at(1)?.to_owned();
                self.advance_past(2);
                let value = self.parse_expr();
                let end = self.expect(&TokenKind::RBrace, "'}'").map(|t| t.span);
                let (Some(value), Some(end)) = (value, end) else {
                    return Some(None);
                };
                let span = start.merge(end);
                let fix = self
                    .raw_text(value.span)
                    .map(|text| (span, format!("({name}) => {text}")));
                self.habit(
                    "A function value is written with '=>'",
                    span,
                    "Write (a, b) => value, or (a) => { ... } for several lines.",
                    fix,
                );
                return Some(Some(Expr {
                    kind: ExprKind::Lambda {
                        params: vec![name],
                        body: Box::new(value),
                    },
                    span,
                }));
            }
            _ => return None,
        }
        let head = start.merge(Span::new(self.peek().span.start, self.peek().span.start));
        let written = self
            .tokens
            .get(self.pos.wrapping_sub(1))
            .map_or(head, |t| start.merge(t.span));
        self.habit(
            "A function value is written with '=>', and its parameters have no types",
            written,
            "Write (a, b) => value, or (a) => { ... } for several lines.",
            Some((head, format!("({}) => ", names.join(", ")))),
        );
        Some(self.lambda_body(start, names))
    }

    /// `() => count += 1`: a change is a statement, so it goes between braces.
    pub(in crate::parser) fn foreign_lambda_assignment(&mut self, target: Expr) -> Option<Expr> {
        let op = match self.peek_kind() {
            TokenKind::Eq => None,
            TokenKind::PlusEq => Some(BinaryOp::Add),
            TokenKind::MinusEq => Some(BinaryOp::Sub),
            TokenKind::StarEq => Some(BinaryOp::Mul),
            TokenKind::SlashEq => Some(BinaryOp::Div),
            _ => return Some(target),
        };
        let operator = self.advance().span;
        let value = self.parse_expr()?;
        let span = target.span.merge(value.span);
        let fix = self
            .raw_text(span)
            .map(|text| (span, format!("{{ {text} }}")));
        self.habit(
            "A change goes between braces",
            operator,
            "Write () => { count = count + 1 }.",
            fix,
        );
        let value = match op {
            Some(op) => Expr {
                kind: ExprKind::Binary {
                    left: Box::new(target.clone()),
                    op,
                    right: Box::new(value),
                },
                span,
            },
            None => value,
        };
        Some(Expr {
            kind: ExprKind::Block(Block {
                stmts: vec![Stmt::Assign {
                    target,
                    value,
                    span,
                }],
                span,
            }),
            span,
        })
    }

    /// A word that starts an expression in other languages, such as `new` or `switch`.
    pub(in crate::parser) fn foreign_expr_word(&mut self) -> Option<Option<Expr>> {
        let word = self.word_at(0)?.to_owned();
        let span = self.peek().span;
        match word.as_str() {
            "new" if self.word_at(1).is_some() && self.same_line(1) => {
                self.advance();
                let gap = Span::new(span.start, self.peek().span.start);
                self.habit(
                    "There is no 'new'",
                    span,
                    "Create a value with its name: User(name: \"Ana\").",
                    Some((gap, String::new())),
                );
                Some(self.parse_primary())
            }
            "console" | "System" | "fmt"
                if self.peek_nth(1).kind == TokenKind::Dot
                    && matches!(
                        self.word_at(2),
                        Some(
                            "log"
                                | "info"
                                | "warn"
                                | "error"
                                | "debug"
                                | "out"
                                | "Println"
                                | "Printf"
                        )
                    )
                    && !self.declares(&word) =>
            {
                let mut last = 2;
                // System.out.println
                while self.peek_nth(last + 1).kind == TokenKind::Dot
                    && self.word_at(last + 2).is_some()
                {
                    last += 2;
                }
                let whole = span.merge(self.peek_nth(last).span);
                self.advance_past(last);
                self.habit(
                    format!("There is no '{word}'"),
                    whole,
                    "Use print(value). Several values: print(a, b).",
                    Some((whole, "print".into())),
                );
                Some(Some(Expr {
                    kind: ExprKind::Ident("print".into()),
                    span: whole,
                }))
            }
            "typeof" | "instanceof" if self.begins_value(1) && self.same_line(1) => {
                self.habit(
                    format!("There is no '{word}'"),
                    span,
                    "The type of a value is known before the program runs. For a value with several forms, declare an 'enum' and use 'match'.",
                    None,
                );
                Some(None)
            }
            "switch" | "when" | "case" if self.starts_foreign_match() => {
                let arms_open = (1..self.tokens.len() - self.pos)
                    .find(|&i| self.peek_nth(i).kind == TokenKind::LBrace)?;
                if matches!(self.word_at(arms_open + 1), Some("case" | "default")) {
                    self.habit(
                        format!("Use 'match' instead of '{word}'"),
                        span,
                        "Write match value { 1 => a  2 => b  _ => c }. Each arm gives one value and there is no break.",
                        None,
                    );
                    let close = self.closing(arms_open)?;
                    self.advance_past(close);
                    return Some(None);
                }
                self.habit(
                    format!("Use 'match' instead of '{word}'"),
                    span,
                    "Write match value { 1 => a  _ => b }.",
                    Some((span, "match".into())),
                );
                Some(self.parse_match())
            }
            "try" if self.peek_nth(1).kind == TokenKind::LBrace => {
                self.habit(
                    "There are no exceptions, so there is no 'try'",
                    span,
                    "A function that can fail returns Result<T, String>. Read it with match call() { ok(v) => ...  err(e) => ... }, or pass the error on with call()?.",
                    None,
                );
                let close = self.closing(1)?;
                self.advance_past(close);
                while matches!(
                    self.word_at(0),
                    Some("catch" | "except" | "finally" | "rescue")
                ) {
                    let open = (1..self.tokens.len() - self.pos).find(|&i| {
                        matches!(self.peek_nth(i).kind, TokenKind::LBrace | TokenKind::Eof)
                    })?;
                    let close = self.closing(open)?;
                    self.advance_past(close);
                }
                Some(None)
            }
            _ => None,
        }
    }

    /// Whether the file gives this name to a value of its own.
    fn declares(&self, name: &str) -> bool {
        self.tokens
            .windows(2)
            .any(|pair| match (&pair[0].kind, &pair[1].kind) {
                (TokenKind::Let | TokenKind::Mut | TokenKind::For, TokenKind::Ident(n))
                | (TokenKind::Ident(n), TokenKind::Colon | TokenKind::FatArrow) => n == name,
                _ => false,
            })
    }

    /// `switch value {` or `switch (value) {`, and not a call to a function with that name.
    fn starts_foreign_match(&self) -> bool {
        if !self.same_line(1) {
            return false;
        }
        if self.peek_nth(1).kind == TokenKind::LParen {
            return self
                .closing(1)
                .is_some_and(|close| self.peek_nth(close + 1).kind == TokenKind::LBrace);
        }
        self.begins_value(1)
            && (2..self.tokens.len() - self.pos)
                .take_while(|&i| self.same_line(i))
                .any(|i| self.peek_nth(i).kind == TokenKind::LBrace)
    }

    /// `/pattern/` at the start of a value.
    pub(in crate::parser) fn foreign_regex(&mut self) {
        let span = self.peek().span;
        self.habit(
            "There are no regular expressions",
            span,
            "Look inside a text with contains, starts_with and ends_with. Change it with replace, split and slice.",
            None,
        );
    }

    // ---- Statements ----
}
