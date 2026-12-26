//! What goes in a view: tags, state, and values between braces.

use super::*;

impl Parser {
    /// Something other than a declaration in the body of a view. Returns the nodes when
    /// it is what the view should draw.
    pub(in crate::parser) fn foreign_view_member(&mut self, view: &str) -> Option<Vec<UiNode>> {
        let token = self.peek().clone();
        let start = token.span;
        match &token.kind {
            TokenKind::Let => {
                let mutable = self.peek_nth(1).kind == TokenKind::Mut;
                let at = if mutable { 2 } else { 1 };
                self.superseded.push(start);
                if self.word_at(at).is_none() {
                    self.advance_past(at - 1);
                    self.foreign_destructuring();
                    self.skip_line();
                    return None;
                }
                let fix = start.merge(self.peek_nth(at - 1).span);
                self.habit(
                    format!("A variable of view '{view}' starts with 'state'"),
                    fix,
                    "Write 'state count: Int = 0' for a value that changes, or 'derived total = price * count' for one computed from others.",
                    Some((fix, "state".into())),
                );
                self.skip_line();
                None
            }
            TokenKind::Return
            | TokenKind::Ident(_)
            | TokenKind::If
            | TokenKind::For
            | TokenKind::Match => {
                let returned = self.eat(&TokenKind::Return).is_some();
                let looks_like_ui = !matches!(token.kind, TokenKind::Ident(_))
                    || token.kind == TokenKind::Ident(String::new())
                    || matches!(&token.kind, TokenKind::Ident(w) if w.starts_with(char::is_uppercase));
                if !looks_like_ui {
                    return self.unknown_view_member(view);
                }
                let wrapped = returned && self.check(&TokenKind::LParen);
                if wrapped {
                    self.advance();
                }
                let first = self.peek().span;
                let mut nodes = Vec::new();
                while !matches!(
                    self.peek_kind(),
                    TokenKind::RBrace | TokenKind::RParen | TokenKind::Eof
                ) {
                    match self.parse_ui_node() {
                        Some(node) => nodes.push(node),
                        None => break,
                    }
                }
                let last = self
                    .tokens
                    .get(self.pos.wrapping_sub(1))
                    .map_or(first, |t| t.span);
                if wrapped {
                    self.eat(&TokenKind::RParen);
                }
                let fix = self
                    .raw_text(first.merge(last))
                    .filter(|_| !wrapped && !nodes.is_empty())
                    .map(|text| (start.merge(last), format!("render {{\n    {text}\n  }}")));
                if nodes.is_empty() {
                    return None;
                }
                self.habit(
                    format!("What view '{view}' shows goes inside 'render'"),
                    start,
                    format!("Write 'view {view}() {{ render {{ Text(\"Hello\") }} }}'."),
                    fix,
                );
                Some(nodes)
            }
            _ => self.unknown_view_member(view),
        }
    }

    fn unknown_view_member(&mut self, view: &str) -> Option<Vec<UiNode>> {
        let token = self.advance();
        let mut diagnostic = Diagnostic::error(
            "E0014",
            "syntax",
            format!(
                "Unexpected {} inside view '{view}'. Expected 'state', 'derived', 'on_mount', 'on_live', 'fn', or 'render'",
                token.kind.describe(),
            ),
            token.span,
        );
        if matches!(&token.kind, TokenKind::Ident(w) if w == "useEffect" || w == "onMounted" || w == "onMount")
        {
            diagnostic =
                diagnostic.with_hint("Run code when the view opens with 'on_mount { ... }'.");
        } else {
            diagnostic = diagnostic.with_hint(
                "Put values in 'state', code in 'fn' or 'on_mount', and what it shows in 'render { ... }'.",
            );
        }
        self.diagnostics.push(diagnostic);
        self.skip_line();
        None
    }

