//! Cross-file symbol table for LSP `hover` and `definition`.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::ast::*;
use crate::span::{FileMap, Span};

#[derive(Debug, Clone)]
pub struct SymbolLocation {
    pub abs_path: Option<PathBuf>,
    pub file_name: String,
    pub start_line: u32,
    pub start_utf16: u32,
    pub end_line: u32,
    pub end_utf16: u32,
}

#[derive(Debug, Clone)]
pub struct SymbolInfo {
    pub name: String,
    pub kind: &'static str,
    pub hover_md: String,
    pub location: SymbolLocation,
}

#[derive(Debug, Default)]
pub struct SymbolIndex {
    pub top_level: HashMap<String, SymbolInfo>,
    pub members: HashMap<(String, String), SymbolInfo>,
    pub field_index: HashMap<String, Vec<SymbolInfo>>,
}

impl SymbolIndex {
    pub fn build(program: &Program, files: &FileMap) -> Self {
        let mut idx = SymbolIndex::default();
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    let fields_preview: Vec<String> = m
                        .fields
                        .iter()
                        .map(|f| format!("  {}: {}", f.name, f.ty.display()))
                        .collect();
                    let hover = format!(
                        "```aether\nmodel {} {{\n{}\n}}\n```",
                        m.name,
                        fields_preview.join("\n")
                    );
                    idx.top_level.insert(
                        m.name.clone(),
                        SymbolInfo {
                            name: m.name.clone(),
                            kind: "model",
                            hover_md: hover,
                            location: loc_for(files, m.name_span),
                        },
                    );
                    for f in &m.fields {
                        let f_hover = format!(
                            "```aether\n{}.{}: {}\n```",
                            m.name,
                            f.name,
                            f.ty.display()
                        );
                        let info = SymbolInfo {
                            name: f.name.clone(),
                            kind: "field",
                            hover_md: f_hover,
                            location: loc_for(files, f.name_span),
                        };
                        idx.members
                            .insert((m.name.clone(), f.name.clone()), info.clone());
                        idx.field_index
                            .entry(f.name.clone())
                            .or_default()
                            .push(info);
                    }
                }
                Item::Enum(e) => {
                    let vlist: Vec<String> = e
                        .variants
                        .iter()
                        .map(|v| match &v.payload {
                            Some(ty) => format!("  {}({})", v.name, ty.display()),
                            None => format!("  {}", v.name),
                        })
                        .collect();
                    let hover = format!(
                        "```aether\nenum {} {{\n{}\n}}\n```",
                        e.name,
                        vlist.join("\n")
                    );
                    idx.top_level.insert(
                        e.name.clone(),
                        SymbolInfo {
                            name: e.name.clone(),
                            kind: "enum",
                            hover_md: hover,
                            location: loc_for(files, e.name_span),
                        },
                    );
                    for v in &e.variants {
                        let v_sig = match &v.payload {
                            Some(ty) => format!("{}.{}({})", e.name, v.name, ty.display()),
                            None => format!("{}.{}", e.name, v.name),
                        };
                        idx.members.insert(
                            (e.name.clone(), v.name.clone()),
                            SymbolInfo {
                                name: v.name.clone(),
                                kind: "variant",
                                hover_md: format!("```aether\n{}\n```", v_sig),
                                location: loc_for(files, v.span),
                            },
                        );
                    }
                }
                Item::Service(s) => {
                    let endpoints: Vec<String> = s
                        .methods
                        .iter()
                        .map(|m| format!("  {}", format_fn_sig(m)))
                        .collect();
                    let hover = format!(
                        "```aether\nservice {} {{\n{}\n}}\n```",
                        s.name,
                        endpoints.join("\n")
                    );
                    idx.top_level.insert(
                        s.name.clone(),
                        SymbolInfo {
                            name: s.name.clone(),
                            kind: "service",
                            hover_md: hover,
                            location: loc_for(files, s.name_span),
                        },
                    );
                    for m in &s.methods {
                        let hover = format!(
                            "```aether\n{}.{}\n```\nRPC endpoint: `POST /_aether/rpc/{}/{}`",
                            s.name,
                            format_fn_sig(m).trim_start_matches("fn "),
                            s.name,
                            m.name
                        );
                        idx.members.insert(
                            (s.name.clone(), m.name.clone()),
                            SymbolInfo {
                                name: m.name.clone(),
                                kind: "endpoint",
                                hover_md: hover,
                                location: loc_for(files, m.name_span),
                            },
                        );
                    }
                }
                Item::View(v) => {
                    let params: Vec<String> = v
                        .params
                        .iter()
                        .map(|p| format!("{}: {}", p.name, p.ty.display()))
                        .collect();
                    let uses: Vec<String> = v.uses.iter().map(|u| u.name.clone()).collect();
                    let uses_clause = if uses.is_empty() {
                        String::new()
                    } else {
                        format!(" uses [{}]", uses.join(", "))
                    };
                    let hover = format!(
                        "```aether\nview {}({}){}\n```",
                        v.name,
                        params.join(", "),
                        uses_clause
                    );
                    idx.top_level.insert(
                        v.name.clone(),
                        SymbolInfo {
                            name: v.name.clone(),
                            kind: "view",
                            hover_md: hover,
                            location: loc_for(files, v.name_span),
                        },
                    );
                }
                Item::Fn(f) => {
                    idx.top_level.insert(
                        f.name.clone(),
                        SymbolInfo {
                            name: f.name.clone(),
                            kind: "fn",
                            hover_md: format!("```aether\n{}\n```", format_fn_sig(f)),
                            location: loc_for(files, f.name_span),
                        },
                    );
                }
                Item::Import(_) | Item::Route(_) | Item::Test(_) => {}
            }
        }
        // Index module aliases (`import "./m.ae" as m`) and selective aliases (`import { A as B }`)
        let module_of = |span: Span| -> Option<usize> {
            program
                .modules
                .iter()
                .position(|m| span.start >= m.span.start && span.start < m.span.end)
        };
        let mut by_module: HashMap<usize, Vec<(String, SymbolInfo)>> = HashMap::new();
        for item in &program.items {
            let (name, span) = match item {
                Item::Model(m) => (m.name.as_str(), m.name_span),
                Item::Enum(e) => (e.name.as_str(), e.name_span),
                Item::Service(s) => (s.name.as_str(), s.name_span),
                Item::View(v) => (v.name.as_str(), v.name_span),
                Item::Fn(f) => (f.name.as_str(), f.name_span),
                _ => continue,
            };
            if let (Some(mod_idx), Some(info)) = (module_of(span), idx.top_level.get(name).cloned())
            {
                by_module
                    .entry(mod_idx)
                    .or_default()
                    .push((name.to_string(), info));
            }
        }
        for module in &program.modules {
            for imp in &module.imports {
                let Some(target_idx) = imp.target else {
                    continue;
                };
                let Some(target_syms) = by_module.get(&target_idx) else {
                    continue;
                };
                if let Some(alias) = &imp.decl.alias {
                    for (sym_name, info) in target_syms {
                        idx.members
                            .entry((alias.name.clone(), sym_name.clone()))
                            .or_insert_with(|| info.clone());
                    }
                }
                if let Some(names) = &imp.decl.names {
                    for n in names {
                        if let Some(local_alias) = &n.alias {
                            if let Some((_, info)) =
                                target_syms.iter().find(|(sn, _)| sn == &n.name)
                            {
                                idx.top_level
                                    .entry(local_alias.name.clone())
                                    .or_insert_with(|| info.clone());
                            }
                        }
                    }
                }
            }
        }

        idx
    }

    pub fn lookup(&self, qualifier: Option<&str>, ident: &str) -> Option<&SymbolInfo> {
        if let Some(q) = qualifier {
            if let Some(m) = self.members.get(&(q.to_string(), ident.to_string())) {
                return Some(m);
            }
            if let Some(fields) = self.field_index.get(ident) {
                if fields.len() == 1 {
                    return Some(&fields[0]);
                }
            }
            return None;
        }
        self.top_level.get(ident)
    }
}

