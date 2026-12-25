//! `app Name { ... }`, the Smokestack framework block. Only its shape is read here:
//! `crate::smokestack` checks it against the models once every module is loaded.
use super::*;
use crate::ast::{AppDecl, ResourceDecl, Written};

fn repeated(word: &str, span: Span) -> Diagnostic {
    Diagnostic::error(
        "E0050",
        "syntax",
        format!("Use '{word}' at most once here."),
        span,
    )
}

impl Parser {
    /// A non-empty text in quotes, taken literally.
    fn app_text(&mut self, what: &str) -> Option<Written> {
        match self.peek_kind().clone() {
            TokenKind::StringLit(s) | TokenKind::RawStringLit(s) if !s.trim().is_empty() => {
                let text = s.replace('\u{E000}', "{");
                Some((text, self.advance().span))
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "E0050",
                    "syntax",
                    format!("Expected {what} in quotes."),
                    self.peek().span,
                ));
                None
            }
        }
    }

    /// Stores a value once and reports a second one.
    fn app_once(&mut self, word: &Written, slot: &mut Option<Written>, value: Written) {
        if slot.is_some() {
            self.diagnostics.push(repeated(&word.0, word.1));
        }
        *slot = Some(value);
    }

    fn app_unknown(&mut self, word: &Written, place: &str, allowed: &str) {
        self.diagnostics.push(
            Diagnostic::error(
                "E0050",
                "syntax",
                format!("'{}' is not an option of {place}.", word.0),
                word.1,
            )
            .with_hint(format!("Use {allowed}.")),
        );
    }

    pub(super) fn parse_app(&mut self) -> Option<AppDecl> {
        let start = self.advance().span; // `app`
        let mut app = AppDecl {
            name: self.expect_ident("application name")?,
            title: None,
            lang: None,
            accent: None,
            resources: Vec::new(),
            links: Vec::new(),
            span: start,
        };
        self.expect(&TokenKind::LBrace, "'{'")?;
        while !self.check(&TokenKind::RBrace) {
            let word = self.expect_ident("title, lang, accent, link or resource")?;
            match word.0.as_str() {
                "title" => {
                    let value = self.app_text("the application title")?;
                    self.app_once(&word, &mut app.title, value);
                }
                "lang" => {
                    let value = self.app_text("\"en\" or \"es\"")?;
                    self.app_once(&word, &mut app.lang, value);
                }
                "accent" => {
                    let value = self.app_text("a color such as \"#0F766E\"")?;
                    self.app_once(&word, &mut app.accent, value);
                }
                "link" => {
                    let label = self.app_text("the link text")?;
                    self.expect(&TokenKind::Arrow, "'->' before the path")?;
                    let path = self.app_text("a path such as \"/reports\"")?;
                    app.links.push((label, path));
                }
                "resource" => app.resources.push(self.parse_app_resource()?),
                _ => {
                    self.app_unknown(&word, "app", "title, lang, accent, link or resource");
                    return None;
                }
            }
            self.eat(&TokenKind::Semi);
        }
        app.span = start.merge(self.expect(&TokenKind::RBrace, "'}' after app")?.span);
        Some(app)
    }

    fn parse_app_resource(&mut self) -> Option<ResourceDecl> {
        let mut resource = ResourceDecl {
            model: self.expect_ident("model after resource")?,
            title: None,
            one: None,
            named_by: None,
            columns: Vec::new(),
            labels: Vec::new(),
            write: None,
        };
        if self.eat(&TokenKind::LBrace).is_none() {
            return Some(resource);
        }
        while !self.check(&TokenKind::RBrace) {
            let word = self.expect_ident("title, one, named_by, columns, label or write")?;
            match word.0.as_str() {
                "title" => {
                    let value = self.app_text("the plural name")?;
                    self.app_once(&word, &mut resource.title, value);
                }
                "one" => {
                    let value = self.app_text("the singular name")?;
                    self.app_once(&word, &mut resource.one, value);
                }
                "named_by" => {
                    let value = self.expect_ident("field that names a record")?;
                    self.app_once(&word, &mut resource.named_by, value);
                }
                "write" => {
                    let value = self.app_text("\"members\" or \"admin\"")?;
                    self.app_once(&word, &mut resource.write, value);
                }
                "columns" => {
                    if !resource.columns.is_empty() {
                        self.diagnostics.push(repeated(&word.0, word.1));
                    }
                    loop {
                        resource.columns.push(self.expect_ident("field to show")?);
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                }
                "label" => {
                    let field = self.expect_ident("field or enum value")?;
                    let text = self.app_text("the text to show")?;
                    resource.labels.push((field, text));
                }
                _ => {
                    self.app_unknown(
                        &word,
                        "resource",
                        "title, one, named_by, columns, label or write",
                    );
                    return None;
                }
            }
            self.eat(&TokenKind::Semi);
        }
        self.expect(&TokenKind::RBrace, "'}' after resource")?;
        Some(resource)
    }
}
