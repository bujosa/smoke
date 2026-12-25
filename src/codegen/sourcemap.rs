//! Source Map v3 for the generated JavaScript, with no external crates.
//!
//! The emitters do not track output positions. Instead they drop a marker
//! comment in front of a generated line: `/*\u{1}<source offset>*/`. The byte
//! 0x01 never appears in generated code, because string literals escape control
//! characters, so a marker cannot be confused with program text. Once the file
//! is assembled the markers are removed and each one becomes a mapping from the
//! generated position to the `.smoke` file, line and column of that offset.
//!
//! The minifier only removes whitespace and comments, so the same mappings are
//! carried into a minified file by walking both texts together.

use std::path::{Path, PathBuf};

use crate::ast::*;
use crate::codegen::js_expr::{emit_stmt, EmitCtx};
use crate::json::escape_str;
use crate::span::FileMap;

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const MARK_OPEN: &str = "/*\u{1}";
const MARK_CLOSE: &str = "*/";

/// Append one Base64 VLQ value: the sign is the lowest bit and each digit
/// holds five bits, least significant first, with a continuation flag.
pub fn vlq_encode(value: i64, out: &mut String) {
    let magnitude = value.unsigned_abs();
    let mut rest = (magnitude << 1) | u64::from(value < 0);
    loop {
        let mut digit = (rest & 31) as u8;
        rest >>= 5;
        if rest != 0 {
            digit |= 32;
        }
        out.push(BASE64[digit as usize] as char);
        if rest == 0 {
            break;
        }
    }
}

/// Decode every Base64 VLQ value in one segment.
pub fn vlq_decode(segment: &str) -> Result<Vec<i64>, String> {
    let mut values = Vec::new();
    let mut acc: u64 = 0;
    let mut shift = 0u32;
    let mut open = false;
    for ch in segment.bytes() {
        let digit = BASE64
            .iter()
            .position(|&b| b == ch)
            .ok_or_else(|| format!("invalid Base64 VLQ character '{}'", ch as char))?
            as u64;
        if shift > 60 {
            return Err("Base64 VLQ value is too large".into());
        }
        acc |= (digit & 31) << shift;
        shift += 5;
        open = digit & 32 != 0;
        if !open {
            let magnitude = (acc >> 1) as i64;
            values.push(if acc & 1 == 1 { -magnitude } else { magnitude });
            acc = 0;
            shift = 0;
        }
    }
    if open {
        return Err("Base64 VLQ value is not terminated".into());
    }
    Ok(values)
}

/// A position in an original file. Lines and columns are 0-based and columns
/// count UTF-16 code units, as the format requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePos {
    pub source: u32,
    pub line: u32,
    pub col: u32,
}

/// One segment. A segment with no source says the generated code that follows
/// did not come from the program, so runtime helpers are not attributed to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mapping {
    pub gen_line: u32,
    pub gen_col: u32,
    pub source: Option<SourcePos>,
}

/// Encode segments as the `mappings` field. They are sorted by generated position.
pub fn encode_mappings(mappings: &[Mapping]) -> String {
    let mut sorted: Vec<&Mapping> = mappings.iter().collect();
    sorted.sort_by_key(|m| (m.gen_line, m.gen_col));
    let mut out = String::new();
    let mut line = 0u32;
    let mut prev_col = 0i64;
    let (mut prev_source, mut prev_line, mut prev_src_col) = (0i64, 0i64, 0i64);
    let mut first = true;
    for m in sorted {
        while line < m.gen_line {
            out.push(';');
            line += 1;
            prev_col = 0;
            first = true;
        }
        if !first {
            out.push(',');
        }
        first = false;
        vlq_encode(i64::from(m.gen_col) - prev_col, &mut out);
        prev_col = i64::from(m.gen_col);
        if let Some(src) = m.source {
            vlq_encode(i64::from(src.source) - prev_source, &mut out);
            vlq_encode(i64::from(src.line) - prev_line, &mut out);
            vlq_encode(i64::from(src.col) - prev_src_col, &mut out);
            prev_source = i64::from(src.source);
            prev_line = i64::from(src.line);
            prev_src_col = i64::from(src.col);
        }
    }
    out
}

