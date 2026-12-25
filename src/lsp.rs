//! Zero-dependency Language Server Protocol (LSP) implementation (`aether lsp`).
//!
//! Speaks JSON-RPC 2.0 with `Content-Length` byte framing over stdin/stdout:
//! - Lifecycle: `initialize`, `initialized`, `shutdown`, `exit`
//! - Sync: `textDocument/didOpen`, `didChange` (full), `didSave`, `didClose`
//! - Features: multi-file `publishDiagnostics` (UTF-16), `hover`, `definition`,
//!   and `codeAction` powered directly by compiler `suggested_fixes`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use crate::analyze_file_with_overlay;
use crate::ast::{Item, Program};
use crate::diagnostic::{Diagnostic, Severity};
use crate::fmt::format_source;
use crate::json::Json;
use crate::json_parse::{parse_json, JsonVal};
use crate::span::{FileMap, Span};
use crate::symbols::{completion_context_at, ident_at_offset, CompletionContext, SymbolIndex};

pub struct LspServer {
    brand: crate::brand::Brand,
    workspace_root: Option<PathBuf>,
    overlays: HashMap<PathBuf, String>,
    /// Map canonical filesystem paths back to the exact client URI opened by the editor
    /// (prevents macOS `/var` -> `/private/var` or symlinked-workspace diagnostic mismatches).
    uri_aliases: HashMap<PathBuf, String>,
    /// Per-entry set of URIs that have had diagnostics published, so analyzing one
    /// entry never wipes diagnostics owned by an unrelated entry in the same workspace.
    published_uris: HashMap<PathBuf, HashSet<String>>,
    /// Cache last analysis per entry file for fast hover/definition/codeAction/completion/outline
    last_entry: Option<PathBuf>,
    last_files: Option<FileMap>,
    last_program: Option<Program>,
    last_diagnostics: Vec<Diagnostic>,
    last_symbols: SymbolIndex,
    shutdown_requested: bool,
}

impl Default for LspServer {
    fn default() -> Self {
        Self::new()
    }
}

impl LspServer {
    pub fn new() -> Self {
        Self {
            brand: crate::brand::Brand::default(),
            workspace_root: None,
            overlays: HashMap::new(),
            uri_aliases: HashMap::new(),
            published_uris: HashMap::new(),
            last_entry: None,
            last_files: None,
            last_program: None,
            last_diagnostics: Vec::new(),
            last_symbols: SymbolIndex::default(),
            shutdown_requested: false,
        }
    }