fn format_fn_sig(f: &FnDecl) -> String {
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty.display()))
        .collect();
    let ret = f
        .return_type
        .as_ref()
        .map(|t| format!(" -> {}", t.display()))
        .unwrap_or_default();
    let uses = if f.uses.is_empty() {
        String::new()
    } else {
        let u: Vec<String> = f.uses.iter().map(|e| e.name.clone()).collect();
        format!(" uses [{}]", u.join(", "))
    };
    if let Some(ext) = &f.extern_from {
        format!(
            "extern fn {}({}){} from \"{}\"{}",
            f.name,
            params.join(", "),
            ret,
            ext.path,
            uses
        )
    } else {
        format!("fn {}({}){}{}", f.name, params.join(", "), ret, uses)
    }
}

fn loc_for(files: &FileMap, span: Span) -> SymbolLocation {
    let (entry, local) = files.resolve_entry(span);
    let (sl, sc) = entry.file.utf16_line_col(local.start);
    let (el, ec) = entry.file.utf16_line_col(local.end);
    SymbolLocation {
        abs_path: entry.abs_path.clone(),
        file_name: entry.file.name.clone(),
        start_line: sl,
        start_utf16: sc,
        end_line: el,
        end_utf16: ec,
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Extract `(ident, optional_qualifier)` at `byte_offset` in `source`.
/// E.g., cursor on `checkout` in `Store.checkout()` returns `Some(("checkout", Some("Store")))`.
pub fn ident_at_offset(source: &str, byte_offset: usize) -> Option<(String, Option<String>)> {
    let bytes = source.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut pos = byte_offset.min(bytes.len().saturating_sub(1));
    if !is_ident_byte(bytes[pos]) && pos > 0 && is_ident_byte(bytes[pos - 1]) {
        pos -= 1;
    }
    if !is_ident_byte(bytes[pos]) {
        return None;
    }
    let mut start = pos;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }
    let ident = source[start..end].to_string();

    // Check preceding `Qualifier.`
    let qualifier = if start >= 2 && bytes[start - 1] == b'.' {
        let mut q_end = start - 1;
        while q_end > 0 && bytes[q_end - 1].is_ascii_whitespace() {
            q_end -= 1;
        }
        let mut q_start = q_end;
        while q_start > 0 && is_ident_byte(bytes[q_start - 1]) {
            q_start -= 1;
        }
        if q_start < q_end {
            Some(source[q_start..q_end].to_string())
        } else {
            None
        }
    } else {
        None
    };

    Some((ident, qualifier))
}
