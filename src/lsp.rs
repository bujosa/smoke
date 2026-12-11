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
use crate::diagnostic::{Diagnostic, Severity};
use crate::json::Json;
use crate::json_parse::{parse_json, JsonVal};
use crate::span::FileMap;
use crate::symbols::{ident_at_offset, SymbolIndex};

pub struct LspServer {
    workspace_root: Option<PathBuf>,
    overlays: HashMap<PathBuf, String>,
    /// Per-entry set of URIs that have had diagnostics published, so analyzing one
    /// entry never wipes diagnostics owned by an unrelated entry in the same workspace.
    published_uris: HashMap<PathBuf, HashSet<String>>,
    /// Cache last analysis per entry file for fast hover/definition/codeAction
    last_entry: Option<PathBuf>,
    last_files: Option<FileMap>,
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
            workspace_root: None,
            overlays: HashMap::new(),
            published_uris: HashMap::new(),
            last_entry: None,
            last_files: None,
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
                            ("name", Json::s("aether-lsp")),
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
                        if let Some(text) = params.and_then(|p| p.get("text")).and_then(|v| v.as_str()) {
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
                        let closed_uri = path_to_uri(&canon);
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
                let u = path_to_uri(abs);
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
                .map(|p| path_to_uri(p))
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
                ("source", Json::s("aether")),
                ("message", Json::s(msg)),
            ]));
        }

        self.published_uris.insert(entry.clone(), current_uris);
        self.last_symbols = SymbolIndex::build(&out.program, &out.files);
        self.last_diagnostics = out.diagnostics;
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

    fn lookup_symbol_at_params(&mut self, params: Option<&JsonVal>) -> Option<crate::symbols::SymbolInfo> {
        let uri = params?
            .get("textDocument")?
            .get("uri")?
            .as_str()?;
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
        self.last_symbols
            .lookup(qualifier.as_deref(), &ident)
            .cloned()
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
        let uri = sym
            .location
            .abs_path
            .as_ref()
            .map(|p| path_to_uri(p))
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
                        ("title", Json::s(format!("Aether: {}", fix.title))),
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
                    ("title", Json::s("Aether: Fix all auto-fixable issues in file")),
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
}

/// Discover the project entry `.ae` file for `file_path`:
/// 1. Walk up looking for `aether.json` with `{ "entry": "..." }`.
/// 2. Reverse-import scan in parent/sibling directories for any `.ae` file importing `file_path`.
/// 3. Fallback to `file_path` itself.
pub fn discover_entry_file(file_path: &Path, workspace_root: Option<&Path>) -> PathBuf {
    let canon = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let mut cur = canon.parent();
    while let Some(dir) = cur {
        let cfg = dir.join("aether.json");
        if cfg.is_file() {
            if let Ok(raw) = fs::read_to_string(&cfg) {
                if let Ok(val) = parse_json(&raw) {
                    if let Some(entry_rel) = val.get("entry").and_then(|v| v.as_str()) {
                        let candidate = dir.join(entry_rel);
                        if candidate.is_file() {
                            return fs::canonicalize(&candidate).unwrap_or(candidate);
                        }
                    }
                }
            }
        }
        if workspace_root.map_or(false, |r| dir == r) {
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
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("ae"))
                    .collect();
                candidates.sort();
                for cand in candidates {
                    let cand_canon = fs::canonicalize(&cand).unwrap_or(cand);
                    if cand_canon == canon {
                        continue;
                    }
                    if let Ok(src) = fs::read_to_string(&cand_canon) {
                        if src.contains("import ") && src.contains(fname) {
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
            Json::obj(vec![("line", Json::n(sl as usize)), ("character", Json::n(sc as usize))]),
        ),
        (
            "end",
            Json::obj(vec![("line", Json::n(el as usize)), ("character", Json::n(ec as usize))]),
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

fn json_compact(j: &Json) -> String {
    let mut out = String::new();
    write_compact(j, &mut out);
    out
}

fn write_compact(j: &Json, out: &mut String) {
    match j {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => out.push_str(&n.to_string()),
        Json::Str(s) => out.push_str(&crate::json::escape_str(s)),
        Json::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_compact(item, out);
            }
            out.push(']');
        }
        Json::Obj(entries) => {
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&crate::json::escape_str(k));
                out.push(':');
                write_compact(v, out);
            }
            out.push('}');
        }
    }
}

fn rpc_response(id: Option<&JsonVal>, result: Json) -> String {
    json_compact(&Json::obj(vec![
        ("jsonrpc", Json::s("2.0")),
        ("id", id_to_json(id)),
        ("result", result),
    ]))
}

fn rpc_notification(method: &str, params: Json) -> String {
    json_compact(&Json::obj(vec![
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s(method)),
        ("params", params),
    ]))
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
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = LspServer::new();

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
