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
        for t in &program.themes {
            idx.top_level.insert(
                t.name.clone(),
                SymbolInfo {
                    name: t.name.clone(),
                    kind: "theme",
                    hover_md: format!(
                        "theme {} · {} / {} · {}",
                        t.name, t.primary, t.background, t.font
                    ),
                    location: loc_for(files, t.span),
                },
            );
        }
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    let fields_preview: Vec<String> = m
                        .fields
                        .iter()
                        .map(|f| {
                            let mut prefix = String::new();
                            if f.unique {
                                prefix.push_str("@unique ");
                            } else if f.indexed {
                                prefix.push_str("@index ");
                            }
                            format!("  {}{}: {}", prefix, f.name, f.ty.display())
                        })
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
                        let mut attrs = Vec::new();
                        if let Some(fk) = &f.foreign_key {
                            attrs.push(format!(
                                "@ref({}, {})",
                                fk.target_model,
                                fk.on_delete.as_str()
                            ));
                        }
                        if f.unique {
                            attrs.push("@unique".to_string());
                        } else if f.indexed {
                            attrs.push("@index".to_string());
                        }
                        let attr = if attrs.is_empty() {
                            String::new()
                        } else {
                            format!("{} ", attrs.join(" "))
                        };
                        let f_hover = format!(
                            "```aether\n{}{}.{}: {}\n```",
                            attr,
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
                Item::Trait(tr) => {
                    let mlist: Vec<String> = tr
                        .methods
                        .iter()
                        .map(|m| {
                            let params: Vec<String> = m
                                .params
                                .iter()
                                .enumerate()
                                .map(|(i, p)| {
                                    if i == 0 && m.has_self {
                                        "self".to_string()
                                    } else {
                                        format!("{}: {}", p.name, p.ty.display())
                                    }
                                })
                                .collect();
                            let ret = m
                                .return_type
                                .as_ref()
                                .map(|r| format!(" -> {}", r.display()))
                                .unwrap_or_default();
                            format!("  fn {}({}){}", m.name, params.join(", "), ret)
                        })
                        .collect();
                    let hover = format!(
                        "```smoke\ntrait {} {{\n{}\n}}\n```",
                        tr.name,
                        mlist.join("\n")
                    );
                    idx.top_level.insert(
                        tr.name.clone(),
                        SymbolInfo {
                            name: tr.name.clone(),
                            kind: "trait",
                            hover_md: hover,
                            location: loc_for(files, tr.name_span),
                        },
                    );
                    for m in &tr.methods {
                        idx.members.insert(
                            (tr.name.clone(), m.name.clone()),
                            SymbolInfo {
                                name: m.name.clone(),
                                kind: "method",
                                hover_md: format!("```smoke\n{}.{}\n```", tr.name, m.name),
                                location: loc_for(files, m.name_span),
                            },
                        );
                    }
                }
                Item::TypeAlias(ta) => {
                    let tparams = if ta.type_params.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "<{}>",
                            ta.type_params
                                .iter()
                                .map(|p| p.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    };
                    idx.top_level.insert(
                        ta.name.clone(),
                        SymbolInfo {
                            name: ta.name.clone(),
                            kind: "type",
                            hover_md: format!(
                                "```smoke\ntype {}{} = {}\n```",
                                ta.name,
                                tparams,
                                ta.target.display()
                            ),
                            location: loc_for(files, ta.name_span),
                        },
                    );
                }
                Item::TraitImpl(_) => {}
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
                        let mut lines = vec![format!(
                            "```aether\n{}.{}\n```\nRPC endpoint: `POST /_aether/rpc/{}/{}`",
                            s.name,
                            format_fn_sig(m).trim_start_matches("fn "),
                            s.name,
                            m.name
                        )];
                        if let Some(hr) = &m.http_route {
                            lines.push(format!("HTTP route: `{} {}`", hr.method, hr.path));
                        }
                        if let Some(sc) = &m.schedule {
                            let sdesc = match &sc.kind {
                                ScheduleKind::EverySeconds(n) => format!("@every {}s", n),
                                ScheduleKind::CronExpr(e) => format!("@cron \"{}\"", e),
                            };
                            lines.push(format!("Schedule: `{}`", sdesc));
                        }
                        if let Some((rpm, _)) = m.rate_limit_rpm {
                            lines.push(format!("Rate limit: `{} req/min` per IP", rpm));
                        }
                        if let Some((ttl, _)) = m.cache_ttl_secs {
                            lines.push(format!(
                                "Cache TTL: `{}s` (auto-invalidates on DB writes)",
                                ttl
                            ));
                        }
                        let hover = lines.join("\n\n");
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
                    let live_models: Vec<String> = v
                        .on_live
                        .iter()
                        .flat_map(|h| h.models.iter().map(|(m, _)| m.clone()))
                        .collect();
                    let live_note = if live_models.is_empty() {
                        String::new()
                    } else {
                        format!("\nLive subscriptions: `{}`", live_models.join(", "))
                    };
                    let hover = format!(
                        "```aether\nview {}({}){}\n```{}",
                        v.name,
                        params.join(", "),
                        uses_clause,
                        live_note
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
                    if let (Some((target, _)), Some(method)) = (&f.impl_target, &f.impl_method) {
                        let params: Vec<String> = f
                            .params
                            .iter()
                            .enumerate()
                            .map(|(i, p)| {
                                if i == 0 && f.has_self {
                                    "self".to_string()
                                } else {
                                    format!("{}: {}", p.name, p.ty.display())
                                }
                            })
                            .collect();
                        let ret = f
                            .return_type
                            .as_ref()
                            .map(|t| format!(" -> {}", t.display()))
                            .unwrap_or_default();
                        let uses = if f.uses.is_empty() {
                            String::new()
                        } else {
                            let us: Vec<&str> = f.uses.iter().map(|u| u.name.as_str()).collect();
                            format!(" uses [{}]", us.join(", "))
                        };
                        let info = SymbolInfo {
                            name: method.clone(),
                            kind: "method",
                            hover_md: format!(
                                "```aether\nimpl {target} {{\n  fn {method}({}){ret}{uses}\n}}\n```",
                                params.join(", ")
                            ),
                            location: loc_for(files, f.name_span),
                        };
                        idx.members
                            .insert((target.clone(), method.clone()), info.clone());
                        idx.field_index
                            .entry(method.clone())
                            .or_default()
                            .push(info);
                    } else {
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
                }
                Item::Const(c) => {
                    let annotation =
                        c.ty.as_ref()
                            .map(|t| format!(": {}", t.display()))
                            .unwrap_or_default();
                    idx.top_level.insert(
                        c.name.clone(),
                        SymbolInfo {
                            name: c.name.clone(),
                            kind: "const",
                            hover_md: format!("```aether\nlet {}{}\n```", c.name, annotation),
                            location: loc_for(files, c.name_span),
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
                Item::Trait(t) => (t.name.as_str(), t.name_span),
                Item::Service(s) => (s.name.as_str(), s.name_span),
                Item::View(v) => (v.name.as_str(), v.name_span),
                Item::Fn(f) => (f.name.as_str(), f.name_span),
                Item::Const(c) => (c.name.as_str(), c.name_span),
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

    /// Return `(label, kind_tag, detail)` completion candidates for `qualifier` (or top-level scope).
    pub fn completions(&self, qualifier: Option<&str>) -> Vec<(String, &'static str, String)> {
        let mut out: Vec<(String, &'static str, String)> = Vec::new();
        if let Some(q) = qualifier {
            if q == "parallel" {
                return crate::tasks::METHODS
                    .iter()
                    .map(|&name| (name.to_string(), "method", crate::tasks::signature(name)))
                    .collect();
            }
            if let Some(functions) = crate::numeric::namespace(q) {
                return functions
                    .iter()
                    .map(|f| (f.name.to_string(), "method", f.signature(q)))
                    .collect();
            }
            let builtins: &[(&str, &str, &str)] = match q {
                "db" => &[
                    ("all", "method", "db.all(\"Model\") -> List<Model>"),
                    ("find", "method", "db.find(\"Model\", id) -> Option<Model>"),
                    ("exists", "method", "db.exists(\"Model\", id) -> Bool"),
                    ("children", "method", "db.children(\"ChildModel\", \"fk_field\", parent_id) -> List<ChildModel>"),
                    ("parent", "method", "db.parent(\"ParentModel\", fk_id) -> Option<ParentModel>"),
                    ("where", "method", "db.where(\"Model\", field: val, order_by:, limit:, offset:) -> List<Model>"),
                    ("first", "method", "db.first(\"Model\", field: val, order_by:) -> Option<Model>"),
                    ("count", "method", "db.count(\"Model\", field: val) -> Int"),
                    ("insert", "method", "db.insert(\"Model\", record) -> Model"),
                    ("upsert", "method", "db.upsert(\"Model\", record) -> Model"),
                    ("update", "method", "db.update(\"Model\", id, record) -> Model"),
                    ("patch", "method", "db.patch(\"Model\", id, field: val, ...) -> Option<Model>"),
                    ("delete", "method", "db.delete(\"Model\", id) -> Bool"),
                    ("delete_where", "method", "db.delete_where(\"Model\", field: val, ...) -> Int"),
                    ("sql", "method", "db.sql(\"Model\", sql: String, params?: List) -> List<Model>"),
                    ("exec", "method", "db.exec(sql: String, params?: List) -> Int"),
                    ("transaction", "method", "db.transaction(() => { ... }) -> Result<T, E>"),
                    ("reset", "method", "db.reset() (test-only)"),
                ],
                "ui" => &[
                    ("toast", "method", "ui.toast(message: String)"),
                    ("copy", "method", "ui.copy(text: String)"),
                    ("navigate", "method", "ui.navigate(path: String)"),
                    ("back", "method", "ui.back()"),
                    ("focus", "method", "ui.focus(control_id: String)"),
                    ("celebrate", "method", "ui.celebrate()"),
                    ("pulse", "method", "ui.pulse(control_id: String)"),
                    ("burst", "method", "ui.burst(control_id: String, label: String)"),
                    ("set_token", "method", "ui.set_token(token: String)"),
                    ("clear_token", "method", "ui.clear_token()"),
                    ("get_token", "method", "ui.get_token() -> String"),
                ],
                "env" => &[
                    ("get", "method", "env.get(key: String) -> Option<String>"),
                    ("require", "method", "env.require(key: String) -> Result<String, String>"),
                    ("set", "method", "env.set(key: String, value: String) (test-only)"),
                ],
                "net" => &[
                    ("get", "method", "net.get(url: String, headers:, timeout_ms:) -> Result<String, String>"),
                    ("post", "method", "net.post(url: String, body: String, headers:, timeout_ms:) -> Result<String, String>"),
                    ("dns", "method", "net.dns(host: String) -> Result<List<String>, String>"),
                    ("mock", "method", "net.mock(pattern: String, status: Int, body: String) (test-only)"),
                ],
                "json" => &[
                    ("encode", "method", "json.encode(value) -> String"),
                    ("decode", "method", "json.decode(\"Model\", text: String) -> Result<Model, String>"),
                ],
                "auth" => &[
                    ("user", "property", "Current authenticated user (or null)"),
                    ("admin", "property", "Bool: true if current user has role 'admin'"),
                    ("issue_token", "method", "auth.issue_token(id: String, role: String) -> String"),
                    ("verify_token", "method", "auth.verify_token(token: String) -> Option<User>"),
                    ("hash_password", "method", "auth.hash_password(password: String) -> String (scrypt)"),
                    ("verify_password", "method", "auth.verify_password(password: String, hash: String) -> Bool"),
                    ("hmac_sha256", "method", "auth.hmac_sha256(secret: String, payload: String) -> String (hex)"),
                    ("timing_safe_eq", "method", "auth.timing_safe_eq(a: String, b: String) -> Bool"),
                    ("act_as", "method", "auth.act_as(id: String, role: String) (test-only)"),
                    ("clear", "method", "auth.clear() (test-only)"),
                ],
                "http" => &[
                    ("header", "method", "http.header(name: String) -> Option<String>"),
                    ("cookie", "method", "http.cookie(name: String) -> Option<String>"),
                    ("method", "method", "http.method() -> String"),
                    ("path", "method", "http.path() -> String"),
                    ("ip", "method", "http.ip() -> String"),
                    ("ctx", "method", "http.ctx(key: String) -> Option<String>"),
                    ("set_ctx", "method", "http.set_ctx(key: String, val: String)"),
                    ("set_response_header", "method", "http.set_response_header(name: String, val: String)"),
                    ("set_cookie", "method", "http.set_cookie(name: String, val: String)"),
                    ("mock_header", "method", "http.mock_header(name: String, val: String) (test-only)"),
                    ("mock_clear", "method", "http.mock_clear() (test-only)"),
                    ("set_header", "method", "http.set_header(name: String, val: String) (test-only alias for mock_header)"),
                    ("clear", "method", "http.clear() (test-only alias for mock_clear)"),
                ],
                "rand" => &[
                    ("int", "method", "rand.int(min: Int, max: Int) -> Int"),
                    ("float", "method", "rand.float() -> Float"),
                    ("bool", "method", "rand.bool() -> Bool"),
                    ("uuid", "method", "rand.uuid() -> String"),
                    ("pick", "method", "rand.pick(list: List<T>) -> Option<T>"),
                ],
                "fs" => &[
                    ("read_text", "method", "fs.read_text(path: String) -> Result<String, String>"),
                    ("write_text", "method", "fs.write_text(path: String, content: String) -> Result<Bool, String>"),
                    ("exists", "method", "fs.exists(path: String) -> Bool"),
                    ("delete", "method", "fs.delete(path: String) -> Result<Bool, String>"),
                ],
                "clipboard" => &[
                    ("read_text", "method", "clipboard.read_text() -> Result<String, String> (uses [clipboard.read])"),
                    ("next_text", "method", "clipboard.next_text() -> Result<String, String> (uses [clipboard.read])"),
                    ("write_text", "method", "clipboard.write_text(text: String) -> Result<Bool, String> (uses [clipboard.write])"),
                ],
                "storage" => &[
                    ("get", "method", "storage.get(key: String) -> String"),
                    ("set", "method", "storage.set(key: String, value: String)"),
                    ("remove", "method", "storage.remove(key: String)"),
                ],
                "time" => &[
                    ("wait", "method", "time.wait(ms: Int)"),
                    ("now", "method", "time.now() -> Int"),
                    ("iso", "method", "time.iso() -> String"),
                ],
                "log" => &[
                    ("info", "method", "log.info(msg: String)"),
                    ("warn", "method", "log.warn(msg: String)"),
                    ("error", "method", "log.error(msg: String)"),
                ],
                "realtime" => &[
                    ("publish", "method", "realtime.publish(channel: String, payload: String) -> Bool"),
                    ("presence", "method", "realtime.presence(channel: String) -> Int"),
                ],
                "ai" => &[
                    ("complete", "method", "ai.complete(prompt: String, system?: String, model?: String, temperature?: Float, max_tokens?: Int) -> Result<String, String>"),
                    ("stream", "method", "ai.stream(prompt: String, channel?: String, on_token?: (tok: String) => Void, system?: String, model?: String) -> Result<String, String>"),
                    ("extract", "method", "ai.extract(\"Model\", prompt: String, system?: String, model?: String, temperature?: Float) -> Result<Model, String>"),
                    ("embed", "method", "ai.embed(text: String, model?: String) -> Result<List<Float>, String>"),
                    ("cosine", "method", "ai.cosine(a: List<Float>, b: List<Float>) -> Float"),
                    ("mock", "method", "ai.mock(pattern: String, response: String) (test-only)"),
                ],
                "queue" => &[
                    ("enqueue", "method", "queue.enqueue(topic: String, payload: String) -> String"),
                    ("pending", "method", "queue.pending(topic: String) -> Int"),
                    ("dead_letters", "method", "queue.dead_letters(topic: String) -> Int"),
                    ("retry", "method", "queue.retry(job_id: String) -> Bool"),
                    ("drain", "method", "queue.drain() -> Int"),
                ],
                "email" => &[
                    ("send", "method", "email.send(to: String, subject: String, body: String, html?: String, from?: String) -> Result<String, String>"),
                    ("sent", "method", "email.sent() -> Int (test-only)"),
                    ("last_to", "method", "email.last_to() -> Option<String> (test-only)"),
                    ("last_subject", "method", "email.last_subject() -> Option<String> (test-only)"),
                ],
                "crypto" => &[
                    ("sha256", "method", "crypto.sha256(text: String) -> String"),
                    ("base64_encode", "method", "crypto.base64_encode(text: String) -> String"),
                    ("base64_decode", "method", "crypto.base64_decode(b64: String) -> Result<String, String>"),
                    ("uuid", "method", "crypto.uuid() -> String"),
                    ("encrypt", "method", "crypto.encrypt(plaintext: String) -> Result<String, String> (uses [secrets])"),
                    ("decrypt", "method", "crypto.decrypt(ciphertext: String) -> Result<String, String> (uses [secrets])"),
                ],
                "device" => &[
                    ("haptics", "module", "device.haptics.impact(style?: \"light\"|\"medium\"|\"heavy\")"),
                    ("camera", "module", "device.camera.capture() -> Result<String, String>"),
                    ("gps", "module", "device.gps.current() -> Result<String, String>"),
                    ("biometrics", "module", "device.biometrics.authenticate(reason?: String) -> Result<Bool, String>"),
                    ("push", "module", "device.push.request_permission() -> Result<String, String>"),
                ],
                "haptics" => &[("impact", "method", "device.haptics.impact(style?: String) -> Void")],
                "camera" => &[("capture", "method", "device.camera.capture() -> Result<String, String>")],
                "gps" => &[("current", "method", "device.gps.current() -> Result<String, String>")],
                "biometrics" => &[("authenticate", "method", "device.biometrics.authenticate(reason?: String) -> Result<Bool, String>")],
                "push" => &[("request_permission", "method", "device.push.request_permission() -> Result<String, String>")],
                _ => &[],
            };
            if !builtins.is_empty() {
                for &(lbl, kind, det) in builtins {
                    out.push((lbl.to_string(), kind, det.to_string()));
                }
                return out;
            }
            for ((owner, member), info) in &self.members {
                if owner == q {
                    let detail = info
                        .hover_md
                        .lines()
                        .find(|l| !l.starts_with("```") && !l.trim().is_empty())
                        .unwrap_or(info.kind)
                        .to_string();
                    out.push((member.clone(), info.kind, detail));
                }
            }
            if self.top_level.get(q).map(|s| s.kind) == Some("enum") {
                out.push((
                    "values".to_string(),
                    "method",
                    format!("{}.values() -> List<{}>", q, q),
                ));
                out.push((
                    "parse".to_string(),
                    "method",
                    format!("{}.parse(text: String) -> Option<{}>", q, q),
                ));
            }
            out.sort_by(|a, b| a.0.cmp(&b.0));
            return out;
        }

        for info in self.top_level.values() {
            let detail = info
                .hover_md
                .lines()
                .find(|l| !l.starts_with("```") && !l.trim().is_empty())
                .unwrap_or(info.kind)
                .to_string();
            out.push((info.name.clone(), info.kind, detail));
        }
        for kw in [
            "import", "model", "api", "app", "resource", "page", "theme", "crud", "enum",
            "service", "view", "route", "fn", "extern", "state", "derived", "on_mount", "on_live",
            "render", "match", "if", "else", "for", "while", "break", "continue", "let", "mut",
            "return", "uses", "requires", "ensures", "where", "test", "assert",
        ] {
            out.push((kw.to_string(), "keyword", "Aether keyword".to_string()));
        }
        for ns in [
            "db",
            "ui",
            "env",
            "net",
            "json",
            "auth",
            "fs",
            "storage",
            "time",
            "log",
            "rand",
            "http",
            "device",
            "realtime",
            "ai",
            "queue",
            "email",
            "crypto",
            "parallel",
            "clipboard",
        ] {
            out.push((
                ns.to_string(),
                "module",
                format!("Capability namespace '{}'", ns),
            ));
        }
        out.push((
            "spawn".into(),
            "keyword",
            "spawn { ok(value) } — start a block-scoped routine".into(),
        ));
        out.push((
            "channel".into(),
            "function",
            "let messages = channel<String>(capacity)".into(),
        ));
        for ns in crate::numeric::NAMESPACES {
            out.push((ns.to_string(), "module", format!("Pure functions in {ns}")));
        }
        for (ui_el, props) in crate::checker::UI_COMPONENTS {
            out.push((
                ui_el.to_string(),
                "view",
                format!("{}({})", ui_el, props.join(", ")),
            ));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.dedup_by(|a, b| a.0 == b.0);
        out
    }
}

/// Detect completion trigger context right before `byte_offset`:
/// - `CompletionContext::Attr` when right after `@` (or `@idx`)
/// - `CompletionContext::Member(qualifier, prefix)` when right after `Qualifier.` (or `Qualifier.pre`)
/// - `CompletionContext::General(prefix)` otherwise
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompletionContext {
    Attr(String),
    Member(String, String),
    General(String),
}

pub fn completion_context_at(source: &str, byte_offset: usize) -> CompletionContext {
    let bytes = source.as_bytes();
    let end = byte_offset.min(bytes.len());
    let mut start = end;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let prefix = source[start..end].to_string();
    if start > 0 && bytes[start - 1] == b'@' {
        return CompletionContext::Attr(prefix);
    }
    if start > 0 && bytes[start - 1] == b'.' {
        let mut q_end = start - 1;
        while q_end > 0 && bytes[q_end - 1].is_ascii_whitespace() {
            q_end -= 1;
        }
        let mut q_start = q_end;
        while q_start > 0 && is_ident_byte(bytes[q_start - 1]) {
            q_start -= 1;
        }
        if q_start < q_end {
            return CompletionContext::Member(source[q_start..q_end].to_string(), prefix);
        }
    }
    CompletionContext::General(prefix)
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