/// Decode a `mappings` field back into absolute positions.
pub fn decode_mappings(mappings: &str) -> Result<Vec<Mapping>, String> {
    let mut out = Vec::new();
    let (mut source, mut line, mut col) = (0i64, 0i64, 0i64);
    for (gen_line, group) in mappings.split(';').enumerate() {
        let mut gen_col = 0i64;
        for segment in group.split(',').filter(|s| !s.is_empty()) {
            let fields = vlq_decode(segment)?;
            if !matches!(fields.len(), 1 | 4 | 5) {
                return Err(format!("segment '{segment}' has {} fields", fields.len()));
            }
            gen_col += fields[0];
            let original = if fields.len() >= 4 {
                source += fields[1];
                line += fields[2];
                col += fields[3];
                if source < 0 || line < 0 || col < 0 {
                    return Err(format!("segment '{segment}' points before the start"));
                }
                Some(SourcePos {
                    source: source as u32,
                    line: line as u32,
                    col: col as u32,
                })
            } else {
                None
            };
            if gen_col < 0 {
                return Err(format!("segment '{segment}' has a negative column"));
            }
            out.push(Mapping {
                gen_line: gen_line as u32,
                gen_col: gen_col as u32,
                source: original,
            });
        }
    }
    Ok(out)
}

/// The JSON document. `sources` and `sourcesContent` are index-aligned.
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    pub file: String,
    pub sources: Vec<String>,
    pub sources_content: Vec<Option<String>>,
    pub mappings: Vec<Mapping>,
}

impl SourceMap {
    pub fn new(file: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            ..Self::default()
        }
    }

    pub fn add_source(&mut self, path: impl Into<String>, content: Option<String>) -> u32 {
        self.sources.push(path.into());
        self.sources_content.push(content);
        (self.sources.len() - 1) as u32
    }

    pub fn to_json(&self) -> String {
        let sources: Vec<String> = self.sources.iter().map(|s| escape_str(s)).collect();
        let contents: Vec<String> = self
            .sources_content
            .iter()
            .map(|c| c.as_deref().map_or_else(|| "null".to_string(), escape_str))
            .collect();
        format!(
            "{{\"version\":3,\"file\":{},\"sourceRoot\":\"\",\"sources\":[{}],\"sourcesContent\":[{}],\"names\":[],\"mappings\":{}}}\n",
            escape_str(&self.file),
            sources.join(","),
            contents.join(","),
            escape_str(&encode_mappings(&self.mappings))
        )
    }
}

/// The marker for generated code that starts at this source offset.
pub(crate) fn mark(offset: usize) -> String {
    format!("{MARK_OPEN}{offset}{MARK_CLOSE}")
}

/// The marker that closes a mapped region.
pub(crate) fn mark_end() -> String {
    format!("{MARK_OPEN}-{MARK_CLOSE}")
}

/// A marker after it was removed: where it stood and what it pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Anchor {
    pub offset: usize,
    pub src: Option<usize>,
}

/// Remove every marker. Each anchor is moved to the code that follows it, past
/// the indentation, so the mapping starts at the first token of the line.
pub(crate) fn strip_markers(js: &str) -> (String, Vec<Anchor>) {
    let mut clean = String::with_capacity(js.len());
    let mut anchors = Vec::new();
    let mut rest = js;
    while let Some(at) = rest.find(MARK_OPEN) {
        clean.push_str(&rest[..at]);
        let body = &rest[at + MARK_OPEN.len()..];
        let Some(close) = body.find(MARK_CLOSE) else {
            rest = body;
            continue;
        };
        anchors.push(Anchor {
            offset: clean.len(),
            src: body[..close].parse().ok(),
        });
        rest = &body[close + MARK_CLOSE.len()..];
    }
    clean.push_str(rest);
    let bytes = clean.as_bytes();
    anchors.retain_mut(|a| {
        while a.offset < bytes.len() && bytes[a.offset].is_ascii_whitespace() {
            a.offset += 1;
        }
        a.offset < bytes.len()
    });
    (clean, anchors)
}

