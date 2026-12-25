use crate::json::Json;
use crate::span::{FileMap, SourceFile, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SuggestedFix {
    pub title: String,
    pub span: Span,
    pub replacement: String,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub category: String,
    pub message: String,
    pub span: Span,
    pub hint: Option<String>,
    pub suggested_fixes: Vec<SuggestedFix>,
}

impl Diagnostic {
    pub fn error(
        code: impl Into<String>,
        category: impl Into<String>,
        message: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Error,
            category: category.into(),
            message: message.into(),
            span,
            hint: None,
            suggested_fixes: Vec::new(),
        }
    }

    pub fn warning(
        code: impl Into<String>,
        category: impl Into<String>,
        message: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Warning,
            category: category.into(),
            message: message.into(),
            span,
            hint: None,
            suggested_fixes: Vec::new(),
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_fix(
        mut self,
        title: impl Into<String>,
        span: Span,
        replacement: impl Into<String>,
    ) -> Self {
        self.suggested_fixes.push(SuggestedFix {
            title: title.into(),
            span,
            replacement: replacement.into(),
        });
        self
    }

    pub fn to_json_with_map(&self, map: &FileMap) -> Json {
        let (file, local_span) = map.resolve(self.span);
        let start = file.line_col(local_span.start);
        let end = file.line_col(local_span.end);
        let fixes = self
            .suggested_fixes
            .iter()
            .map(|f| {
                let (ffile, flocal) = map.resolve(f.span);
                let fs = ffile.line_col(flocal.start);
                let fe = ffile.line_col(flocal.end);
                Json::obj(vec![
                    ("title", Json::s(&f.title)),
                    ("file", Json::s(&ffile.name)),
                    ("replacement", Json::s(&f.replacement)),
                    (
                        "span",
                        Json::obj(vec![
                            ("line", Json::n(fs.line)),
                            ("col", Json::n(fs.col)),
                            ("end_line", Json::n(fe.line)),
                            ("end_col", Json::n(fe.col)),
                            ("byte_start", Json::n(flocal.start)),
                            ("byte_end", Json::n(flocal.end)),
                        ]),
                    ),
                ])
            })
            .collect();

        Json::obj(vec![
            ("code", Json::s(&self.code)),
            ("severity", Json::s(self.severity.as_str())),
            ("category", Json::s(&self.category)),
            ("file", Json::s(&file.name)),
            ("message", Json::s(&self.message)),
            (
                "span",
                Json::obj(vec![
                    ("line", Json::n(start.line)),
                    ("col", Json::n(start.col)),
                    ("end_line", Json::n(end.line)),
                    ("end_col", Json::n(end.col)),
                    ("byte_start", Json::n(local_span.start)),
                    ("byte_end", Json::n(local_span.end)),
                ]),
            ),
            (
                "hint",
                match &self.hint {
                    Some(h) => Json::s(h),
                    None => Json::Null,
                },
            ),
            ("suggested_fixes", Json::Arr(fixes)),
        ])
    }

    pub fn render_human_with_map(&self, map: &FileMap) -> String {
        let (file, local_span) = map.resolve(self.span);
        let mut local_diag = self.clone();
        local_diag.span = local_span;
        local_diag.render_human(file)
    }

    pub fn to_json(&self, file: &SourceFile) -> Json {
        let start = file.line_col(self.span.start);
        let end = file.line_col(self.span.end);
        let fixes = self
            .suggested_fixes
            .iter()
            .map(|f| {
                let fs = file.line_col(f.span.start);
                let fe = file.line_col(f.span.end);
                Json::obj(vec![
                    ("title", Json::s(&f.title)),
                    ("replacement", Json::s(&f.replacement)),
                    (
                        "span",
                        Json::obj(vec![
                            ("line", Json::n(fs.line)),
                            ("col", Json::n(fs.col)),
                            ("end_line", Json::n(fe.line)),
                            ("end_col", Json::n(fe.col)),
                            ("byte_start", Json::n(f.span.start)),
                            ("byte_end", Json::n(f.span.end)),
                        ]),
                    ),
                ])
            })
            .collect();

        Json::obj(vec![
            ("code", Json::s(&self.code)),
            ("severity", Json::s(self.severity.as_str())),
            ("category", Json::s(&self.category)),
            ("message", Json::s(&self.message)),
            (
                "span",
                Json::obj(vec![
                    ("line", Json::n(start.line)),
                    ("col", Json::n(start.col)),
                    ("end_line", Json::n(end.line)),
                    ("end_col", Json::n(end.col)),
                    ("byte_start", Json::n(self.span.start)),
                    ("byte_end", Json::n(self.span.end)),
                ]),
            ),
            (
                "hint",
                match &self.hint {
                    Some(h) => Json::s(h),
                    None => Json::Null,
                },
            ),
            ("suggested_fixes", Json::Arr(fixes)),
        ])
    }

    pub fn render_human(&self, file: &SourceFile) -> String {
        let start = file.line_col(self.span.start);
        let end = file.line_col(self.span.end);
        let line_text = file.line_text(start.line);
        let mut out = String::new();
        out.push_str(&format!(
            "{}[{}]: {}\n  --> {}:{}:{}\n",
            self.severity.as_str(),
            self.code,
            self.message,
            file.name,
            start.line,
            start.col
        ));
        let line_num = start.line.to_string();
        let pad = " ".repeat(line_num.len());
        out.push_str(&format!("{} |\n", pad));
        out.push_str(&format!("{} | {}\n", line_num, line_text));
        let caret_pad = " ".repeat(start.col.saturating_sub(1));
        let caret_len = if start.line == end.line {
            end.col.saturating_sub(start.col).max(1)
        } else {
            1
        };
        out.push_str(&format!(
            "{} | {}{}\n",
            pad,
            caret_pad,
            "^".repeat(caret_len)
        ));
        if let Some(hint) = &self.hint {
            out.push_str(&format!("{} = hint: {}\n", pad, hint));
        }
        for fix in &self.suggested_fixes {
            out.push_str(&format!(
                "{} = auto-fix: {} -> `{}`\n",
                pad, fix.title, fix.replacement
            ));
        }
        out
    }
}

/// Shows diagnostics to a person, in color when the terminal has it.
pub fn print_diagnostics(files: &FileMap, diagnostics: &[Diagnostic]) {
    let style = crate::style::Style::stderr();
    for (i, d) in diagnostics.iter().enumerate() {
        let gap = if i > 0 && !style.is_plain() { "\n" } else { "" };
        eprint!("{gap}{}", style.diagnostic(&d.render_human_with_map(files)));
    }
}

pub fn diagnostics_to_json(file: &SourceFile, diagnostics: &[Diagnostic]) -> String {
    let has_errors = diagnostics.iter().any(|d| d.severity == Severity::Error);
    let arr = diagnostics.iter().map(|d| d.to_json(file)).collect();
    Json::obj(vec![
        ("ok", Json::Bool(!has_errors)),
        ("file", Json::s(&file.name)),
        (
            "error_count",
            Json::n(
                diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .count(),
            ),
        ),
        (
            "warning_count",
            Json::n(
                diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Warning)
                    .count(),
            ),
        ),
        ("diagnostics", Json::Arr(arr)),
    ])
    .to_pretty()
}

pub fn diagnostics_to_json_with_map(map: &FileMap, diagnostics: &[Diagnostic]) -> String {
    let has_errors = diagnostics.iter().any(|d| d.severity == Severity::Error);
    let arr = diagnostics
        .iter()
        .map(|d| d.to_json_with_map(map))
        .collect();
    Json::obj(vec![
        ("ok", Json::Bool(!has_errors)),
        ("file", Json::s(&map.primary().name)),
        ("files_loaded", Json::n(map.entries.len())),
        (
            "fixable_count",
            Json::n(
                diagnostics
                    .iter()
                    .filter(|d| !d.suggested_fixes.is_empty())
                    .count(),
            ),
        ),
        (
            "error_count",
            Json::n(
                diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .count(),
            ),
        ),
        (
            "warning_count",
            Json::n(
                diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Warning)
                    .count(),
            ),
        ),
        ("diagnostics", Json::Arr(arr)),
    ])
    .to_pretty()
}