    /// Skips to the next line outside every bracket opened on this one, or to the brace
    /// that closes the block.
    pub(super) fn skip_line(&mut self) {
        let mut depth = 0usize;
        let mut first = true;
        while !self.check(&TokenKind::Eof) {
            if depth == 0 && !first && self.peek().newline_before {
                return;
            }
            match self.peek_kind() {
                TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RBrace if depth == 0 => return,
                TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1)
                }
                _ => {}
            }
            self.skipped = true;
            first = false;
            self.advance();
        }
    }

    /// `done && Text("a")`, `done ? Text("a") : Text("b")`, `items.map(x => Text(x))` and
    /// tags, where render expects an element.
    pub(in crate::parser) fn foreign_ui_node(&mut self) -> Option<Option<UiNode>> {
        let start = self.peek().span;
        let is_element = |token: &TokenKind| matches!(token, TokenKind::Ident(w) if w.starts_with(char::is_uppercase));
        // <Text>Hello</Text>
        if self.check(&TokenKind::Lt) {
            self.diagnostics.push(
                Diagnostic::error("E0017", "syntax", "There are no tags in a view", start)
                    .with_hint(
                    "Write Text(\"Hello\"), or Column { Text(\"Hello\") } to put things inside.",
                ),
            );
            let mut depth = 0usize;
            while !self.check(&TokenKind::Eof) {
                match self.peek_kind() {
                    TokenKind::LBrace => depth += 1,
                    TokenKind::RBrace if depth == 0 => break,
                    TokenKind::RBrace => depth -= 1,
                    _ => {}
                }
                self.skipped = true;
                self.advance();
            }
            // The caller moves on by one token when it gets nothing.
            self.pos = self.pos.saturating_sub(1);
            return Some(None);
        }
        // {done && Text("a")}
        if self.check(&TokenKind::LBrace) {
            let close = self.closing(0)?;
            let whole = start.merge(self.peek_nth(close).span);
            let inner = self.peek_nth(1).span.merge(self.peek_nth(close - 1).span);
            let fix = self
                .raw_text(inner)
                .filter(|_| close > 1)
                .map(|text| (whole, text));
            self.habit(
                "Code in render needs no braces around it",
                start,
                "Write 'if done { ... }' or 'for item in items { ... }' directly.",
                fix,
            );
            self.advance();
            let node = self.parse_ui_node();
            if self.check(&TokenKind::RBrace) {
                self.advance();
            }
            return Some(node);
        }
        // let total = price * count
        if self.check(&TokenKind::Let) {
            let from = self.pos;
            let Some(Stmt::Let {
                name,
                name_span,
                value,
                span,
                ..
            }) = self.parse_stmt()
            else {
                return Some(None);
            };
            let words = start.merge(self.tokens[from + 1].span);
            self.habit(
                "render only draws, so it has no 'let'",
                if self.tokens[from + 1].kind == TokenKind::Mut { words } else { start },
                format!("Declare it above 'render': 'derived {name} = ...'. It follows the state on its own."),
                None,
            );
            self.derived.push(DerivedDecl {
                name,
                name_span,
                expr: value,
                span,
            });
            return Some(self.parse_ui_node_or_end());
        }
        if !matches!(self.peek_kind(), TokenKind::Ident(_) | TokenKind::Bang)
            || is_element(self.peek_kind())
        {
            return None;
        }
        // items.map(item => Text(item))
        if self.word_at(0).is_some() {
            let mut at = 0;
            while self.peek_nth(at + 1).kind == TokenKind::Dot && self.word_at(at + 2).is_some() {
                at += 2;
            }
            if at > 0
                && self.word_at(at) == Some("map")
                && self.peek_nth(at + 1).kind == TokenKind::LParen
            {
                let wrapped = self.peek_nth(at + 2).kind == TokenKind::LParen;
                let name_at = at + 2 + usize::from(wrapped);
                let arrow = name_at + 1 + usize::from(wrapped);
                if self.peek_nth(arrow).kind == TokenKind::FatArrow {
                    let name = self.word_at(name_at)?.to_owned();
                    let list_span = start.merge(self.peek_nth(at - 2).span);
                    let close = self.closing(at + 1)?;
                    let whole = start.merge(self.peek_nth(close).span);
                    let list_end = self.pos + at - 1;
                    // Read 'items' on its own, up to the '.map'.
                    let kept = std::mem::replace(&mut self.tokens[list_end].kind, TokenKind::Semi);
                    let iter = self.parse_expr();
                    self.tokens[list_end].kind = kept;
                    let iter = iter?;
                    self.pos = list_end;
                    self.advance_past(arrow - at + 1);
                    let braces = matches!(self.peek_kind(), TokenKind::LParen | TokenKind::LBrace);
                    if braces {
                        self.advance();
                        self.eat(&TokenKind::Return);
                    }
                    let Some(node) = self.parse_ui_node() else {
                        return Some(None);
                    };
                    let body = crate::parser::ui_node_span(&node);
                    if braces {
                        self.advance();
                    }
                    self.expect(&TokenKind::RParen, "')'")?;
                    let fix = self
                        .raw_text(list_span)
                        .zip(self.raw_text(body))
                        .map(|(list, item)| (whole, format!("for {name} in {list} {{ {item} }}")));
                    self.habit(
                        "render draws a list with 'for'",
                        whole,
                        "Write 'for item in items { Text(item) }'.",
                        fix,
                    );
                    return Some(Some(UiNode::For {
                        var: name,
                        iter,
                        body: vec![node],
                        span: whole,
                    }));
                }
            }
        }
        // condition && Element, and condition ? Element : Element
        let mut depth = 0usize;
        for offset in 1..self.tokens.len().saturating_sub(self.pos) {
            let token = self.peek_nth(offset);
            if token.newline_before || token.kind == TokenKind::Eof {
                return None;
            }
            match token.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket if depth > 0 => depth -= 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::LBrace | TokenKind::RBrace => {
                    return None
                }
                TokenKind::AndAnd | TokenKind::Question
                    if depth == 0 && is_element(&self.peek_nth(offset + 1).kind) =>
                {
                    let ternary = token.kind == TokenKind::Question;
                    let operator = token.span;
                    let at = self.pos + offset;
                    let kept = std::mem::replace(&mut self.tokens[at].kind, TokenKind::Semi);
                    let cond = self.parse_expr();
                    self.tokens[at].kind = kept;
                    let cond = cond?;
                    self.pos = at;
                    self.advance();
                    let then = self.parse_ui_node()?;
                    let other = if ternary {
                        self.expect(&TokenKind::Colon, "':'")?;
                        // ': null' draws nothing.
                        if matches!(self.peek_kind(), TokenKind::Ident(w) if w == "None") {
                            let nothing = self.advance().span;
                            self.superseded.push(nothing);
                            None
                        } else {
                            Some(self.parse_ui_node()?)
                        }
                    } else {
                        None
                    };
                    let end = self
                        .tokens
                        .get(self.pos.wrapping_sub(1))
                        .map_or(operator, |t| t.span);
                    let whole = start.merge(end);
                    let fix = self
                        .raw_text(cond.span)
                        .zip(self.raw_text(crate::parser::ui_node_span(&then)))
                        .and_then(|(c, a)| {
                            let tail = match &other {
                                Some(node) => {
                                    format!(
                                        " else {{ {} }}",
                                        self.raw_text(crate::parser::ui_node_span(node))?
                                    )
                                }
                                None => String::new(),
                            };
                            Some((whole, format!("if {c} {{ {a} }}{tail}")))
                        });
                    self.habit(
                        "render chooses what to draw with 'if'",
                        operator,
                        "Write 'if done { Text(\"Ready\") } else { Spinner() }'.",
                        fix,
                    );
                    return Some(Some(UiNode::If {
                        cond,
                        then_nodes: vec![then],
                        else_nodes: other.into_iter().collect(),
                        span: whole,
                    }));
                }
                _ => {}
            }
        }
        None
    }

    /// The next element, or nothing at the end of the block. The caller skips one token
    /// when it gets nothing, so the brace that closes the block has to stay.
    fn parse_ui_node_or_end(&mut self) -> Option<UiNode> {
        if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            self.pos = self.pos.saturating_sub(1);
            return None;
        }
        self.parse_ui_node()
    }

    /// The hint for an element that render does not know how to draw.
    pub(in crate::parser) fn foreign_ui_hint(&self) -> Option<&'static str> {
        match self.peek_kind() {
            TokenKind::AndAnd => {
                Some("Show something only when a condition is true with 'if condition { Text(\"Hello\") }'.")
            }
            TokenKind::StringLit(_) => Some("Show a text with Text(\"Hello\")."),
            TokenKind::Return => Some("render needs no 'return'. Write the elements one after another."),
            _ => None,
        }
    }
}

