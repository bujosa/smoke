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

#[inline]
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}

#[inline]
fn regex_after_keyword(word: &str) -> bool {
    matches!(
        word,
        "return"
            | "throw"
            | "case"
            | "delete"
            | "void"
            | "typeof"
            | "in"
            | "instanceof"
            | "of"
            | "else"
            | "do"
            | "yield"
            | "await"
            | "new"
    )
}

/// Safe token-aware JS/TSX minifier:
/// - Strips `//` and `/* ... */` comments outside strings, template literals, and regexes
/// - Collapses whitespace around safe punctuation/operators without merging tokens (`+ +`, `- -`, identifiers)
/// - Safely drops newlines after ASI-immune tokens (`;`, `{`, `,`, `(`, `[`) while preserving all other newlines for ASI
/// - Preserves strings, template literals, and regex literals verbatim
pub fn minify_js(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len * 2 / 3);
    let mut i = 0usize;

    let mut pending_space = false;
    let mut pending_newline = false;
    let mut regex_allowed = true;
    let mut last_was_stmt_kw = false;
    let mut paren_stack: Vec<bool> = Vec::new();

    let emit_sep =
        |out: &mut String, next_b: u8, pending_space: &mut bool, pending_newline: &mut bool| {
            if out.is_empty() {
                *pending_space = false;
                *pending_newline = false;
                return;
            }
            let prev = *out.as_bytes().last().unwrap();
            if *pending_newline {
                // Newlines after `;`, `{`, `,`, `(`, `[` cannot trigger ASI and can be dropped safely.
                let drop_nl = matches!(prev, b';' | b'{' | b',' | b'(' | b'[')
                    || matches!(next_b, b'}' | b')' | b']' | b',');
                if !drop_nl {
                    out.push('\n');
                    *pending_space = false;
                    *pending_newline = false;
                    return;
                }
                // Fall through to horizontal separator check when newline was dropped.
                *pending_space = true;
                *pending_newline = false;
            }
            if *pending_space {
                let need_space = (is_ident_byte(prev) && is_ident_byte(next_b))
                    || (prev.is_ascii_digit() && next_b == b'.')
                    || (prev == b'+' && next_b == b'+')
                    || (prev == b'-' && next_b == b'-')
                    || (prev == b'/' && (next_b == b'/' || next_b == b'*'))
                    || (prev == b'<' && (next_b == b'!' || next_b == b'-'));
                if need_space {
                    out.push(' ');
                }
                *pending_space = false;
            }
        };

    while i < len {
        let b = bytes[i];

        // Whitespace
        if b.is_ascii_whitespace() {
            if b == b'\n' || b == b'\r' {
                pending_newline = true;
            } else {
                pending_space = true;
            }
            i += 1;
            continue;
        }

        // Single-line comment `// ...`
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Multi-line block comment `/* ... */`
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut saw_nl = false;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    saw_nl = true;
                }
                i += 1;
            }
            i = (i + 2).min(len);
            if saw_nl {
                pending_newline = true;
            } else {
                pending_space = true;
            }
            continue;
        }

        // String literal `"..."` or `'...'`
        if b == b'"' || b == b'\'' {
            emit_sep(&mut out, b, &mut pending_space, &mut pending_newline);
            let start = i;
            let quote = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push_str(&input[start..i]);
            regex_allowed = false;
            last_was_stmt_kw = false;
            continue;
        }

        // Template literal `` `...` `` (preserving nested `${ ... }` balanced braces verbatim)
        if b == b'`' {
            emit_sep(&mut out, b, &mut pending_space, &mut pending_newline);
            let start = i;
            i += 1;
            let mut expr_stack: Vec<usize> = Vec::new();
            while i < len {
                if let Some(brace_depth) = expr_stack.last_mut() {
                    let c = bytes[i];
                    if c == b'"' || c == b'\'' {
                        let q = c;
                        i += 1;
                        while i < len {
                            if bytes[i] == b'\\' {
                                i = (i + 2).min(len);
                                continue;
                            }
                            if bytes[i] == q {
                                i += 1;
                                break;
                            }
                            i += 1;
                        }
                        continue;
                    }
                    if c == b'`' {
                        // Nested template literal inside `${...}`: consume it cleanly
                        i += 1;
                        let mut nested = 0usize;
                        while i < len {
                            if bytes[i] == b'\\' {
                                i = (i + 2).min(len);
                                continue;
                            }
                            if nested == 0 && bytes[i] == b'`' {
                                i += 1;
                                break;
                            }
                            if bytes[i] == b'$' && i + 1 < len && bytes[i + 1] == b'{' {
                                nested += 1;
                                i += 2;
                                continue;
                            }
                            if nested > 0 && bytes[i] == b'}' {
                                nested -= 1;
                            }
                            i += 1;
                        }
                        continue;
                    }
                    if c == b'{' {
                        *brace_depth += 1;
                    } else if c == b'}' {
                        if *brace_depth == 0 {
                            expr_stack.pop();
                        } else {
                            *brace_depth -= 1;
                        }
                    }
                    i += 1;
                    continue;
                }
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if bytes[i] == b'$' && i + 1 < len && bytes[i + 1] == b'{' {
                    expr_stack.push(0);
                    i += 2;
                    continue;
                }
                if bytes[i] == b'`' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push_str(&input[start..i]);
            regex_allowed = false;
            last_was_stmt_kw = false;
            continue;
        }

        // Regex literal `/pattern/flags`
        if b == b'/' && regex_allowed {
            emit_sep(&mut out, b, &mut pending_space, &mut pending_newline);
            let start = i;
            i += 1;
            let mut in_class = false;
            while i < len {
                let c = bytes[i];
                if c == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if c == b'[' {
                    in_class = true;
                } else if c == b']' {
                    in_class = false;
                } else if c == b'/' && !in_class {
                    i += 1;
                    while i < len && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    break;
                } else if c == b'\n' {
                    // Malformed / unexpected newline: stop scanning regex
                    break;
                }
                i += 1;
            }
            out.push_str(&input[start..i]);
            regex_allowed = false;
            last_was_stmt_kw = false;
            continue;
        }

        // Identifier / keyword / numeric literal
        if is_ident_byte(b) {
            emit_sep(&mut out, b, &mut pending_space, &mut pending_newline);
            let start = i;
            while i < len && is_ident_byte(bytes[i]) {
                i += 1;
            }
            let word = &input[start..i];
            out.push_str(word);
            regex_allowed = regex_after_keyword(word);
            last_was_stmt_kw = matches!(word, "if" | "while" | "for" | "with");
            continue;
        }

        // Punctuation & operators
        emit_sep(&mut out, b, &mut pending_space, &mut pending_newline);
        // Handle `++` and `--` as single tokens so we don't flip `regex_allowed` incorrectly
        if (b == b'+' || b == b'-') && i + 1 < len && bytes[i + 1] == b {
            out.push(b as char);
            out.push(b as char);
            i += 2;
            regex_allowed = false;
            last_was_stmt_kw = false;
            continue;
        }
        out.push(b as char);
        i += 1;
        if b == b'(' {
            paren_stack.push(last_was_stmt_kw);
            regex_allowed = true;
        } else if b == b')' {
            regex_allowed = paren_stack.pop().unwrap_or(false);
        } else {
            regex_allowed = !matches!(b, b']' | b'}');
        }
        last_was_stmt_kw = false;
    }

    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minify_js_preserves_strings_templates_regexes_and_asi() {
        let src = r#"
// top comment
const re = /https?:\/\/[a-z/]+\/v1/gi;
const a = 10 / 2 + 1;
const msg = "hello /* not a comment */  world";
const tpl = `line 1
  line 2 ${a + 1}`;
/* block comment */
function add(x, y) {
  return x + +y - -1;
}
let n = 1
let m = 2
"#;
        let min = minify_js(src);
        assert!(min.contains("/https?:\\/\\/[a-z/]+\\/v1/gi;"));
        assert!(min.contains("const a=10/2+1;"));
        assert!(min.contains("\"hello /* not a comment */  world\""));
        assert!(min.contains("`line 1\n  line 2 ${a + 1}`"));
        assert!(min.contains("return x+ +y- -1;"));
        assert!(min.contains("let n=1\nlet m=2\n"));
        assert!(!min.contains("top comment"));
        assert!(!min.contains("block comment"));
        assert!(min.len() < src.len() * 4 / 5);
    }
}
