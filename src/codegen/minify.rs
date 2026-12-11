//! Zero-dependency safe CSS & JS minifier for `aether build --minify`.

/// Safe CSS minifier: strips `/* ... */` comments, collapses whitespace outside strings,
/// and removes unneeded spaces around `{`, `}`, `;`, `:`, `,`.
pub fn minify_css(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() * 2 / 3);
    let mut i = 0usize;
    let mut in_quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            if b == b'\\' && i + 1 < bytes.len() {
                let nc = input[i + 1..].chars().next().unwrap();
                out.push(nc);
                i += 1 + nc.len_utf8();
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            out.push(b as char);
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b.is_ascii_whitespace() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let prev = out.bytes().last();
            let next = bytes.get(i).copied();
            let skip = matches!(prev, None | Some(b'{' | b'}' | b';' | b':' | b',' | b'('))
                || matches!(next, None | Some(b'{' | b'}' | b';' | b',' | b')'));
            if !skip {
                out.push(' ');
            }
            continue;
        }
        if b == b';' && bytes.get(i + 1).map(|&c| c == b'}').unwrap_or(false) {
            i += 1;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out.trim().to_string()
}

/// Safe line-preserving JS/TSX minifier: strips full-line `//` comments, removes blank lines,
/// and trims leading/trailing indentation on lines outside multi-line template literals.
/// Preserves ASI (automatic semicolon insertion) and all string/regex/template contents verbatim.
pub fn minify_js(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3 / 4);
    let mut in_template = false;

    for raw_line in input.lines() {
        if in_template {
            out.push_str(raw_line);
            out.push('\n');
            in_template = update_template_state(raw_line, in_template);
            continue;
        }
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        out.push_str(trimmed);
        out.push('\n');
        in_template = update_template_state(trimmed, in_template);
    }
    out
}

fn update_template_state(line: &str, mut in_template: bool) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut in_str: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if in_template {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'`' {
                in_template = false;
            }
            i += 1;
            continue;
        }
        if let Some(q) = in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if b == b'"' || b == b'\'' {
            in_str = Some(b);
            i += 1;
            continue;
        }
        if b == b'`' {
            in_template = true;
            i += 1;
            continue;
        }
        i += 1;
    }
    in_template
}
