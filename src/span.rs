use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineCol {
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct SourceFile {
    pub name: String,
    pub source: String,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, source: impl Into<String>) -> Self {
        let source = source.into();
        let mut line_starts = vec![0];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            name: name.into(),
            source,
            line_starts,
        }
    }

    pub fn line_col(&self, byte_offset: usize) -> LineCol {
        let clamped = byte_offset.min(self.source.len());
        let line_idx = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let mut safe_end = clamped;
        while safe_end > line_start && !self.source.is_char_boundary(safe_end) {
            safe_end -= 1;
        }
        let col = self.source[line_start..safe_end].chars().count() + 1;
        LineCol {
            line: line_idx + 1,
            col,
        }
    }

    /// 0-based `(line, utf16_col)` suitable for LSP positions.
    pub fn utf16_line_col(&self, byte_offset: usize) -> (u32, u32) {
        let clamped = byte_offset.min(self.source.len());
        let line_idx = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let mut safe_end = clamped;
        while safe_end > line_start && !self.source.is_char_boundary(safe_end) {
            safe_end -= 1;
        }
        let utf16_col: usize = self.source[line_start..safe_end]
            .chars()
            .map(|c| c.len_utf16())
            .sum();
        (line_idx as u32, utf16_col as u32)
    }

    /// Convert a 0-based LSP `(line, utf16_col)` back to a byte offset in `self.source`.
    pub fn byte_offset_from_utf16(&self, line: u32, utf16_col: u32) -> usize {
        let idx = (line as usize).min(self.line_starts.len().saturating_sub(1));
        let start = self.line_starts[idx];
        let end = if idx + 1 < self.line_starts.len() {
            self.line_starts[idx + 1].saturating_sub(1)
        } else {
            self.source.len()
        };
        let mut units = 0u32;
        for (rel_byte, ch) in self.source[start..end.max(start)].char_indices() {
            if units >= utf16_col {
                return start + rel_byte;
            }
            units += ch.len_utf16() as u32;
        }
        end.max(start)
    }

    pub fn line_text(&self, line_1_based: usize) -> &str {
        if line_1_based == 0 || line_1_based > self.line_starts.len() {
            return "";
        }
        let start = self.line_starts[line_1_based - 1];
        let end = if line_1_based < self.line_starts.len() {
            self.line_starts[line_1_based].saturating_sub(1)
        } else {
            self.source.len()
        };
        let slice = &self.source[start..end.max(start)];
        slice.strip_suffix('\r').unwrap_or(slice)
    }

    pub fn slice(&self, span: Span) -> &str {
        let s = span.start.min(self.source.len());
        let e = span.end.min(self.source.len()).max(s);
        &self.source[s..e]
    }
}

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub base_offset: usize,
    pub abs_path: Option<PathBuf>,
    pub file: SourceFile,
}

#[derive(Debug, Clone)]
pub struct FileMap {
    pub entries: Vec<FileEntry>,
}

impl FileMap {
    pub fn single(file: SourceFile) -> Self {
        Self {
            entries: vec![FileEntry {
                base_offset: 0,
                abs_path: None,
                file,
            }],
        }
    }

    pub fn resolve(&self, span: Span) -> (&SourceFile, Span) {
        let (entry, local) = self.resolve_entry(span);
        (&entry.file, local)
    }

    pub fn resolve_entry(&self, span: Span) -> (&FileEntry, Span) {
        for entry in self.entries.iter().rev() {
            if span.start >= entry.base_offset {
                let local_start = span.start - entry.base_offset;
                let local_end = span.end.saturating_sub(entry.base_offset).max(local_start);
                return (entry, Span::new(local_start, local_end));
            }
        }
        (&self.entries[0], span)
    }

    pub fn primary(&self) -> &SourceFile {
        &self.entries[0].file
    }
}