    /// Process a single decoded JSON-RPC message and return 0..N outgoing JSON-RPC payloads
    /// plus `should_exit: bool`.
    pub fn handle_message(&mut self, msg: &JsonVal) -> (Vec<String>, bool) {
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = msg.get("id");
        let params = msg.get("params");

        match method {
            "initialize" => {
                if let Some(root_uri) = params
                    .and_then(|p| p.get("rootUri"))
                    .and_then(|v| v.as_str())
                {
                    if let Some(p) = uri_to_path(root_uri) {
                        self.workspace_root = Some(fs::canonicalize(&p).unwrap_or(p));
                    }
                } else if let Some(root_path) = params
                    .and_then(|p| p.get("rootPath"))
                    .and_then(|v| v.as_str())
                {
                    let p = PathBuf::from(root_path);
                    self.workspace_root = Some(fs::canonicalize(&p).unwrap_or(p));
                }

                let result = Json::obj(vec![
                    (
                        "capabilities",
                        Json::obj(vec![
                            ("textDocumentSync", Json::n(1)), // Full document sync
                            ("hoverProvider", Json::Bool(true)),
                            ("definitionProvider", Json::Bool(true)),
                            (
                                "completionProvider",
                                Json::obj(vec![(
                                    "triggerCharacters",
                                    Json::Arr(vec![Json::s("."), Json::s("@")]),
                                )]),
                            ),
                            ("documentSymbolProvider", Json::Bool(true)),
                            ("documentFormattingProvider", Json::Bool(true)),
                            ("referencesProvider", Json::Bool(true)),
                            (
                                "renameProvider",
                                Json::obj(vec![("prepareProvider", Json::Bool(true))]),
                            ),
                            ("inlayHintProvider", Json::Bool(true)),
                            (
                                "codeActionProvider",
                                Json::obj(vec![(
                                    "codeActionKinds",
                                    Json::Arr(vec![Json::s("quickfix")]),
                                )]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo",
                        Json::obj(vec![
                            ("name", Json::s(format!("{}-lsp", self.brand.binary()))),
                            ("version", Json::s(env!("CARGO_PKG_VERSION"))),
                        ]),
                    ),
                ]);
                (vec![rpc_response(id, result)], false)
            }
            "initialized" => (Vec::new(), false),
            "shutdown" => {
                self.shutdown_requested = true;
                (vec![rpc_response(id, Json::Null)], false)
            }
            "exit" => (Vec::new(), true),
            "textDocument/didOpen" => {
                if let Some(td) = params.and_then(|p| p.get("textDocument")) {
                    if let (Some(uri), Some(text)) = (
                        td.get("uri").and_then(|v| v.as_str()),
                        td.get("text").and_then(|v| v.as_str()),
                    ) {
                        if let Some(path) = uri_to_path(uri) {
                            let canon = fs::canonicalize(&path).unwrap_or(path);
                            self.uri_aliases.insert(canon.clone(), uri.to_string());
                            self.overlays.insert(canon.clone(), text.to_string());
                            return (self.reanalyze_and_publish(&canon), false);
                        }
                    }
                }
                (Vec::new(), false)
            }
            "textDocument/didChange" => {
                if let (Some(uri), Some(changes)) = (
                    params
                        .and_then(|p| p.get("textDocument"))
                        .and_then(|td| td.get("uri"))
                        .and_then(|v| v.as_str()),
                    params
                        .and_then(|p| p.get("contentChanges"))
                        .and_then(|v| v.as_arr()),
                ) {
                    if let Some(last_text) = changes
                        .last()
                        .and_then(|c| c.get("text"))
                        .and_then(|v| v.as_str())
                    {
                        if let Some(path) = uri_to_path(uri) {
                            let canon = fs::canonicalize(&path).unwrap_or(path);
                            self.uri_aliases.insert(canon.clone(), uri.to_string());
                            self.overlays.insert(canon.clone(), last_text.to_string());
                            return (self.reanalyze_and_publish(&canon), false);
                        }
                    }
                }
                (Vec::new(), false)
            }
            "textDocument/didSave" => {
                if let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(|v| v.as_str())
                {
                    if let Some(path) = uri_to_path(uri) {
                        let canon = fs::canonicalize(&path).unwrap_or(path);
                        self.uri_aliases.insert(canon.clone(), uri.to_string());
                        if let Some(text) =
                            params.and_then(|p| p.get("text")).and_then(|v| v.as_str())
                        {
                            self.overlays.insert(canon.clone(), text.to_string());
                        }
                        return (self.reanalyze_and_publish(&canon), false);
                    }
                }
                (Vec::new(), false)
            }
            "textDocument/didClose" => {
                if let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(|v| v.as_str())
                {
                    if let Some(path) = uri_to_path(uri) {
                        let canon = fs::canonicalize(&path).unwrap_or(path);
                        self.overlays.remove(&canon);
                        if canon.exists() {
                            return (self.reanalyze_and_publish(&canon), false);
                        }
                        let closed_uri = self.uri_for_path(&canon);
                        self.uri_aliases.remove(&canon);
                        for uris in self.published_uris.values_mut() {
                            uris.remove(&closed_uri);
                            uris.remove(uri);
                        }
                        return (
                            vec![rpc_notification(
                                "textDocument/publishDiagnostics",
                                Json::obj(vec![
                                    ("uri", Json::s(uri)),
                                    ("diagnostics", Json::Arr(Vec::new())),
                                ]),
                            )],
                            false,
                        );
                    }
                }
                (Vec::new(), false)
            }
            "textDocument/hover" => {
                let res = self.handle_hover(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/definition" => {
                let res = self.handle_definition(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/codeAction" => {
                let res = self.handle_code_action(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/completion" => {
                let res = self.handle_completion(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/documentSymbol" => {
                let res = self.handle_document_symbol(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/formatting" => {
                let res = self.handle_formatting(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/references" => {
                let res = self.handle_references(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/prepareRename" => {
                let res = self.handle_prepare_rename(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/rename" => {
                let res = self.handle_rename(params);
                (vec![rpc_response(id, res)], false)
            }
            "textDocument/inlayHint" => {
                let res = self.handle_inlay_hint(params);
                (vec![rpc_response(id, res)], false)
            }
            _ => {
                if id.is_some() {
                    // Return null for unknown requests so clients never hang
                    (vec![rpc_response(id, Json::Null)], false)
                } else {
                    (Vec::new(), false)
                }
            }
        }
    }

    fn uri_for_path(&self, path: &Path) -> String {
        self.uri_aliases
            .get(path)
            .cloned()
            .unwrap_or_else(|| path_to_uri(path))
    }

    fn ensure_analyzed_for(&mut self, file_path: &Path) {
        if let Some(files) = &self.last_files {
            if files
                .entries
                .iter()
                .any(|e| e.abs_path.as_deref() == Some(file_path))
            {
                return;
            }
        }
        let _ = self.reanalyze_and_publish(file_path);
    }

    fn reanalyze_and_publish(&mut self, changed_path: &Path) -> Vec<String> {
        let mut entry = discover_entry_file(changed_path, self.workspace_root.as_deref());
        let overlays_ref = &self.overlays;
        let analyzed = panic::catch_unwind(AssertUnwindSafe(|| {
            analyze_file_with_overlay(&entry, overlays_ref)
        }));

        let Ok(Ok(mut out)) = analyzed else {
            return Vec::new();
        };

        // If `aether.json` or reverse-import pointed at an entry that doesn't actually
        // include `changed_path` (e.g. a sibling standalone `.ae` app), analyze `changed_path`
        // directly so its own diagnostics, hover, and definitions still work.
        let contains_changed = out
            .files
            .entries
            .iter()
            .any(|e| e.abs_path.as_deref() == Some(changed_path));
        if !contains_changed && entry != changed_path {
            let fallback = panic::catch_unwind(AssertUnwindSafe(|| {
                analyze_file_with_overlay(changed_path, overlays_ref)
            }));
            if let Ok(Ok(fb_out)) = fallback {
                entry = changed_path.to_path_buf();
                out = fb_out;
            }
        }

        let mut by_uri: HashMap<String, Vec<Json>> = HashMap::new();
        let mut current_uris: HashSet<String> = HashSet::new();
        // Ensure every file in this entry's FileMap gets a publishDiagnostics notification
        for fe in &out.files.entries {
            if let Some(abs) = &fe.abs_path {
                let u = self.uri_for_path(abs);
                current_uris.insert(u.clone());
                by_uri.entry(u).or_default();
            }
        }
        // Only clear stale URIs previously published by THIS entry (never other entries)
        if let Some(prev_uris) = self.published_uris.get(&entry) {
            for prev_uri in prev_uris {
                by_uri.entry(prev_uri.clone()).or_default();
            }
        }

        for diag in &out.diagnostics {
            let (fe, local) = out.files.resolve_entry(diag.span);
            let uri = fe
                .abs_path
                .as_ref()
                .map(|p| self.uri_for_path(p))
                .unwrap_or_else(|| path_to_uri(Path::new(&fe.file.name)));
            current_uris.insert(uri.clone());
            let (sl, sc) = fe.file.utf16_line_col(local.start);
            let (el, ec) = fe.file.utf16_line_col(local.end.max(local.start));
            let sev = match diag.severity {
                Severity::Error => 1,
                Severity::Warning => 2,
            };
            let msg = match &diag.hint {
                Some(h) => format!("{}\nHint: {}", diag.message, h),
                None => diag.message.clone(),
            };
            by_uri.entry(uri).or_default().push(Json::obj(vec![
                ("range", lsp_range(sl, sc, el, ec)),
                ("severity", Json::n(sev)),
                ("code", Json::s(&diag.code)),
                ("source", Json::s(self.brand.binary())),
                ("message", Json::s(msg)),
            ]));
        }

        self.published_uris.insert(entry.clone(), current_uris);
        self.last_symbols = SymbolIndex::build(&out.program, &out.files);
        self.last_diagnostics = out.diagnostics;
        self.last_program = Some(out.program);
        self.last_files = Some(out.files);
        self.last_entry = Some(entry);

        let mut notifications = Vec::new();
        let mut sorted_uris: Vec<String> = by_uri.keys().cloned().collect();
        sorted_uris.sort();
        for uri in sorted_uris {
            let diags = by_uri.remove(&uri).unwrap_or_default();
            notifications.push(rpc_notification(
                "textDocument/publishDiagnostics",
                Json::obj(vec![
                    ("uri", Json::s(uri)),
                    ("diagnostics", Json::Arr(diags)),
                ]),
            ));
        }
        notifications
    }

    fn lookup_symbol_at_params(
        &mut self,
        params: Option<&JsonVal>,
    ) -> Option<crate::symbols::SymbolInfo> {
        let uri = params?.get("textDocument")?.get("uri")?.as_str()?;
        let pos = params?.get("position")?;
        let line = pos.get("line")?.as_u32()?;
        let character = pos.get("character")?.as_u32()?;
        let path = uri_to_path(uri)?;
        let canon = fs::canonicalize(&path).unwrap_or(path);
        self.ensure_analyzed_for(&canon);

        let files = self.last_files.as_ref()?;
        let entry = files
            .entries
            .iter()
            .find(|e| e.abs_path.as_deref() == Some(canon.as_path()))?;
        let offset = entry.file.byte_offset_from_utf16(line, character);
        let (ident, qualifier) = ident_at_offset(&entry.file.source, offset)?;
        if let Some(ref q) = qualifier {
            if let Some(sym) = self.last_symbols.lookup(Some(q), &ident) {
                return Some(sym.clone());
            }
            let global_offset = entry.base_offset + offset;
            if let Some(resolved_ty) = self.resolve_binding_type(q, global_offset) {
                if let Some(sym) = self.last_symbols.lookup(Some(&resolved_ty), &ident) {
                    return Some(sym.clone());
                }
            }
        }
        self.last_symbols
            .lookup(qualifier.as_deref(), &ident)
            .cloned()
    }

    /// Best-effort type lookup for a local variable / parameter / view state / `self` at `global_offset`,
    /// used to power receiver dot-completion, hover, and go-to-definition on `impl` methods & model fields.
    fn resolve_binding_type(&self, var_name: &str, global_offset: usize) -> Option<String> {
        let program = self.last_program.as_ref()?;
        let files = self.last_files.as_ref()?;
        let mut best: Option<(usize, String)> = None;
        let mut consider = |span: Span, ty_name: String| {
            let base = ty_name
                .split('<')
                .next()
                .unwrap_or(&ty_name)
                .trim()
                .to_string();
            if base.is_empty() {
                return;
            }
            if span.start <= global_offset
                && best.as_ref().map_or(true, |(prev, _)| span.start >= *prev)
            {
                best = Some((span.start, base));
            }
        };

        // 1. Check inferred `let` / `const` bindings recorded by typeck
        for (span, ty_str) in program.inferred_lets.iter() {
            let (fe, local) = files.resolve_entry(*span);
            if fe
                .file
                .source
                .get(local.start..local.end)
                .is_some_and(|s| s == var_name)
            {
                consider(*span, ty_str.clone());
            }
        }

        // 2. Check enclosing function / service method / view params, states, `self`, and annotated `let`s
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    if global_offset >= f.span.start && global_offset <= f.span.end {
                        for p in &f.params {
                            if p.name == var_name {
                                consider(p.name_span, p.ty.name.clone());
                            }
                        }
                        collect_annotated_lets(&f.body, var_name, &mut consider);
                    }
                }
                Item::Service(s) => {
                    for m in &s.methods {
                        if global_offset >= m.span.start && global_offset <= m.span.end {
                            for p in &m.params {
                                if p.name == var_name {
                                    consider(p.name_span, p.ty.name.clone());
                                }
                            }
                            collect_annotated_lets(&m.body, var_name, &mut consider);
                        }
                    }
                }
                Item::View(v) => {
                    if global_offset >= v.span.start && global_offset <= v.span.end {
                        for p in &v.params {
                            if p.name == var_name {
                                consider(p.name_span, p.ty.name.clone());
                            }
                        }
                        for st in &v.states {
                            if st.name == var_name {
                                if let Some(t) = &st.ty {
                                    consider(st.name_span, t.name.clone());
                                }
                            }
                        }
                        for m in &v.methods {
                            if global_offset >= m.span.start && global_offset <= m.span.end {
                                for p in &m.params {
                                    if p.name == var_name {
                                        consider(p.name_span, p.ty.name.clone());
                                    }
                                }
                                collect_annotated_lets(&m.body, var_name, &mut consider);
                            }
                        }
                    }
                }
                Item::Test(t) => {
                    if global_offset >= t.span.start && global_offset <= t.span.end {
                        collect_annotated_lets(&t.body, var_name, &mut consider);
                    }
                }
                Item::Const(c) if c.name == var_name => {
                    if let Some(t) = &c.ty {
                        consider(c.name_span, t.name.clone());
                    }
                }
                _ => {}
            }
        }
        best.map(|(_, ty)| ty)
    }

    fn handle_hover(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(sym) = self.lookup_symbol_at_params(params) else {
            return Json::Null;
        };
        Json::obj(vec![(
            "contents",
            Json::obj(vec![
                ("kind", Json::s("markdown")),
                ("value", Json::s(sym.hover_md)),
            ]),
        )])
    }

    fn handle_definition(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(sym) = self.lookup_symbol_at_params(params) else {
            return Json::Null;
        };
        if let Some(block) = self.app_block(&sym.location.file_name) {
            return block;
        }
        let uri = sym
            .location
            .abs_path
            .as_ref()
            .map(|p| self.uri_for_path(p))
            .unwrap_or_else(|| path_to_uri(Path::new(&sym.location.file_name)));
        Json::obj(vec![
            ("uri", Json::s(uri)),
            (
                "range",
                lsp_range(
                    sym.location.start_line,
                    sym.location.start_utf16,
                    sym.location.end_line,
                    sym.location.end_utf16,
                ),
            ),
        ])
    }

    /// Where a declaration written by Smokestack comes from: the name in the `app`
    /// block, because the generated text is in no file.
    fn app_block(&self, file_name: &str) -> Option<Json> {
        use crate::lexer::TokenKind;
        let app = file_name.strip_prefix(crate::smokestack::FILE_PREFIX)?;
        for fe in &self.last_files.as_ref()?.entries {
            let Some(path) = &fe.abs_path else { continue };
            let (tokens, _) = crate::lexer::Lexer::new(&fe.file.source).tokenize();
            let name = tokens
                .windows(3)
                .find_map(|w| match (&w[0].kind, &w[1].kind) {
                    (TokenKind::Ident(word), TokenKind::Ident(name))
                        if word == "app" && name == app && w[2].kind == TokenKind::LBrace =>
                    {
                        Some(w[1].span)
                    }
                    _ => None,
                });
            if let Some(span) = name {
                let (sl, sc) = fe.file.utf16_line_col(span.start);
                let (el, ec) = fe.file.utf16_line_col(span.end);
                return Some(Json::obj(vec![
                    ("uri", Json::s(self.uri_for_path(path))),
                    ("range", lsp_range(sl, sc, el, ec)),
                ]));
            }
        }
        None
    }

    fn handle_code_action(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|v| v.as_str())
        else {
            return Json::Arr(Vec::new());
        };
        let Some(path) = uri_to_path(uri) else {
            return Json::Arr(Vec::new());
        };
        let canon = fs::canonicalize(&path).unwrap_or(path);
        self.ensure_analyzed_for(&canon);

        let req_start_line = params
            .and_then(|p| p.get("range"))
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(|v| v.as_u32())
            .unwrap_or(0);
        let req_end_line = params
            .and_then(|p| p.get("range"))
            .and_then(|r| r.get("end"))
            .and_then(|e| e.get("line"))
            .and_then(|v| v.as_u32())
            .unwrap_or(u32::MAX);

        let Some(files) = &self.last_files else {
            return Json::Arr(Vec::new());
        };

        let mut actions = Vec::new();
        let mut all_file_edits: Vec<(usize, usize, Json)> = Vec::new();

        for diag in &self.last_diagnostics {
            for fix in &diag.suggested_fixes {
                let (fe, local) = files.resolve_entry(fix.span);
                if fe.abs_path.as_deref() != Some(canon.as_path()) {
                    continue;
                }
                let (sl, sc) = fe.file.utf16_line_col(local.start);
                let (el, ec) = fe.file.utf16_line_col(local.end);
                let text_edit = Json::obj(vec![
                    ("range", lsp_range(sl, sc, el, ec)),
                    ("newText", Json::s(&fix.replacement)),
                ]);
                all_file_edits.push((local.start, local.end, text_edit.clone()));

                let overlaps_range = !(el < req_start_line || sl > req_end_line);
                if overlaps_range {
                    actions.push(Json::obj(vec![
                        (
                            "title",
                            Json::s(format!("{}: {}", self.brand.title(), fix.title)),
                        ),
                        ("kind", Json::s("quickfix")),
                        ("isPreferred", Json::Bool(true)),
                        (
                            "edit",
                            Json::obj(vec![(
                                "changes",
                                Json::obj(vec![(uri, Json::Arr(vec![text_edit]))]),
                            )]),
                        ),
                    ]));
                }
            }
        }

        // Offer non-overlapping "Fix all" action when >= 2 fixes exist in the file
        if all_file_edits.len() >= 2 {
            all_file_edits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let mut non_overlapping = Vec::new();
            let mut last_end = 0usize;
            for (s, e, edit) in all_file_edits {
                if non_overlapping.is_empty() || s >= last_end {
                    last_end = e;
                    non_overlapping.push(edit);
                }
            }
            if non_overlapping.len() >= 2 {
                actions.push(Json::obj(vec![
                    (
                        "title",
                        Json::s(format!(
                            "{}: Fix all auto-fixable issues in file",
                            self.brand.title()
                        )),
                    ),
                    ("kind", Json::s("quickfix")),
                    (
                        "edit",
                        Json::obj(vec![(
                            "changes",
                            Json::obj(vec![(uri, Json::Arr(non_overlapping))]),
                        )]),
                    ),
                ]));
            }
        }

        Json::Arr(actions)
    }

    fn handle_completion(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|v| v.as_str())
        else {
            return Json::Arr(Vec::new());
        };
        let Some(pos) = params.and_then(|p| p.get("position")) else {
            return Json::Arr(Vec::new());
        };
        let (Some(line), Some(character)) = (
            pos.get("line").and_then(|v| v.as_u32()),
            pos.get("character").and_then(|v| v.as_u32()),
        ) else {
            return Json::Arr(Vec::new());
        };
        let Some(path) = uri_to_path(uri) else {
            return Json::Arr(Vec::new());
        };
        let canon = fs::canonicalize(&path).unwrap_or(path);
        self.ensure_analyzed_for(&canon);

        let Some(files) = &self.last_files else {
            return Json::Arr(Vec::new());
        };
        let Some(entry) = files
            .entries
            .iter()
            .find(|e| e.abs_path.as_deref() == Some(canon.as_path()))
        else {
            return Json::Arr(Vec::new());
        };
        let offset = entry.file.byte_offset_from_utf16(line, character);
        let ctx = completion_context_at(&entry.file.source, offset);
        let (candidates, prefix): (Vec<(String, &'static str, String)>, String) = match ctx {
            CompletionContext::Attr(pre) => (
                vec![
                    ("index".to_string(), "keyword", "Create database secondary index on this model field".to_string()),
                    ("unique".to_string(), "keyword", "Create database UNIQUE index on this model field".to_string()),
                    ("ref".to_string(), "keyword", "@ref(Model[, cascade|restrict|set_null]) — foreign key constraint".to_string()),
                    ("db".to_string(), "keyword", "@db(\"store\") — bind model to a named polyglot database store".to_string()),
                    ("table".to_string(), "keyword", "@table(\"name\") — custom SQL table name for this model".to_string()),
                    ("collection".to_string(), "keyword", "@collection(\"name\") — custom MongoDB collection / SQL table name".to_string()),
                    ("timestamps".to_string(), "keyword", "@timestamps — automatically maintain created_at and updated_at epoch ms fields".to_string()),
                    ("soft_delete".to_string(), "keyword", "@soft_delete — add deleted_at and filter out soft-deleted rows automatically".to_string()),
                    ("secret".to_string(), "keyword", "@secret — redact field automatically from HTTP and RPC JSON responses".to_string()),
                    ("immutable".to_string(), "keyword", "@immutable — reject modifications via db.patch and preserve on upsert/update".to_string()),
                    ("check".to_string(), "keyword", "@check(expr) — attach a declarative validation invariant to a model field".to_string()),
                    ("get".to_string(), "keyword", "@get \"/api/...\" — expose service method as HTTP GET endpoint".to_string()),
                    ("post".to_string(), "keyword", "@post \"/api/...\" — expose service method as HTTP POST / webhook endpoint".to_string()),
                    ("put".to_string(), "keyword", "@put \"/api/...\" — expose service method as HTTP PUT endpoint".to_string()),
                    ("patch".to_string(), "keyword", "@patch \"/api/...\" — expose service method as HTTP PATCH endpoint".to_string()),
                    ("delete".to_string(), "keyword", "@delete \"/api/...\" — expose service method as HTTP DELETE endpoint".to_string()),
                    ("prefix".to_string(), "keyword", "@prefix \"/api/...\" — prepend a shared base path to all HTTP routes in a service".to_string()),
                    ("before".to_string(), "keyword", "@before \"/api/*\" — pre-request HTTP hook returning Result<Bool, String>".to_string()),
                    ("after".to_string(), "keyword", "@after \"/api/*\" — post-response HTTP hook".to_string()),
                    ("middleware".to_string(), "keyword", "@middleware — reusable named HTTP guard attached via @use(...)".to_string()),
                    ("use".to_string(), "keyword", "@use(guard_fn) — attach middleware guard(s) to a service or endpoint".to_string()),
                    ("on_error".to_string(), "keyword", "@on_error — global HTTP error response formatter".to_string()),
                    ("worker".to_string(), "keyword", "@worker \"topic\" — durable background queue worker".to_string()),
                    ("retries".to_string(), "keyword", "@retries 3 — total attempt limit for a @worker handler".to_string()),
                    ("every".to_string(), "keyword", "@every 60 — run zero-arg service method every N seconds".to_string()),
                    ("cron".to_string(), "keyword", "@cron \"*/5 * * * *\" — run zero-arg service method on a 5-field cron schedule".to_string()),
                    ("rate_limit".to_string(), "keyword", "@rate_limit 60 — per-IP sliding-window rate limit (req/min)".to_string()),
                    ("cache".to_string(), "keyword", "@cache 30 — auto-invalidating read cache TTL in seconds".to_string()),
                ],
                pre,
            ),
            CompletionContext::Member(q, pre) => {
                let mut cands = self.last_symbols.completions(Some(&q));
                if cands.is_empty() {
                    let global_offset = entry.base_offset + offset;
                    if let Some(resolved_ty) = self.resolve_binding_type(&q, global_offset) {
                        cands = self.last_symbols.completions(Some(&resolved_ty));
                    }
                }
                (cands, pre)
            }
            CompletionContext::General(pre) => (self.last_symbols.completions(None), pre),
        };
        let pre_lower = prefix.to_lowercase();
        let items: Vec<Json> = candidates
            .into_iter()
            .filter(|(label, _, _)| {
                pre_lower.is_empty() || label.to_lowercase().starts_with(&pre_lower)
            })
            .map(|(label, kind, detail)| {
                let kind_num = match kind {
                    "method" | "endpoint" => 2,
                    "fn" => 3,
                    "field" => 5,
                    "service" | "view" => 7,
                    "module" => 9,
                    "property" => 10,
                    "enum" => 13,
                    "keyword" => 14,
                    "variant" => 20,
                    "model" => 23,
                    _ => 1,
                };
                Json::obj(vec![
                    ("label", Json::s(label)),
                    ("kind", Json::n(kind_num)),
                    ("detail", Json::s(detail)),
                ])
            })
            .collect();
        Json::Arr(items)
    }

    fn handle_document_symbol(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|v| v.as_str())
        else {
            return Json::Arr(Vec::new());
        };
        let Some(path) = uri_to_path(uri) else {
            return Json::Arr(Vec::new());
        };
        let canon = fs::canonicalize(&path).unwrap_or(path);
        self.ensure_analyzed_for(&canon);

        let (Some(files), Some(program)) = (&self.last_files, &self.last_program) else {
            return Json::Arr(Vec::new());
        };

        let make_sym = |name: &str,
                        detail: &str,
                        kind: usize,
                        span: Span,
                        sel_span: Span,
                        children: Vec<Json>|
         -> Option<Json> {
            let (fe, local) = files.resolve_entry(span);
            if fe.abs_path.as_deref() != Some(canon.as_path()) {
                return None;
            }
            let (_, sel_local) = files.resolve_entry(sel_span);
            let (sl, sc) = fe.file.utf16_line_col(local.start);
            let (el, ec) = fe.file.utf16_line_col(local.end.max(local.start));
            let (ssl, ssc) = fe.file.utf16_line_col(sel_local.start);
            let (sel, sec) = fe.file.utf16_line_col(sel_local.end.max(sel_local.start));
            Some(Json::obj(vec![
                ("name", Json::s(name)),
                ("detail", Json::s(detail)),
                ("kind", Json::n(kind)),
                ("range", lsp_range(sl, sc, el, ec)),
                ("selectionRange", lsp_range(ssl, ssc, sel, sec)),
                ("children", Json::Arr(children)),
            ]))
        };

        let mut symbols = Vec::new();
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    let children: Vec<Json> = m
                        .fields
                        .iter()
                        .filter_map(|f| {
                            make_sym(&f.name, &f.ty.display(), 8, f.span, f.name_span, Vec::new())
                        })
                        .collect();
                    if let Some(s) = make_sym(&m.name, "model", 23, m.span, m.name_span, children) {
                        symbols.push(s);
                    }
                }
                Item::Enum(e) => {
                    let children: Vec<Json> = e
                        .variants
                        .iter()
                        .filter_map(|v| {
                            let det = v.payload.as_ref().map(|t| t.display()).unwrap_or_default();
                            make_sym(&v.name, &det, 22, v.span, v.name_span, Vec::new())
                        })
                        .collect();
                    if let Some(s) = make_sym(&e.name, "enum", 10, e.span, e.name_span, children) {
                        symbols.push(s);
                    }
                }
                Item::Trait(tr) => {
                    let children: Vec<Json> = tr
                        .methods
                        .iter()
                        .filter_map(|m| {
                            let det = m
                                .return_type
                                .as_ref()
                                .map(|t| format!("-> {}", t.display()))
                                .unwrap_or_default();
                            make_sym(&m.name, &det, 6, m.span, m.name_span, Vec::new())
                        })
                        .collect();
                    if let Some(s) =
                        make_sym(&tr.name, "trait", 11, tr.span, tr.name_span, children)
                    {
                        symbols.push(s);
                    }
                }
                Item::TypeAlias(ta) => {
                    if let Some(s) = make_sym(
                        &ta.name,
                        &format!("= {}", ta.target.display()),
                        26,
                        ta.span,
                        ta.name_span,
                        Vec::new(),
                    ) {
                        symbols.push(s);
                    }
                }
                Item::TraitImpl(_) => {}
                Item::Service(sv) => {
                    let children: Vec<Json> = sv
                        .methods
                        .iter()
                        .filter_map(|m| {
                            let det = m
                                .return_type
                                .as_ref()
                                .map(|t| format!("-> {}", t.display()))
                                .unwrap_or_default();
                            make_sym(&m.name, &det, 6, m.span, m.name_span, Vec::new())
                        })
                        .collect();
                    if let Some(s) =
                        make_sym(&sv.name, "service", 5, sv.span, sv.name_span, children)
                    {
                        symbols.push(s);
                    }
                }
                Item::View(v) => {
                    let mut children = Vec::new();
                    for st in &v.states {
                        let det = st
                            .ty
                            .as_ref()
                            .map(|t| format!("state: {}", t.display()))
                            .unwrap_or_else(|| "state".to_string());
                        if let Some(c) =
                            make_sym(&st.name, &det, 13, st.span, st.name_span, Vec::new())
                        {
                            children.push(c);
                        }
                    }
                    for d in &v.deriveds {
                        if let Some(c) =
                            make_sym(&d.name, "derived", 14, d.span, d.name_span, Vec::new())
                        {
                            children.push(c);
                        }
                    }
                    for m in &v.methods {
                        if let Some(c) =
                            make_sym(&m.name, "action", 6, m.span, m.name_span, Vec::new())
                        {
                            children.push(c);
                        }
                    }
                    if let Some(s) = make_sym(&v.name, "view", 5, v.span, v.name_span, children) {
                        symbols.push(s);
                    }
                }
                Item::Fn(f) => {
                    let (name, det, kind) = if f.impl_target.is_some() {
                        (f.display_name(), "method", 6usize)
                    } else if f.extern_from.is_some() {
                        (f.name.clone(), "extern fn", 12usize)
                    } else {
                        (f.name.clone(), "fn", 12usize)
                    };
                    if let Some(s) = make_sym(&name, det, kind, f.span, f.name_span, Vec::new()) {
                        symbols.push(s);
                    }
                }
                Item::Route(r) => {
                    let lbl = format!("route \"{}\" -> {}", r.path, r.view_name);
                    if let Some(s) = make_sym(&lbl, "route", 7, r.span, r.view_span, Vec::new()) {
                        symbols.push(s);
                    }
                }
                Item::Const(c) => {
                    if let Some(s) = make_sym(&c.name, "let", 14, c.span, c.name_span, Vec::new()) {
                        symbols.push(s);
                    }
                }
                Item::Test(t) => {
                    let lbl = format!("test \"{}\"", t.name);
                    if let Some(s) = make_sym(&lbl, "test", 12, t.span, t.span, Vec::new()) {
                        symbols.push(s);
                    }
                }
                Item::Import(_) => {}
            }
        }
        Json::Arr(symbols)
    }

    fn handle_formatting(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|v| v.as_str())
        else {
            return Json::Arr(Vec::new());
        };
        let Some(path) = uri_to_path(uri) else {
            return Json::Arr(Vec::new());
        };
        let canon = fs::canonicalize(&path).unwrap_or(path);
        let raw = if let Some(ov) = self.overlays.get(&canon) {
            ov.clone()
        } else if let Ok(disk) = fs::read_to_string(&canon) {
            disk
        } else {
            return Json::Arr(Vec::new());
        };
        let formatted = format_source(&raw);
        if formatted == raw {
            return Json::Arr(Vec::new());
        }
        let sf = crate::span::SourceFile::new("", raw.clone());
        let (el, ec) = sf.utf16_line_col(raw.len());
        Json::Arr(vec![Json::obj(vec![
            ("range", lsp_range(0, 0, el, ec)),
            ("newText", Json::s(formatted)),
        ])])
    }

    fn ident_token_at_params(
        &mut self,
        params: Option<&JsonVal>,
    ) -> Option<(PathBuf, String, Option<String>, Span)> {
        let uri = params?.get("textDocument")?.get("uri")?.as_str()?;
        let pos = params?.get("position")?;
        let line = pos.get("line")?.as_u32()?;
        let character = pos.get("character")?.as_u32()?;
        let path = uri_to_path(uri)?;
        let canon = fs::canonicalize(&path).unwrap_or(path);
        self.ensure_analyzed_for(&canon);

        let files = self.last_files.as_ref()?;
        let entry = files
            .entries
            .iter()
            .find(|e| e.abs_path.as_deref() == Some(canon.as_path()))?;
        let offset = entry.file.byte_offset_from_utf16(line, character);
        let (tokens, _) = crate::lexer::Lexer::new(&entry.file.source).tokenize();
        let tok_idx = tokens.iter().position(|t| {
            matches!(t.kind, crate::lexer::TokenKind::Ident(_))
                && offset >= t.span.start
                && offset <= t.span.end
        })?;
        let tok = &tokens[tok_idx];
        let crate::lexer::TokenKind::Ident(ident) = &tok.kind else {
            return None;
        };
        let qualifier =
            if tok_idx >= 2 && matches!(tokens[tok_idx - 1].kind, crate::lexer::TokenKind::Dot) {
                match &tokens[tok_idx - 2].kind {
                    crate::lexer::TokenKind::Ident(q) => Some(q.clone()),
                    _ => None,
                }
            } else {
                None
            };
        Some((canon, ident.clone(), qualifier, tok.span))
    }

    fn collect_workspace_refs(
        &self,
        ident: &str,
        is_member: bool,
    ) -> Vec<(String, Span, u32, u32, u32, u32)> {
        let Some(files) = &self.last_files else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for fe in &files.entries {
            // What Smokestack writes is in no file, so there is nothing to open or edit.
            if fe.file.name.starts_with(crate::smokestack::FILE_PREFIX) {
                continue;
            }
            let uri = fe
                .abs_path
                .as_ref()
                .map(|p| self.uri_for_path(p))
                .unwrap_or_else(|| path_to_uri(Path::new(&fe.file.name)));
            let (tokens, _) = crate::lexer::Lexer::new(&fe.file.source).tokenize();
            for (i, tok) in tokens.iter().enumerate() {
                let crate::lexer::TokenKind::Ident(name) = &tok.kind else {
                    continue;
                };
                if name != ident {
                    continue;
                }
                let prev_is_dot =
                    i > 0 && matches!(tokens[i - 1].kind, crate::lexer::TokenKind::Dot);
                let prev_is_fn_or_field_decl = i > 0
                    && matches!(tokens[i - 1].kind, crate::lexer::TokenKind::Fn)
                    || (i + 1 < tokens.len()
                        && matches!(tokens[i + 1].kind, crate::lexer::TokenKind::Colon));
                let matched = if is_member {
                    prev_is_dot || prev_is_fn_or_field_decl
                } else {
                    true
                };
                if matched {
                    let (sl, sc) = fe.file.utf16_line_col(tok.span.start);
                    let (el, ec) = fe.file.utf16_line_col(tok.span.end);
                    out.push((uri.clone(), tok.span, sl, sc, el, ec));
                }
            }
        }
        out
    }

    fn handle_references(&mut self, params: Option<&JsonVal>) -> Json {
        let Some((_, ident, qualifier, _)) = self.ident_token_at_params(params) else {
            return Json::Arr(Vec::new());
        };
        let include_decl = params
            .and_then(|p| p.get("context"))
            .and_then(|c| c.get("includeDeclaration"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let decl_loc = if !include_decl {
            self.last_symbols
                .lookup(qualifier.as_deref(), &ident)
                .map(|s| {
                    let u = s
                        .location
                        .abs_path
                        .as_ref()
                        .map(|p| self.uri_for_path(p))
                        .unwrap_or_else(|| path_to_uri(Path::new(&s.location.file_name)));
                    (u, s.location.start_line, s.location.start_utf16)
                })
        } else {
            None
        };
        let refs = self.collect_workspace_refs(&ident, qualifier.is_some());
        let locs: Vec<Json> = refs
            .into_iter()
            .filter(|(u, _, sl, sc, _, _)| {
                decl_loc
                    .as_ref()
                    .map_or(true, |(du, dl, dc)| !(du == u && *dl == *sl && *dc == *sc))
            })
            .map(|(u, _, sl, sc, el, ec)| {
                Json::obj(vec![
                    ("uri", Json::s(u)),
                    ("range", lsp_range(sl, sc, el, ec)),
                ])
            })
            .collect();
        Json::Arr(locs)
    }

    fn written_by_smokestack(&self, ident: &str) -> bool {
        self.last_symbols.lookup(None, ident).is_some_and(|s| {
            s.location
                .file_name
                .starts_with(crate::smokestack::FILE_PREFIX)
        })
    }

    fn handle_prepare_rename(&mut self, params: Option<&JsonVal>) -> Json {
        let Some((canon, ident, _, local_span)) = self.ident_token_at_params(params) else {
            return Json::Null;
        };
        if !is_renameable_ident(&ident) || self.written_by_smokestack(&ident) {
            return Json::Null;
        }
        let Some(files) = &self.last_files else {
            return Json::Null;
        };
        let Some(fe) = files
            .entries
            .iter()
            .find(|e| e.abs_path.as_deref() == Some(canon.as_path()))
        else {
            return Json::Null;
        };
        let (sl, sc) = fe.file.utf16_line_col(local_span.start);
        let (el, ec) = fe.file.utf16_line_col(local_span.end);
        Json::obj(vec![
            ("range", lsp_range(sl, sc, el, ec)),
            ("placeholder", Json::s(ident)),
        ])
    }

    fn handle_rename(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(new_name) = params
            .and_then(|p| p.get("newName"))
            .and_then(|v| v.as_str())
        else {
            return Json::Null;
        };
        if !is_valid_new_ident(new_name) {
            return Json::Null;
        }
        let Some((_, ident, qualifier, _)) = self.ident_token_at_params(params) else {
            return Json::Null;
        };
        if !is_renameable_ident(&ident) || self.written_by_smokestack(&ident) {
            return Json::Null;
        }
        let refs = self.collect_workspace_refs(&ident, qualifier.is_some());
        if refs.is_empty() {
            return Json::Null;
        }
        let mut by_uri: std::collections::BTreeMap<String, Vec<Json>> =
            std::collections::BTreeMap::new();
        for (u, _, sl, sc, el, ec) in refs {
            by_uri.entry(u).or_default().push(Json::obj(vec![
                ("range", lsp_range(sl, sc, el, ec)),
                ("newText", Json::s(new_name)),
            ]));
        }
        let changes: Vec<(String, Json)> = by_uri
            .into_iter()
            .map(|(u, edits)| (u, Json::Arr(edits)))
            .collect();
        Json::obj(vec![("changes", Json::Obj(changes))])
    }

    fn handle_inlay_hint(&mut self, params: Option<&JsonVal>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|v| v.as_str())
        else {
            return Json::Arr(Vec::new());
        };
        let Some(path) = uri_to_path(uri) else {
            return Json::Arr(Vec::new());
        };
        let canon = fs::canonicalize(&path).unwrap_or(path);
        self.ensure_analyzed_for(&canon);

        let req_start_line = params
            .and_then(|p| p.get("range"))
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(|v| v.as_u32())
            .unwrap_or(0);
        let req_end_line = params
            .and_then(|p| p.get("range"))
            .and_then(|r| r.get("end"))
            .and_then(|e| e.get("line"))
            .and_then(|v| v.as_u32())
            .unwrap_or(u32::MAX);

        let (Some(files), Some(program)) = (&self.last_files, &self.last_program) else {
            return Json::Arr(Vec::new());
        };
        let mut entries: Vec<(usize, u32, u32, &String)> = Vec::new();
        for (span, ty_str) in program.inferred_lets.iter() {
            let (fe, local) = files.resolve_entry(*span);
            if fe.abs_path.as_deref() != Some(canon.as_path()) {
                continue;
            }
            let (el, ec) = fe.file.utf16_line_col(local.end);
            if el < req_start_line || el > req_end_line {
                continue;
            }
            entries.push((local.end, el, ec, ty_str));
        }
        entries.sort_by_key(|(off, _, _, _)| *off);
        let hints = entries
            .into_iter()
            .map(|(_, line, ch, ty)| {
                Json::obj(vec![
                    (
                        "position",
                        Json::obj(vec![
                            ("line", Json::n(line as usize)),
                            ("character", Json::n(ch as usize)),
                        ]),
                    ),
                    ("label", Json::s(format!(": {ty}"))),
                    ("kind", Json::n(1)), // InlayHintKind::Type
                    ("paddingLeft", Json::Bool(false)),
                    ("paddingRight", Json::Bool(false)),
                ])
            })
            .collect();
        Json::Arr(hints)
    }
}

fn collect_annotated_lets(
    block: &crate::ast::Block,
    var_name: &str,
    consider: &mut impl FnMut(Span, String),
) {
    for stmt in &block.stmts {
        match stmt {
            crate::ast::Stmt::Let {
                name,
                name_span,
                ty: Some(te),
                ..
            } if name == var_name => {
                consider(*name_span, te.name.clone());
            }
            crate::ast::Stmt::For { body, .. } | crate::ast::Stmt::While { body, .. } => {
                collect_annotated_lets(body, var_name, consider);
            }
            _ => {}
        }
    }
}

fn is_renameable_ident(ident: &str) -> bool {
    !matches!(
        ident,
        "self"
            | "db"
            | "http"
            | "auth"
            | "net"
            | "queue"
            | "time"
            | "log"
            | "json"
            | "env"
            | "fs"
            | "crypto"
            | "email"
            | "ai"
            | "math"
            | "rand"
            | "device"
            | "ui"
            | "storage"
            | "clipboard"
            | "realtime"
            | "parallel"
            | "physics"
            | "print"
            | "ok"
            | "err"
            | "some"
            | "none"
            | "Int"
            | "Float"
            | "String"
            | "Bool"
            | "Void"
            | "List"
            | "Map"
            | "Option"
            | "Result"
            | "Action"
    )
}

fn is_valid_new_ident(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_') && is_renameable_ident(name)
}

/// Discover the project entry `.ae` file for `file_path`:
/// 1. Walk up looking for `aether.json` with `{ "entry": "..." }`.
/// 2. Reverse-import scan in parent/sibling directories for any `.ae` file importing `file_path`.
/// 3. Fallback to `file_path` itself.
pub fn discover_entry_file(file_path: &Path, workspace_root: Option<&Path>) -> PathBuf {
    let canon = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let mut cur = canon.parent();
    while let Some(dir) = cur {
        let cfg = crate::package::manifest_path(dir);
        if cfg.is_file() {
            if let Ok(manifest) = crate::package::load_manifest(&cfg) {
                let candidate = dir.join(&manifest.entry);
                if candidate.is_file() {
                    return fs::canonicalize(&candidate).unwrap_or(candidate);
                }
            }
        }
        if workspace_root == Some(dir) {
            break;
        }
        cur = dir.parent();
    }

    // Reverse-import scan: check parent & grandparent directories for a file importing this file
    if let Some(fname) = canon.file_name().and_then(|s| s.to_str()) {
        let mut search_dirs = Vec::new();
        if let Some(p) = canon.parent() {
            search_dirs.push(p.to_path_buf());
            if let Some(gp) = p.parent() {
                search_dirs.push(gp.to_path_buf());
            }
        }
        for dir in search_dirs {
            if let Ok(rd) = fs::read_dir(&dir) {
                let mut candidates: Vec<PathBuf> = rd
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        crate::brand::Brand::from_source(p)
                            .is_some_and(|b| b != crate::brand::Brand::OrcaPreview)
                    })
                    .collect();
                candidates.sort();
                for cand in candidates {
                    let cand_canon = fs::canonicalize(&cand).unwrap_or(cand);
                    if cand_canon == canon {
                        continue;
                    }
                    if let Ok(src) = fs::read_to_string(&cand_canon) {
                        let implicit = canon
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .is_some_and(|stem| src.contains(&format!("/{stem}\"")));
                        if src.contains("import ") && (src.contains(fname) || implicit) {
                            return cand_canon;
                        }
                    }
                }
            }
        }
    }

    canon
}

fn lsp_range(sl: u32, sc: u32, el: u32, ec: u32) -> Json {
    Json::obj(vec![
        (
            "start",
            Json::obj(vec![
                ("line", Json::n(sl as usize)),
                ("character", Json::n(sc as usize)),
            ]),
        ),
        (
            "end",
            Json::obj(vec![
                ("line", Json::n(el as usize)),
                ("character", Json::n(ec as usize)),
            ]),
        ),
    ])
}

fn id_to_json(id: Option<&JsonVal>) -> Json {
    match id {
        Some(JsonVal::Num(n)) => Json::Num(*n as i64),
        Some(JsonVal::Str(s)) => Json::s(s),
        _ => Json::Null,
    }
}

fn rpc_response(id: Option<&JsonVal>, result: Json) -> String {
    Json::obj(vec![
        ("jsonrpc", Json::s("2.0")),
        ("id", id_to_json(id)),
        ("result", result),
    ])
    .to_compact()
}

fn rpc_notification(method: &str, params: Json) -> String {
    Json::obj(vec![
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s(method)),
        ("params", params),
    ])
    .to_compact()
}

pub fn path_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len() + 8);
    if raw.starts_with('/') {
        encoded.push_str("file://");
    } else {
        encoded.push_str("file:///");
    }
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                encoded.push(b as char)
            }
            other => encoded.push_str(&format!("%{:02X}", other)),
        }
    }
    encoded
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let stripped = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(stripped.len());
    let raw = stripped.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(hex_str) = std::str::from_utf8(&raw[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    bytes.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        bytes.push(raw[i]);
        i += 1;
    }
    let decoded = String::from_utf8(bytes).ok()?;
    #[cfg(windows)]
    let decoded = decoded.strip_prefix('/').unwrap_or(&decoded).to_string();
    Some(PathBuf::from(decoded))
}

