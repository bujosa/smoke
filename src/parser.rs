mod app;
mod habits;
mod simple;
mod theme;

use crate::ast::*;
use crate::diagnostic::Diagnostic;
use crate::lexer::{Lexer, Token, TokenKind};
use crate::span::Span;

pub(crate) use habits::{foreign_component, foreign_type, foreign_type_hint};

pub fn parse(source: &str) -> (Program, Vec<Diagnostic>) {
    parse_with_offset(source, 0)
}

pub fn parse_with_offset(source: &str, base_offset: usize) -> (Program, Vec<Diagnostic>) {
    let (tokens, mut diagnostics) = Lexer::new_with_offset(source, base_offset).tokenize();
    let mut parser = Parser {
        tokens,
        pos: 0,
        diagnostics: Vec::new(),
        skipped: false,
        source: source.to_string(),
        base_offset,
        superseded: Vec::new(),
        derived: Vec::new(),
    };
    // After a text that never ends, the rest of the file reads inside out.
    if diagnostics.iter().any(|d| d.code == "E0003") {
        diagnostics.retain(|d| matches!(d.code.as_str(), "E0001" | "E0003"));
        return (
            Program {
                unparsed: true,
                ..Program::default()
            },
            diagnostics,
        );
    }
    let program = parser.parse_program();
    diagnostics.retain(|d| {
        !parser
            .superseded
            .iter()
            .any(|s| s.start <= d.span.start && d.span.end <= s.end)
    });
    diagnostics.extend(parser.diagnostics);
    keep_first_syntax_error_per_line(source, base_offset, &mut diagnostics);
    (program, diagnostics)
}

/// Reads a type written by `Ty::display`, or nothing when it has open parts.
pub(crate) fn parse_type_text(text: &str) -> Option<TypeExpr> {
    let (tokens, _) = Lexer::new(text).tokenize();
    let mut parser = Parser {
        tokens,
        pos: 0,
        diagnostics: Vec::new(),
        skipped: false,
        source: String::new(),
        base_offset: 0,
        superseded: Vec::new(),
        derived: Vec::new(),
    };
    let ty = parser.parse_type()?;
    parser.check(&TokenKind::Eof).then_some(ty)
}

/// The implicit entry point of a script: its top-level statements, in order.
/// `start` is the first token, used as the name so diagnostics point at real text.
pub(crate) fn script_main(stmts: Vec<Stmt>, start: Span, span: Span) -> FnDecl {
    FnDecl {
        type_params: Vec::new(),
        name: "main".into(),
        name_span: start,
        params: vec![],
        return_type: None,
        uses: vec![],
        uses_span: None,
        header_end_span: start,
        requires: vec![],
        ensures: vec![],
        body: Block { stmts, span },
        extern_from: None,
        http_route: None,
        http_hook: None,
        middlewares: Vec::new(),
        schedule: None,
        rate_limit_rpm: None,
        cache_ttl_secs: None,
        worker_topic: None,
        worker_retries: None,
        impl_target: None,
        impl_trait: None,
        impl_method: None,
        has_self: false,
        span,
    }
}

pub(crate) fn main_with_statements(span: Span) -> Diagnostic {
    Diagnostic::error(
        "E0100",
        "semantic",
        "This file has both 'fn main' and statements outside it",
        span,
    )
    .with_hint("Keep one starting point. Move these statements into 'fn main', or delete 'fn main' and call what it did from here.")
}

/// Later syntax errors on a line are almost always echoes of the first one.
fn keep_first_syntax_error_per_line(source: &str, base: usize, diagnostics: &mut Vec<Diagnostic>) {
    if diagnostics.len() < 2 {
        return;
    }
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_of =
        |offset: usize| line_starts.partition_point(|&s| s <= offset.saturating_sub(base));
    let mut seen = std::collections::HashSet::new();
    let mut order: Vec<usize> = (0..diagnostics.len()).collect();
    order.sort_by_key(|&i| diagnostics[i].span.start);
    let mut drop = vec![false; diagnostics.len()];
    for i in order {
        let d = &diagnostics[i];
        let echo = !seen.insert(line_of(d.span.start));
        if d.category == "syntax" && echo {
            drop[i] = true;
        }
    }
    let mut index = 0;
    diagnostics.retain(|_| {
        index += 1;
        !drop[index - 1]
    });
}

/// Words that mean something in other languages and have a direct equivalent here.
fn foreign_word_hint(kind: &TokenKind) -> Option<&'static str> {
    let TokenKind::Ident(word) = kind else {
        return None;
    };
    Some(match word.as_str() {
        "and" => "Use '&&' instead of 'and'.",
        "or" => "Use '||' instead of 'or'.",
        "not" => "Use '!' instead of 'not'.",
        "elif" | "elsif" | "elseif" => "Write 'else if'.",
        "then" | "do" => "Blocks use braces: if condition { ... }",
        _ => return None,
    })
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    diagnostics: Vec<Diagnostic>,
    /// Set when error recovery skipped tokens.
    skipped: bool,
    /// The text being parsed and where it starts among all loaded files.
    source: String,
    base_offset: usize,
    /// Where a parser message already explains what the lexer reported.
    superseded: Vec<Span>,
    /// Values that a view declares with 'let' inside its render.
    derived: Vec<DerivedDecl>,
}

