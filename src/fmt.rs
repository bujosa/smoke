//! Zero-dependency canonical formatter for Aether (`.ae`) source files (`aether fmt`).
//!
//! Guarantees:
//! - Preserves all comments (`//` and `/* ... */`) and string literals verbatim
//! - Deterministic 2-space indentation using a delimiter-origin stack (handles nested
//!   calls + lambdas like `db.transaction(() => { ... })` cleanly with 1 indent level)
//! - Collapses runs of >1 blank lines and removes trailing whitespace
//! - Idempotent: `format_source(&format_source(s)) == format_source(s)`

use std::fs;
use std::path::Path;

pub fn format_source(input: &str) -> String {
    // Format a multiline literal as part of its opening line. A physical
    // newline inside a token is data, including leading spaces and CRLFs.
    let (tokens, diagnostics) = crate::lexer::Lexer::new(input).tokenize();
    if diagnostics
        .iter()
        .any(|d| matches!(d.code.as_str(), "E0001" | "E0003"))
    {
        return input.to_owned();
    }
    let mut literals = tokens
        .iter()
        .filter(|t| {
            matches!(
                t.kind,
                crate::lexer::TokenKind::StringLit(_) | crate::lexer::TokenKind::RawStringLit(_)
            )
        })
        .peekable();
    let mut offset = 0;
    let lines = input.split(|c: char| {
        let at = offset;
        offset += c.len_utf8();
        if !matches!(c, '\r' | '\n') {
            return false;
        }
        while literals.peek().is_some_and(|t| t.span.end <= at) {
            literals.next();
        }
        // Treat a CRLF outside strings as one line break.
        (c != '\r' || input.as_bytes().get(offset) != Some(&b'\n'))
            && !literals.peek().is_some_and(|t| at >= t.span.start)
    });
    let mut out_lines: Vec<String> = Vec::new();
    // Stack of (open_delim, indent_level_of_line_that_opened_it)
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut in_block_comment = false;
    let mut pending_blank = false;

    for raw_line in lines {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !out_lines.is_empty() {
                pending_blank = true;
            }
            continue;
        }

        // Compute current base indent from the delimiter stack
        let base_indent = stack.last().map_or(0, |&(_, lvl)| lvl + 1);

        if in_block_comment {
            if pending_blank {
                out_lines.push(String::new());
                pending_blank = false;
            }
            let cleaned = raw_line.trim_end();
            out_lines.push(cleaned.to_string());
            if trimmed.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }

        // Leading closing delimiters dedent this line to the matching opener's level
        let mut line_indent = base_indent;
        let bytes = trimmed.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'}' | b')' | b']' => {
                    if let Some((_, open_lvl)) = pop_matching(&mut stack, bytes[i]) {
                        line_indent = line_indent.min(open_lvl);
                    }
                    i += 1;
                }
                _ => break,
            }
        }

        // Emit at most one blank line between statements, never directly before a closing brace
        // or directly after an opening brace.
        if pending_blank {
            let prev_opened = out_lines
                .last()
                .map(|l| l.trim_end().ends_with('{'))
                .unwrap_or(false);
            let starts_with_close = matches!(bytes.first(), Some(b'}' | b')' | b']'));
            if !prev_opened && !starts_with_close {
                out_lines.push(String::new());
            }
            pending_blank = false;
        }

        // Normalize intra-line spacing outside strings and comments
        let clean_line = normalize_line_spacing(trimmed);
        let mut formatted = String::with_capacity(line_indent * 2 + clean_line.len());
        for _ in 0..line_indent {
            formatted.push_str("  ");
        }
        formatted.push_str(&clean_line);
        out_lines.push(formatted);

        // Scan remaining characters on this line to update delimiter stack & block-comment state
        scan_line_delimiters(trimmed, i, line_indent, &mut stack, &mut in_block_comment);
    }

    if out_lines.is_empty() {
        return String::new();
    }
    let mut res = out_lines.join("\n");
    res.push('\n');
    res
}

fn matching_open(close: u8) -> u8 {
    match close {
        b'}' => b'{',
        b')' => b'(',
        b']' => b'[',
        _ => 0,
    }
}

fn pop_matching(stack: &mut Vec<(u8, usize)>, close: u8) -> Option<(u8, usize)> {
    let want = matching_open(close);
    if let Some(pos) = stack.iter().rposition(|&(ch, _)| ch == want) {
        let item = stack[pos];
        stack.truncate(pos);
        Some(item)
    } else {
        stack.pop()
    }
}