fn comment_end(src: &[u8], at: usize) -> Option<usize> {
    if src.get(at) != Some(&b'/') {
        return None;
    }
    match src.get(at + 1) {
        Some(b'/') => Some(
            src[at..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(src.len(), |n| at + n),
        ),
        Some(b'*') => Some(
            src[at + 2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(src.len(), |n| at + 2 + n + 2),
        ),
        _ => None,
    }
}

/// Move the anchors from `clean` to its minified form. The minifier keeps every
/// token in order and never writes a comment, so both texts are read together
/// and only whitespace and comments are skipped. Returns false if the two texts
/// stop agreeing; the caller then ships no map instead of a wrong one.
pub(crate) fn remap_minified(clean: &str, minified: &str, anchors: &mut Vec<Anchor>) -> bool {
    let (src, min) = (clean.as_bytes(), minified.as_bytes());
    let mut moved = Vec::with_capacity(anchors.len());
    let (mut i, mut j, mut next) = (0usize, 0usize, 0usize);
    while j < min.len() {
        if i >= src.len() {
            return false;
        }
        let comment = comment_end(src, i).filter(|_| src.get(i + 1) != min.get(j + 1));
        if src[i] == min[j] && comment.is_none() {
            while next < anchors.len() && anchors[next].offset <= i {
                moved.push(Anchor {
                    offset: j,
                    src: anchors[next].src,
                });
                next += 1;
            }
            i += 1;
            j += 1;
        } else if let Some(end) = comment {
            i = end;
        } else if src[i].is_ascii_whitespace() {
            i += 1;
        } else if min[j].is_ascii_whitespace() {
            j += 1;
        } else {
            return false;
        }
    }
    *anchors = moved;
    true
}

/// Who reads the map, which decides what it may contain.
#[derive(Clone, Copy)]
pub(crate) enum Content<'a> {
    /// A map kept next to the server. It carries each source file whole, and
    /// every line of runtime code points back at the generated file itself:
    /// Node resolves a position to the nearest mapping before it and ignores
    /// segments with no source, so without these a runtime frame in a stack
    /// trace would be blamed on the last line of the program above it.
    Server,
    /// A map served to browsers. It carries only the declarations that reached
    /// this output, every other line blank, so no service or server code is
    /// published. Runtime code is left unmapped, which browsers honour.
    Browser(&'a Program),
}

fn item_span(item: &Item) -> crate::span::Span {
    match item {
        Item::Import(d) => d.span,
        Item::Model(d) => d.span,
        Item::Enum(d) => d.span,
        Item::TypeAlias(d) => d.span,
        Item::Trait(d) => d.span,
        Item::TraitImpl(d) => d.span,
        Item::Service(d) => d.span,
        Item::View(d) => d.span,
        Item::Route(d) => d.span,
        Item::Fn(d) => d.span,
        Item::Test(d) => d.span,
        Item::Const(d) => d.span,
    }
}

fn entry_index(files: &FileMap, offset: usize) -> usize {
    files
        .entries
        .iter()
        .rposition(|e| offset >= e.base_offset)
        .unwrap_or(0)
}

/// The path with every link on its way resolved. A tail that does not exist
/// yet, such as an output folder about to be created, is kept as written.
fn resolved(path: &Path) -> Option<PathBuf> {
    let full = std::path::absolute(path).ok()?;
    let mut tail = Vec::new();
    let mut head = full.as_path();
    loop {
        if let Ok(real) = head.canonicalize() {
            return Some(tail.iter().rev().fold(real, |path, part| path.join(part)));
        }
        let (Some(name), Some(parent)) = (head.file_name(), head.parent()) else {
            return Some(full.clone());
        };
        tail.push(name);
        head = parent;
    }
}

/// Sources are loaded through their real path. The output folder is resolved
/// the same way, or a linked folder would spell the whole machine path out.
fn relative_path(from_dir: &Path, to: &Path) -> Option<String> {
    let from = resolved(from_dir)?;
    let to = resolved(to)?;
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return None;
    }
    let mut out = PathBuf::new();
    for _ in shared..from.len() {
        out.push("..");
    }
    for part in &to[shared..] {
        out.push(part);
    }
    Some(out.to_string_lossy().replace('\\', "/"))
}

fn utf16_position(js: &str, line_starts: &[usize], offset: usize) -> (u32, u32) {
    let line = match line_starts.binary_search(&offset) {
        Ok(i) => i,
        Err(i) => i - 1,
    };
    let col: usize = js[line_starts[line]..offset]
        .chars()
        .map(char::len_utf16)
        .sum();
    (line as u32, col as u32)
}

/// Build the map for `js` from the anchors left by its markers. Source paths are
/// written relative to `map_dir`, the directory that will hold the map.
pub(crate) fn build_map(
    file: &str,
    js: &str,
    anchors: &[Anchor],
    files: &FileMap,
    map_dir: &Path,
    content: Content,
) -> SourceMap {
    let mut map = SourceMap::new(file);
    let mut source_of_entry: Vec<Option<u32>> = vec![None; files.entries.len()];
    let mut shipped: Vec<usize> = Vec::new();
    let mut line_starts = vec![0usize];
    line_starts.extend(
        js.bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
            .map(|(i, _)| i + 1),
    );
    for anchor in anchors {
        if anchor.offset >= js.len() || !js.is_char_boundary(anchor.offset) {
            continue;
        }
        let (gen_line, gen_col) = utf16_position(js, &line_starts, anchor.offset);
        let source = anchor.src.map(|offset| {
            let idx = entry_index(files, offset);
            let entry = &files.entries[idx];
            let source = *source_of_entry[idx].get_or_insert_with(|| {
                let path = entry
                    .abs_path
                    .as_deref()
                    .and_then(|p| relative_path(map_dir, p))
                    .unwrap_or_else(|| entry.file.name.replace('\\', "/"));
                map.add_source(path, None)
            });
            shipped.push(offset);
            let (line, col) = entry.file.utf16_line_col(offset - entry.base_offset);
            SourcePos { source, line, col }
        });
        // Two markers can land on one token: the end of a declaration and the
        // start of the next. The start wins, and the first start wins.
        match map
            .mappings
            .iter_mut()
            .rev()
            .find(|m| m.gen_line == gen_line && m.gen_col == gen_col)
        {
            Some(existing) if existing.source.is_none() => existing.source = source,
            Some(_) => {}
            None => map.mappings.push(Mapping {
                gen_line,
                gen_col,
                source,
            }),
        }
    }
    if matches!(content, Content::Server) {
        point_runtime_at_itself(&mut map, file, line_starts.len() as u32);
    }
    for (idx, entry) in files.entries.iter().enumerate() {
        let Some(source) = source_of_entry[idx] else {
            continue;
        };
        let text = match content {
            Content::Server => entry.file.source.clone(),
            Content::Browser(program) => {
                let end = entry.base_offset + entry.file.source.len();
                let kept: Vec<(usize, usize)> = program
                    .items
                    .iter()
                    .map(item_span)
                    .filter(|s| s.start >= entry.base_offset && s.start < end)
                    .filter(|s| shipped.iter().any(|&o| o >= s.start && o < s.end))
                    .map(|s| (s.start - entry.base_offset, s.end - entry.base_offset))
                    .collect();
                let mut out = String::with_capacity(entry.file.source.len());
                let mut at = 0usize;
                for line in entry.file.source.split_inclusive('\n') {
                    let line_end = at + line.len();
                    if kept.iter().any(|&(s, e)| at < e && line_end > s) {
                        out.push_str(line);
                    } else if line.ends_with('\n') {
                        out.push('\n');
                    }
                    at = line_end;
                }
                out
            }
        };
        map.sources_content[source as usize] = Some(text);
    }
    map
}

/// Give every stretch of generated code that is not the program a mapping to
/// its own position in the generated file, listed as one more source.
fn point_runtime_at_itself(map: &mut SourceMap, file: &str, lines: u32) {
    let own = map.add_source(file, None);
    map.mappings.sort_by_key(|m| (m.gen_line, m.gen_col));
    let mut filled = Vec::with_capacity(map.mappings.len() + lines as usize);
    let mut next = 0usize;
    let mut in_program = false;
    for line in 0..lines {
        let starts_here = map
            .mappings
            .get(next)
            .is_some_and(|m| m.gen_line == line && m.gen_col == 0);
        if !in_program && !starts_here {
            filled.push(Mapping {
                gen_line: line,
                gen_col: 0,
                source: Some(SourcePos {
                    source: own,
                    line,
                    col: 0,
                }),
            });
        }
        while let Some(m) = map.mappings.get(next).filter(|m| m.gen_line == line) {
            in_program = m.source.is_some();
            filled.push(Mapping {
                source: m.source.or(Some(SourcePos {
                    source: own,
                    line,
                    col: m.gen_col,
                })),
                ..*m
            });
            next += 1;
        }
    }
    map.mappings = filled;
}

/// Strip the markers, minify if asked, and return the final file with its
/// `sourceMappingURL` line and the map. Without a file map there is nothing to
/// point at, so the code is returned as is.
pub(crate) fn finish(
    marked: &str,
    minify: bool,
    file: &str,
    files: Option<&FileMap>,
    map_dir: &Path,
    content: Content,
) -> (String, Option<String>) {
    let (clean, mut anchors) = strip_markers(marked);
    let mut js = clean;
    if minify {
        let minified = super::minify::minify_js(&js);
        if !remap_minified(&js, &minified, &mut anchors) {
            anchors.clear();
        }
        js = minified;
    }
    let Some(files) = files else {
        return (js, None);
    };
    if !anchors.iter().any(|a| a.src.is_some()) {
        return (js, None);
    }
    let map = build_map(file, &js, &anchors, files, map_dir, content);
    if !js.ends_with('\n') {
        js.push('\n');
    }
    js.push_str(&format!("//# sourceMappingURL={file}.map\n"));
    (js, Some(map.to_json()))
}

fn stmt_span(stmt: &Stmt) -> crate::span::Span {
    match stmt {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::For { span, .. }
        | Stmt::While { span, .. } => *span,
        Stmt::Break(span) | Stmt::Continue(span) => *span,
        Stmt::Expr(e) => e.span,
    }
}

fn expr_blocks<'a>(expr: &'a Expr, out: &mut Vec<&'a Block>) {
    match &expr.kind {
        ExprKind::Block(b) | ExprKind::Optimistic(b) => out.push(b),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_blocks(cond, out);
            out.push(then_block);
            out.extend(else_block);
        }
        ExprKind::Match { subject, arms } => {
            expr_blocks(subject, out);
            for arm in arms {
                expr_blocks(&arm.body, out);
            }
        }
        ExprKind::Lambda { body, .. } | ExprKind::Try(body) => expr_blocks(body, out),
        ExprKind::Unary { expr, .. } => expr_blocks(expr, out),
        ExprKind::Binary { left, right, .. } => {
            expr_blocks(left, out);
            expr_blocks(right, out);
        }
        ExprKind::Field { object, .. } => expr_blocks(object, out),
        ExprKind::Index { object, index } => {
            expr_blocks(object, out);
            expr_blocks(index, out);
        }
        ExprKind::Call { callee, args } => {
            expr_blocks(callee, out);
            for arg in args {
                expr_blocks(&arg.value, out);
            }
        }
        ExprKind::List(items) => items.iter().for_each(|e| expr_blocks(e, out)),
        ExprKind::Map(pairs) => pairs.iter().for_each(|(k, v)| {
            expr_blocks(k, out);
            expr_blocks(v, out);
        }),
        ExprKind::Template(parts) => parts.iter().for_each(|p| {
            if let TemplatePart::Expr(e) = p {
                expr_blocks(e, out);
            }
        }),
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Ident(_)
        | ExprKind::Bind(_) => {}
    }
}