/// The component to use for an HTML tag or a name from another library.
pub(crate) fn foreign_component(tag: &str) -> Option<(&'static str, &'static str)> {
    // The component, and what to say when a plain replacement is not enough.
    Some(match tag {
        "div" | "section" | "main" | "article" | "VStack" | "Box" | "Container" | "View"
        | "Stack" | "Flex" => (
            "Column",
            "Column puts its children one below another, and Row side by side.",
        ),
        "HStack" => (
            "Row",
            "Row puts its children side by side, and Column one below another.",
        ),
        "p" | "span" | "label" | "Label" | "Paragraph" | "small" => {
            ("Text", "Write Text(\"Hello\").")
        }
        "h1" | "h2" | "h3" | "Title" | "Header" => (
            "Heading",
            "Write Heading(\"Title\"), or Heading(\"Title\", level: 2).",
        ),
        "button" | "TouchableOpacity" | "Pressable" => {
            ("Button", "Write Button(label: \"Save\", on_click: save).")
        }
        "input" | "TextField" | "TextInput" => (
            "Input",
            "Write Input(value: bind name) with a 'state name: String = \"\"'.",
        ),
        "textarea" | "TextArea" => ("Textarea", "Write Textarea(value: bind text)."),
        "img" | "Img" => (
            "Image",
            "Write Image(src: \"/photo.png\", alt: \"What it shows\").",
        ),
        "a" | "Anchor" => ("Link", "Write Link(label: \"Read more\", to: \"/about\")."),
        "select" | "Dropdown" => (
            "Select",
            "Write Select(value: bind choice, options: [\"a\", \"b\"]).",
        ),
        "hr" => ("Divider", "Write Divider()."),
        "table" => ("Table", "Write Table with its rows."),
        "Loading" | "Loader" => ("Spinner", "Write Spinner()."),
        "Dialog" => ("Modal", "Write Modal(open: bind shown) { ... }."),
        _ => return None,
    })
}
