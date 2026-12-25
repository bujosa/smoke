//! Color for people who read in a terminal. Pipes, files and tools get plain text.
//!
//! The palette is the one in `brand/README.md`: greys, and one orange for what
//! is burning. A warning is not orange.
use std::io::IsTerminal;

/// Orange, the closest to `#FF5A1F` in the 256 colors that terminals share.
const EMBER: &str = "38;5;202";
const STRONG: &str = "1";
const FAINT: &str = "2";

/// The icon of Smoke in dots. The last line is the ember.
const MARK: [&str; 6] = [
    " ⢠⣴⣶⠟⠉   ",
    " ⢿⣿⣿⣄⡀   ",
    "  ⠙⠻⣿⣿⣷⣄ ",
    "   ⢀⣿⣿⣿⡿ ",
    "   ⣾⣿⣿⠏  ",
    "   ▀▀▀▀  ",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    color: bool,
}

impl Style {
    pub const PLAIN: Self = Self { color: false };

    pub fn stdout() -> Self {
        Self::of(std::io::stdout().is_terminal())
    }

    pub fn stderr() -> Self {
        Self::of(std::io::stderr().is_terminal())
    }

    fn of(terminal: bool) -> Self {
        let color = wants_color(terminal, cfg!(windows), |name| {
            std::env::var(name).ok().filter(|value| !value.is_empty())
        });
        Self { color }
    }

    pub fn is_plain(self) -> bool {
        !self.color
    }

    fn paint(self, code: &str, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn ember(self, text: &str) -> String {
        self.paint(&format!("{STRONG};{EMBER}"), text)
    }

    pub fn strong(self, text: &str) -> String {
        self.paint(STRONG, text)
    }

    pub fn faint(self, text: &str) -> String {
        self.paint(FAINT, text)
    }

    /// White smoke when everything passed, black smoke when something did not.
    /// Both labels set the text and its background, so they read on any theme.
    pub fn smoke(self, passed: bool) -> String {
        match (passed, self.color) {
            (true, true) => self.paint("1;38;5;16;48;5;255", " White smoke "),
            (false, true) => format!(
                "{}{}",
                self.paint("1;48;5;16;38;5;202", " ●"),
                self.paint("1;48;5;16;38;5;255", " Black smoke ")
            ),
            (true, false) => "White smoke.".into(),
            (false, false) => "Black smoke.".into(),
        }
    }

    /// The icon with some lines beside it. Without color only the lines remain.
    pub fn mark(self, beside: &[String]) -> String {
        if !self.color {
            return beside.join("\n") + "\n";
        }
        let first = (MARK.len() - beside.len().min(MARK.len())) / 2;
        let mut out = String::from("\n");
        for (i, art) in MARK.iter().enumerate() {
            let art = match i {
                5 => self.ember(art),
                _ => art.to_string(),
            };
            let text = i.checked_sub(first).and_then(|n| beside.get(n));
            let line = format!("  {art}  {}", text.map_or("", String::as_str));
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    /// Colors the text of `Diagnostic::render_human`.
    pub fn diagnostic(self, text: &str) -> String {
        if !self.color {
            return text.to_string();
        }
        let failed = text.starts_with("error");
        let alert = |text: &str| {
            if failed {
                self.ember(text)
            } else {
                self.strong(text)
            }
        };
        let mut out = String::new();
        let mut in_message = true;
        for line in text.split_inclusive('\n') {
            let (line, end) = match line.strip_suffix('\n') {
                Some(line) => (line, "\n"),
                None => (line, ""),
            };
            if in_message {
                if let Some(place) = line.strip_prefix("  --> ") {
                    in_message = false;
                    out.push_str(&format!("  {} {place}", self.faint("-->")));
                } else if let Some((label, message)) =
                    line.split_once("]: ").filter(|_| out.is_empty())
                {
                    out.push_str(&alert(&format!("{label}]")));
                    out.push_str(&self.strong(&format!(": {message}")));
                } else {
                    out.push_str(&self.strong(line));
                }
            } else if let Some((gutter, code)) = line.split_once(" |") {
                out.push_str(&self.faint(&format!("{gutter} |")));
                let marks = code.trim_start();
                if gutter.trim().is_empty() && marks.starts_with('^') {
                    out.push_str(&code[..code.len() - marks.len()]);
                    out.push_str(&alert(marks));
                } else {
                    out.push_str(code);
                }
            } else {
                out.push_str(line);
            }
            out.push_str(end);
        }
        out
    }
}

/// `NO_COLOR` wins, then `FORCE_COLOR` and `CLICOLOR_FORCE`, then the terminal.
fn wants_color(terminal: bool, windows: bool, env: impl Fn(&str) -> Option<String>) -> bool {
    if env("NO_COLOR").is_some() {
        return false;
    }
    if ["FORCE_COLOR", "CLICOLOR_FORCE"]
        .iter()
        .any(|name| env(name).is_some_and(|value| value != "0" && value != "false"))
    {
        return true;
    }
    if !terminal || env("TERM").as_deref() == Some("dumb") {
        return false;
    }
    // Old Windows consoles print the escape codes. These ones say they do not.
    !windows
        || [
            "WT_SESSION",
            "TERM",
            "TERM_PROGRAM",
            "ANSICON",
            "ConEmuANSI",
        ]
        .iter()
        .any(|name| env(name).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLOR: Style = Style { color: true };

    fn strip(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("\x1b[") {
            out.push_str(before);
            rest = after.split_once('m').map_or("", |(_, rest)| rest);
        }
        out + rest
    }

    #[test]
    fn color_follows_the_terminal_and_the_settings() {
        let wants = |terminal, windows, set: &[(&str, &str)]| {
            wants_color(terminal, windows, |name| {
                set.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_string())
            })
        };
        assert!(wants(true, false, &[]));
        assert!(!wants(false, false, &[]));
        assert!(!wants(true, false, &[("TERM", "dumb")]));
        assert!(!wants(
            true,
            false,
            &[("NO_COLOR", "1"), ("FORCE_COLOR", "1")]
        ));
        assert!(wants(false, false, &[("FORCE_COLOR", "1")]));
        assert!(!wants(false, false, &[("FORCE_COLOR", "0")]));
        assert!(!wants(true, true, &[]));
        assert!(wants(true, true, &[("WT_SESSION", "x")]));
    }

    #[test]
    fn color_never_changes_the_words() {
        let text = "error[E0111]: Expected | found ]: here\n  --> a.smoke:2:3\n  |\n2 |   a | b\n  |   ^^^\n  = hint: Use one.\n";
        assert_eq!(strip(&COLOR.diagnostic(text)), text);
        assert_eq!(Style::PLAIN.diagnostic(text), text);
        assert!(COLOR.diagnostic(text).contains("  \x1b[1;38;5;202m^^^"));
        let warning = text.replace("error[", "warning[");
        assert!(!COLOR.diagnostic(&warning).contains(EMBER));
        assert_eq!(strip(&COLOR.diagnostic(&warning)), warning);
    }

    #[test]
    fn without_color_there_is_no_icon() {
        assert_eq!(Style::PLAIN.mark(&["Smoke 1".into()]), "Smoke 1\n");
        assert!(COLOR.mark(&["Smoke 1".into()]).contains("Smoke 1"));
        assert_eq!(Style::PLAIN.smoke(true), "White smoke.");
    }
}