fn stmt_blocks<'a>(stmt: &'a Stmt, out: &mut Vec<&'a Block>) {
    match stmt {
        Stmt::Let { value, .. } | Stmt::Expr(value) => expr_blocks(value, out),
        Stmt::Assign { target, value, .. } => {
            expr_blocks(target, out);
            expr_blocks(value, out);
        }
        Stmt::Return { value, .. } => value.iter().for_each(|v| expr_blocks(v, out)),
        Stmt::Assert { cond, message, .. } => {
            expr_blocks(cond, out);
            message.iter().for_each(|m| expr_blocks(m, out));
        }
        Stmt::For { iter, body, .. } => {
            expr_blocks(iter, out);
            out.push(body);
        }
        Stmt::While { cond, body, .. } => {
            expr_blocks(cond, out);
            out.push(body);
        }
        Stmt::Break(_) | Stmt::Continue(_) => {}
    }
}

/// Find the generated line that starts each statement. A statement is emitted
/// again on its own to learn its first line and its height; the lines are then
/// matched in order. The value of a block is written as `return x;` or as an
/// assignment, so the last statement may also match the end of a line. A
/// statement that is not found gets no mapping. Returns the line after the block.
fn align(
    lines: &[&str],
    marks: &mut [Option<usize>],
    range: (usize, usize),
    stmts: &[Stmt],
    ctx: &EmitCtx,
) -> usize {
    let (mut cursor, hi) = range;
    for (idx, stmt) in stmts.iter().enumerate() {
        let text = emit_stmt(stmt, ctx, "");
        let Some(first) = text.lines().next().map(str::trim).filter(|l| !l.is_empty()) else {
            continue;
        };
        let is_last = idx + 1 == stmts.len();
        let found = (cursor..hi).find(|&i| {
            let line = lines[i].trim();
            marks[i].is_none()
                && (line == first
                    || (is_last && (line.ends_with(first) || line.contains(&format!("{first} ")))))
        });
        let Some(at) = found else { continue };
        marks[at] = Some(stmt_span(stmt).start);
        let end = (at + text.lines().count()).clamp(at + 1, hi);
        let mut blocks = Vec::new();
        stmt_blocks(stmt, &mut blocks);
        let mut inner = at + 1;
        for block in blocks {
            inner = align(lines, marks, (inner, end), &block.stmts, ctx);
        }
        cursor = end;
    }
    cursor
}

