use crate::diagnostic::Diagnostic;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Keywords
    Import,
    Model,
    Enum,
    Service,
    View,
    Route,
    Fn,
    State,
    Derived,
    OnMount,
    OnLive,
    OnChannel,
    Optimistic,
    Render,
    Let,
    Mut,
    If,
    Else,
    Match,
    For,
    In,
    While,
    Break,
    Continue,
    Return,
    Uses,
    Requires,
    Ensures,
    Where,
    Test,
    Assert,
    Bind,
    True,
    False,

    // Identifiers & Literals
    Ident(String),
    IntLit(i64),
    FloatLit(f64),
    StringLit(String),
    RawStringLit(String),

    // Punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semi,
    Dot,
    DotDot,
    DotDotEq, // ..=
    Arrow,    // ->
    FatArrow, // =>
    Question, // ?
    At,       // @

    // Operators
    Plus,
    PlusEq,
    Minus,
    MinusEq,
    Star,
    StarEq,
    Slash,
    SlashEq,
    PercentEq,
    Percent,
    Eq,
    EqEq,
    Bang,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AndAnd,
    OrOr,
    Pipe, // | (only in forms from other languages)

    Eof,
}

impl TokenKind {
    /// Source-like spelling for diagnostics, so messages show `','` instead of `Comma`.
    pub fn describe(&self) -> String {
        use TokenKind::*;
        let text = match self {
            Ident(name) => return format!("'{name}'"),
            IntLit(n) => return format!("'{n}'"),
            FloatLit(n) => return format!("'{n}'"),
            StringLit(_) | RawStringLit(_) => return "a string".into(),
            Eof => return "the end of the file".into(),
            Import => "import",
            Model => "model",
            Enum => "enum",
            Service => "service",
            View => "view",
            Route => "route",
            Fn => "fn",
            State => "state",
            Derived => "derived",
            OnMount => "on_mount",
            OnLive => "on_live",
            OnChannel => "on_channel",
            Optimistic => "optimistic",
            Render => "render",
            Let => "let",
            Mut => "mut",
            If => "if",
            Else => "else",
            Match => "match",
            For => "for",
            In => "in",
            While => "while",
            Break => "break",
            Continue => "continue",
            Return => "return",
            Uses => "uses",
            Requires => "requires",
            Ensures => "ensures",
            Where => "where",
            Test => "test",
            Assert => "assert",
            Bind => "bind",
            True => "true",
            False => "false",
            LParen => "(",
            RParen => ")",
            LBrace => "{",
            RBrace => "}",
            LBracket => "[",
            RBracket => "]",
            Comma => ",",
            Colon => ":",
            Semi => ";",
            Dot => ".",
            DotDot => "..",
            DotDotEq => "..=",
            Arrow => "->",
            FatArrow => "=>",
            Question => "?",
            At => "@",
            Plus => "+",
            PlusEq => "+=",
            Minus => "-",
            MinusEq => "-=",
            Star => "*",
            StarEq => "*=",
            Slash => "/",
            SlashEq => "/=",
            PercentEq => "%=",
            Percent => "%",
            Eq => "=",
            EqEq => "==",
            Bang => "!",
            BangEq => "!=",
            Lt => "<",
            LtEq => "<=",
            Gt => ">",
            GtEq => ">=",
            AndAnd => "&&",
            OrOr => "||",
            Pipe => "|",
        };
        format!("'{text}'")
    }
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub newline_before: bool,
    pub has_escapes: bool,
}

/// JavaScript, which runs most targets, counts one by one up to here.
pub const LARGEST_INT: i64 = 9_007_199_254_740_991;