fn starts_raw_string(bytes: &[u8], i: usize) -> Option<usize> {
    if bytes.get(i) != Some(&b'r') {
        return None;
    }
    if i > 0 {
        let prev = bytes[i - 1];
        if prev.is_ascii_alphanumeric() || prev == b'_' {
            return None;
        }
    }
    let mut j = i + 1;
    let mut hashes = 0usize;
    while bytes.get(j) == Some(&b'#') {
        hashes += 1;
        j += 1;
    }
    if bytes.get(j) == Some(&b'"') {
        Some(hashes)
    } else {
        None
    }
}

fn scan_line_delimiters(
    line: &str,
    start_idx: usize,
    mut line_indent: usize,
    stack: &mut Vec<(u8, usize)>,
    in_block_comment: &mut bool,
) {
    let bytes = line.as_bytes();
    let mut i = start_idx.min(bytes.len());
    let mut in_str = false;
    let mut raw_str_hashes: Option<usize> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if *in_block_comment {
            if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                *in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(h) = raw_str_hashes {
            if b == b'"'
                && bytes[i + 1..].len() >= h
                && bytes[i + 1..i + 1 + h].iter().all(|&x| x == b'#')
            {
                raw_str_hashes = None;
                i += 1 + h;
            } else {
                i += 1;
            }
            continue;
        }
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if let Some(h) = starts_raw_string(bytes, i) {
            raw_str_hashes = Some(h);
            i += 2 + h;
            continue;
        }
        if b == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        match b {
            b'{' | b'(' | b'[' => {
                stack.push((b, line_indent));
            }
            b'}' | b')' | b']' => {
                // In `alt: "...") {` the continuation ends before the
                // body starts. Anchor the new block to the original call.
                if let Some((_, origin)) = pop_matching(stack, b) {
                    line_indent = line_indent.min(origin);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Conservative intra-line spacing normalizer:
/// - Preserves string literals and comments verbatim
/// - Collapses consecutive spaces/tabs into a single space
/// - Ensures a space before `{` after `)` or an identifier/keyword (`){` -> `) {`)
/// - Ensures a space after `,` when followed by a non-space token
fn normalize_line_spacing(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len() + 4);
    let mut i = 0usize;
    let mut in_str = false;
    let mut raw_str_hashes: Option<usize> = None;
    let mut in_block_comment = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_block_comment {
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                out.push('/');
                in_block_comment = false;
                i += 2;
            } else {
                i += ch.len_utf8();
            }
            continue;
        }
        if let Some(h) = raw_str_hashes {
            if b == b'"'
                && bytes[i + 1..].len() >= h
                && bytes[i + 1..i + 1 + h].iter().all(|&x| x == b'#')
            {
                out.push('"');
                for _ in 0..h {
                    out.push('#');
                }
                raw_str_hashes = None;
                i += 1 + h;
            } else {
                let ch = line[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
            continue;
        }
        if in_str {
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            if b == b'\\' && i + 1 < bytes.len() {
                let next_ch = line[i + 1..].chars().next().unwrap();
                out.push(next_ch);
                i += 1 + next_ch.len_utf8();
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if let Some(h) = starts_raw_string(bytes, i) {
            out.push('r');
            for _ in 0..h {
                out.push('#');
            }
            out.push('"');
            raw_str_hashes = Some(h);
            i += 2 + h;
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            // Preserve comment verbatim
            out.push_str(&line[i..]);
            break;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            in_block_comment = true;
            out.push_str("/*");
            i += 2;
            continue;
        }
        if b == b' ' || b == b'\t' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            i += 1;
            continue;
        }
        if b == b'{' {
            if let Some(prev) = out.chars().last() {
                if prev == ')'
                    || prev == ']'
                    || prev == '>'
                    || prev.is_ascii_alphanumeric()
                    || prev == '_'
                {
                    out.push(' ');
                }
            }
            out.push('{');
            i += 1;
            continue;
        }
        if b == b',' {
            out.push(',');
            if let Some(&next_b) = bytes.get(i + 1) {
                if next_b != b' '
                    && next_b != b'\t'
                    && next_b != b')'
                    && next_b != b']'
                    && next_b != b'}'
                {
                    out.push(' ');
                }
            }
            i += 1;
            continue;
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out.trim_end().to_string()
}

pub struct FmtResult {
    pub changed: bool,
    pub formatted: String,
}

pub fn format_file(path: &Path, write: bool) -> Result<FmtResult, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;
    let formatted = format_source(&raw);
    let changed = formatted != raw;
    if write && changed {
        fs::write(path, &formatted)
            .map_err(|e| format!("Failed to write '{}': {}", path.display(), e))?;
    }
    Ok(FmtResult { changed, formatted })
}