/// Mark the statements of `block` in generated `text`, whose lines come after
/// `skip` leading lines that belong to the caller.
pub(crate) fn annotate_block(text: &str, skip: usize, block: &Block, ctx: &EmitCtx) -> String {
    annotate(text, None, skip, block, ctx)
}

/// Mark a generated function: its first line maps to the declaration and each
/// statement line to its statement. An end marker follows the function.
pub(crate) fn annotate_fn(text: &str, f: &FnDecl, ctx: &EmitCtx) -> String {
    let mut out = annotate(text, Some(f.name_span.start), 1, &f.body, ctx);
    out.push_str(&mark_end());
    out
}

fn annotate(text: &str, head: Option<usize>, skip: usize, block: &Block, ctx: &EmitCtx) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut marks: Vec<Option<usize>> = vec![None; lines.len()];
    if lines.len() > skip {
        align(&lines, &mut marks, (skip, lines.len()), &block.stmts, ctx);
    }
    if let (Some(head), Some(first)) = (head, marks.first_mut()) {
        *first = Some(head);
    }
    let mut out = String::with_capacity(text.len() + lines.len() * 4);
    for (line, at) in lines.iter().zip(&marks) {
        if let Some(offset) = at {
            out.push_str(&mark(*offset));
        }
        out.push_str(line);
    }
    out
}