pub struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    base_offset: usize,
    pub diagnostics: Vec<Diagnostic>,
    /// The token just read was 'var', which stands for 'let mut'.
    var_keyword: bool,
    /// Where the first text that goes over several lines starts.
    first_long_text: Option<usize>,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self::new_with_offset(src, 0)
    }

    pub fn new_with_offset(src: &'a str, base_offset: usize) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            base_offset,
            diagnostics: Vec::new(),
            var_keyword: false,
            first_long_text: None,
        }
    }

    fn mk_span(&self, start: usize, end: usize) -> Span {
        Span::new(self.base_offset + start, self.base_offset + end)
    }

    pub fn tokenize(mut self) -> (Vec<Token>, Vec<Diagnostic>) {
        let mut tokens = Vec::new();
        let mut pending_newline = false;
        loop {
            if self.skip_ws_and_comments() {
                pending_newline = true;
            }
            if self.pos >= self.bytes.len() {
                tokens.push(Token {
                    kind: TokenKind::Eof,
                    span: self.mk_span(self.pos, self.pos),
                    newline_before: pending_newline,
                    has_escapes: false,
                });
                break;
            }
            if let Some(mut tok) = self.next_token() {
                tok.newline_before = pending_newline;
                pending_newline = false;
                let end = tok.span.end;
                tokens.push(tok);
                if std::mem::take(&mut self.var_keyword) {
                    tokens.push(Token {
                        kind: TokenKind::Mut,
                        span: Span::new(end, end),
                        newline_before: false,
                        has_escapes: false,
                    });
                }
            }
        }
        (tokens, self.diagnostics)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_next(&self) -> Option<u8> {
        self.bytes.get(self.pos + 1).copied()
    }

    fn skip_ws_and_comments(&mut self) -> bool {
        let mut saw_newline = false;
        loop {
            while let Some(b) = self.peek() {
                if b.is_ascii_whitespace() {
                    if b == b'\n' {
                        saw_newline = true;
                    }
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.peek() == Some(b'/') && self.peek_next() == Some(b'/') {
                self.pos += 2;
                while let Some(b) = self.peek() {
                    self.pos += 1;
                    if b == b'\n' {
                        saw_newline = true;
                        break;
                    }
                }
                continue;
            }
            if self.peek() == Some(b'/') && self.peek_next() == Some(b'*') {
                let start = self.pos;
                self.pos += 2;
                let mut closed = false;
                while self.pos + 1 < self.bytes.len() {
                    if self.bytes[self.pos] == b'\n' {
                        saw_newline = true;
                    }
                    if self.bytes[self.pos] == b'*' && self.bytes[self.pos + 1] == b'/' {
                        self.pos += 2;
                        closed = true;
                        break;
                    }
                    self.pos += 1;
                }
                if !closed {
                    self.pos = self.bytes.len();
                    let span = self.mk_span(start, self.pos);
                    self.diagnostics.push(Diagnostic::error(
                        "E0001",
                        "syntax",
                        "Unterminated block comment",
                        span,
                    ));
                }
                continue;
            }
            break;
        }
        saw_newline
    }

    fn next_token(&mut self) -> Option<Token> {
        let start = self.pos;
        let b = self.peek()?;

        // String literal
        if b == b'"' {
            return Some(self.lex_string());
        }

        // Number literal
        if b.is_ascii_digit() {
            return Some(self.lex_number());
        }

        // Raw string literal: r"..." or r#"..."# (no escaping or {interpolation})
        if b == b'r' {
            if self.peek_next() == Some(b'"') {
                return Some(self.lex_raw_string());
            }
            if self.peek_next() == Some(b'#') {
                let mut h = 1;
                while self.bytes.get(self.pos + h) == Some(&b'#') {
                    h += 1;
                }
                if self.bytes.get(self.pos + h) == Some(&b'"') {
                    return Some(self.lex_raw_string());
                }
            }
        }

        // Identifier or keyword (handle LLM anti-habit tokens gracefully)
        if b.is_ascii_alphabetic() || b == b'_' {
            return self.lex_ident();
        }

        // Three-char LLM anti-habit operators: === and !==
        if b == b'='
            && self.peek_next() == Some(b'=')
            && self.bytes.get(self.pos + 2) == Some(&b'=')
        {
            self.pos += 3;
            let span = self.mk_span(start, self.pos);
            self.diagnostics.push(
                Diagnostic::error("E0033", "ai-habit", "Use '==' instead of '==='", span)
                    .with_hint("Equality is always strict.")
                    .with_fix("Replace '===' with '=='", span, "=="),
            );
            return Some(Token {
                kind: TokenKind::EqEq,
                span,
                newline_before: false,
                has_escapes: false,
            });
        }
        if b == b'!'
            && self.peek_next() == Some(b'=')
            && self.bytes.get(self.pos + 2) == Some(&b'=')
        {
            self.pos += 3;
            let span = self.mk_span(start, self.pos);
            self.diagnostics.push(
                Diagnostic::error("E0033", "ai-habit", "Use '!=' instead of '!=='", span)
                    .with_hint("Inequality is always strict.")
                    .with_fix("Replace '!==' with '!='", span, "!="),
            );
            return Some(Token {
                kind: TokenKind::BangEq,
                span,
                newline_before: false,
                has_escapes: false,
            });
        }

        // Three-char range inclusive: ..=
        if b == b'.'
            && self.peek_next() == Some(b'.')
            && self.bytes.get(self.pos + 2) == Some(&b'=')
        {
            self.pos += 3;
            return Some(Token {
                kind: TokenKind::DotDotEq,
                span: self.mk_span(start, self.pos),
                newline_before: false,
                has_escapes: false,
            });
        }

        // LLM anti-habit operator: :: (use '.' in Aether)
        if b == b':' && self.peek_next() == Some(b':') {
            self.pos += 2;
            let span = self.mk_span(start, self.pos);
            self.diagnostics.push(
                Diagnostic::error(
                    "E0035",
                    "ai-habit",
                    "Use '.' instead of '::' for enum variants and member access",
                    span,
                )
                .with_hint("Write 'Enum.Variant' using a dot ('.') instead of '::'.")
                .with_fix("Replace '::' with '.'", span, "."),
            );
            return Some(Token {
                kind: TokenKind::Dot,
                span,
                newline_before: false,
                has_escapes: false,
            });
        }

        // Two-char operators
        let next = self.peek_next();
        let two = match (b, next) {
            (b'-', Some(b'>')) => Some(TokenKind::Arrow),
            (b'=', Some(b'>')) => Some(TokenKind::FatArrow),
            (b'=', Some(b'=')) => Some(TokenKind::EqEq),
            (b'!', Some(b'=')) => Some(TokenKind::BangEq),
            (b'<', Some(b'=')) => Some(TokenKind::LtEq),
            (b'>', Some(b'=')) => Some(TokenKind::GtEq),
            (b'&', Some(b'&')) => Some(TokenKind::AndAnd),
            (b'|', Some(b'|')) => Some(TokenKind::OrOr),
            (b'.', Some(b'.')) => Some(TokenKind::DotDot),
            (b'+', Some(b'=')) => Some(TokenKind::PlusEq),
            (b'-', Some(b'=')) => Some(TokenKind::MinusEq),
            (b'*', Some(b'=')) => Some(TokenKind::StarEq),
            (b'/', Some(b'=')) => Some(TokenKind::SlashEq),
            (b'%', Some(b'=')) => Some(TokenKind::PercentEq),
            _ => None,
        };
        if let Some(kind) = two {
            self.pos += 2;
            return Some(Token {
                kind,
                span: self.mk_span(start, self.pos),
                newline_before: false,
                has_escapes: false,
            });
        }

        // Single-char tokens
        let one = match b {
            b'(' => Some(TokenKind::LParen),
            b')' => Some(TokenKind::RParen),
            b'{' => Some(TokenKind::LBrace),
            b'}' => Some(TokenKind::RBrace),
            b'[' => Some(TokenKind::LBracket),
            b']' => Some(TokenKind::RBracket),
            b',' => Some(TokenKind::Comma),
            b':' => Some(TokenKind::Colon),
            b';' => Some(TokenKind::Semi),
            b'.' => Some(TokenKind::Dot),
            b'?' => Some(TokenKind::Question),
            b'@' => Some(TokenKind::At),
            b'+' => Some(TokenKind::Plus),
            b'-' => Some(TokenKind::Minus),
            b'*' => Some(TokenKind::Star),
            b'/' => Some(TokenKind::Slash),
            b'%' => Some(TokenKind::Percent),
            b'=' => Some(TokenKind::Eq),
            b'!' => Some(TokenKind::Bang),
            b'<' => Some(TokenKind::Lt),
            b'>' => Some(TokenKind::Gt),
            b'|' => Some(TokenKind::Pipe),
            _ => None,
        };

        if let Some(kind) = one {
            self.pos += 1;
            return Some(Token {
                kind,
                span: self.mk_span(start, self.pos),
                newline_before: false,
                has_escapes: false,
            });
        }

        if matches!(
            self.src[self.pos..].chars().next(),
            Some('\'' | '`' | '\u{201C}' | '\u{2018}' | '\u{00AB}')
        ) {
            if let Some(token) = self.lex_foreign_string() {
                return Some(token);
            }
        }

        // Unknown character
        let ch = self.src[self.pos..].chars().next().unwrap();
        self.pos += ch.len_utf8();
        let span = self.mk_span(start, self.pos);
        let mut diag = Diagnostic::error(
            "E0002",
            "syntax",
            format!("Unexpected character '{}'", ch),
            span,
        );
        match ch {
            '#' => {
                diag = diag
                    .with_hint("A comment starts with //. A color goes in quotes: \"#ff8800\".");
                // The rest of the line is the comment.
                let line = self.src[self.pos..]
                    .find('\n')
                    .unwrap_or(self.src.len() - self.pos);
                let at_start = self.src[..start]
                    .rsplit('\n')
                    .next()
                    .is_some_and(|before| before.trim().is_empty());
                if at_start || self.src[self.pos..].starts_with(' ') {
                    diag = diag.with_fix("Replace '#' with '//'", span, "//");
                    self.pos += line;
                }
            }
            '&' => {
                let mut end = self.pos;
                if self.src[end..].starts_with("mut ") {
                    end += 4;
                    self.pos = end;
                }
                diag = diag
                    .with_hint("There are no references. Write the value or its type directly.")
                    .with_fix("Remove '&'", self.mk_span(start, end), "");
            }
            '\'' | '`' | '\u{201C}' | '\u{201D}' | '\u{2018}' | '\u{2019}' => {
                diag = diag.with_hint("A text goes between double quotes: \"hello\".");
            }
            '$' => {
                diag = diag
                    .with_hint("A name has no '$'. Inside a text write {name}.")
                    .with_fix("Remove '$'", span, "");
            }
            '^' | '~' => {
                diag = diag.with_hint("There are no operators on bits.");
            }
            '\\' => diag = diag.with_hint("A statement can go on to the next line without '\\'."),
            _ => {}
        }
        self.diagnostics.push(diag);
        None
    }

    /// `'text'`, `` `text ${value}` `` and text between the quotes of a word processor,
    /// read as the text between double quotes.
    fn lex_foreign_string(&mut self) -> Option<Token> {
        let start = self.pos;
        let open = self.src[start..].chars().next()?;
        let close = match open {
            '\u{201C}' => '\u{201D}',
            '\u{2018}' => '\u{2019}',
            '\u{00AB}' => '\u{00BB}',
            same => same,
        };
        let rest = &self.src[start + open.len_utf8()..];
        let mut end = None;
        let mut escaped = false;
        for (at, ch) in rest.char_indices() {
            if ch == '\n' && open != '`' {
                break;
            }
            if ch == close && !escaped {
                end = Some(at);
                break;
            }
            escaped = ch == '\\' && !escaped;
        }
        let body = &rest[..end?];
        let mut text = body.replace(&format!("\\{close}"), &close.to_string());
        if open == '`' {
            text = text.replace("${", "{");
        }
        // A quote that already has its backslash stays as it is.
        let mut fixed = String::from("\"");
        let mut before = ' ';
        for ch in text.chars() {
            if ch == '"' && before != '\\' {
                fixed.push('\\');
            }
            fixed.push(ch);
            before = ch;
        }
        fixed.push('"');
        self.pos = start + open.len_utf8() + body.len() + close.len_utf8();
        let span = self.mk_span(start, self.pos);
        let hint = if open == '`' {
            "A text goes between double quotes, and {name} puts a value in it: \"Hello, {name}\"."
        } else {
            "A text goes between double quotes: \"hello\"."
        };
        let title = "Use double quotes";
        self.diagnostics.push(
            Diagnostic::error("E0002", "ai-habit", "A text needs double quotes", span)
                .with_hint(hint)
                .with_fix(title, span, fixed),
        );
        Some(Token {
            kind: TokenKind::RawStringLit(text),
            span,
            newline_before: false,
            has_escapes: true,
        })
    }

    /// 'func add(' or 'fun add(', as Go, Swift and Kotlin write 'fn add('.
    fn declares_function(&self) -> bool {
        let rest = self.src[self.pos..].trim_start_matches([' ', '\t']);
        let name = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        name > 0
            && self.peek() == Some(b' ')
            && (rest[name..].starts_with('(') || rest[name..].starts_with('<'))
    }

    fn lex_string(&mut self) -> Token {
        let start = self.pos;
        self.pos += 1; // skip opening '"'
        let mut value = String::new();
        let mut closed = false;
        let mut has_escapes = false;

        while self.pos < self.bytes.len() {
            let ch = self.src[self.pos..].chars().next().unwrap();
            self.pos += ch.len_utf8();
            if ch == '"' {
                closed = true;
                break;
            }
            if ch == '\\' && self.pos < self.bytes.len() {
                has_escapes = true;
                let at = self.pos - 1;
                let esc = self.src[self.pos..].chars().next().unwrap();
                self.pos += esc.len_utf8();
                match esc {
                    'n' => value.push('\n'),
                    'r' => value.push('\r'),
                    't' => value.push('\t'),
                    '"' => value.push('"'),
                    '\\' => value.push('\\'),
                    '{' => value.push('\u{E000}'), // unambiguous sentinel for escaped brace
                    'u' | 'x' => match self.lex_code_point(esc) {
                        Some('{') => value.push('\u{E000}'),
                        Some(ch) => value.push(ch),
                        None => self.wrong_escape(at, esc),
                    },
                    'a'..='z' | 'A'..='Z' | '0'..='9' => self.wrong_escape(at, esc),
                    other => value.push(other),
                }
            } else {
                value.push(ch);
            }
        }

        if !closed {
            // A missing quote turns every later text inside out, so the last one to stay
            // open is rarely the one at fault: blame the first that went over its line.
            let at = self.first_long_text.unwrap_or(start);
            let line = self.src[at..].find('\n').map_or(self.src.len(), |n| at + n);
            let line = at + self.src[at..line].trim_end().len();
            self.diagnostics.push(
                Diagnostic::error(
                    "E0003",
                    "syntax",
                    "This text has no closing quote",
                    self.mk_span(at, line),
                )
                .with_hint("Add \" at the end of the text. Write \\\" for a quote inside it."),
            );
        } else if self.src[start..self.pos].contains('\n') {
            self.first_long_text.get_or_insert(start);
        }

        Token {
            kind: TokenKind::StringLit(value),
            span: self.mk_span(start, self.pos),
            newline_before: false,
            has_escapes,
        }
    }

    /// The character of `\u{1F600}`, `\u00e9` or `\x1b`, after its letter. An emoji can
    /// come in the two halves that JSON writes, `\ud83d\ude00`.
    fn lex_code_point(&mut self, letter: char) -> Option<char> {
        let start = self.pos;
        let rest = &self.src[start..];
        let hex = |text: &str| {
            let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit());
            digits.then(|| u32::from_str_radix(text, 16).ok()).flatten()
        };
        let (code, len) = if letter == 'x' {
            (hex(rest.get(..2)?)?, 2)
        } else if let Some(inside) = rest.strip_prefix('{') {
            let end = inside.find('}').filter(|end| *end <= 6)?;
            (hex(&inside[..end])?, end + 2)
        } else {
            let first = hex(rest.get(..4)?)?;
            let second = rest.get(4..10).and_then(|t| hex(t.strip_prefix("\\u")?));
            match second {
                Some(low @ 0xDC00..=0xDFFF) if (0xD800..0xDC00).contains(&first) => {
                    (0x10000 + ((first - 0xD800) << 10) + (low - 0xDC00), 10)
                }
                _ => (first, 4),
            }
        };
        let ch = char::from_u32(code)?;
        self.pos = start + len;
        Some(ch)
    }

    fn wrong_escape(&mut self, at: usize, letter: char) {
        let rest = self.src[self.pos..].split(['"', '\n']).next().unwrap_or("");
        if let (true, Some(end)) = (rest.starts_with('{') && letter == 'u', rest.find('}')) {
            self.pos += end + 1;
        }
        let span = self.mk_span(at, self.pos);
        let (message, hint) = if matches!(letter, 'u' | 'x') {
            (
                format!("'\\{letter}' needs the number of a character"),
                "Write it as in \\u{1F600} or \\u00e9.",
            )
        } else {
            (
                format!("There is no '\\{letter}' in a text"),
                "Write \\\\ for a backslash. A text also has \\n, \\t, \\r, \\\", \\{ and \\u{1F600}.",
            )
        };
        let mut wrong = Diagnostic::error("E0004", "syntax", message, span).with_hint(hint);
        if !matches!(letter, 'u' | 'x') {
            wrong = wrong.with_fix("Write the backslash", span, format!("\\\\{letter}"));
        }
        self.diagnostics.push(wrong);
    }

    fn lex_raw_string(&mut self) -> Token {
        let start = self.pos;
        self.pos += 1; // skip 'r'
        let mut hashes = 0usize;
        while self.peek() == Some(b'#') {
            hashes += 1;
            self.pos += 1;
        }
        self.pos += 1; // skip opening '"'
        let content_start = self.pos;
        let mut closed = false;
        let mut content_end = self.pos;

        while self.pos < self.bytes.len() {
            if self.bytes[self.pos] == b'"' {
                let mut matched = true;
                for k in 0..hashes {
                    if self.bytes.get(self.pos + 1 + k) != Some(&b'#') {
                        matched = false;
                        break;
                    }
                }
                if matched {
                    content_end = self.pos;
                    self.pos += 1 + hashes;
                    closed = true;
                    break;
                }
            }
            let ch = self.src[self.pos..].chars().next().unwrap();
            self.pos += ch.len_utf8();
        }
        if !closed {
            content_end = self.pos;
            let span = self.mk_span(start, self.pos);
            self.diagnostics.push(Diagnostic::error(
                "E0003",
                "syntax",
                "Unterminated raw string literal",
                span,
            ));
        }
        let value = self.src[content_start..content_end].to_string();
        Token {
            kind: TokenKind::RawStringLit(value),
            span: self.mk_span(start, self.pos),
            newline_before: false,
            has_escapes: false,
        }
    }

    /// `e21`, `e-3` or `E+5` after the digits of a number.
    fn eat_exponent(&mut self) -> bool {
        if !matches!(self.peek(), Some(b'e' | b'E')) {
            return false;
        }
        let mut end = self.pos + 1;
        if matches!(self.bytes.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        let digits = end;
        while self.bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
        if end == digits || self.bytes.get(end).is_some_and(word) {
            return false;
        }
        self.pos = end;
        true
    }

    fn lex_number(&mut self) -> Token {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') && self.peek_next().is_some_and(|c| c.is_ascii_digit()) {
            is_float = true;
            self.pos += 1;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() || b == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        is_float |= self.eat_exponent();
        let raw = self.src[start..self.pos].replace('_', "");
        let kind = if is_float {
            TokenKind::FloatLit(raw.parse::<f64>().unwrap_or(0.0))
        } else {
            let value = raw.parse::<i64>().ok().filter(|n| *n <= LARGEST_INT);
            if value.is_none() {
                let span = self.mk_span(start, self.pos);
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0005",
                        "syntax",
                        format!("{raw} does not fit in an Int"),
                        span,
                    )
                    .with_hint(format!(
                        "The largest Int is {LARGEST_INT}. Write a Float, {raw}.0, for an approximate number, or quotes for a code that is not used to calculate."
                    ))
                    .with_fix("Write a Float", span, format!("{raw}.0")),
                );
            }
            TokenKind::IntLit(value.unwrap_or(0))
        };
        Token {
            kind,
            span: self.mk_span(start, self.pos),
            newline_before: false,
            has_escapes: false,
        }
    }

    fn lex_ident(&mut self) -> Option<Token> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let span = self.mk_span(start, self.pos);
        let text = &self.src[start..self.pos];
        let kind = match text {
            "import" => TokenKind::Import,
            "model" => TokenKind::Model,
            "enum" => TokenKind::Enum,
            "service" => TokenKind::Service,
            "view" => TokenKind::View,
            "route" => TokenKind::Route,
            "fn" => TokenKind::Fn,
            "state" => TokenKind::State,
            "derived" => TokenKind::Derived,
            "on_mount" => TokenKind::OnMount,
            "on_live" => TokenKind::OnLive,
            "on_channel" => TokenKind::OnChannel,
            "optimistic" => TokenKind::Optimistic,
            "render" => TokenKind::Render,
            "let" => TokenKind::Let,
            "mut" => TokenKind::Mut,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "match" => TokenKind::Match,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "while" => TokenKind::While,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "return" => TokenKind::Return,
            "uses" => TokenKind::Uses,
            "requires" => TokenKind::Requires,
            "ensures" => TokenKind::Ensures,
            "where" => TokenKind::Where,
            "test" => TokenKind::Test,
            "assert" => TokenKind::Assert,
            "bind" => TokenKind::Bind,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            // LLM Anti-Habit Diagnostics with deterministic auto-fixes!
            "const" => {
                self.diagnostics.push(
                    Diagnostic::error("E0030", "ai-habit", "Use 'let' instead of 'const'", span)
                        .with_hint(
                            "A 'let' value cannot be reassigned. Write 'let mut' for one that can.",
                        )
                        .with_fix("Replace 'const' with 'let'", span, "let"),
                );
                TokenKind::Let
            }
            "var" => {
                self.diagnostics.push(
                    Diagnostic::error("E0030", "ai-habit", "Use 'let mut' instead of 'var'", span)
                        .with_hint("Use 'let mut' for mutable local variables.")
                        .with_fix("Replace 'var' with 'let mut'", span, "let mut"),
                );
                // Read the rest as the corrected 'let mut', so one mistake gives one message.
                self.var_keyword = true;
                TokenKind::Let
            }
            // function(x) { ... }: the parser gives the '=>' form.
            "function" | "func" if self.src[self.pos..].trim_start().starts_with('(') => {
                TokenKind::Fn
            }
            "func" | "fun" if !self.declares_function() => TokenKind::Ident(text.to_string()),
            "function" | "def" | "func" | "fun" => {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0031",
                        "ai-habit",
                        format!("Use 'fn' instead of '{}'", text),
                        span,
                    )
                    .with_hint("Declare functions with 'fn name(...) -> Type { ... }'.")
                    .with_fix(
                        format!("Replace '{}' with 'fn'", text),
                        span,
                        "fn",
                    ),
                );
                TokenKind::Fn
            }
            "async" | "await" => {
                // Include trailing single space if present so fix leaves clean formatting
                let fix_end = if self.peek() == Some(b' ') {
                    self.pos + 1
                } else {
                    self.pos
                };
                let fix_span = self.mk_span(start, fix_end);
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0032",
                        "ai-habit",
                        format!(
                            "Remove '{}'. Calls wait for their result automatically",
                            text
                        ),
                        span,
                    )
                    .with_hint("Call the function directly. The compiler works out where to wait.")
                    .with_fix(format!("Remove '{}'", text), fix_span, ""),
                );
                return None;
            }
            "null" | "undefined" | "nil" => {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0034",
                        "ai-habit",
                        format!("There is no '{}'. Use none for a missing value", text),
                        span,
                    )
                    .with_hint("A value that may be missing has type Option<T>. Write some(value) or none.")
                    .with_fix(
                        format!("Replace '{}' with 'none'", text),
                        span,
                        "none",
                    ),
                );
                TokenKind::Ident("None".to_string())
            }
            _ => TokenKind::Ident(text.to_string()),
        };
        Some(Token {
            kind,
            span,
            newline_before: false,
            has_escapes: false,
        })
    }
}
