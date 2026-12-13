//! Resolved design values shared by CSS and native generation.
use crate::span::Span;

pub const BUILTINS: &[&str] = &["focus", "store", "dark", "ocean", "docs"];
pub const MOTION_EFFECTS: &[&str] = &[
    "fade", "rise", "slide", "pop", "float", "drift", "sway", "spin", "breathe", "twinkle",
    "spring", "flip", "bounce",
];

#[derive(Clone, Debug)]
pub struct Theme {
    pub name: String,
    pub span: Span,
    pub primary: String,
    pub on_primary: String,
    pub background: String,
    pub surface: String,
    pub text: String,
    pub muted: String,
    pub border: String,
    pub font: String,
    pub font_size: u16,
    pub title_size: u16,
    pub spacing: u16,
    pub radius: u16,
    pub motion: Option<String>,
    pub duration: Option<u32>,
}

impl Theme {
    pub fn new(name: String, span: Span) -> Self {
        Self {
            name,
            span,
            primary: "#55368A".into(),
            background: "#F8F8FC".into(),
            on_primary: String::new(),
            surface: String::new(),
            text: String::new(),
            muted: String::new(),
            border: String::new(),
            font: "system".into(),
            font_size: 16,
            title_size: 32,
            spacing: 16,
            radius: 12,
            motion: None,
            duration: None,
        }
    }

    /// Complete omitted colors after reading the block, independent of field order.
    pub(crate) fn resolve(&mut self) {
        let dark = self.dark();
        let fallback = |color: &mut String, light: &str, night: &str| {
            if color.is_empty() {
                *color = if dark { night } else { light }.to_owned();
            }
        };
        fallback(&mut self.surface, "#FFFFFF", "#202235");
        fallback(&mut self.text, "#171823", "#F7F7FC");
        fallback(&mut self.muted, "#575969", "#BCC0D3");
        fallback(&mut self.border, "#DADBE7", "#454962");
        if self.on_primary.is_empty() {
            self.on_primary = if is_dark(&self.primary) {
                "#FFFFFF"
            } else {
                "#000000"
            }
            .into();
        }
    }

    pub fn dark(&self) -> bool {
        is_dark(&self.background)
    }
}

// Relative luminance at which white and black have equal contrast.
fn is_dark(hex: &str) -> bool {
    let channel = |i| {
        let v = u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5) < 0.17913
}
