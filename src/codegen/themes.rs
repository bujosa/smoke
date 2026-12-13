//! Shared theme values are resolved before code generation. Only the platform
//! adapters below translate them to CSS or React Native conventions.
use crate::json::{escape_str, Json};
use crate::theme::Theme;
use std::fmt::Write;

pub fn css(t: &Theme, out: &mut String) {
    let font = match t.font.as_str() {
        "system" => "system-ui, sans-serif".to_owned(),
        "serif" => "Georgia, serif".to_owned(),
        "mono" => "ui-monospace, monospace".to_owned(),
        family => format!(r#""{family}", system-ui, sans-serif"#),
    };
    // Names are identifiers, font names are restricted and all colors have
    // already been checked for exactly six hexadecimal digits.
    writeln!(out, "\n:root[data-ae-theme=\"{}\"] {{", t.name).unwrap();
    for (name, value) in [
        ("bg", t.background.as_str()),
        ("surface", &t.surface),
        ("surface-2", &t.background),
        ("surface-border", &t.border),
        ("surface-border-strong", &t.border),
        ("text", &t.text),
        ("muted", &t.muted),
        ("accent", &t.primary),
        ("accent-hover", &t.primary),
        ("focus-ring", &t.primary),
        ("on-primary", &t.on_primary),
        ("font", &font),
        ("page-layout", "flex"),
        ("badge-neutral-bg", "var(--surface-2)"),
        ("badge-neutral-fg", "var(--muted)"),
        ("badge-accent-bg", "var(--accent)"),
        ("badge-accent-fg", "var(--on-primary)"),
    ] {
        writeln!(out, "  --{name}: {value};").unwrap();
    }
    for (name, value) in [
        ("font-size", t.font_size),
        ("title-size", t.title_size),
        ("spacing", t.spacing),
        ("radius", t.radius),
        ("control-radius", t.radius),
    ] {
        writeln!(out, "  --{name}: {value}px;").unwrap();
    }
    writeln!(
        out,
        "  color-scheme: {};\n}}",
        if t.dark() { "dark" } else { "light" }
    )
    .unwrap();
}

fn motion(t: &Theme) -> Json {
    let mut options = Vec::new();
    if let Some(effect) = &t.motion {
        options.push(("effect", Json::s(effect)));
    }
    if let Some(duration) = t.duration {
        options.push(("duration", Json::Num(duration.into())));
    }
    Json::obj(options)
}

pub fn web_registry(themes: &[Theme]) -> String {
    let entries = themes
        .iter()
        .map(|t| {
            Json::Arr(vec![
                Json::s(&t.name),
                Json::obj(vec![
                    ("background", Json::s(&t.background)),
                    ("dark", Json::Bool(t.dark())),
                    ("motion", motion(t)),
                ]),
            ])
        })
        .collect();
    format!(
        "const __ae_themes = new Map({});\n",
        Json::Arr(entries).to_compact()
    )
}

pub fn native_registry(themes: &[Theme]) -> String {
    let mut out = String::from("const __ae_themes = new Map<string, __ae_Theme>([\n");
    for t in themes {
        let design = Json::obj(vec![
            ("dark", Json::Bool(t.dark())),
            ("bg", Json::s(&t.background)),
            ("surface", Json::s(&t.surface)),
            ("surface2", Json::s(&t.background)),
            ("border", Json::s(&t.border)),
            ("borderStrong", Json::s(&t.border)),
            ("text", Json::s(&t.text)),
            ("muted", Json::s(&t.muted)),
            ("accent", Json::s(&t.primary)),
            ("onAccent", Json::s(&t.on_primary)),
            ("font", Json::s(&t.font)),
            ("fontSize", Json::Num(t.font_size.into())),
            ("titleSize", Json::Num(t.title_size.into())),
            ("spacing", Json::Num(t.spacing.into())),
            ("radius", Json::Num(t.radius.into())),
            ("motion", motion(t)),
        ]);
        writeln!(
            out,
            "  [{}, __ae_design({})],",
            escape_str(&t.name),
            design.to_compact()
        )
        .unwrap();
    }
    out.push_str("]);\n");
    out
}