impl Parser {
    /// Source text of a span on one line, or nothing when it is not at hand.
    fn text_of(&self, span: Span) -> String {
        let start = span.start.wrapping_sub(self.base_offset);
        let end = span.end.wrapping_sub(self.base_offset);
        let text = self.source.get(start..end).unwrap_or_default();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_nth(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, kind: &TokenKind) -> bool {
        self.peek_kind() == kind
    }

    fn eat(&mut self, kind: &TokenKind) -> Option<Token> {
        if self.check(kind) {
            Some(self.advance())
        } else {
            None
        }
    }

    fn expect(&mut self, kind: &TokenKind, label: &str) -> Option<Token> {
        if self.check(kind) {
            Some(self.advance())
        } else {
            let tok = self.peek().clone();
            let mut diag = Diagnostic::error(
                "E0010",
                "syntax",
                format!("Expected {}, found {}", label, tok.kind.describe()),
                tok.span,
            );
            if let Some(hint) = foreign_word_hint(&tok.kind) {
                diag = diag.with_hint(hint);
            } else if self.after_open_text() {
                diag = diag.with_hint(
                    "A quote inside {...} ends the text. Write \\\" for a quote inside the braces, or keep the value in a 'let' first.",
                );
            }
            self.diagnostics.push(diag);
            None
        }
    }

    /// A pattern names the single value of a variant: `Circle(r)`, never `Rect(w, h)`.
    fn one_binding(&mut self) -> Option<()> {
        if !self.check(&TokenKind::Comma) {
            return Some(());
        }
        self.diagnostics.push(
            Diagnostic::error(
                "E0010",
                "syntax",
                "A pattern names the one value of a variant, and this one lists several",
                self.peek().span,
            )
            .with_hint(
                "Name the whole value and read its fields: 'Rect(d) => d.width * d.height'.",
            ),
        );
        None
    }

    /// The previous token is a text that stops inside "{...}" and touches this token,
    /// as in `"{greet("Ana")}"`.
    fn after_open_text(&self) -> bool {
        let Some(before) = self.pos.checked_sub(1).and_then(|i| self.tokens.get(i)) else {
            return false;
        };
        let TokenKind::StringLit(text) = &before.kind else {
            return false;
        };
        before.span.end == self.peek().span.start
            && text
                .rfind('{')
                .is_some_and(|open| !text[open..].contains('}'))
    }

    /// Accepts an identifier or contextual keyword when used as a `name: value` argument/prop label.
    fn peek_named_label(&self) -> Option<String> {
        match self.peek_kind() {
            TokenKind::Ident(s) => Some(s.clone()),
            TokenKind::Model => Some("model".to_string()),
            TokenKind::State => Some("state".to_string()),
            TokenKind::Route => Some("route".to_string()),
            TokenKind::View => Some("view".to_string()),
            TokenKind::Service => Some("service".to_string()),
            TokenKind::Test => Some("test".to_string()),
            TokenKind::Enum => Some("enum".to_string()),
            TokenKind::Derived => Some("derived".to_string()),
            TokenKind::Render => Some("render".to_string()),
            TokenKind::Where => Some("where".to_string()),
            TokenKind::Import => Some("import".to_string()),
            _ => None,
        }
    }

    fn expect_ident(&mut self, label: &str) -> Option<(String, Span)> {
        match self.peek_kind().clone() {
            TokenKind::Ident(s) => {
                let span = self.advance().span;
                Some((s, span))
            }
            _ => {
                let tok = self.peek().clone();
                self.diagnostics.push(Diagnostic::error(
                    "E0011",
                    "syntax",
                    format!("Expected {}, found {}", label, tok.kind.describe()),
                    tok.span,
                ));
                None
            }
        }
    }

    fn parse_program(&mut self) -> Program {
        let mut items = Vec::new();
        let mut themes = Vec::new();
        let mut apps = Vec::new();
        let mut compact = simple::Declarations::default();
        let mut prints = Vec::new();
        let mut first_print = None;
        // Top-level variables that change or are computed: a constant cannot read them.
        let mut locals = std::collections::HashSet::new();
        while !self.check(&TokenKind::Eof) {
            self.skip_modifiers();
            let mut errors_before = self.diagnostics.len();
            let start_pos = self.pos;
            if self.foreign_declaration() {
                if self.skipped && !matches!(self.peek_kind(), TokenKind::Model | TokenKind::View) {
                    self.sync_top_level(start_pos);
                    continue;
                }
                errors_before = self.diagnostics.len();
            }
            match self.peek_kind() {
                TokenKind::Import => {
                    if let Some(imp) = self.parse_import() {
                        items.push(Item::Import(imp));
                    }
                }
                TokenKind::Model => {
                    if let Some(m) = self.parse_model() {
                        items.push(Item::Model(m));
                    }
                }
                TokenKind::At => match &self.peek_nth(1).kind {
                    TokenKind::Ident(attr)
                        if matches!(
                            attr.as_str(),
                            "before" | "after" | "middleware" | "on_error"
                        ) =>
                    {
                        if let Some(f) = self.parse_hook_fn() {
                            items.push(Item::Fn(Box::new(f)));
                        }
                    }
                    TokenKind::Ident(attr) if matches!(attr.as_str(), "use" | "prefix") => {
                        if let Some(s) = self.parse_service() {
                            items.push(Item::Service(s));
                        }
                    }
                    _ => {
                        if let Some(m) = self.parse_model() {
                            items.push(Item::Model(m));
                        }
                    }
                },
                TokenKind::Enum => {
                    if let Some(e) = self.parse_enum() {
                        items.push(Item::Enum(e));
                    }
                }
                TokenKind::Service => {
                    if let Some(s) = self.parse_service() {
                        items.push(Item::Service(s));
                    }
                }
                TokenKind::View => {
                    if let Some(v) = self.parse_view() {
                        items.push(Item::View(Box::new(v)));
                    }
                }
                TokenKind::Route => {
                    if let Some(r) = self.parse_route() {
                        items.push(Item::Route(r));
                    }
                }
                TokenKind::Fn => {
                    if let Some(f) = self.parse_fn(true) {
                        items.push(Item::Fn(Box::new(f)));
                    }
                }
                TokenKind::Ident(kw) if kw == "theme" => {
                    self.advance();
                    if let Some(theme) = self.parse_theme() {
                        themes.push(theme);
                    }
                }
                TokenKind::Ident(kw) if kw == "api" || kw == "page" => {
                    compact.parse(self);
                }
                TokenKind::Ident(kw)
                    if kw == "app"
                        && (self.peek_nth(1).kind == TokenKind::LBrace
                            || (matches!(self.peek_nth(1).kind, TokenKind::Ident(_))
                                && self.peek_nth(2).kind == TokenKind::LBrace)) =>
                {
                    if let Some(app) = self.parse_app() {
                        apps.push(app);
                    }
                }
                TokenKind::Ident(kw)
                    if kw == "type"
                        && matches!(self.peek_nth(1).kind, TokenKind::Ident(_))
                        && matches!(self.peek_nth(2).kind, TokenKind::Eq | TokenKind::Lt) =>
                {
                    if let Some(ta) = self.parse_type_alias() {
                        items.push(Item::TypeAlias(ta));
                    }
                }
                TokenKind::Ident(kw)
                    if kw == "trait" && matches!(self.peek_nth(1).kind, TokenKind::Ident(_)) =>
                {
                    if let Some(tr) = self.parse_trait_block() {
                        items.push(Item::Trait(tr));
                    }
                }
                TokenKind::Ident(kw)
                    if kw == "impl" && matches!(self.peek_nth(1).kind, TokenKind::Ident(_)) =>
                {
                    let (trait_impl, methods) = self.parse_impl_block();
                    if let Some(ti) = trait_impl {
                        items.push(Item::TraitImpl(ti));
                    }
                    for m in methods {
                        items.push(Item::Fn(Box::new(m)));
                    }
                }
                TokenKind::Ident(kw)
                    if kw == "extern" && matches!(self.peek_nth(1).kind, TokenKind::Fn) =>
                {
                    if let Some(f) = self.parse_extern_fn() {
                        items.push(Item::Fn(Box::new(f)));
                    }
                }
                TokenKind::Ident(kw)
                    if kw == "it"
                        && self.peek_nth(1).kind == TokenKind::LParen
                        && matches!(self.peek_nth(2).kind, TokenKind::StringLit(_)) =>
                {
                    self.foreign_it();
                    if let Some(t) = self.parse_test() {
                        items.push(Item::Test(t));
                    }
                }
                TokenKind::Test => {
                    if let Some(t) = self.parse_test() {
                        items.push(Item::Test(t));
                    }
                }
                // Script mode: statements written at the top level run in order,
                // as the body of an implicit entry point.
                _ if self.starts_script_stmt() => {
                    let start = self.peek().span;
                    let pos = self.pos;
                    match self.parse_stmt() {
                        // A fixed value is shared with every function. Anything
                        // computed while the program runs stays a statement.
                        Some(Stmt::Let {
                            mutable: false,
                            name,
                            name_span,
                            ty,
                            value,
                            span,
                        }) if name != "_" && crate::constants::is_fixed_value(&value, &locals) => {
                            items.push(Item::Const(ConstDecl {
                                name,
                                name_span,
                                ty,
                                value,
                                span,
                            }));
                        }
                        Some(statement) => {
                            if let Stmt::Let { name, .. } = &statement {
                                locals.insert(name.clone());
                            }
                            first_print.get_or_insert(start);
                            prints.push(statement);
                        }
                        None => {
                            first_print.get_or_insert(start);
                        }
                    }
                    if self.pos == pos {
                        self.advance();
                    }
                    self.eat(&TokenKind::Semi);
                }
                _ => {
                    let open_text = self.after_open_text();
                    let tok = self.advance();
                    self.skipped = true;
                    if matches!(&tok.kind, TokenKind::Ident(w) if Self::foreign_header_hint(w).is_some())
                    {
                        self.supersede_line();
                    }
                    let hint = match &tok.kind {
                        _ if open_text => {
                            "A quote inside {...} ends the text. Write \\\" for a quote inside the braces, or keep the value in a 'let' first."
                        }
                        TokenKind::RBrace => {
                            "There is one '}' more than '{' above this line."
                        }
                        TokenKind::Else => {
                            "This 'else' has no 'if' before it. A '}' too many above closes the function early."
                        }
                        TokenKind::Return | TokenKind::Break | TokenKind::Continue => {
                            "This statement only works inside a function or a loop."
                        }
                        TokenKind::Ident(word) if matches!(word.as_str(), "class" | "struct" | "type" | "interface") => {
                            "Declare data with 'model Name { field: Type }'."
                        }
                        TokenKind::Ident(word) if Self::foreign_header_hint(word).is_some() => {
                            Self::foreign_header_hint(word).unwrap()
                        }
                        kind if foreign_word_hint(kind).is_some() => {
                            foreign_word_hint(kind).unwrap()
                        }
                        _ => "Write a statement such as 'let x = 1' or 'print(x)', or declare a fn, model, enum, service, view, route, api, page, app, theme, import or test.",
                    };
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0012",
                            "syntax",
                            format!("Unexpected {} at the top level", tok.kind.describe()),
                            tok.span,
                        )
                        .with_hint(hint),
                    );
                }
            }
            // One mistake, one message: after a failed declaration or statement,
            // continue at the next line that is outside every bracket.
            if self.diagnostics.len() > errors_before {
                self.sync_top_level(start_pos);
            }
        }
        compact.lower(&mut items, &mut self.diagnostics);
        // Top-level statements are shorthand for a single zero-argument entry point.
        // Preserve the original spans for type, effect and duplicate-name diagnostics.
        let declares_main = items.iter().any(
            |item| matches!(item, Item::Fn(function) if function.name == "main" && function.extern_from.is_none()),
        );
        if let (Some(start), true) = (first_print, declares_main) {
            self.diagnostics.push(main_with_statements(start));
        } else if let Some(start) = first_print {
            let span = start.merge(self.peek().span);
            items.push(Item::Fn(Box::new(script_main(prints, start, span))));
        }
        Program {
            items,
            themes,
            apps,
            unparsed: self.skipped,
            ..Program::default()
        }
    }

    /// The name after `for`. A parenthesis means a C-style loop was attempted.
    fn loop_variable(&mut self) -> Option<(String, Span)> {
        if self.foreign_loop() {
            return None;
        }
        self.expect_ident("loop variable")
    }

    /// `i++` or `i--` written as three adjacent tokens.
    fn starts_increment(&self) -> bool {
        let (a, b, c) = (self.peek(), self.peek_nth(1), self.peek_nth(2));
        matches!(a.kind, TokenKind::Ident(_))
            && matches!(b.kind, TokenKind::Plus | TokenKind::Minus)
            && b.kind == c.kind
            && a.span.end == b.span.start
            && b.span.end == c.span.start
    }

    /// A top-level token sequence that begins a statement rather than a declaration.
    fn starts_script_stmt(&self) -> bool {
        if self.starts_increment() || self.at_foreign_stmt() {
            return true;
        }
        match self.peek_kind() {
            TokenKind::Let
            | TokenKind::For
            | TokenKind::While
            | TokenKind::If
            | TokenKind::Match => true,
            TokenKind::Ident(_) => {
                self.starts_spawn()
                    || matches!(
                        self.peek_nth(1).kind,
                        TokenKind::LParen
                            | TokenKind::Dot
                            | TokenKind::LBracket
                            | TokenKind::Eq
                            | TokenKind::PlusEq
                            | TokenKind::MinusEq
                            | TokenKind::StarEq
                            | TokenKind::SlashEq
                    )
            }
            _ => false,
        }
    }

    /// Skip the remainder of a broken top-level construct. Stops before the first
    /// token that starts a new line outside every bracket opened since `from`.
    fn sync_top_level(&mut self, from: usize) {
        let mut depth = 0usize;
        for tok in &self.tokens[from..self.pos.min(self.tokens.len())] {
            match tok.kind {
                TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1)
                }
                _ => {}
            }
        }
        while !self.check(&TokenKind::Eof) {
            if depth == 0 && self.peek().newline_before && self.pos > from {
                break;
            }
            self.skipped = true;
            match self.peek_kind() {
                TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1)
                }
                _ => {}
            }
            self.advance();
        }
    }

    fn eat_contextual(&mut self, word: &str) -> Option<Token> {
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == word) {
            Some(self.advance())
        } else {
            None
        }
    }

    /// `extern fn name(a: T) -> R from "./mod.mjs" uses [...]` (contextual `extern` / `from`).
    fn parse_extern_fn(&mut self) -> Option<FnDecl> {
        let keyword_span = self.advance().span; // `extern`
        self.expect(&TokenKind::Fn, "'fn'")?;
        let (name, name_span) = self.expect_ident("extern function name")?;
        let params = self.parse_param_list()?;
        let return_type = if self.eat(&TokenKind::Arrow).is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        let (mut uses, mut uses_span) = self.parse_optional_uses();
        if self.eat_contextual("from").is_none() {
            let tok = self.peek().clone();
            self.diagnostics.push(
                Diagnostic::error(
                    "E0021",
                    "syntax",
                    format!(
                        "Expected 'from \"./module.mjs\"' in extern fn '{}', found {}",
                        name,
                        tok.kind.describe()
                    ),
                    tok.span,
                )
                .with_hint(format!(
                    "Write: extern fn {}(...) -> Type from \"./module.mjs\" uses [server.capability]",
                    name
                )),
            );
            return None;
        }
        let (path, path_span) = match self.peek_kind().clone() {
            TokenKind::StringLit(s) => {
                let sp = self.advance().span;
                (s, sp)
            }
            _ => {
                let tok = self.peek().clone();
                self.diagnostics.push(Diagnostic::error(
                    "E0021",
                    "syntax",
                    "Expected string literal module path after 'from' in extern fn",
                    tok.span,
                ));
                return None;
            }
        };
        if uses_span.is_none() {
            let (u, us) = self.parse_optional_uses();
            uses = u;
            uses_span = us;
        }
        let mut end = uses_span.unwrap_or(path_span);
        if end.end < path_span.end {
            end = path_span;
        }
        let header_end_span = Span::new(end.end, end.end);
        if self.check(&TokenKind::LBrace) && !self.peek().newline_before {
            let tok = self.peek().clone();
            self.diagnostics.push(
                Diagnostic::error(
                    "E0021",
                    "syntax",
                    format!("extern fn '{}' cannot have a body", name),
                    tok.span,
                )
                .with_hint("Extern functions are implemented in the host module named after 'from'; remove the '{ ... }' block."),
            );
            let _ = self.parse_block();
        }
        self.eat(&TokenKind::Semi);
        let out_rel = path.trim_start_matches("./").to_string();
        Some(FnDecl {
            type_params: Vec::new(),
            name,
            name_span,
            params,
            return_type,
            uses,
            uses_span,
            header_end_span,
            requires: Vec::new(),
            ensures: Vec::new(),
            body: Block {
                stmts: Vec::new(),
                span: header_end_span,
            },
            extern_from: Some(ExternSource {
                path,
                path_span,
                keyword_span,
                abs_path: None,
                out_rel,
            }),
            http_route: None,
            http_hook: None,
            middlewares: Vec::new(),
            schedule: None,
            rate_limit_rpm: None,
            cache_ttl_secs: None,
            worker_topic: None,
            worker_retries: None,
            impl_target: None,
            impl_trait: None,
            impl_method: None,
            has_self: false,
            span: keyword_span.merge(end),
        })
    }

    /// Parses `A` or a dotted qualified name `m.A` / `m.A.B` into a single string.
    fn parse_dotted_tail(&mut self, first: String, first_span: Span) -> (String, Span) {
        let mut name = first;
        let mut span = first_span;
        while self.check(&TokenKind::Dot) && matches!(self.peek_nth(1).kind, TokenKind::Ident(_)) {
            self.advance();
            if let Some((part, pspan)) = self.expect_ident("qualified name") {
                name.push('.');
                name.push_str(&part);
                span = span.merge(pspan);
            }
        }
        (name, span)
    }

    fn parse_import(&mut self) -> Option<ImportDecl> {
        let start = self.expect(&TokenKind::Import, "'import'")?.span;

        // Selective form: import { A, B as C } from "./m.ae"
        if self.eat(&TokenKind::LBrace).is_some() {
            let mut names = Vec::new();
            while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                let Some((name, name_span)) = self.expect_ident("imported name") else {
                    self.advance();
                    continue;
                };
                let alias = if self.eat_contextual("as").is_some() {
                    self.expect_ident("alias name after 'as'")
                        .map(|(n, sp)| ImportAlias { name: n, span: sp })
                } else {
                    None
                };
                names.push(ImportName {
                    name,
                    name_span,
                    alias,
                });
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace, "'}'")?;
            if self.eat_contextual("from").is_none() {
                let tok = self.peek().clone();
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0014",
                        "syntax",
                        "Expected 'from \"./module.ae\"' after selective import list",
                        tok.span,
                    )
                    .with_hint("Write: import { Product, Cart as C } from \"./models.ae\""),
                );
                return None;
            }
            let (path, path_span) = self.parse_import_path()?;
            self.eat(&TokenKind::Semi);
            return Some(ImportDecl {
                path,
                path_span,
                alias: None,
                names: Some(names),
                span: start.merge(path_span),
            });
        }

        let (path, path_span) = self.parse_import_path()?;
        let mut end = path_span;
        let alias = if self.eat_contextual("as").is_some() {
            let (n, sp) = self.expect_ident("module alias after 'as'")?;
            end = sp;
            Some(ImportAlias { name: n, span: sp })
        } else {
            None
        };
        self.eat(&TokenKind::Semi);
        Some(ImportDecl {
            path,
            path_span,
            alias,
            names: None,
            span: start.merge(end),
        })
    }

    fn parse_import_path(&mut self) -> Option<(String, Span)> {
        match self.peek_kind().clone() {
            TokenKind::StringLit(s) => {
                let sp = self.advance().span;
                Some((s, sp))
            }
            _ => {
                let tok = self.peek().clone();
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0014",
                        "syntax",
                        "Expected string literal path after 'import' (e.g. import \"./models.ae\")",
                        tok.span,
                    )
                    .with_hint("Write: import \"./models.ae\""),
                );
                None
            }
        }
    }

    fn parse_type_alias(&mut self) -> Option<TypeAliasDecl> {
        let start = self.advance().span; // contextual `type`
        let (name, name_span) = self.expect_ident("type alias name")?;
        let type_params = self.parse_type_params(false)?;
        self.expect(&TokenKind::Eq, "'='")?;
        let target = self.parse_type()?;
        let span = start.merge(target.span);
        Some(TypeAliasDecl {
            name,
            name_span,
            type_params,
            target,
            span,
        })
    }

    fn parse_type_params(&mut self, bounds: bool) -> Option<Vec<TypeParam>> {
        let mut params = Vec::new();
        if self.eat(&TokenKind::Lt).is_some() {
            loop {
                let (name, span) = self.expect_ident("type parameter")?;
                let mut numeric = false;
                let mut trait_bounds = Vec::new();
                if bounds && self.eat(&TokenKind::Colon).is_some() {
                    loop {
                        let (first, first_span) =
                            self.expect_ident("constraint ('Number' or trait name)")?;
                        let (constraint, location) = self.parse_dotted_tail(first, first_span);
                        if constraint == "Number" {
                            numeric = true;
                        } else {
                            trait_bounds.push((constraint, location));
                        }
                        if self.eat(&TokenKind::Plus).is_none() {
                            break;
                        }
                    }
                }
                params.push(TypeParam {
                    name,
                    span,
                    numeric,
                    bounds: trait_bounds,
                });
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect(&TokenKind::Gt, "'>'")?;
        }
        Some(params)
    }

    fn parse_model(&mut self) -> Option<ModelDecl> {
        let mut model_db: Option<String> = None;
        let mut model_table: Option<String> = None;
        let mut timestamps = false;
        let mut soft_delete = false;
        let mut deco_start: Option<Span> = None;

        while let Some(at_tok) = self.eat(&TokenKind::At) {
            if deco_start.is_none() {
                deco_start = Some(at_tok.span);
            }
            let Some((attr, attr_span)) = self
                .expect_ident("model attribute ('db', 'table', 'timestamps', or 'soft_delete')")
            else {
                break;
            };
            match attr.as_str() {
                "db" => {
                    if self.expect(&TokenKind::LParen, "'(' after '@db'").is_some() {
                        let name_val = match self.peek_kind().clone() {
                            TokenKind::StringLit(s) => {
                                self.advance();
                                Some(s)
                            }
                            TokenKind::Ident(s) => {
                                self.advance();
                                Some(s)
                            }
                            _ => {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        "Expected database name inside '@db(...)'",
                                        self.peek().span,
                                    )
                                    .with_hint("Example: @db(\"mariadb\") or @db(\"mongo\")"),
                                );
                                None
                            }
                        };
                        let _ = self.expect(&TokenKind::RParen, "')'");
                        if let Some(v) = name_val {
                            if !v.trim().is_empty() {
                                model_db = Some(v.trim().to_string());
                            }
                        }
                    }
                }
                "table" | "collection" => {
                    if self
                        .expect(&TokenKind::LParen, "'(' after '@table'")
                        .is_some()
                    {
                        let name_val =
                            match self.peek_kind().clone() {
                                TokenKind::StringLit(s) => {
                                    self.advance();
                                    Some(s)
                                }
                                TokenKind::Ident(s) => {
                                    self.advance();
                                    Some(s)
                                }
                                _ => {
                                    self.diagnostics.push(Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    "Expected table or collection name inside '@table(...)'",
                                    self.peek().span,
                                ).with_hint("Example: @table(\"orders\")"));
                                    None
                                }
                            };
                        let _ = self.expect(&TokenKind::RParen, "')'");
                        if let Some(v) = name_val {
                            if !v.trim().is_empty() {
                                model_table = Some(v.trim().to_string());
                            }
                        }
                    }
                }
                "timestamps" => timestamps = true,
                "soft_delete" => soft_delete = true,
                other => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0022",
                            "syntax",
                            format!("Unknown model attribute '@{other}'"),
                            at_tok.span.merge(attr_span),
                        )
                        .with_hint("Supported model attributes are '@db(\"name\")', '@table(\"name\")', '@timestamps', and '@soft_delete'."),
                    );
                }
            }
        }

        let model_kw_span = self.expect(&TokenKind::Model, "'model'")?.span;
        let start = deco_start.unwrap_or(model_kw_span);
        let (name, name_span) = self.expect_ident("model name")?;
        let type_params = self.parse_type_params(false)?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fields = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            let mut indexed = false;
            let mut unique = false;
            let mut secret = false;
            let mut immutable = false;
            let mut check_attr: Option<Expr> = None;
            let mut foreign_key: Option<ForeignKeyRef> = None;
            let mut attr_start: Option<Span> = None;
            while let Some(at_tok) = self.eat(&TokenKind::At) {
                if attr_start.is_none() {
                    attr_start = Some(at_tok.span);
                }
                if let Some((attr, attr_span)) = self.expect_ident(
                    "field attribute ('index', 'unique', 'ref', 'secret', 'immutable', or 'check')",
                ) {
                    match attr.as_str() {
                        "index" => indexed = true,
                        "unique" => unique = true,
                        "secret" | "hidden" => secret = true,
                        "immutable" | "readonly" => immutable = true,
                        "check" => {
                            if self
                                .expect(&TokenKind::LParen, "'(' after '@check'")
                                .is_some()
                            {
                                if let Some(expr) = self.parse_expr() {
                                    check_attr = Some(expr);
                                }
                                let _ = self.expect(&TokenKind::RParen, "')'");
                            }
                        }
                        "ref" => {
                            if self
                                .expect(&TokenKind::LParen, "'(' after '@ref'")
                                .is_none()
                            {
                                continue;
                            }
                            let Some((first, first_span)) =
                                self.expect_ident("referenced model name")
                            else {
                                continue;
                            };
                            let (target_model, target_span) =
                                self.parse_dotted_tail(first, first_span);
                            let mut on_delete = OnDeletePolicy::Restrict;
                            if self.eat(&TokenKind::Comma).is_some() {
                                if let Some((pol, pol_span)) = self.expect_ident(
                                    "on-delete policy ('restrict', 'cascade', or 'set_null')",
                                ) {
                                    match pol.as_str() {
                                        "restrict" => on_delete = OnDeletePolicy::Restrict,
                                        "cascade" => on_delete = OnDeletePolicy::Cascade,
                                        "set_null" => on_delete = OnDeletePolicy::SetNull,
                                        other => {
                                            self.diagnostics.push(
                                                Diagnostic::error(
                                                    "E0022",
                                                    "syntax",
                                                    format!("Unknown @ref delete policy '{}'", other),
                                                    pol_span,
                                                )
                                                .with_hint("Use 'restrict', 'cascade', or 'set_null', e.g. @ref(Product, cascade)."),
                                            );
                                        }
                                    }
                                }
                            }
                            let rp_span = self
                                .expect(&TokenKind::RParen, "')'")
                                .map(|t| t.span)
                                .unwrap_or(target_span);
                            let full_span = at_tok.span.merge(rp_span);
                            if foreign_key.is_some() {
                                self.diagnostics.push(Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    "Duplicate '@ref' attribute on the same model field",
                                    full_span,
                                ));
                            } else {
                                foreign_key = Some(ForeignKeyRef {
                                    target_model,
                                    target_span,
                                    on_delete,
                                    span: full_span,
                                });
                            }
                        }
                        other => {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    format!("Unknown model field attribute '@{}'", other),
                                    at_tok.span.merge(attr_span),
                                )
                                .with_hint("Supported model field attributes are '@index', '@unique', '@ref(Model[, cascade|restrict|set_null])', '@secret', '@immutable', and '@check(expr)'."),
                            );
                        }
                    }
                }
            }
            if self.function_in_model(&name) {
                continue;
            }
            let (mut fname, mut fspan) = match self.expect_ident("field name") {
                Some(v) => v,
                None => {
                    self.advance();
                    continue;
                }
            };
            let ty = self.type_after_name(&mut fname, &mut fspan)?;
            let mut end = ty.span;
            let constraint = if self.eat(&TokenKind::Where).is_some() {
                let c = self.parse_expr()?;
                end = c.span;
                Some(c)
            } else {
                check_attr
            };
            let default = if self.eat(&TokenKind::Eq).is_some() {
                let d = self.parse_expr()?;
                end = d.span;
                Some(d)
            } else {
                None
            };
            if self.eat(&TokenKind::Comma).is_none() {
                self.eat(&TokenKind::Semi);
            }
            fields.push(ModelField {
                name: fname,
                name_span: fspan,
                ty,
                constraint,
                default,
                indexed,
                unique,
                secret,
                immutable,
                synthetic: false,
                foreign_key,
                span: attr_start.unwrap_or(fspan).merge(end),
            });
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        // Auto-synthesize strongly typed fields for `@timestamps` and `@soft_delete`
        if timestamps {
            for (cname, imm) in [("created_at", true), ("updated_at", false)] {
                if !fields.iter().any(|f| f.name == cname) {
                    fields.push(ModelField {
                        name: cname.into(),
                        name_span,
                        ty: TypeExpr {
                            name: "Int".into(),
                            args: vec![],
                            span: name_span,
                        },
                        constraint: None,
                        default: Some(Expr {
                            kind: ExprKind::Int(0),
                            span: name_span,
                        }),
                        indexed: cname == "created_at",
                        unique: false,
                        secret: false,
                        immutable: imm,
                        synthetic: true,
                        foreign_key: None,
                        span: name_span,
                    });
                }
            }
        }
        if soft_delete && !fields.iter().any(|f| f.name == "deleted_at") {
            fields.push(ModelField {
                name: "deleted_at".into(),
                name_span,
                ty: TypeExpr {
                    name: "Option".into(),
                    args: vec![TypeExpr {
                        name: "Int".into(),
                        args: vec![],
                        span: name_span,
                    }],
                    span: name_span,
                },
                constraint: None,
                default: Some(Expr {
                    kind: ExprKind::Ident("none".into()),
                    span: name_span,
                }),
                indexed: true,
                unique: false,
                secret: false,
                immutable: false,
                synthetic: true,
                foreign_key: None,
                span: name_span,
            });
        }
        Some(ModelDecl {
            type_params,
            name,
            name_span,
            fields,
            db: model_db,
            table: model_table,
            timestamps,
            soft_delete,
            span: start.merge(end),
        })
    }

    fn parse_enum(&mut self) -> Option<EnumDecl> {
        let start = self.expect(&TokenKind::Enum, "'enum'")?.span;
        let (name, name_span) = self.expect_ident("enum name")?;
        let type_params = self.parse_type_params(false)?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut variants = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            if self.foreign_enum_item() {
                continue;
            }
            let (vname, vspan) = match self.expect_ident("enum variant name") {
                Some(v) => v,
                None => {
                    self.advance();
                    continue;
                }
            };
            let mut end = vspan;
            let payload = if !self.peek().newline_before && self.eat(&TokenKind::LParen).is_some() {
                let ty = self.parse_type()?;
                if self.check(&TokenKind::Comma) || self.check(&TokenKind::Colon) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0010",
                            "syntax",
                            format!("Variant '{vname}' carries one value, and this one lists several"),
                            self.peek().span,
                        )
                        .with_hint(format!(
                            "Group them in a model, 'model {vname}Data {{ a: Float, b: Float }}', write '{vname}({vname}Data)' and read the fields in a match: '{vname}(d) => d.a'."
                        )),
                    );
                    return None;
                }
                end = self.expect(&TokenKind::RParen, "')'")?.span;
                Some(ty)
            } else {
                None
            };
            self.foreign_enum_value();
            self.eat(&TokenKind::Comma);
            variants.push(EnumVariant {
                name: vname,
                name_span: vspan,
                payload,
                span: vspan.merge(end),
            });
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        Some(EnumDecl {
            type_params,
            name,
            name_span,
            variants,
            span: start.merge(end),
        })
    }

    fn parse_use_attr_list(&mut self, out: &mut Vec<(String, Span)>) {
        if self
            .expect(&TokenKind::LParen, "'(' after '@use'")
            .is_none()
        {
            return;
        }
        let mut parsed_any = false;
        while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
            let Some((first, first_sp)) = self.expect_ident("middleware function name") else {
                break;
            };
            let mut full = first;
            let mut sp = first_sp;
            if self.eat(&TokenKind::Dot).is_some() {
                if let Some((member, msp)) = self.expect_ident("middleware name after '.'") {
                    full = format!("{full}.{member}");
                    sp = sp.merge(msp);
                }
            }
            out.push((full, sp));
            parsed_any = true;
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        if !parsed_any {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0022",
                    "syntax",
                    "Expected at least one middleware name inside '@use(...)'",
                    self.peek().span,
                )
                .with_hint("Write: @use(require_api_key)"),
            );
        }
        let _ = self.expect(&TokenKind::RParen, "')'");
    }

    fn parse_hook_fn(&mut self) -> Option<FnDecl> {
        let mut hook: Option<HttpHookAttr> = None;
        let mut deco_start: Option<Span> = None;

        while let Some(at_tok) = self.eat(&TokenKind::At) {
            if deco_start.is_none() {
                deco_start = Some(at_tok.span);
            }
            let Some((attr, attr_span)) = self
                .expect_ident("hook attribute ('before', 'after', 'middleware', or 'on_error')")
            else {
                break;
            };
            let mut end_sp = attr_span;
            let parsed_kind = match attr.as_str() {
                "before" | "after" => {
                    let pattern = if !self.peek().newline_before {
                        if self.eat(&TokenKind::LParen).is_some() {
                            let pat = match self.peek_kind().clone() {
                                TokenKind::StringLit(s) | TokenKind::RawStringLit(s) => {
                                    end_sp = self.advance().span;
                                    Some(s)
                                }
                                _ => {
                                    self.diagnostics.push(
                                        Diagnostic::error(
                                            "E0022",
                                            "syntax",
                                            format!("Expected path string inside '@{attr}(...)'"),
                                            self.peek().span,
                                        )
                                        .with_hint(format!("Write: @{attr} \"/api/*\"")),
                                    );
                                    None
                                }
                            };
                            if let Some(rp) = self.expect(&TokenKind::RParen, "')'") {
                                end_sp = rp.span;
                            }
                            pat
                        } else {
                            match self.peek_kind().clone() {
                                TokenKind::StringLit(s) | TokenKind::RawStringLit(s) => {
                                    end_sp = self.advance().span;
                                    Some(s)
                                }
                                _ => None,
                            }
                        }
                    } else {
                        None
                    };
                    if attr == "before" {
                        Some(HttpHookKind::Before(pattern))
                    } else {
                        Some(HttpHookKind::After(pattern))
                    }
                }
                "middleware" => Some(HttpHookKind::Middleware),
                "on_error" => Some(HttpHookKind::OnError),
                other => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0022",
                            "syntax",
                            format!("Unknown function attribute '@{other}'"),
                            at_tok.span.merge(attr_span),
                        )
                        .with_hint("Supported top-level function attributes: @before, @after, @middleware, @on_error."),
                    );
                    None
                }
            };
            if let Some(kind) = parsed_kind {
                let sp = at_tok.span.merge(end_sp);
                if hook.is_some() {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0022",
                            "syntax",
                            "Only one HTTP hook attribute (@before, @after, @middleware, @on_error) is allowed per function",
                            sp,
                        ),
                    );
                } else {
                    hook = Some(HttpHookAttr { kind, span: sp });
                }
            }
        }

        if !self.check(&TokenKind::Fn) {
            let tok = self.peek().clone();
            self.diagnostics.push(
                Diagnostic::error(
                    "E0013",
                    "syntax",
                    format!(
                        "Expected 'fn' after HTTP hook attribute, found {}",
                        tok.kind.describe()
                    ),
                    tok.span,
                )
                .with_hint("Attach @before, @after, @middleware, or @on_error directly above a top-level 'fn'."),
            );
            return None;
        }
        let mut f = self.parse_fn(true)?;
        if let Some(ds) = deco_start {
            f.span = ds.merge(f.span);
        }
        f.http_hook = hook;
        Some(f)
    }

    fn parse_service(&mut self) -> Option<ServiceDecl> {
        let mut service_middlewares: Vec<(String, Span)> = Vec::new();
        let mut service_prefix: Option<(String, Span)> = None;
        let mut deco_start: Option<Span> = None;
        while let Some(at_tok) = self.eat(&TokenKind::At) {
            if deco_start.is_none() {
                deco_start = Some(at_tok.span);
            }
            let Some((attr, attr_span)) =
                self.expect_ident("service attribute ('use' or 'prefix')")
            else {
                break;
            };
            if attr == "use" {
                self.parse_use_attr_list(&mut service_middlewares);
            } else if attr == "prefix" {
                let (path, path_span) = match self.peek_kind().clone() {
                    TokenKind::StringLit(s) | TokenKind::RawStringLit(s) => {
                        let sp = self.advance().span;
                        (s, sp)
                    }
                    _ => {
                        let tok = self.peek().clone();
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0022",
                                "syntax",
                                "Expected route prefix string literal after '@prefix'",
                                tok.span,
                            )
                            .with_hint("Write: @prefix \"/api/v1/tickets\""),
                        );
                        continue;
                    }
                };
                let full_span = at_tok.span.merge(path_span);
                if !path.starts_with('/') {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0022",
                            "syntax",
                            format!("Service '@prefix' path '{}' must start with '/'", path),
                            path_span,
                        )
                        .with_hint("Write: @prefix \"/api/resource\""),
                    );
                } else if service_prefix.is_some() {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0022",
                            "syntax",
                            "Duplicate '@prefix' attribute on the same service",
                            full_span,
                        )
                        .with_hint("Declare a single '@prefix \"/api/...\"' per service."),
                    );
                } else {
                    service_prefix = Some((path, path_span));
                }
            } else {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0022",
                        "syntax",
                        format!("Unknown service attribute '@{attr}'"),
                        at_tok.span.merge(attr_span),
                    )
                    .with_hint(
                        "Supported service attributes: '@prefix \"/api/...\"' and '@use(middleware_fn)'.",
                    ),
                );
            }
        }
        let svc_kw = self.expect(&TokenKind::Service, "'service'")?.span;
        let start = deco_start.unwrap_or(svc_kw);
        let (name, name_span) = self.expect_ident("service name")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut methods = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            let mut http_route: Option<HttpRouteAttr> = None;
            let mut schedule: Option<ScheduleAttr> = None;
            let mut rate_limit_rpm: Option<(i64, Span)> = None;
            let mut cache_ttl_secs: Option<(i64, Span)> = None;
            let mut worker_topic: Option<(String, Span)> = None;
            let mut worker_retries: Option<(i64, Span)> = None;
            let mut method_middlewares: Vec<(String, Span)> = Vec::new();
            let mut attr_start: Option<Span> = None;

            while let Some(at_tok) = self.eat(&TokenKind::At) {
                if attr_start.is_none() {
                    attr_start = Some(at_tok.span);
                }
                let Some((attr_name, attr_span)) = self.expect_ident(
                    "service method attribute ('get', 'post', 'put', 'patch', 'delete', 'every', 'cron')",
                ) else {
                    continue;
                };
                match attr_name.as_str() {
                    "get" | "post" | "put" | "patch" | "delete" => {
                        let method = attr_name.to_uppercase();
                        let (path, path_span) = match self.peek_kind().clone() {
                            TokenKind::StringLit(s) | TokenKind::RawStringLit(s) => {
                                let sp = self.advance().span;
                                (s, sp)
                            }
                            _ => {
                                let tok = self.peek().clone();
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        format!(
                                            "Expected route string literal after '@{}'",
                                            attr_name
                                        ),
                                        tok.span,
                                    )
                                    .with_hint(format!("Write: @{} \"/api/resource\"", attr_name)),
                                );
                                continue;
                            }
                        };
                        let full_span = at_tok.span.merge(path_span);
                        if http_route.is_some() {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    "Duplicate HTTP route attribute on the same service method",
                                    full_span,
                                )
                                .with_hint("Declare one HTTP route attribute (@get/@post/@put/@patch/@delete) per method."),
                            );
                        } else {
                            http_route = Some(HttpRouteAttr {
                                json_object: false,
                                method,
                                path,
                                path_span,
                                span: full_span,
                            });
                        }
                    }
                    "every" => {
                        let (secs, num_span) = match self.peek_kind().clone() {
                            TokenKind::IntLit(n) => {
                                let sp = self.advance().span;
                                (n, sp)
                            }
                            TokenKind::Minus => {
                                let msp = self.advance().span;
                                if let TokenKind::IntLit(n) = self.peek_kind().clone() {
                                    let nsp = self.advance().span;
                                    (-n, msp.merge(nsp))
                                } else {
                                    self.diagnostics.push(
                                        Diagnostic::error(
                                            "E0022",
                                            "syntax",
                                            "Expected positive integer seconds after '@every'",
                                            msp,
                                        )
                                        .with_hint("Write: @every 60"),
                                    );
                                    continue;
                                }
                            }
                            _ => {
                                let tok = self.peek().clone();
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        "Expected integer seconds after '@every'",
                                        tok.span,
                                    )
                                    .with_hint("Write: @every 60 (interval in seconds)"),
                                );
                                continue;
                            }
                        };
                        let full_span = at_tok.span.merge(num_span);
                        if schedule.is_some() {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    "Duplicate schedule attribute on the same service method",
                                    full_span,
                                )
                                .with_hint(
                                    "Use either '@every N' or '@cron \"...\"' once per method.",
                                ),
                            );
                        } else {
                            schedule = Some(ScheduleAttr {
                                kind: ScheduleKind::EverySeconds(secs),
                                span: full_span,
                            });
                        }
                    }
                    "cron" => {
                        let (expr, expr_span) = match self.peek_kind().clone() {
                            TokenKind::StringLit(s) | TokenKind::RawStringLit(s) => {
                                let sp = self.advance().span;
                                (s, sp)
                            }
                            _ => {
                                let tok = self.peek().clone();
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        "Expected 5-field cron string literal after '@cron'",
                                        tok.span,
                                    )
                                    .with_hint("Write: @cron \"*/5 * * * *\""),
                                );
                                continue;
                            }
                        };
                        let full_span = at_tok.span.merge(expr_span);
                        if schedule.is_some() {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    "Duplicate schedule attribute on the same service method",
                                    full_span,
                                )
                                .with_hint(
                                    "Use either '@every N' or '@cron \"...\"' once per method.",
                                ),
                            );
                        } else {
                            schedule = Some(ScheduleAttr {
                                kind: ScheduleKind::CronExpr(expr),
                                span: full_span,
                            });
                        }
                    }
                    "rate_limit" | "cache" => {
                        let (val, num_span) = match self.peek_kind().clone() {
                            TokenKind::IntLit(n) => {
                                let sp = self.advance().span;
                                (n, sp)
                            }
                            TokenKind::Minus => {
                                let msp = self.advance().span;
                                if let TokenKind::IntLit(n) = self.peek_kind().clone() {
                                    let nsp = self.advance().span;
                                    (-n, msp.merge(nsp))
                                } else {
                                    self.diagnostics.push(Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        format!("Expected positive integer after '@{}'", attr_name),
                                        msp,
                                    ));
                                    continue;
                                }
                            }
                            _ => {
                                let tok = self.peek().clone();
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        format!("Expected integer after '@{}'", attr_name),
                                        tok.span,
                                    )
                                    .with_hint(
                                        if attr_name == "rate_limit" {
                                            "Write: @rate_limit 60 (requests per minute per IP)"
                                        } else {
                                            "Write: @cache 30 (cache TTL in seconds)"
                                        },
                                    ),
                                );
                                continue;
                            }
                        };
                        let full_span = at_tok.span.merge(num_span);
                        if attr_name == "rate_limit" {
                            if rate_limit_rpm.is_some() {
                                self.diagnostics.push(Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    "Duplicate '@rate_limit' attribute on the same method",
                                    full_span,
                                ));
                            } else {
                                rate_limit_rpm = Some((val, full_span));
                            }
                        } else if cache_ttl_secs.is_some() {
                            self.diagnostics.push(Diagnostic::error(
                                "E0022",
                                "syntax",
                                "Duplicate '@cache' attribute on the same method",
                                full_span,
                            ));
                        } else {
                            cache_ttl_secs = Some((val, full_span));
                        }
                    }
                    "worker" => {
                        let (topic, tspan) = match self.peek_kind().clone() {
                            TokenKind::StringLit(s) => {
                                let sp = self.advance().span;
                                (s, sp)
                            }
                            _ => {
                                let tok = self.peek().clone();
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        "Expected topic string literal after '@worker'",
                                        tok.span,
                                    )
                                    .with_hint("Write: @worker \"emails\""),
                                );
                                continue;
                            }
                        };
                        let full_span = at_tok.span.merge(tspan);
                        if worker_topic.is_some() {
                            self.diagnostics.push(Diagnostic::error(
                                "E0022",
                                "syntax",
                                "Duplicate '@worker' attribute on the same method",
                                full_span,
                            ));
                        } else {
                            worker_topic = Some((topic, full_span));
                        }
                    }
                    "retries" => {
                        let (val, nspan) = match self.peek_kind().clone() {
                            TokenKind::IntLit(n) => {
                                let sp = self.advance().span;
                                (n, sp)
                            }
                            _ => {
                                let tok = self.peek().clone();
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0022",
                                        "syntax",
                                        "Expected integer after '@retries'",
                                        tok.span,
                                    )
                                    .with_hint("Write: @retries 3"),
                                );
                                continue;
                            }
                        };
                        let span = at_tok.span.merge(nspan);
                        if worker_retries.is_some() {
                            self.diagnostics.push(Diagnostic::error(
                                "E0022",
                                "syntax",
                                "Duplicate '@retries' on the same method",
                                span,
                            ));
                        } else {
                            worker_retries = Some((val, span));
                        }
                    }
                    "use" => {
                        self.parse_use_attr_list(&mut method_middlewares);
                    }
                    other => {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0022",
                                "syntax",
                                format!("Unknown service method attribute '@{}'", other),
                                at_tok.span.merge(attr_span),
                            )
                            .with_hint("Supported service attributes: @get, @post, @put, @patch, @delete, @use, @every, @cron, @rate_limit, @cache, @worker, @retries."),
                        );
                    }
                }
            }

            self.skip_modifiers();
            self.foreign_method();
            if self.check(&TokenKind::Fn) {
                if let Some(mut m) = self.parse_fn(false) {
                    if let Some(a_sp) = attr_start {
                        m.span = a_sp.merge(m.span);
                    }
                    if let (Some((pfx, _)), Some(hr)) = (&service_prefix, &mut http_route) {
                        hr.path = join_route_prefix(pfx, &hr.path);
                    }
                    m.http_route = http_route;
                    m.middlewares = method_middlewares;
                    m.schedule = schedule;
                    m.rate_limit_rpm = rate_limit_rpm;
                    m.cache_ttl_secs = cache_ttl_secs;
                    m.worker_topic = worker_topic;
                    m.worker_retries = worker_retries;
                    methods.push(m);
                }
            } else {
                let tok = self.advance();
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0013",
                        "syntax",
                        format!(
                            "Expected 'fn' inside service '{}', found {}",
                            name,
                            tok.kind.describe()
                        ),
                        tok.span,
                    )
                    .with_hint(
                        "A service has functions only: 'fn list() -> List<Task> uses [db.read] { db.all(\"Task\") }'. Keep what it stores in a 'model'.",
                    ),
                );
            }
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        Some(ServiceDecl {
            name,
            name_span,
            prefix: service_prefix,
            middlewares: service_middlewares,
            methods,
            span: start.merge(end),
        })
    }

    fn parse_view(&mut self) -> Option<ViewDecl> {
        let start = self.expect(&TokenKind::View, "'view'")?.span;
        let (name, name_span) = self.expect_ident("view name")?;
        let params = if self.check(&TokenKind::LParen) {
            self.parse_param_list()?
        } else {
            Vec::new()
        };
        let (uses, uses_span) = self.parse_optional_uses();
        let header_end_span = Span::new(self.peek().span.start, self.peek().span.start);
        self.expect(&TokenKind::LBrace, "'{'")?;

        let mut states = Vec::new();
        let mut deriveds = Vec::new();
        let mut on_mount = None;
        let mut on_live = Vec::new();
        let mut on_channel = Vec::new();
        let mut methods = Vec::new();
        let mut render = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            self.skip_modifiers();
            match self.peek_kind() {
                TokenKind::State => {
                    let s_start = self.advance().span;
                    let (sname, s_name_span) = self.expect_ident("state variable name")?;
                    let ty = if self.eat(&TokenKind::Colon).is_some() {
                        Some(self.parse_type()?)
                    } else {
                        None
                    };
                    self.expect(&TokenKind::Eq, "'='")?;
                    let init = self.parse_expr()?;
                    self.eat(&TokenKind::Semi);
                    let span = s_start.merge(init.span);
                    states.push(StateDecl {
                        name: sname,
                        name_span: s_name_span,
                        ty,
                        init,
                        span,
                    });
                }
                TokenKind::Derived => {
                    let d_start = self.advance().span;
                    let (dname, d_name_span) = self.expect_ident("derived name")?;
                    self.expect(&TokenKind::Eq, "'='")?;
                    let expr = self.parse_expr()?;
                    self.eat(&TokenKind::Semi);
                    let span = d_start.merge(expr.span);
                    deriveds.push(DerivedDecl {
                        name: dname,
                        name_span: d_name_span,
                        expr,
                        span,
                    });
                }
                TokenKind::OnMount => {
                    self.advance();
                    on_mount = self.parse_block();
                }
                TokenKind::OnLive => {
                    let l_start = self.advance().span;
                    self.expect(&TokenKind::LBracket, "'['")?;
                    let mut models = Vec::new();
                    while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
                        if let Some((first, first_span)) = self.expect_ident("model name") {
                            let (mname, mspan) = self.parse_dotted_tail(first, first_span);
                            models.push((mname, mspan));
                        } else {
                            self.advance();
                        }
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RBracket, "']'")?;
                    if let Some(body) = self.parse_block() {
                        let span = l_start.merge(body.span);
                        on_live.push(LiveHook { models, body, span });
                    }
                }
                TokenKind::OnChannel => {
                    let c_start = self.advance().span;
                    let (channel, channel_span) = match self.peek_kind().clone() {
                        TokenKind::StringLit(s) | TokenKind::RawStringLit(s) => {
                            let sp = self.advance().span;
                            (s, sp)
                        }
                        _ => {
                            let tok = self.advance();
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0022",
                                    "syntax",
                                    "Expected channel name string after 'on_channel'",
                                    tok.span,
                                )
                                .with_hint("Write: on_channel \"lobby\" (msg: String) { ... }"),
                            );
                            continue;
                        }
                    };
                    self.expect(&TokenKind::LParen, "'('")?;
                    let (param, param_span) = match self.expect_ident("message parameter name") {
                        Some(p) => p,
                        None => continue,
                    };
                    if self.eat(&TokenKind::Colon).is_some() {
                        let _ = self.parse_type();
                    }
                    self.expect(&TokenKind::RParen, "')'")?;
                    if let Some(body) = self.parse_block() {
                        let span = c_start.merge(body.span);
                        on_channel.push(ChannelHook {
                            channel,
                            channel_span,
                            param,
                            param_span,
                            body,
                            span,
                        });
                    }
                }
                TokenKind::Fn => {
                    if let Some(m) = self.parse_fn(false) {
                        methods.push(m);
                    }
                }
                TokenKind::Render => {
                    self.advance();
                    self.expect(&TokenKind::LBrace, "'{'")?;
                    render = self.parse_ui_nodes();
                    deriveds.append(&mut self.derived);
                    self.expect(&TokenKind::RBrace, "'}'")?;
                }
                _ => {
                    if let Some(nodes) = self.foreign_view_member(&name) {
                        render = nodes;
                    }
                }
            }
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        Some(ViewDecl {
            name,
            name_span,
            params,
            uses,
            uses_span,
            header_end_span,
            states,
            deriveds,
            on_mount,
            on_live,
            on_channel,
            methods,
            render,
            span: start.merge(end),
        })
    }

    fn parse_route(&mut self) -> Option<RouteDecl> {
        let start = self.expect(&TokenKind::Route, "'route'")?.span;
        let path = match self.peek_kind().clone() {
            TokenKind::StringLit(s) => {
                self.advance();
                s
            }
            _ => {
                let tok = self.peek().clone();
                self.diagnostics.push(Diagnostic::error(
                    "E0015",
                    "syntax",
                    "Expected route path string literal, e.g. route \"/\" -> Home",
                    tok.span,
                ));
                return None;
            }
        };
        self.expect(&TokenKind::Arrow, "'->'")?;
        let (view_first, view_first_span) = self.expect_ident("view name")?;
        let (view_name, view_span) = self.parse_dotted_tail(view_first, view_first_span);
        self.eat(&TokenKind::Semi);
        Some(RouteDecl {
            path,
            view_name,
            view_span,
            span: start.merge(view_span),
        })
    }

    fn parse_fn(&mut self, allow_generics: bool) -> Option<FnDecl> {
        let start = self.expect(&TokenKind::Fn, "'fn'")?.span;
        let (name, name_span) = self.expect_ident("function name")?;
        let type_params = if allow_generics {
            self.parse_type_params(true)?
        } else {
            Vec::new()
        };
        let params = self.parse_param_list()?;
        let return_type = self.return_type()?;
        let (uses, uses_span) = self.parse_optional_uses();
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        loop {
            if self.eat(&TokenKind::Requires).is_some() {
                if let Some(expr) = self.parse_expr() {
                    requires.push(expr);
                }
            } else if self.eat(&TokenKind::Ensures).is_some() {
                if let Some(expr) = self.parse_expr() {
                    ensures.push(expr);
                }
            } else {
                break;
            }
        }
        let header_end_span = Span::new(self.peek().span.start, self.peek().span.start);
        let body = match self.foreign_body() {
            Some(body) => body,
            None => self.parse_block()?,
        };
        let span = start.merge(body.span);
        Some(FnDecl {
            type_params,
            name,
            name_span,
            params,
            return_type,
            uses,
            uses_span,
            header_end_span,
            requires,
            ensures,
            body,
            extern_from: None,
            http_route: None,
            http_hook: None,
            middlewares: Vec::new(),
            schedule: None,
            rate_limit_rpm: None,
            cache_ttl_secs: None,
            worker_topic: None,
            worker_retries: None,
            impl_target: None,
            impl_trait: None,
            impl_method: None,
            has_self: false,
            span,
        })
    }

    fn parse_trait_block(&mut self) -> Option<TraitDecl> {
        let start = self.advance().span; // consume 'trait'
        let (name, name_span) = self.expect_ident("trait name")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut methods = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            self.skip_modifiers();
            self.foreign_method();
            let pos_before = self.pos;
            if self.check(&TokenKind::Fn) {
                if let Some(m) = self.parse_trait_method(&name, name_span) {
                    methods.push(m);
                }
            } else {
                let tok = self.peek().clone();
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0011",
                        "syntax",
                        format!(
                            "Expected 'fn' inside 'trait {}' block, found {}",
                            name,
                            tok.kind.describe()
                        ),
                        tok.span,
                    )
                    .with_hint(format!(
                        "Declare trait methods inside 'trait {}' with 'fn method(self, ...) -> Type' or provide a default body '{{ ... }}'.",
                        name
                    )),
                );
                self.advance();
            }
            if self.pos == pos_before {
                self.advance();
            }
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        Some(TraitDecl {
            name,
            name_span,
            methods,
            span: start.merge(end),
        })
    }

    fn parse_trait_method(&mut self, _trait_name: &str, _trait_span: Span) -> Option<TraitMethod> {
        let start = self.expect(&TokenKind::Fn, "'fn'")?.span;
        let (name, name_span) = self.expect_ident("trait method name")?;
        let (params, has_self) = self.parse_impl_param_list("Self", name_span)?;
        let mut end = params.last().map(|p| p.span).unwrap_or(name_span);
        let return_type = if self.eat(&TokenKind::Arrow).is_some() {
            let rt = self.parse_type()?;
            end = rt.span;
            Some(rt)
        } else {
            None
        };
        let (uses, uses_span) = self.parse_optional_uses();
        if let Some(us) = uses_span {
            end = us;
        }
        let default_body = if self.check(&TokenKind::LBrace) {
            let blk = self.parse_block()?;
            end = blk.span;
            Some(blk)
        } else {
            None
        };
        Some(TraitMethod {
            name,
            name_span,
            params,
            has_self,
            return_type,
            uses,
            uses_span,
            default_body,
            span: start.merge(end),
        })
    }

    fn parse_impl_block(&mut self) -> (Option<TraitImplDecl>, Vec<FnDecl>) {
        let mut methods = Vec::new();
        let start = self.advance().span; // consume 'impl'
        let Some((first, first_span)) =
            self.expect_ident("model, enum, or trait name after 'impl'")
        else {
            return (None, methods);
        };
        let (first_name, first_full_span) = self.parse_dotted_tail(first, first_span);
        let (impl_trait, target_name, target_span) = if self.eat(&TokenKind::For).is_some() {
            let Some((tfirst, tfirst_span)) = self.expect_ident("model or enum name after 'for'")
            else {
                return (None, methods);
            };
            let (tname, tspan) = self.parse_dotted_tail(tfirst, tfirst_span);
            (Some((first_name, first_full_span)), tname, tspan)
        } else {
            (None, first_name, first_full_span)
        };
        if self.expect(&TokenKind::LBrace, "'{'").is_none() {
            return (None, methods);
        }
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            self.skip_modifiers();
            self.foreign_method();
            let pos_before = self.pos;
            if self.check(&TokenKind::Fn) {
                if let Some(m) = self.parse_impl_fn(&target_name, target_span, impl_trait.clone()) {
                    methods.push(m);
                }
            } else {
                let tok = self.peek().clone();
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0011",
                        "syntax",
                        format!(
                            "Expected 'fn' inside 'impl {}' block, found {}",
                            target_name,
                            tok.kind.describe()
                        ),
                        tok.span,
                    )
                    .with_hint(format!(
                        "Declare methods inside 'impl {}' with 'fn method(self, ...) -> Type {{ ... }}'.",
                        target_name
                    )),
                );
                self.advance();
            }
            if self.pos == pos_before {
                self.advance();
            }
        }
        let end = self
            .expect(&TokenKind::RBrace, "'}'")
            .map(|t| t.span)
            .unwrap_or(target_span);
        let trait_impl = impl_trait.map(|(trait_name, trait_span)| TraitImplDecl {
            trait_name,
            trait_span,
            target_name,
            target_span,
            provided_methods: methods
                .iter()
                .filter_map(|m| m.impl_method.clone())
                .collect(),
            span: start.merge(end),
        });
        (trait_impl, methods)
    }

    fn parse_impl_fn(
        &mut self,
        target_name: &str,
        target_span: Span,
        impl_trait: Option<(String, Span)>,
    ) -> Option<FnDecl> {
        let start = self.expect(&TokenKind::Fn, "'fn'")?.span;
        let (method_name, name_span) = self.expect_ident("method name")?;
        let type_params = self.parse_type_params(true)?;
        let (params, has_self) = self.parse_impl_param_list(target_name, target_span)?;
        let return_type = self.return_type()?;
        let (uses, uses_span) = self.parse_optional_uses();
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        loop {
            if self.eat(&TokenKind::Requires).is_some() {
                if let Some(expr) = self.parse_expr() {
                    requires.push(expr);
                }
            } else if self.eat(&TokenKind::Ensures).is_some() {
                if let Some(expr) = self.parse_expr() {
                    ensures.push(expr);
                }
            } else {
                break;
            }
        }
        let header_end_span = Span::new(self.peek().span.start, self.peek().span.start);
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        let mangled = format!("__impl_{target_name}__{method_name}");
        Some(FnDecl {
            type_params,
            name: mangled,
            name_span,
            params,
            return_type,
            uses,
            uses_span,
            header_end_span,
            requires,
            ensures,
            body,
            extern_from: None,
            http_route: None,
            http_hook: None,
            middlewares: Vec::new(),
            schedule: None,
            rate_limit_rpm: None,
            cache_ttl_secs: None,
            worker_topic: None,
            worker_retries: None,
            impl_target: Some((target_name.to_string(), target_span)),
            impl_trait,
            impl_method: Some(method_name),
            has_self,
            span,
        })
    }

    fn parse_impl_param_list(
        &mut self,
        target_name: &str,
        target_span: Span,
    ) -> Option<(Vec<Param>, bool)> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        let mut has_self = false;
        let mut seen_default = false;
        while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
            let (mut pname, mut pspan) = self.expect_ident("parameter name")?;
            if params.is_empty() && pname == "self" {
                has_self = true;
                let (ty, span) = if self.eat(&TokenKind::Colon).is_some() {
                    let ty = self.parse_type()?;
                    let span = pspan.merge(ty.span);
                    (ty, span)
                } else {
                    (
                        TypeExpr {
                            name: target_name.to_string(),
                            args: Vec::new(),
                            span: target_span,
                        },
                        pspan,
                    )
                };
                params.push(Param {
                    name: pname,
                    name_span: pspan,
                    ty,
                    default: None,
                    span,
                });
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
                continue;
            }
            if matches!(self.peek_kind(), TokenKind::Comma | TokenKind::RParen) {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0010",
                        "syntax",
                        format!("Parameter '{pname}' needs a type"),
                        pspan,
                    )
                    .with_hint(format!(
                        "Write '{pname}: Int', '{pname}: String', '{pname}: List<Int>' or a model name. Only 'self' (as first parameter in an 'impl' method) and lambdas can omit the type."
                    )),
                );
                return None;
            }
            let ty = self.type_after_name(&mut pname, &mut pspan)?;
            let default = if self.eat(&TokenKind::Eq).is_some() {
                Some(self.parse_expr()?)
            } else {
                None
            };
            if default.is_some() {
                seen_default = true;
            } else if seen_default {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0023",
                        "syntax",
                        format!(
                            "Required parameter '{pname}' cannot follow a parameter with a default value"
                        ),
                        pspan,
                    )
                    .with_hint(
                        "Move required parameters before defaulted parameters, or give this parameter a default value.",
                    ),
                );
            }
            let span = pspan.merge(default.as_ref().map_or(ty.span, |e| e.span));
            params.push(Param {
                name: pname,
                name_span: pspan,
                ty,
                default,
                span,
            });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Some((params, has_self))
    }

    fn parse_test(&mut self) -> Option<TestDecl> {
        let start = self.expect(&TokenKind::Test, "'test'")?.span;
        let name = match self.peek_kind().clone() {
            TokenKind::StringLit(s) => {
                self.advance();
                s
            }
            TokenKind::LParen if matches!(self.peek_nth(1).kind, TokenKind::StringLit(_)) => {
                self.foreign_test()?
            }
            _ => {
                let tok = self.peek().clone();
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0016",
                        "syntax",
                        "Expected test description string literal",
                        tok.span,
                    )
                    .with_hint(
                        "Say what it proves: 'test \"adds two numbers\" { assert add(1, 2) == 3 }'.",
                    ),
                );
                return None;
            }
        };
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(TestDecl { name, body, span })
    }

    fn parse_param_list(&mut self) -> Option<Vec<Param>> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        let mut seen_default = false;
        while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
            let (mut pname, mut pspan) = self.expect_ident("parameter name")?;
            if matches!(self.peek_kind(), TokenKind::Comma | TokenKind::RParen) {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0010",
                        "syntax",
                        format!("Parameter '{pname}' needs a type"),
                        pspan,
                    )
                    .with_hint(format!(
                        "Write '{pname}: Int', '{pname}: String', '{pname}: List<Int>' or a model name. Only lambdas such as (x) => x * 2 can leave the type out."
                    )),
                );
                return None;
            }
            let ty = self.type_after_name(&mut pname, &mut pspan)?;
            let default = if self.eat(&TokenKind::Eq).is_some() {
                Some(self.parse_expr()?)
            } else {
                None
            };
            if default.is_some() {
                seen_default = true;
            } else if seen_default {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0023",
                        "syntax",
                        format!(
                            "Required parameter '{pname}' cannot follow a parameter with a default value"
                        ),
                        pspan,
                    )
                    .with_hint(
                        "Move required parameters before defaulted parameters, or give this parameter a default value.",
                    ),
                );
            }
            let span = pspan.merge(default.as_ref().map_or(ty.span, |e| e.span));
            params.push(Param {
                name: pname,
                name_span: pspan,
                ty,
                default,
                span,
            });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Some(params)
    }

    fn parse_optional_uses(&mut self) -> (Vec<EffectRef>, Option<Span>) {
        if !self.check(&TokenKind::Uses) {
            return (Vec::new(), None);
        }
        let start = self.advance().span;
        if self.expect(&TokenKind::LBracket, "'['").is_none() {
            return (Vec::new(), Some(start));
        }
        let mut effects = Vec::new();
        while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
            let Some((first, mut span)) = self.expect_ident("effect name") else {
                self.advance();
                continue;
            };
            let mut full = first;
            while self.eat(&TokenKind::Dot).is_some() {
                if let Some((part, pspan)) = self.expect_ident("effect sub-capability") {
                    full.push('.');
                    full.push_str(&part);
                    span = span.merge(pspan);
                }
            }
            effects.push(EffectRef { name: full, span });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        let end = self
            .expect(&TokenKind::RBracket, "']'")
            .map(|t| t.span)
            .unwrap_or(start);
        (effects, Some(start.merge(end)))
    }

    fn parse_type(&mut self) -> Option<TypeExpr> {
        if let Some(read) = self.foreign_type_start() {
            return read.map(|ty| self.foreign_type_end(ty));
        }
        let (first, first_span) = self.expect_ident("type name")?;
        let (name, start) = self.parse_dotted_tail(first, first_span);
        let mut end = start;
        let mut args = Vec::new();
        if self.eat(&TokenKind::Lt).is_some() {
            while !self.check(&TokenKind::Gt) && !self.check(&TokenKind::Eof) {
                args.push(self.parse_type()?);
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            if let Some(gt) = self.expect(&TokenKind::Gt, "'>'") {
                end = gt.span;
            }
        }
        Some(self.foreign_type_end(TypeExpr {
            name,
            args,
            span: start.merge(end),
        }))
    }

    fn parse_block(&mut self) -> Option<Block> {
        if self.foreign_block_colon() {
            return None;
        }
        let start = self.expect(&TokenKind::LBrace, "'{'")?.span;
        let mut stmts = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            if self.check(&TokenKind::Else) {
                self.missing_brace_before_else();
                let end = self.peek().span.start;
                return Some(Block {
                    stmts,
                    span: Span::new(start.start, end),
                });
            }
            let from = self.pos;
            if let Some(stmt) = self.parse_stmt() {
                stmts.push(stmt);
            } else {
                self.sync_stmt(from);
            }
            self.eat(&TokenKind::Semi);
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        Some(Block {
            stmts,
            span: start.merge(end),
        })
    }

    /// Skip a statement that failed to parse. Stops before the next line of the
    /// enclosing block or before the brace that closes it.
    fn sync_stmt(&mut self, from: usize) {
        let mut depth = 0usize;
        for tok in &self.tokens[from..self.pos.min(self.tokens.len())] {
            match tok.kind {
                TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1)
                }
                _ => {}
            }
        }
        self.skipped = true;
        let mut first = self.pos == from;
        while !self.check(&TokenKind::Eof) {
            if depth == 0
                && !first
                && (self.check(&TokenKind::RBrace) || self.peek().newline_before)
            {
                break;
            }
            first = false;
            match self.peek_kind() {
                TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1)
                }
                _ => {}
            }
            self.advance();
        }
    }

    // Lower these statement forms to calls so name resolution, source maps,
    // formatting and effect analysis see normal expressions and captures.
    // The internal callee names cannot collide with a user declaration.
    fn starts_spawn(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(name) if name == "spawn")
            && matches!(self.peek_nth(1).kind, TokenKind::LBrace)
    }

    fn parse_spawn(&mut self) -> Option<Expr> {
        let start = self.advance().span;
        let block = self.parse_block()?;
        let span = block.span;
        let value = Expr {
            kind: ExprKind::Lambda {
                params: Vec::new(),
                body: Box::new(Expr {
                    kind: ExprKind::Block(block),
                    span,
                }),
            },
            span,
        };
        Some(Expr {
            kind: ExprKind::Call {
                callee: Box::new(Expr {
                    kind: ExprKind::Ident("$spawn".into()),
                    span: start,
                }),
                args: vec![CallArg {
                    name: None,
                    name_span: None,
                    value,
                    span,
                }],
            },
            span: start.merge(span),
        })
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        match self.peek_kind() {
            TokenKind::Let => {
                let start = self.advance().span;
                let mutable = self.eat(&TokenKind::Mut).is_some();
                if self.foreign_destructuring() {
                    return None;
                }
                let (name, name_span) = self.expect_ident("variable name")?;
                let ty = if self.eat(&TokenKind::Colon).is_some() {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Eq, "'='")?;
                let (ty, value) = if ty.is_none()
                    && matches!(self.peek_kind(), TokenKind::Ident(n) if n == "channel")
                    && matches!(self.peek_nth(1).kind, TokenKind::Lt)
                    && self.peek().span.end == self.peek_nth(1).span.start
                {
                    let start = self.peek().span;
                    let mut ty = self.parse_type()?;
                    ty.name = "$Channel".into();
                    let open = self.expect(&TokenKind::LParen, "'(' after the channel type")?;
                    // `channel<T>()` hands each message directly to a waiting receiver.
                    let capacity = if self.check(&TokenKind::RParen) {
                        Expr {
                            kind: ExprKind::Int(0),
                            span: open.span,
                        }
                    } else {
                        self.parse_expr()?
                    };
                    let end = self
                        .expect(&TokenKind::RParen, "')' after channel capacity")?
                        .span;
                    let arg = CallArg {
                        name: None,
                        name_span: None,
                        span: capacity.span,
                        value: capacity,
                    };
                    (
                        Some(ty),
                        Expr {
                            kind: ExprKind::Call {
                                callee: Box::new(Expr {
                                    kind: ExprKind::Ident("$channel".into()),
                                    span: start,
                                }),
                                args: vec![arg],
                            },
                            span: start.merge(end),
                        },
                    )
                } else if self.starts_spawn() {
                    (ty, self.parse_spawn()?)
                } else {
                    (ty, self.parse_expr()?)
                };
                let span = start.merge(value.span);
                Some(Stmt::Let {
                    mutable,
                    name,
                    name_span,
                    ty,
                    value,
                    span,
                })
            }
            TokenKind::Return => {
                let start = self.advance().span;
                if self.check(&TokenKind::RBrace) || self.check(&TokenKind::Semi) {
                    Some(Stmt::Return {
                        value: None,
                        span: start,
                    })
                } else {
                    let value = self.parse_expr()?;
                    let span = start.merge(value.span);
                    Some(Stmt::Return {
                        value: Some(value),
                        span,
                    })
                }
            }
            TokenKind::Assert => {
                let start = self.advance().span;
                let cond = self.parse_expr()?;
                let mut end = cond.span;
                let message = if self.eat(&TokenKind::Comma).is_some() {
                    let m = self.parse_expr()?;
                    end = m.span;
                    Some(m)
                } else {
                    None
                };
                let text = self.text_of(cond.span);
                Some(Stmt::Assert {
                    cond,
                    message,
                    text,
                    span: start.merge(end),
                })
            }
            TokenKind::For => {
                let start = self.advance().span;
                let (var, _) = self.loop_variable()?;
                self.expect(&TokenKind::In, "'in'")?;
                let iter = self.parse_expr()?;
                let iter = self.foreign_range(iter);
                let body = self.parse_block()?;
                let span = start.merge(body.span);
                Some(Stmt::For {
                    var,
                    iter,
                    body,
                    span,
                })
            }
            TokenKind::While => {
                let start = self.advance().span;
                let cond = self.parse_expr()?;
                let body = self.parse_block()?;
                let span = start.merge(body.span);
                Some(Stmt::While { cond, body, span })
            }
            TokenKind::Break => {
                let span = self.advance().span;
                Some(Stmt::Break(span))
            }
            TokenKind::Continue => {
                let span = self.advance().span;
                Some(Stmt::Continue(span))
            }
            _ if self.starts_spawn() => Some(Stmt::Expr(self.parse_spawn()?)),
            _ if self.at_foreign_stmt() => self.foreign_stmt(),
            _ if self.starts_increment() => {
                let name_tok = self.advance();
                let op_tok = self.advance();
                let end = self.advance().span;
                let TokenKind::Ident(name) = name_tok.kind else {
                    return None;
                };
                let (op, sign) = if op_tok.kind == TokenKind::Plus {
                    (BinaryOp::Add, "+")
                } else {
                    (BinaryOp::Sub, "-")
                };
                let span = name_tok.span.merge(end);
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0030",
                        "ai-habit",
                        format!("Write '{name} {sign}= 1' instead of '{name}{sign}{sign}'"),
                        span,
                    )
                    .with_hint("There are no ++ or -- operators.")
                    .with_fix(
                        format!("Replace with '{name} {sign}= 1'"),
                        span,
                        format!("{name} {sign}= 1"),
                    ),
                );
                let target = Expr {
                    kind: ExprKind::Ident(name),
                    span: name_tok.span,
                };
                Some(Stmt::Assign {
                    target: target.clone(),
                    value: Expr {
                        kind: ExprKind::Binary {
                            left: Box::new(target),
                            op,
                            right: Box::new(Expr {
                                kind: ExprKind::Int(1),
                                span: end,
                            }),
                        },
                        span,
                    },
                    span,
                })
            }
            _ => {
                let expr = self.parse_expr()?;
                if self.eat(&TokenKind::Eq).is_some() {
                    let value = self.parse_expr()?;
                    let span = expr.span.merge(value.span);
                    Some(Stmt::Assign {
                        target: expr,
                        value,
                        span,
                    })
                } else if self.eat(&TokenKind::PlusEq).is_some() {
                    let rhs = self.parse_expr()?;
                    let span = expr.span.merge(rhs.span);
                    Some(Stmt::Assign {
                        target: expr.clone(),
                        value: Expr {
                            kind: ExprKind::Binary {
                                left: Box::new(expr),
                                op: BinaryOp::Add,
                                right: Box::new(rhs),
                            },
                            span,
                        },
                        span,
                    })
                } else if self.eat(&TokenKind::MinusEq).is_some() {
                    let rhs = self.parse_expr()?;
                    let span = expr.span.merge(rhs.span);
                    Some(Stmt::Assign {
                        target: expr.clone(),
                        value: Expr {
                            kind: ExprKind::Binary {
                                left: Box::new(expr),
                                op: BinaryOp::Sub,
                                right: Box::new(rhs),
                            },
                            span,
                        },
                        span,
                    })
                } else if self.eat(&TokenKind::StarEq).is_some() {
                    let rhs = self.parse_expr()?;
                    let span = expr.span.merge(rhs.span);
                    Some(Stmt::Assign {
                        target: expr.clone(),
                        value: Expr {
                            kind: ExprKind::Binary {
                                left: Box::new(expr),
                                op: BinaryOp::Mul,
                                right: Box::new(rhs),
                            },
                            span,
                        },
                        span,
                    })
                } else if self.eat(&TokenKind::SlashEq).is_some() {
                    let rhs = self.parse_expr()?;
                    let span = expr.span.merge(rhs.span);
                    Some(Stmt::Assign {
                        target: expr.clone(),
                        value: Expr {
                            kind: ExprKind::Binary {
                                left: Box::new(expr),
                                op: BinaryOp::Div,
                                right: Box::new(rhs),
                            },
                            span,
                        },
                        span,
                    })
                } else {
                    Some(Stmt::Expr(expr))
                }
            }
        }
    }

    fn parse_ui_nodes(&mut self) -> Vec<UiNode> {
        let mut nodes = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            if let Some(node) = self.parse_ui_node() {
                nodes.push(node);
            } else {
                self.advance();
            }
        }
        nodes
    }

    fn parse_ui_node(&mut self) -> Option<UiNode> {
        if let Some(read) = self.foreign_ui_node() {
            return read;
        }
        match self.peek_kind() {
            TokenKind::If => {
                let start = self.advance().span;
                if self.eat(&TokenKind::Let).is_some() {
                    let pattern = self.parse_pattern()?;
                    self.expect(&TokenKind::Eq, "'='")?;
                    let expr = self.parse_expr()?;
                    self.expect(&TokenKind::LBrace, "'{'")?;
                    let then_nodes = self.parse_ui_nodes();
                    let mut end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                    let else_nodes = if self.eat(&TokenKind::Else).is_some() {
                        if self.check(&TokenKind::If) {
                            let nested = self.parse_ui_node()?;
                            end = ui_node_span(&nested);
                            vec![nested]
                        } else {
                            self.expect(&TokenKind::LBrace, "'{'")?;
                            let nodes = self.parse_ui_nodes();
                            end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                            nodes
                        }
                    } else {
                        Vec::new()
                    };
                    return Some(UiNode::IfLet {
                        pattern,
                        expr,
                        then_nodes,
                        else_nodes,
                        span: start.merge(end),
                    });
                }
                let cond = self.parse_expr()?;
                self.expect(&TokenKind::LBrace, "'{'")?;
                let then_nodes = self.parse_ui_nodes();
                let mut end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                let else_nodes = if self.eat(&TokenKind::Else).is_some() {
                    if self.check(&TokenKind::If) {
                        let nested = self.parse_ui_node()?;
                        end = ui_node_span(&nested);
                        vec![nested]
                    } else {
                        self.expect(&TokenKind::LBrace, "'{'")?;
                        let nodes = self.parse_ui_nodes();
                        end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                        nodes
                    }
                } else {
                    Vec::new()
                };
                Some(UiNode::If {
                    cond,
                    then_nodes,
                    else_nodes,
                    span: start.merge(end),
                })
            }
            TokenKind::Match => {
                let start = self.advance().span;
                let subject = self.parse_expr()?;
                self.expect(&TokenKind::LBrace, "'{'")?;
                let mut arms = Vec::new();
                while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                    let pattern = self.parse_pattern()?;
                    self.match_arrow()?;
                    let (body, bend) = if self.eat(&TokenKind::LBrace).is_some() {
                        let nodes = self.parse_ui_nodes();
                        let e = self.expect(&TokenKind::RBrace, "'}'")?.span;
                        (nodes, e)
                    } else {
                        let node = self.parse_ui_node()?;
                        let e = ui_node_span(&node);
                        (vec![node], e)
                    };
                    let pspan = pattern_span(&pattern);
                    arms.push(UiMatchArm {
                        pattern,
                        body,
                        span: pspan.merge(bend),
                    });
                    self.eat(&TokenKind::Comma);
                }
                let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                Some(UiNode::Match {
                    subject,
                    arms,
                    span: start.merge(end),
                })
            }
            TokenKind::For => {
                let start = self.advance().span;
                let (var, _) = self.loop_variable()?;
                self.expect(&TokenKind::In, "'in'")?;
                let iter = self.parse_expr()?;
                let iter = self.foreign_range(iter);
                self.expect(&TokenKind::LBrace, "'{'")?;
                let body = self.parse_ui_nodes();
                let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                Some(UiNode::For {
                    var,
                    iter,
                    body,
                    span: start.merge(end),
                })
            }
            TokenKind::Ident(_) => {
                let (tag_first, tag_first_span) = self.expect_ident("UI component name")?;
                let (tag, tag_span) = self.parse_dotted_tail(tag_first, tag_first_span);
                let mut end = tag_span;
                let mut props = Vec::new();
                if self.eat(&TokenKind::LParen).is_some() {
                    while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
                        let pstart = self.peek().span;
                        let is_named = self.peek_named_label().is_some()
                            && matches!(self.peek_nth(1).kind, TokenKind::Colon);
                        let (name, name_span) = if is_named {
                            let n = self.peek_named_label().unwrap();
                            let ns = self.advance().span;
                            self.expect(&TokenKind::Colon, "':'")?;
                            (Some(n), Some(ns))
                        } else {
                            (None, None)
                        };
                        let value = self.parse_expr()?;
                        let pspan = pstart.merge(value.span);
                        props.push(UiProp {
                            name,
                            name_span,
                            value,
                            span: pspan,
                        });
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    end = self.expect(&TokenKind::RParen, "')'")?.span;
                }
                let children = if self.eat(&TokenKind::LBrace).is_some() {
                    let c = self.parse_ui_nodes();
                    end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                    c
                } else {
                    Vec::new()
                };
                Some(UiNode::Element {
                    tag,
                    tag_span,
                    props,
                    children,
                    span: tag_span.merge(end),
                })
            }
            _ => {
                let tok = self.peek().clone();
                let mut diag = Diagnostic::error(
                    "E0017",
                    "syntax",
                    format!(
                        "Expected UI element, 'if', or 'for' inside render block, found {}",
                        tok.kind.describe()
                    ),
                    tok.span,
                );
                if let Some(hint) = self.foreign_ui_hint() {
                    diag = diag.with_hint(hint);
                }
                self.diagnostics.push(diag);
                None
            }
        }
    }

    // ---- Expressions (Pratt parser) ----

    fn parse_expr(&mut self) -> Option<Expr> {
        let expr = self.parse_or()?;
        self.foreign_operators(expr)
    }

    fn parse_or(&mut self) -> Option<Expr> {
        let mut left = self.parse_and()?;
        while self.eat(&TokenKind::OrOr).is_some() || self.foreign_word("or", "||") {
            let right = self.parse_and()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op: BinaryOp::Or,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_and(&mut self) -> Option<Expr> {
        let mut left = self.parse_equality()?;
        while self.eat(&TokenKind::AndAnd).is_some() || self.foreign_word("and", "&&") {
            let right = self.parse_equality()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op: BinaryOp::And,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_equality(&mut self) -> Option<Expr> {
        let mut left = self.parse_comparison()?;
        loop {
            if let Some(op) = self.foreign_is() {
                let right = self.parse_comparison()?;
                let span = left.span.merge(right.span);
                left = Expr {
                    kind: ExprKind::Binary {
                        left: Box::new(left),
                        op,
                        right: Box::new(right),
                    },
                    span,
                };
                continue;
            }
            let op = match self.peek_kind() {
                TokenKind::EqEq => BinaryOp::Eq,
                TokenKind::BangEq => BinaryOp::Neq,
                _ => break,
            };
            self.advance();
            let right = self.parse_comparison()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_comparison(&mut self) -> Option<Expr> {
        let mut left = self.parse_range()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Lt => BinaryOp::Lt,
                TokenKind::LtEq => BinaryOp::LtEq,
                TokenKind::Gt => BinaryOp::Gt,
                TokenKind::GtEq => BinaryOp::GtEq,
                _ => break,
            };
            self.advance();
            let right = self.parse_range()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        self.foreign_in(left)
    }

    fn parse_range(&mut self) -> Option<Expr> {
        let mut left = self.parse_term()?;
        if self.eat(&TokenKind::DotDotEq).is_some() {
            let right = self.parse_term()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op: BinaryOp::RangeInclusive,
                    right: Box::new(right),
                },
                span,
            };
        } else if self.eat(&TokenKind::DotDot).is_some() {
            let right = self.parse_term()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op: BinaryOp::Range,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_term(&mut self) -> Option<Expr> {
        let mut left = self.parse_factor()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.parse_factor()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_factor(&mut self) -> Option<Expr> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Mod,
                _ => break,
            };
            let operator = self.advance().span;
            if op == BinaryOp::Mul
                && self.check(&TokenKind::Star)
                && operator.end == self.peek().span.start
            {
                left = self.foreign_power(left, operator)?;
                continue;
            }
            let right = self.parse_unary()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_unary(&mut self) -> Option<Expr> {
        self.foreign_not();
        match self.peek_kind() {
            TokenKind::Minus => {
                let start = self.advance().span;
                let expr = self.parse_unary()?;
                let span = start.merge(expr.span);
                Some(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            TokenKind::Bang => {
                let start = self.advance().span;
                let expr = self.parse_unary()?;
                let span = start.merge(expr.span);
                Some(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Option<Expr> {
        let expr = self.parse_primary()?;
        self.parse_postfix_of(expr)
    }

    fn parse_postfix_of(&mut self, mut expr: Expr) -> Option<Expr> {
        loop {
            if self.eat(&TokenKind::Dot).is_some() {
                // `where` is a keyword (model constraints) but also the `db.where(...)` method.
                let (field, fspan) = if self.peek_kind() == &TokenKind::Where {
                    ("where".to_string(), self.advance().span)
                } else if self.check(&TokenKind::Match) {
                    self.foreign_regex();
                    return None;
                } else {
                    self.expect_ident("field or method name")?
                };
                let span = expr.span.merge(fspan);
                expr = Expr {
                    kind: ExprKind::Field {
                        object: Box::new(expr),
                        field,
                    },
                    span,
                };
            } else if !self.peek().newline_before && self.eat(&TokenKind::LParen).is_some() {
                let mut args = Vec::new();
                while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
                    let astart = self.peek().span;
                    let is_named = self.peek_named_label().is_some()
                        && matches!(self.peek_nth(1).kind, TokenKind::Colon);
                    let (name, name_span) = if is_named {
                        let n = self.peek_named_label().unwrap();
                        let ns = self.advance().span;
                        self.expect(&TokenKind::Colon, "':'")?;
                        (Some(n), Some(ns))
                    } else {
                        (None, None)
                    };
                    let value = self.parse_expr()?;
                    let aspan = astart.merge(value.span);
                    args.push(CallArg {
                        name,
                        name_span,
                        value,
                        span: aspan,
                    });
                    if self.eat(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                let end = match self.eat(&TokenKind::RParen) {
                    Some(close) => close.span,
                    // The line ends inside the call: say it once and go on after it.
                    None if self.peek().newline_before => {
                        let found = self.peek().kind.describe();
                        let last = self
                            .tokens
                            .get(self.pos.wrapping_sub(1))
                            .map_or(expr.span, |t| t.span);
                        let at = Span::new(last.end, last.end);
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0010",
                                "syntax",
                                format!("Expected ')', found {found}"),
                                last,
                            )
                            .with_hint("Close the call at the end of this line, or put ',' before the next value.")
                            .with_fix("Add ')'", at, ")"),
                        );
                        last
                    }
                    None => self.expect(&TokenKind::RParen, "')'")?.span,
                };
                let span = expr.span.merge(end);
                expr = Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                    span,
                };
            } else if !self.peek().newline_before && self.check(&TokenKind::LBracket) {
                let open = self.advance().span;
                if self.check(&TokenKind::Colon) {
                    expr = self.foreign_slice(&expr, None, open)?;
                    continue;
                }
                let index = self.parse_expr()?;
                if self.check(&TokenKind::Colon) {
                    expr = self.foreign_slice(&expr, Some(index), open)?;
                    continue;
                }
                let end = self.expect(&TokenKind::RBracket, "']'")?.span;
                let span = expr.span.merge(end);
                expr = Expr {
                    kind: ExprKind::Index {
                        object: Box::new(expr),
                        index: Box::new(index),
                    },
                    span,
                };
            } else if self.at_nullish() || self.at_ternary() {
                break;
            } else if self.foreign_postfix(&mut expr) {
                if matches!(
                    self.tokens.get(self.pos.wrapping_sub(1)).map(|t| &t.kind),
                    Some(TokenKind::Bang)
                ) {
                    continue;
                }
            } else if let Some(q) = self.eat(&TokenKind::Question) {
                let span = expr.span.merge(q.span);
                expr = Expr {
                    kind: ExprKind::Try(Box::new(expr)),
                    span,
                };
            } else {
                break;
            }
        }
        Some(expr)
    }

    /// What follows the parameters of a lambda. A lambda from another language has no
    /// '=>', and its error has been given.
    fn lambda_body(&mut self, start: Span, params: Vec<String>) -> Option<Expr> {
        self.eat(&TokenKind::FatArrow);
        let body = if self.check(&TokenKind::LBrace) {
            let blk = self.parse_block()?;
            let bspan = blk.span;
            Expr {
                kind: ExprKind::Block(blk),
                span: bspan,
            }
        } else if self.check(&TokenKind::Return) {
            let stmt = self.parse_stmt()?;
            let sspan = match &stmt {
                Stmt::Return { span, .. } => *span,
                _ => start,
            };
            Expr {
                kind: ExprKind::Block(Block {
                    stmts: vec![stmt],
                    span: sspan,
                }),
                span: sspan,
            }
        } else {
            let value = self.parse_expr()?;
            self.foreign_lambda_assignment(value)?
        };
        let span = start.merge(body.span);
        Some(Expr {
            kind: ExprKind::Lambda {
                params,
                body: Box::new(body),
            },
            span,
        })
    }

    fn is_lambda_ahead(&self) -> bool {
        if !self.check(&TokenKind::LParen) {
            return false;
        }
        let mut idx = 1;
        loop {
            match &self.peek_nth(idx).kind {
                TokenKind::RParen => {
                    return matches!(self.peek_nth(idx + 1).kind, TokenKind::FatArrow);
                }
                TokenKind::Ident(_) | TokenKind::Comma => idx += 1,
                _ => return false,
            }
        }
    }

    fn parse_primary(&mut self) -> Option<Expr> {
        let tok = self.peek().clone();
        if let TokenKind::Ident(name) = &tok.kind {
            // x => value, the same as (x) => value
            if self.peek_nth(1).kind == TokenKind::FatArrow {
                self.advance();
                return self.lambda_body(tok.span, vec![name.clone()]);
            }
            if let Some(read) = self.foreign_expr_word() {
                return read;
            }
        }
        if let Some(read) = self.foreign_lambda() {
            return read;
        }
        match tok.kind {
            TokenKind::IntLit(v) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Int(v),
                    span: tok.span,
                })
            }
            TokenKind::FloatLit(v) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Float(v),
                    span: tok.span,
                })
            }
            TokenKind::True => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Bool(true),
                    span: tok.span,
                })
            }
            TokenKind::False => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Bool(false),
                    span: tok.span,
                })
            }
            TokenKind::StringLit(s) => {
                self.advance();
                Some(self.build_string_or_template(s, tok.span, tok.has_escapes))
            }
            TokenKind::RawStringLit(s) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Str(s),
                    span: tok.span,
                })
            }
            TokenKind::Ident(s) => {
                self.advance();
                // 'Item { name: "Tea" }' is how other languages build a record.
                if s.starts_with(char::is_uppercase)
                    && self.check(&TokenKind::LBrace)
                    && matches!(self.peek_nth(1).kind, TokenKind::Ident(_))
                    && matches!(self.peek_nth(2).kind, TokenKind::Colon)
                {
                    let open = self.peek().span;
                    let mut diagnostic = Diagnostic::error(
                        "E0018",
                        "syntax",
                        format!("'{s}' is created with parentheses, not braces"),
                        open,
                    )
                    .with_hint(format!(
                        "Write {s}(field: value, other: value). Braces only open a block or a map with quoted keys."
                    ));
                    // The matching '}' closes the same list of fields.
                    let mut depth = 0usize;
                    let close = self.tokens[self.pos..].iter().find(|token| {
                        match token.kind {
                            TokenKind::LBrace => depth += 1,
                            TokenKind::RBrace => depth -= 1,
                            _ => {}
                        }
                        depth == 0
                    });
                    let fields = close
                        .filter(|token| token.kind == TokenKind::RBrace)
                        .and_then(|close| {
                            let start = open.end.checked_sub(self.base_offset)?;
                            let end = close.span.start.checked_sub(self.base_offset)?;
                            let inner = self.source.get(start..end)?.trim();
                            Some((
                                Span::new(tok.span.end, close.span.end),
                                format!("({inner})"),
                            ))
                        });
                    if let Some((whole, call)) = fields {
                        diagnostic = diagnostic.with_fix("Use parentheses", whole, call);
                    }
                    self.diagnostics.push(diagnostic);
                    return None;
                }
                Some(Expr {
                    kind: ExprKind::Ident(s),
                    span: tok.span,
                })
            }
            TokenKind::Bind => {
                let start = self.advance().span;
                let has_paren = self.eat(&TokenKind::LParen).is_some();
                let (name, nspan) = self.expect_ident("state variable name after 'bind'")?;
                let end = if has_paren {
                    self.expect(&TokenKind::RParen, "')'")?.span
                } else {
                    nspan
                };
                Some(Expr {
                    kind: ExprKind::Bind(name),
                    span: start.merge(end),
                })
            }
            TokenKind::LBracket => {
                let start = self.advance().span;
                let mut items = Vec::new();
                while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
                    if self.at_spread() {
                        return self.foreign_list_spread(start, items);
                    }
                    items.push(self.parse_expr()?);
                    if self.eat(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                let end = self.expect(&TokenKind::RBracket, "']'")?.span;
                Some(Expr {
                    kind: ExprKind::List(items),
                    span: start.merge(end),
                })
            }
            TokenKind::LParen => {
                if self.is_lambda_ahead() {
                    let start = self.advance().span;
                    let mut params = Vec::new();
                    while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
                        let (p, _) = self.expect_ident("lambda parameter")?;
                        params.push(p);
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen, "')'")?;
                    self.lambda_body(start, params)
                } else {
                    self.advance();
                    let inner = self.parse_expr()?;
                    self.expect(&TokenKind::RParen, "')'")?;
                    Some(inner)
                }
            }
            TokenKind::LBrace
                if self.peek_nth(1).kind == TokenKind::DotDot
                    && self.peek_nth(2).kind == TokenKind::Dot =>
            {
                self.foreign_record_spread()
            }
            TokenKind::LBrace => {
                let is_empty_map = matches!(self.peek_nth(1).kind, TokenKind::Colon)
                    && matches!(self.peek_nth(2).kind, TokenKind::RBrace);
                let is_kv_map = matches!(
                    self.peek_nth(1).kind,
                    TokenKind::StringLit(_) | TokenKind::RawStringLit(_)
                ) && matches!(self.peek_nth(2).kind, TokenKind::Colon);
                if let (TokenKind::Ident(key), TokenKind::Colon) =
                    (&self.peek_nth(1).kind, &self.peek_nth(2).kind)
                {
                    let key = key.clone();
                    let span = self.peek_nth(1).span;
                    let quoted = self.quote_map_keys();
                    let mut diag = Diagnostic::error(
                        "E0018",
                        "syntax",
                        format!("Map keys are strings. Write \"{key}\" instead of {key}"),
                        span,
                    );
                    if let Some((whole, text)) = quoted {
                        diag = diag.with_fix("Put the keys in quotes", whole, text);
                    }
                    self.diagnostics.push(
                        diag.with_hint(format!(
                            "A map looks like {{\"{key}\": value}} and is read with m[\"{key}\"]. For fixed fields declare 'model Name {{ {key}: Type }}' and create it with Name({key}: value)."
                        )),
                    );
                    return None;
                }
                if is_empty_map {
                    let start = self.advance().span;
                    self.advance(); // ':'
                    let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                    Some(Expr {
                        kind: ExprKind::Map(Vec::new()),
                        span: start.merge(end),
                    })
                } else if is_kv_map {
                    let start = self.advance().span;
                    let mut entries = Vec::new();
                    while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                        let k = self.parse_expr()?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        let v = self.parse_expr()?;
                        entries.push((k, v));
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
                    Some(Expr {
                        kind: ExprKind::Map(entries),
                        span: start.merge(end),
                    })
                } else {
                    let blk = self.parse_block()?;
                    let span = blk.span;
                    Some(Expr {
                        kind: ExprKind::Block(blk),
                        span,
                    })
                }
            }
            TokenKind::If => {
                let start = self.advance().span;
                self.parse_if(start)
            }
            TokenKind::Optimistic => {
                let start = self.advance().span;
                let blk = self.parse_block()?;
                let end = blk.span;
                Some(Expr {
                    kind: ExprKind::Optimistic(blk),
                    span: start.merge(end),
                })
            }
            TokenKind::Match => self.parse_match(),
            _ => {
                let mut diag = Diagnostic::error(
                    "E0018",
                    "syntax",
                    format!("Expected expression, found {}", tok.kind.describe()),
                    tok.span,
                );
                if tok.kind == TokenKind::Slash {
                    self.foreign_regex();
                    return None;
                }
                if matches!(tok.kind, TokenKind::Lt | TokenKind::Gt | TokenKind::Pipe) {
                    diag = diag.with_hint(
                        "There are no operators on bits. Join conditions with && and ||.",
                    );
                }
                if tok.kind == TokenKind::Else {
                    diag = diag
                        .with_hint("An 'else' follows the '}' that closes the block of its 'if'.");
                }
                if matches!(
                    tok.kind,
                    TokenKind::Assert | TokenKind::Let | TokenKind::For | TokenKind::While
                ) {
                    diag = diag.with_hint(
                        "This is a statement, not a value. After '=>' put it inside braces: '=> { ... }'.",
                    );
                }
                self.diagnostics.push(diag);
                None
            }
        }
    }

    /// The rest of an 'if', after the word itself.
    fn parse_if(&mut self, start: Span) -> Option<Expr> {
        if self.eat(&TokenKind::Let).is_some() {
            let pattern = self.parse_pattern()?;
            self.expect(&TokenKind::Eq, "'='")?;
            let subject = self.parse_expr()?;
            let then_block = self.parse_block()?;
            let mut end = then_block.span;
            let else_block = if self.eat(&TokenKind::Else).is_some() {
                if self.check(&TokenKind::If) {
                    let nested_if = self.parse_primary()?;
                    end = nested_if.span;
                    Block {
                        span: nested_if.span,
                        stmts: vec![Stmt::Expr(nested_if)],
                    }
                } else {
                    let eb = self.parse_block()?;
                    end = eb.span;
                    eb
                }
            } else {
                Block {
                    stmts: Vec::new(),
                    span: end,
                }
            };
            let pspan = pattern_span(&pattern);
            let then_span = then_block.span;
            let else_span = else_block.span;
            return Some(Expr {
                kind: ExprKind::Match {
                    subject: Box::new(subject),
                    arms: vec![
                        MatchArm {
                            pattern,
                            body: Expr {
                                kind: ExprKind::Block(then_block),
                                span: then_span,
                            },
                            span: pspan.merge(then_span),
                        },
                        MatchArm {
                            pattern: Pattern::Wildcard(else_span),
                            body: Expr {
                                kind: ExprKind::Block(else_block),
                                span: else_span,
                            },
                            span: else_span,
                        },
                    ],
                },
                span: start.merge(end),
            });
        }
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let mut end = then_block.span;
        let elif = self.foreign_elif();
        let else_block = if elif.is_some() || self.eat(&TokenKind::Else).is_some() {
            if elif.is_some() || self.check(&TokenKind::If) {
                let nested_if = match elif {
                    Some(word) => self.parse_if(word)?,
                    None => self.parse_primary()?,
                };
                end = nested_if.span;
                Some(Block {
                    span: nested_if.span,
                    stmts: vec![Stmt::Expr(nested_if)],
                })
            } else {
                let eb = self.parse_block()?;
                end = eb.span;
                Some(eb)
            }
        } else {
            None
        };
        Some(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_block,
            },
            span: start.merge(end),
        })
    }

    /// A 'match', from the word itself.
    fn parse_match(&mut self) -> Option<Expr> {
        let start = self.advance().span;
        let subject = self.parse_expr()?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut arms = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            let pattern = self.parse_pattern()?;
            self.match_arrow()?;
            let body = if self.check(&TokenKind::LBrace) {
                let blk = self.parse_block()?;
                let bspan = blk.span;
                Expr {
                    kind: ExprKind::Block(blk),
                    span: bspan,
                }
            } else if self.check(&TokenKind::Return) {
                let stmt = self.parse_stmt()?;
                let sspan = match &stmt {
                    Stmt::Return { span, .. } => *span,
                    _ => start,
                };
                Expr {
                    kind: ExprKind::Block(Block {
                        stmts: vec![stmt],
                        span: sspan,
                    }),
                    span: sspan,
                }
            } else {
                self.parse_expr()?
            };
            let pspan = pattern_span(&pattern);
            let arm_span = pspan.merge(body.span);
            arms.push(MatchArm {
                pattern,
                body,
                span: arm_span,
            });
            self.eat(&TokenKind::Comma);
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?.span;
        Some(Expr {
            kind: ExprKind::Match {
                subject: Box::new(subject),
                arms,
            },
            span: start.merge(end),
        })
    }

    fn parse_pattern(&mut self) -> Option<Pattern> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(s) if s == "_" => {
                self.advance();
                Some(Pattern::Wildcard(tok.span))
            }
            TokenKind::Ident(s) if s == "None" || s == "none" => {
                self.advance();
                let span = if self.eat(&TokenKind::LParen).is_some() {
                    tok.span
                        .merge(self.expect(&TokenKind::RParen, "')' after none")?.span)
                } else {
                    tok.span
                };
                Some(Pattern::None(span))
            }
            TokenKind::Ident(s) => {
                self.advance();
                if self.eat(&TokenKind::Dot).is_some() {
                    let (mut variant, mut vspan) = self.expect_ident("enum variant name")?;
                    let mut s = s;
                    // Qualified enum via module alias: `m.Status.Active`
                    while self.check(&TokenKind::Dot)
                        && matches!(self.peek_nth(1).kind, TokenKind::Ident(_))
                    {
                        self.advance();
                        let (next, nspan) = self.expect_ident("enum variant name")?;
                        s.push('.');
                        s.push_str(&variant);
                        variant = next;
                        vspan = nspan;
                    }
                    let mut end = vspan;
                    let (binding, has_parens) = if self.eat(&TokenKind::LParen).is_some() {
                        let b = if self.check(&TokenKind::RParen) {
                            None
                        } else {
                            let (bn, _) = self.expect_ident("pattern binding")?;
                            self.one_binding()?;
                            if bn == "_" {
                                None
                            } else {
                                Some(bn)
                            }
                        };
                        end = self.expect(&TokenKind::RParen, "')'")?.span;
                        (b, true)
                    } else {
                        (None, false)
                    };
                    Some(Pattern::EnumVariant {
                        enum_name: s,
                        variant,
                        binding,
                        has_parens,
                        span: tok.span.merge(end),
                    })
                } else if self.eat(&TokenKind::LParen).is_some() {
                    let binding = if self.check(&TokenKind::RParen) {
                        None
                    } else {
                        let (b, _) = self.expect_ident("pattern binding")?;
                        self.one_binding()?;
                        if b == "_" {
                            None
                        } else {
                            Some(b)
                        }
                    };
                    let end = self.expect(&TokenKind::RParen, "')'")?.span;
                    // The same spellings work when constructing and destructuring.
                    let tag = match s.as_str() {
                        "ok" => "Ok".into(),
                        "err" => "Err".into(),
                        "some" => "Some".into(),
                        _ => s,
                    };
                    Some(Pattern::Variant {
                        tag,
                        binding,
                        span: tok.span.merge(end),
                    })
                } else {
                    Some(Pattern::Ident(s, tok.span))
                }
            }
            TokenKind::Minus => {
                let start = self.advance().span;
                match self.peek_kind().clone() {
                    TokenKind::IntLit(n) => {
                        let end = self.advance().span;
                        Some(Pattern::Int(-n, start.merge(end)))
                    }
                    _ => {
                        let next_tok = self.peek().clone();
                        self.diagnostics.push(Diagnostic::error(
                            "E0019",
                            "syntax",
                            format!(
                                "Expected integer literal after '-' in match pattern, found {}",
                                next_tok.kind.describe()
                            ),
                            next_tok.span,
                        ));
                        None
                    }
                }
            }
            TokenKind::IntLit(n) => {
                self.advance();
                Some(Pattern::Int(n, tok.span))
            }
            TokenKind::True => {
                self.advance();
                Some(Pattern::Bool(true, tok.span))
            }
            TokenKind::False => {
                self.advance();
                Some(Pattern::Bool(false, tok.span))
            }
            TokenKind::StringLit(s) => {
                self.advance();
                Some(Pattern::Str(s, tok.span))
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "E0019",
                    "syntax",
                    format!("Expected match pattern, found {}", tok.kind.describe()),
                    tok.span,
                ));
                None
            }
        }
    }

    fn build_string_or_template(&mut self, raw: String, span: Span, has_escapes: bool) -> Expr {
        if !raw.contains('{') && !raw.contains('\u{E000}') {
            return Expr {
                kind: ExprKind::Str(raw),
                span,
            };
        }
        let mut parts = Vec::new();
        let mut lit = String::new();
        let bytes = raw.as_bytes();
        let mut i = 0usize;
        let mut has_expr = false;

        while i < bytes.len() {
            let ch = raw[i..].chars().next().unwrap();
            if ch == '\u{E000}' {
                lit.push('{');
                i += ch.len_utf8();
                continue;
            }
            if bytes[i] == b'{' {
                let expr_start = i + 1;
                let mut depth = 1usize;
                i += 1;
                while i < bytes.len() && depth > 0 {
                    if bytes[i] == b'{' {
                        depth += 1;
                    } else if bytes[i] == b'}' {
                        depth -= 1;
                    }
                    if depth > 0 {
                        let c2 = raw[i..].chars().next().unwrap();
                        i += c2.len_utf8();
                    }
                }
                if depth == 0 {
                    if !lit.is_empty() {
                        parts.push(TemplatePart::Literal(std::mem::take(&mut lit)));
                    }
                    let expr_src = &raw[expr_start..i];
                    let diag_span = if !has_escapes {
                        let offset = span.start + 1 + expr_start;
                        Span::new(offset, offset + expr_src.len())
                    } else {
                        span
                    };
                    let (mut sub_tokens, sub_lex_diags) = Lexer::new(expr_src).tokenize();
                    if !has_escapes {
                        let offset = span.start + 1 + expr_start;
                        for t in &mut sub_tokens {
                            t.span = Span::new(t.span.start + offset, t.span.end + offset);
                        }
                    } else {
                        for t in &mut sub_tokens {
                            t.span = span;
                        }
                    }
                    if !sub_lex_diags.is_empty() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0020",
                            "syntax",
                            format!("Invalid interpolation expression '{{{}}}'", expr_src),
                            diag_span,
                        ));
                    } else {
                        let mut sub = Parser {
                            tokens: sub_tokens,
                            pos: 0,
                            diagnostics: Vec::new(),
                            skipped: false,
                            source: expr_src.to_string(),
                            base_offset: span.start + 1 + expr_start,
                            superseded: Vec::new(),
                            derived: Vec::new(),
                        };
                        match sub.parse_expr() {
                            // A form from another language has its own message, and the
                            // parser read it as the Smoke one.
                            Some(expr)
                                if sub.check(&TokenKind::Eof)
                                    && (sub.diagnostics.is_empty()
                                        || !has_escapes
                                            && sub
                                                .diagnostics
                                                .iter()
                                                .all(|d| d.category == "ai-habit")) =>
                            {
                                self.diagnostics.append(&mut sub.diagnostics);
                                parts.push(TemplatePart::Expr(expr));
                                has_expr = true;
                            }
                            _ => {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0020",
                                        "syntax",
                                        format!(
                                            "Invalid interpolation expression '{{{}}}' (syntax error or unexpected trailing tokens)",
                                            expr_src
                                        ),
                                        diag_span,
                                    )
                                    .with_hint(
                                        "String interpolations must contain a single valid expression, or escape braces with '\\{'.",
                                    ),
                                );
                            }
                        }
                    }
                    i += 1; // skip '}'
                } else {
                    lit.push('{');
                    lit.push_str(&raw[expr_start..]);
                    break;
                }
            } else {
                lit.push(ch);
                i += ch.len_utf8();
            }
        }

        if !has_expr {
            return Expr {
                kind: ExprKind::Str(lit),
                span,
            };
        }
        if !lit.is_empty() {
            parts.push(TemplatePart::Literal(lit));
        }
        Expr {
            kind: ExprKind::Template(parts),
            span,
        }
    }
}

fn ui_node_span(n: &UiNode) -> Span {
    match n {
        UiNode::If { span, .. }
        | UiNode::IfLet { span, .. }
        | UiNode::Match { span, .. }
        | UiNode::For { span, .. }
        | UiNode::Element { span, .. } => *span,
    }
}

fn pattern_span(p: &Pattern) -> Span {
    match p {
        Pattern::Wildcard(s)
        | Pattern::None(s)
        | Pattern::Variant { span: s, .. }
        | Pattern::EnumVariant { span: s, .. }
        | Pattern::Ident(_, s)
        | Pattern::Int(_, s)
        | Pattern::Bool(_, s)
        | Pattern::Str(_, s) => *s,
    }
}

fn join_route_prefix(prefix: &str, route: &str) -> String {
    let base = prefix.trim_end_matches('/');
    let sub = route.trim();
    if sub.is_empty() || sub == "/" {
        if base.is_empty() {
            "/".to_string()
        } else {
            base.to_string()
        }
    } else if sub.starts_with('/') {
        format!("{base}{sub}")
    } else {
        format!("{base}/{sub}")
    }
}