/// Mark the top-level functions and constants inside a block of generated
/// declarations, such as the output of the shared function emitters.
pub(crate) fn annotate_decls(text: &str, program: &Program, ctx: &EmitCtx) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::with_capacity(text.len() + 64);
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let decl = program.items.iter().find_map(|item| match item {
            Item::Fn(f)
                if line.starts_with(&format!("function {}(", f.name))
                    || line.starts_with(&format!("async function {}(", f.name)) =>
            {
                Some((Some(f), f.name_span.start))
            }
            Item::Const(c) if line.starts_with(&format!("const {} = ", c.name)) => {
                Some((None, c.name_span.start))
            }
            _ => None,
        });
        match decl {
            Some((Some(f), _)) if f.extern_from.is_none() => {
                let len = lines[i..]
                    .iter()
                    .position(|l| l.starts_with('}'))
                    .map_or(lines.len() - i, |n| n + 1);
                out.push_str(&annotate_fn(&lines[i..i + len].concat(), f, ctx));
                i += len;
            }
            Some((_, offset)) => {
                out.push_str(&mark(offset));
                out.push_str(line);
                out.push_str(&mark_end());
                i += 1;
            }
            None => {
                out.push_str(line);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlq_matches_the_reference_values() {
        for (value, text) in [
            (0, "A"),
            (1, "C"),
            (-1, "D"),
            (15, "e"),
            (16, "gB"),
            (-16, "hB"),
            (123, "2H"),
            (511, "+f"),
            (1024, "ggC"),
        ] {
            let mut out = String::new();
            vlq_encode(value, &mut out);
            assert_eq!(out, text, "{value}");
            assert_eq!(vlq_decode(text).unwrap(), vec![value]);
        }
        let mut out = String::new();
        for value in [0, -7, 300_000, i64::from(i32::MAX), i64::from(i32::MIN)] {
            vlq_encode(value, &mut out);
        }
        assert_eq!(
            vlq_decode(&out).unwrap(),
            vec![0, -7, 300_000, i64::from(i32::MAX), i64::from(i32::MIN)]
        );
        assert!(vlq_decode("g").is_err());
        assert!(vlq_decode("!").is_err());
    }

    #[test]
    fn mappings_round_trip_with_gaps_and_unmapped_segments() {
        let at = |source, line, col| Some(SourcePos { source, line, col });
        let mappings = vec![
            Mapping {
                gen_line: 0,
                gen_col: 4,
                source: at(0, 9, 2),
            },
            Mapping {
                gen_line: 0,
                gen_col: 40,
                source: None,
            },
            Mapping {
                gen_line: 3,
                gen_col: 0,
                source: at(1, 0, 0),
            },
            Mapping {
                gen_line: 3,
                gen_col: 12,
                source: at(0, 4, 7),
            },
        ];
        let encoded = encode_mappings(&mappings);
        assert_eq!(encoded.matches(';').count(), 3);
        assert_eq!(decode_mappings(&encoded).unwrap(), mappings);
    }

    #[test]
    fn markers_follow_the_code_through_the_minifier() {
        let marked = format!(
            "// header\n{}function a() {{\n  {}return \"x // y\"; // note\n}}\n{}const re = 4 / 2;\n",
            mark(10),
            mark(20),
            mark(30)
        );
        let (clean, mut anchors) = strip_markers(&marked);
        assert!(!clean.contains('\u{1}'));
        assert_eq!(
            anchors
                .iter()
                .map(|a| &clean[a.offset..a.offset + 6])
                .collect::<Vec<_>>(),
            ["functi", "return", "const "]
        );
        let minified = crate::codegen::minify::minify_js(&clean);
        assert!(remap_minified(&clean, &minified, &mut anchors));
        assert_eq!(
            anchors
                .iter()
                .map(|a| (&minified[a.offset..a.offset + 6], a.src))
                .collect::<Vec<_>>(),
            [
                ("functi", Some(10)),
                ("return", Some(20)),
                ("const ", Some(30))
            ]
        );
        assert!(!remap_minified("let a = 1;", "let b=1;", &mut anchors));
    }
}
