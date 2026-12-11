#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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
        let col = self.source[line_start..clamped].chars().count() + 1;
        LineCol {
            line: line_idx + 1,
            col,
        }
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
                file,
            }],
        }
    }

    pub fn resolve(&self, span: Span) -> (&SourceFile, Span) {
        for entry in self.entries.iter().rev() {
            if span.start >= entry.base_offset {
                let local_start = span.start - entry.base_offset;
                let local_end = span.end.saturating_sub(entry.base_offset).max(local_start);
                return (&entry.file, Span::new(local_start, local_end));
            }
        }
        (&self.entries[0].file, span)
    }

    pub fn primary(&self) -> &SourceFile {
        &self.entries[0].file
    }
}