pub fn read_lsp_message<R: BufRead>(reader: &mut R) -> io::Result<Option<String>> {
    let mut content_length: Option<usize> = None;
    let mut saw_header = false;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if saw_header {
                break;
            }
            continue;
        }
        saw_header = true;
        if let Some((name, val)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("Content-Length") {
                if let Ok(len) = val.trim().parse::<usize>() {
                    content_length = Some(len);
                }
            }
        }
    }
    let Some(len) = content_length else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Missing Content-Length header",
        ));
    };
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write_lsp_message<W: Write>(writer: &mut W, payload: &str) -> io::Result<()> {
    write!(
        writer,
        "Content-Length: {}\r\n\r\n{}",
        payload.len(),
        payload
    )?;
    writer.flush()
}

pub fn run_lsp_stdio() -> i32 {
    run_lsp_for(crate::brand::Brand::default())
}

pub fn run_lsp_for(brand: crate::brand::Brand) -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = LspServer {
        brand,
        ..LspServer::new()
    };

    loop {
        match read_lsp_message(&mut reader) {
            Ok(Some(raw)) => {
                if let Ok(msg) = parse_json(&raw) {
                    let (responses, should_exit) = server.handle_message(&msg);
                    for resp in responses {
                        if write_lsp_message(&mut writer, &resp).is_err() {
                            return 1;
                        }
                    }
                    if should_exit {
                        return if server.shutdown_requested { 0 } else { 1 };
                    }
                }
            }
            Ok(None) => return 0,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
            Err(_) => return 1,
        }
    }
}
