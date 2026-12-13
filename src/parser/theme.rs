use super::*;
use crate::theme::{Theme, MOTION_EFFECTS};
use std::collections::HashSet;

impl Parser {
    pub(super) fn parse_theme(&mut self) -> Option<Theme> {
        let (name, span) = self.expect_ident("theme name")?;
        self.expect(&TokenKind::LBrace, "'{' after theme name")?;
        let mut theme = Theme::new(name, span);
        let mut seen = HashSet::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            let (field, at) = self.expect_ident("theme field")?;
            self.expect(&TokenKind::Colon, "':' before theme value")?;
            if self.check(&TokenKind::RBrace) || self.check(&TokenKind::Eof) {
                self.diagnostics.push(Diagnostic::error(
                    "E0052",
                    "theme",
                    format!("Missing value for '{field}'"),
                    at,
                ));
                break;
            }
            let token = self.advance();
            if !seen.insert(field.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0052",
                    "theme",
                    format!("Duplicate theme field '{field}'"),
                    at,
                ));
            } else if let Err(error) = set_field(&mut theme, &field, &token.kind) {
                let (location, expected) = match error {
                    FieldError::Unknown => (at, "Unknown theme field. Use primary, on_primary, background, surface, text, muted, border, font, font_size, title_size, spacing, radius, motion or duration.".into()),
                    FieldError::Invalid(message) => (token.span, message),
                };
                self.diagnostics.push(Diagnostic::error(
                    "E0052",
                    "theme",
                    format!("{}.{}: {expected}", theme.name, field),
                    location,
                ));
            }
            self.eat(&TokenKind::Comma)
                .or_else(|| self.eat(&TokenKind::Semi));
        }
        self.expect(&TokenKind::RBrace, "'}' after theme")?;
        theme.resolve();
        Some(theme)
    }
}

enum FieldError {
    Unknown,
    Invalid(String),
}

fn set_field(t: &mut Theme, field: &str, value: &TokenKind) -> Result<(), FieldError> {
    use FieldError::Invalid;
    let text = match value {
        TokenKind::StringLit(s) | TokenKind::RawStringLit(s) => s.as_str(),
        _ => "",
    };
    let number = |min, max| match value {
        TokenKind::IntLit(n) if (min..=max).contains(n) => Ok(*n),
        _ => Err(Invalid(format!("Expected an integer from {min} to {max}"))),
    };
    let color = || {
        if text.len() == 7
            && text.starts_with('#')
            && text[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            Ok(text.to_string())
        } else {
            Err(Invalid("Expected a quoted #RRGGBB color".into()))
        }
    };
    match field {
        "primary" => t.primary = color()?,
        "on_primary" => t.on_primary = color()?,
        "background" => t.background = color()?,
        "surface" => t.surface = color()?,
        "text" => t.text = color()?,
        "muted" => t.muted = color()?,
        "border" => t.border = color()?,
        "font" => {
            if text.trim().is_empty()
                || text.len() > 80
                || !text
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            {
                return Err(Invalid(
                    r#"Use "system", "serif", "mono" or an installed font family"#.into(),
                ));
            }
            t.font = text.trim().to_owned();
        }
        "font_size" => t.font_size = number(8, 96)? as u16,
        "title_size" => t.title_size = number(8, 160)? as u16,
        "spacing" => t.spacing = number(0, 256)? as u16,
        "radius" => t.radius = number(0, 999)? as u16,
        "motion" if MOTION_EFFECTS.contains(&text) => t.motion = Some(text.into()),
        "motion" => {
            return Err(Invalid(format!(
                "Choose one of {}",
                MOTION_EFFECTS.join(", ")
            )))
        }
        "duration" => t.duration = Some(number(16, 120_000)? as u32),
        _ => return Err(FieldError::Unknown),
    }
    Ok(())
}
