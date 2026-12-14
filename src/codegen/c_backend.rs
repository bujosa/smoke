//! Ultralight Full-Stack C11 + LLVM (`clang -O3`) Native Backend (`--target c`).
//!
//! Features:
//! - Linear per-request bump arena allocator (`AeArena`): 1-cycle reset, zero GC pauses.
//! - Multi-core non-blocking `kqueue` (macOS/BSD) & `epoll` + per-worker `SO_REUSEPORT` (Linux) reactor.
//! - True non-blocking async write queue (`EVFILT_WRITE` / `EPOLLOUT`) — zero blocking `poll()`.
//! - Idle / slowloris connection reaper (`ORKALIO_IDLE_TIMEOUT_MS`) & dynamic growable request buffers
//!   up to 4 MB (`413 Payload Too Large` guard), strict `Connection: close` & `OPTIONS` CORS support.
//! - Full depth-tracking JSON body parser supporting nested `model`s, `List<T>`, UTF-8 `\uXXXX`,
//!   and typed RPC `POST /_aether/rpc/<Service>/<method>` (`{"args":[...]}`).
//! - Zero-header `dlopen` SQLite WAL engine with lock-free thread-local `mmap` readers and
//!   compile-time parameterized `db.where` / `db.first` queries.
//! - Full-stack single-binary mode: embeds minified Web SPA (`index.html`, `app.js`, `styles.css`)
//!   with strong `ETag` (`304 Not Modified`) and compile-time OpenAPI 3.1 (`/_aether/openapi.json`).
//! - FIPS-180-4 SHA-256 + RFC 2104 HMAC-SHA256 `@auth`, per-IP `@rate_limit`, DB-invalidated `@cache`,
//!   and atomic `/_aether/metrics`.

use super::console;
use crate::ast::{
    BinaryOp, Block, CallArg, ConstDecl, Expr, ExprKind, FnDecl, HttpHookKind, Item, ModelDecl,
    Pattern, Program, ServiceDecl, Stmt, TemplatePart, TypeExpr, UnaryOp,
};
use crate::checker::route_param_names;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const C_LIMIT: &str = "C backend supports pure console programs, REST/RPC/SQLite services, and full-stack Web+API apps with Int, Float, Bool, String, List, Option, Result, model, match, db.*, @auth, @rate_limit, @cache. Use --target server or --target all for JS-only runtime features.";

#[derive(Clone, Debug, PartialEq, Eq)]
enum CTy {
    Int,
    Float,
    Bool,
    Str,
    Void,
    ListInt,
    ListFloat,
    ListStr,
    ListModel(String),
    Model(String),
    Option(Box<CTy>),
    Result(Box<CTy>),
}

impl CTy {
    fn tag_suffix(&self) -> Result<String, &'static str> {
        match self {
            CTy::Int => Ok("I64".into()),
            CTy::Float => Ok("F64".into()),
            CTy::Bool => Ok("Bool".into()),
            CTy::Str => Ok("Str".into()),
            CTy::ListInt => Ok("ListI64".into()),
            CTy::ListFloat => Ok("ListF64".into()),
            CTy::ListStr => Ok("ListStr".into()),
            CTy::ListModel(m) => Ok(format!("ListM_{m}")),
            CTy::Model(m) => Ok(format!("M_{m}")),
            _ => Err(C_LIMIT),
        }
    }

    fn c_type(&self) -> String {
        match self {
            CTy::Int => "int64_t".into(),
            CTy::Float => "double".into(),
            CTy::Bool => "bool".into(),
            CTy::Str => "const char*".into(),
            CTy::Void => "void".into(),
            CTy::ListInt => "AeListI64".into(),
            CTy::ListFloat => "AeListF64".into(),
            CTy::ListStr => "AeListStr".into(),
            CTy::ListModel(m) => format!("AeListM_{m}"),
            CTy::Model(n) => format!("M_{n}"),
            CTy::Option(inner) => format!("AeOpt_{}", inner.tag_suffix().unwrap_or_default()),
            CTy::Result(inner) => format!("AeRes_{}", inner.tag_suffix().unwrap_or_default()),
        }
    }
}

fn map_c_ty(t: &TypeExpr, models: &HashMap<&str, &ModelDecl>) -> Result<CTy, &'static str> {
    match t.name.as_str() {
        "Int" => Ok(CTy::Int),
        "Float" => Ok(CTy::Float),
        "Bool" => Ok(CTy::Bool),
        "String" | "Id" => Ok(CTy::Str),
        "Void" => Ok(CTy::Void),
        "List" => match t.args.first().map(|e| e.name.as_str()) {
            Some("Int") => Ok(CTy::ListInt),
            Some("Float") => Ok(CTy::ListFloat),
            Some("String" | "Id") => Ok(CTy::ListStr),
            Some(name) if models.contains_key(name) => Ok(CTy::ListModel(name.to_string())),
            _ => Err(C_LIMIT),
        },
        "Option" => {
            let inner = map_c_ty(t.args.first().ok_or(C_LIMIT)?, models)?;
            let _ = inner.tag_suffix()?;
            Ok(CTy::Option(Box::new(inner)))
        }
        "Result" => {
            let ok_ty = map_c_ty(t.args.first().ok_or(C_LIMIT)?, models)?;
            let _ = ok_ty.tag_suffix()?;
            Ok(CTy::Result(Box::new(ok_ty)))
        }
        name if models.contains_key(name) => Ok(CTy::Model(name.to_string())),
        _ => Err(C_LIMIT),
    }
}

fn c_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn c_byte_array(name: &str, bytes: &[u8]) -> String {
    let mut out = format!("static const unsigned char {name}[] = {{\n");
    for chunk in bytes.chunks(24) {
        out.push_str("  ");
        for (i, b) in chunk.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("{b}"));
        }
        out.push_str(",\n");
    }
    if bytes.is_empty() {
        out.push_str("  0\n");
    }
    out.push_str("};\n");
    out
}

fn fnv1a_etag(bytes: &[u8]) -> String {
    let mut h: u64 = 14695981039346656037;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    format!("\"{h:016x}\"")
}

/// Collects all top-level function names transitively called from `services` (or `main`),
/// allowing full-stack apps with client-only UI helpers (e.g. `.filter`/`.sorted`) to
/// compile their server + embedded Web SPA cleanly to a single C11 native binary.
fn collect_called_idents_expr(e: &Expr, out: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::Call { callee, args } => {
            if let ExprKind::Ident(n) = &callee.kind {
                out.insert(n.clone());
            } else {
                collect_called_idents_expr(callee, out);
            }
            for a in args {
                collect_called_idents_expr(&a.value, out);
            }
        }
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => collect_called_idents_expr(expr, out),
        ExprKind::Binary { left, right, .. } => {
            collect_called_idents_expr(left, out);
            collect_called_idents_expr(right, out);
        }
        ExprKind::Field { object, .. } => collect_called_idents_expr(object, out),
        ExprKind::Index { object, index } => {
            collect_called_idents_expr(object, out);
            collect_called_idents_expr(index, out);
        }
        ExprKind::List(xs) => {
            for x in xs {
                collect_called_idents_expr(x, out);
            }
        }
        ExprKind::Map(ps) => {
            for (k, v) in ps {
                collect_called_idents_expr(k, out);
                collect_called_idents_expr(v, out);
            }
        }
        ExprKind::Template(parts) => {
            for p in parts {
                if let TemplatePart::Expr(ex) = p {
                    collect_called_idents_expr(ex, out);
                }
            }
        }
        ExprKind::Lambda { body, .. } => collect_called_idents_expr(body, out),
        ExprKind::Block(b) | ExprKind::Optimistic(b) => collect_called_idents_block(b, out),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            collect_called_idents_expr(cond, out);
            collect_called_idents_block(then_block, out);
            if let Some(eb) = else_block {
                collect_called_idents_block(eb, out);
            }
        }
        ExprKind::Match { subject, arms } => {
            collect_called_idents_expr(subject, out);
            for arm in arms {
                collect_called_idents_expr(&arm.body, out);
            }
        }
        _ => {}
    }
}

fn collect_called_idents_block(b: &Block, out: &mut HashSet<String>) {
    for s in &b.stmts {
        match s {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } | Stmt::Expr(value) => {
                collect_called_idents_expr(value, out);
            }
            Stmt::Return { value: Some(v), .. } => collect_called_idents_expr(v, out),
            Stmt::While { cond, body, .. } => {
                collect_called_idents_expr(cond, out);
                collect_called_idents_block(body, out);
            }
            Stmt::For { iter, body, .. } => {
                collect_called_idents_expr(iter, out);
                collect_called_idents_block(body, out);
            }
            _ => {}
        }
    }
}

pub fn can_compile(program: &Program) -> bool {
    emit_c(program).is_ok()
}

pub fn emit_c(program: &Program) -> Result<String, &'static str> {
    let mut models: HashMap<&str, &ModelDecl> = HashMap::new();
    let mut model_order: Vec<&ModelDecl> = Vec::new();
    let mut services: Vec<&ServiceDecl> = Vec::new();
    let mut all_fns: HashMap<&str, &FnDecl> = HashMap::new();
    let mut has_http = false;
    let mut has_views = false;
    let mut uses_db = false;

    for item in &program.items {
        match item {
            Item::Model(m) => {
                models.insert(m.name.as_str(), m);
                model_order.push(m);
            }
            Item::View(v) => {
                // Real-time channels/live streams still require the JS runtime for now.
                if !v.on_channel.is_empty() || !v.on_live.is_empty() {
                    return Err(C_LIMIT);
                }
                has_views = true;
            }
            Item::Route(_) => {
                has_views = true;
            }
            Item::Service(s) => {
                if s.methods.iter().any(|m| {
                    !m.uses.iter().all(|u| {
                        matches!(
                            u.name.as_str(),
                            "db.read"
                                | "db.write"
                                | "db"
                                | "auth.user"
                                | "auth.admin"
                                | "auth"
                                | "secrets"
                                | "net"
                                | "log"
                        )
                    }) || !m.requires.is_empty()
                        || !m.ensures.is_empty()
                        || !m.type_params.is_empty()
                        || m.schedule.is_some()
                        || m.worker_topic.is_some()
                }) {
                    return Err(C_LIMIT);
                }
                if s.methods.iter().any(|m| {
                    m.uses
                        .iter()
                        .any(|u| u.name == "db" || u.name.starts_with("db."))
                }) {
                    uses_db = true;
                }
                if !s.methods.is_empty() {
                    has_http = true;
                }
                services.push(s);
            }
            Item::Fn(f) => {
                all_fns.insert(f.name.as_str(), f);
            }
            Item::Test(_) | Item::Import(_) | Item::Const(_) => {}
            _ => return Err(C_LIMIT),
        }
    }

    if has_views && !cfg!(unix) {
        return Err(C_LIMIT);
    }
    if has_views {
        has_http = true;
    }
    if uses_db && !cfg!(unix) {
        return Err(C_LIMIT);
    }

    let is_console_mode = console::entry(program).is_some() && !has_http;
    if !is_console_mode && !has_http {
        return Err(C_LIMIT);
    }

    // Determine which top-level functions are reachable from the server/console entrypoints.
    // When `has_views` is true, skip client-only view helper functions!
    let reachable_fns: HashSet<String> = if has_views {
        let mut seeds = HashSet::new();
        for (name, f) in &all_fns {
            if f.http_hook.is_some() {
                seeds.insert((*name).to_string());
            }
        }
        for s in &services {
            for (mw, _) in &s.middlewares {
                seeds.insert(mw.clone());
            }
            for m in &s.methods {
                for (mw, _) in &m.middlewares {
                    seeds.insert(mw.clone());
                }
                collect_called_idents_block(&m.body, &mut seeds);
            }
        }
        let mut visited = HashSet::new();
        let mut stack: Vec<String> = seeds.into_iter().collect();
        while let Some(name) = stack.pop() {
            if !visited.insert(name.clone()) {
                continue;
            }
            if let Some(f) = all_fns.get(name.as_str()) {
                let mut next = HashSet::new();
                collect_called_idents_block(&f.body, &mut next);
                for n in next {
                    if !visited.contains(&n) {
                        stack.push(n);
                    }
                }
            }
        }
        visited
    } else {
        all_fns.keys().map(|k| (*k).to_string()).collect()
    };

    // Validate reachable top-level functions
    let mut functions: HashMap<String, (String, CTy)> = HashMap::new();
    let mut fn_list: Vec<(String, &FnDecl, CTy)> = Vec::new();
    let mut fn_counter = 0usize;

    for item in &program.items {
        if let Item::Fn(f) = item {
            if !reachable_fns.contains(&f.name) {
                continue;
            }
            if f.extern_from.is_some()
                || !f.uses.iter().all(|u| {
                    matches!(
                        u.name.as_str(),
                        "db.read"
                            | "db.write"
                            | "db"
                            | "auth.user"
                            | "auth.admin"
                            | "auth"
                            | "secrets"
                            | "net"
                            | "log"
                    )
                })
                || !f.requires.is_empty()
                || !f.ensures.is_empty()
                || !f.type_params.is_empty()
            {
                return Err(C_LIMIT);
            }
            if f.uses
                .iter()
                .any(|u| u.name == "db" || u.name.starts_with("db."))
            {
                uses_db = true;
            }
            let ret = match &f.return_type {
                Some(t) => map_c_ty(t, &models)?,
                None => CTy::Void,
            };
            let cname = format!("ae_f{fn_counter}");
            fn_counter += 1;
            functions.insert(f.name.clone(), (cname.clone(), ret.clone()));
            fn_list.push((cname, f, ret));
        }
    }

    let mut svc_methods: Vec<(&ServiceDecl, &FnDecl, String, CTy)> = Vec::new();
    for s in &services {
        for m in &s.methods {
            let ret = match &m.return_type {
                Some(t) => map_c_ty(t, &models)?,
                None => CTy::Void,
            };
            let cname = format!("ae_s{fn_counter}");
            fn_counter += 1;
            functions.insert(
                format!("{}.{}", s.name, m.name),
                (cname.clone(), ret.clone()),
            );
            svc_methods.push((s, m, cname, ret));
        }
    }

    let consts: Vec<&ConstDecl> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) => Some(c),
            _ => None,
        })
        .collect();

    let mut out = String::new();
    out.push_str(C_PRELUDE);

    // Emit model structs, typed containers (List/Option/Result), & compiled arena JSON writers
    for m in &model_order {
        out.push_str("typedef struct {\n");
        for f in &m.fields {
            let ft = map_c_ty(&f.ty, &models)?;
            out.push_str(&format!("  {} f_{};\n", ft.c_type(), f.name));
        }
        let mn = &m.name;
        out.push_str(&format!("}} M_{mn};\n"));
        out.push_str(&format!(
            "typedef struct {{ M_{mn} *data; size_t len; size_t cap; }} AeListM_{mn};\n"
        ));
        out.push_str(&format!(
            "typedef struct {{ bool some; M_{mn} val; }} AeOpt_M_{mn};\n"
        ));
        out.push_str(&format!(
            "typedef struct {{ bool ok; M_{mn} val; const char *err; }} AeRes_M_{mn};\n"
        ));
        out.push_str(&format!(
            "typedef struct {{ bool some; AeListM_{mn} val; }} AeOpt_ListM_{mn};\n"
        ));
        out.push_str(&format!(
            "typedef struct {{ bool ok; AeListM_{mn} val; const char *err; }} AeRes_ListM_{mn};\n"
        ));
        out.push_str(&format!(
            "static inline AeRes_M_{mn} ae_opt_to_res_M_{mn}(AeOpt_M_{mn} o, const char *err) {{ return o.some ? (AeRes_M_{mn}){{ true, o.val, NULL }} : (AeRes_M_{mn}){{ false, o.val, err }}; }}\n"
        ));
        out.push_str(&format!(
            "static inline M_{mn} ae_opt_unwrap_M_{mn}(AeOpt_M_{mn} o, M_{mn} def) {{ return o.some ? o.val : def; }}\n"
        ));

        out.push_str(&format!(
            "static void ae_json_M_{mn}(AeStrBuf *b, M_{mn} v) {{\n  ae_sb_putc(b, '{{');\n"
        ));
        let visible_fields: Vec<_> = m.fields.iter().filter(|f| !f.secret).collect();
        for (i, f) in visible_fields.iter().enumerate() {
            if i > 0 {
                out.push_str("  ae_sb_putc(b, ',');\n");
            }
            let key = format!("\"{}\":", f.name);
            out.push_str(&format!(
                "  ae_sb_puts(b, {}, {});\n",
                c_escape(&key),
                key.len()
            ));
            let ft = map_c_ty(&f.ty, &models)?;
            out.push_str(&emit_c_json_write("b", &format!("v.f_{}", f.name), &ft));
        }
        out.push_str("  ae_sb_putc(b, '}');\n}\n");
        out.push_str(&format!(
            "static void ae_json_list_M_{mn}(AeStrBuf *b, AeListM_{mn} xs) {{\n  ae_sb_putc(b, '[');\n  for (size_t i = 0; i < xs.len; ++i) {{ if (i) ae_sb_putc(b, ','); ae_json_M_{mn}(b, xs.data[i]); }}\n  ae_sb_putc(b, ']');\n}}\n"
        ));
    }

    // Emit JSON object/list parsers (supporting nested models and List<T> in POST/RPC bodies!)
    out.push_str(C_JSON_PARSERS);
    for m in &model_order {
        out.push_str(&emit_c_model_json_parser(m, &models)?);
    }

    // Emit zero-header dlopen SQLite WAL engine + per-model prepared CRUD functions if uses [db.*]
    if uses_db {
        out.push_str(C_SQLITE_RUNTIME);
        out.push_str(&emit_c_sqlite_models(&model_order, &models)?);
    }

    // Forward declarations so functions can call each other in any order
    for (cname, f, _) in &fn_list {
        out.push_str(&emit_c_sig(f, cname, &models)?);
        out.push_str(";\n");
    }
    for (_, m, cname, _) in &svc_methods {
        out.push_str(&emit_c_sig(m, cname, &models)?);
        out.push_str(";\n");
    }

    // Emit function bodies (and collect any synthesized db.where / list.map helpers)
    let mut helpers = String::new();
    let mut helper_id = 0usize;
    let mut fn_bodies = String::new();
    for (cname, f, ret) in &fn_list {
        let mut sc = CScope {
            functions: &functions,
            models: &models,
            locals: HashMap::new(),
            next_id: 0,
            expected_ret: Some(ret.clone()),
            helpers: &mut helpers,
            helper_id: &mut helper_id,
        };
        fn_bodies.push_str(&sc.emit_fn(f, cname, &consts)?);
    }
    for (_, m, cname, ret) in &svc_methods {
        let mut sc = CScope {
            functions: &functions,
            models: &models,
            locals: HashMap::new(),
            next_id: 0,
            expected_ret: Some(ret.clone()),
            helpers: &mut helpers,
            helper_id: &mut helper_id,
        };
        fn_bodies.push_str(&sc.emit_fn(m, cname, &consts)?);
    }
    out.push_str(&helpers);
    out.push_str(&fn_bodies);

    if is_console_mode {
        let main = console::entry(program).ok_or(C_LIMIT)?;
        if !main.params.is_empty() || main.return_type.is_some() {
            return Err(C_LIMIT);
        }
        let db_boot = if uses_db {
            "  if (!ae_db_open()) { fprintf(stderr, \"SQLite init failed\\n\"); return 1; }\n  ae_db_init_all();\n"
        } else {
            ""
        };
        out.push_str(&format!(
            "\nint main(void) {{\n{db_boot}  AeArena arena; ae_arena_init(&arena, 65536);\n  {}(&arena);\n  ae_arena_free(&arena);\n  return 0;\n}}\n",
            functions["main"].0
        ));
    } else {
        let mut before_hooks: Vec<(&FnDecl, String, CTy)> = Vec::new();
        let mut after_hooks: Vec<(&FnDecl, String, CTy)> = Vec::new();
        let mut on_error_hook: Option<(&FnDecl, String, CTy)> = None;
        for (cname, f, ret) in &fn_list {
            if let Some(hook) = &f.http_hook {
                match &hook.kind {
                    HttpHookKind::Before(_) => before_hooks.push((f, cname.clone(), ret.clone())),
                    HttpHookKind::After(_) => after_hooks.push((f, cname.clone(), ret.clone())),
                    HttpHookKind::OnError => {
                        on_error_hook = Some((f, cname.clone(), ret.clone()));
                    }
                    HttpHookKind::Middleware => {}
                }
            }
        }
        let has_hooks = !before_hooks.is_empty()
            || !after_hooks.is_empty()
            || on_error_hook.is_some()
            || services.iter().any(|s| {
                !s.middlewares.is_empty() || s.methods.iter().any(|m| !m.middlewares.is_empty())
            });
        let uses_http_ctx = has_hooks || super::js_expr::program_uses_ident(program, "http");
        out.push_str(&emit_c_http_server(
            program,
            &svc_methods,
            &functions,
            &before_hooks,
            &after_hooks,
            on_error_hook.as_ref(),
            &models,
            uses_db,
            has_views,
            has_hooks,
            uses_http_ctx,
        )?);
    }

    Ok(out)
}

fn emit_c_sig(
    f: &FnDecl,
    cname: &str,
    models: &HashMap<&str, &ModelDecl>,
) -> Result<String, &'static str> {
    let ret = match &f.return_type {
        Some(t) => map_c_ty(t, models)?.c_type(),
        None => "void".into(),
    };
    let mut params = vec!["AeArena *__a".to_string()];
    for (i, p) in f.params.iter().enumerate() {
        let pt = map_c_ty(&p.ty, models)?;
        params.push(format!("{} p{i}", pt.c_type()));
    }
    Ok(format!("static {ret} {cname}({})", params.join(", ")))
}

fn emit_c_json_write(buf: &str, val: &str, ty: &CTy) -> String {
    match ty {
        CTy::Int => format!("  ae_sb_i64({buf}, {val});\n"),
        CTy::Float => format!("  ae_sb_f64({buf}, {val});\n"),
        CTy::Bool => format!("  ae_sb_bool({buf}, {val});\n"),
        CTy::Str => format!("  ae_sb_json_str({buf}, {val});\n"),
        CTy::ListInt => format!("  ae_sb_list_i64({buf}, {val});\n"),
        CTy::ListFloat => format!("  ae_sb_list_f64({buf}, {val});\n"),
        CTy::ListStr => format!("  ae_sb_list_str({buf}, {val});\n"),
        CTy::ListModel(m) => format!("  ae_json_list_M_{m}({buf}, {val});\n"),
        CTy::Model(m) => format!("  ae_json_M_{m}({buf}, {val});\n"),
        CTy::Option(inner) => format!(
            "  if (({val}).some) {{\n{}  }} else {{ ae_sb_puts({buf}, \"null\", 4); }}\n",
            emit_c_json_write(buf, &format!("({val}).val"), inner)
        ),
        CTy::Result(inner) => format!(
            "  if (({val}).ok) {{\n{}  }} else {{ ae_sb_puts({buf}, \"{{\\\"error\\\":\", 9); ae_sb_json_str({buf}, ({val}).err ? ({val}).err : \"Error\"); ae_sb_putc({buf}, '}}'); }}\n",
            emit_c_json_write(buf, &format!("({val}).val"), inner)
        ),
        CTy::Void => format!("  ae_sb_puts({buf}, \"null\", 4);\n"),
    }
}

fn emit_c_rpc_json_write(buf: &str, val: &str, ty: &CTy) -> String {
    match ty {
        CTy::Result(inner) => format!(
            "    ae_sb_puts({buf}, \"{{\\\"result\\\":\", 10);\n    if (({val}).ok) {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"Ok\\\",\\\"value\\\":\", 21);\n{}      ae_sb_puts({buf}, \"}}}}\", 2);\n    }} else {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"Err\\\",\\\"error\\\":\", 22);\n      ae_sb_json_str({buf}, ({val}).err ? ({val}).err : \"Request failed\");\n      ae_sb_puts({buf}, \"}}}}\", 2);\n    }}\n",
            emit_c_json_write(buf, &format!("({val}).val"), inner)
        ),
        CTy::Option(inner) => format!(
            "    ae_sb_puts({buf}, \"{{\\\"result\\\":\", 10);\n    if (({val}).some) {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"Some\\\",\\\"value\\\":\", 23);\n{}      ae_sb_puts({buf}, \"}}}}\", 2);\n    }} else {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"None\\\"}}}}\", 17);\n    }}\n",
            emit_c_json_write(buf, &format!("({val}).val"), inner)
        ),
        _ => format!(
            "    ae_sb_puts({buf}, \"{{\\\"result\\\":\", 10);\n{}    ae_sb_putc({buf}, '}}');\n",
            emit_c_json_write(buf, val, ty)
        ),
    }
}

fn emit_c_model_json_parser(
    m: &ModelDecl,
    models: &HashMap<&str, &ModelDecl>,
) -> Result<String, &'static str> {
    let mn = &m.name;
    let mut out = format!(
        "static bool ae_parse_M_{mn}(AeArena *a, const char *json, M_{mn} *out) {{\n  if (!json) return false;\n  memset(out, 0, sizeof(*out));\n"
    );
    for f in &m.fields {
        let ft = map_c_ty(&f.ty, models)?;
        let fname = &f.name;
        let key = c_escape(fname);
        out.push_str(&format!(
            "  {{ const char *raw = ae_json_field(a, json, {key});\n"
        ));
        match ft {
            CTy::Str => {
                out.push_str(&format!("    out->f_{fname} = raw ? raw : \"\";\n  }}\n"));
            }
            CTy::Int => {
                out.push_str(&format!(
                    "    if (raw) out->f_{fname} = strtoll(raw, NULL, 10);\n  }}\n"
                ));
            }
            CTy::Float => {
                out.push_str(&format!(
                    "    if (raw) out->f_{fname} = strtod(raw, NULL);\n  }}\n"
                ));
            }
            CTy::Bool => {
                out.push_str(&format!(
                    "    if (raw) out->f_{fname} = (strcmp(raw, \"true\") == 0 || strcmp(raw, \"1\") == 0);\n  }}\n"
                ));
            }
            CTy::ListInt => {
                out.push_str(&format!(
                    "    if (raw) ae_parse_list_i64(a, raw, &out->f_{fname});\n  }}\n"
                ));
            }
            CTy::ListFloat => {
                out.push_str(&format!(
                    "    if (raw) ae_parse_list_f64(a, raw, &out->f_{fname});\n  }}\n"
                ));
            }
            CTy::ListStr => {
                out.push_str(&format!(
                    "    if (raw) ae_parse_list_str(a, raw, &out->f_{fname});\n  }}\n"
                ));
            }
            CTy::Model(sub) => {
                out.push_str(&format!(
                    "    if (raw) ae_parse_M_{sub}(a, raw, &out->f_{fname});\n  }}\n"
                ));
            }
            CTy::ListModel(sub) => {
                out.push_str(&format!(
                    "    if (raw) ae_parse_list_M_{sub}(a, raw, &out->f_{fname});\n  }}\n"
                ));
            }
            _ => {
                out.push_str("    (void)raw;\n  }\n");
            }
        }
    }
    out.push_str("  return true;\n}\n");
    out.push_str(&format!(
        "static bool ae_parse_list_M_{mn}(AeArena *a, const char *json, AeListM_{mn} *out) {{\n  out->data = NULL; out->len = 0; out->cap = 0;\n  if (!json) return false;\n  size_t cap = 8, len = 0;\n  M_{mn} *tmp = (M_{mn}*)malloc(cap * sizeof(M_{mn}));\n  for (size_t idx = 0; ; ++idx) {{\n    bool found = false;\n    const char *el = ae_json_array_elem(a, json, idx, &found);\n    if (!found) break;\n    M_{mn} item; memset(&item, 0, sizeof(item));\n    ae_parse_M_{mn}(a, el, &item);\n    if (len == cap) {{ cap *= 2; tmp = (M_{mn}*)realloc(tmp, cap * sizeof(M_{mn})); }}\n    tmp[len++] = item;\n  }}\n  M_{mn} *arr = len ? (M_{mn}*)ae_arena_alloc(a, len * sizeof(M_{mn})) : NULL;\n  if (len) memcpy(arr, tmp, len * sizeof(M_{mn}));\n  free(tmp);\n  out->data = arr; out->len = len; out->cap = len;\n  return true;\n}}\n"
    ));
    Ok(out)
}

fn emit_c_sqlite_models(
    model_order: &[&ModelDecl],
    models: &HashMap<&str, &ModelDecl>,
) -> Result<String, &'static str> {
    let mut out = String::new();
    let mut init_calls = String::new();

    for m in model_order {
        let Some(id_field) = m.fields.iter().find(|f| f.name == "id") else {
            continue;
        };
        let id_ty = map_c_ty(&id_field.ty, models)?;
        if !matches!(id_ty, CTy::Str | CTy::Int) {
            continue;
        }
        let mut cols: Vec<(&str, CTy, bool)> = Vec::new();
        let mut scalar_ok = true;
        for f in &m.fields {
            let ft = map_c_ty(&f.ty, models)?;
            let is_supported = match &ft {
                CTy::Int | CTy::Float | CTy::Bool | CTy::Str => true,
                CTy::Option(inner) => {
                    matches!(inner.as_ref(), CTy::Int | CTy::Float | CTy::Bool | CTy::Str)
                }
                _ => false,
            };
            if !is_supported {
                scalar_ok = false;
                break;
            }
            cols.push((f.name.as_str(), ft, f.immutable));
        }
        if !scalar_ok {
            continue;
        }

        let mn = &m.name;
        let tname = m.table_name();
        init_calls.push_str(&format!("  ae_db_init_M_{mn}();\n"));

        let mut ddl_cols = Vec::new();
        let mut pg_ddl_cols = Vec::new();
        let id_sql_type = if id_ty == CTy::Int { "INTEGER" } else { "TEXT" };
        let id_pg_type = if id_ty == CTy::Int { "BIGINT" } else { "TEXT" };
        ddl_cols.push(format!("\\\"id\\\" {id_sql_type} PRIMARY KEY"));
        ddl_cols.push("\\\"_seq\\\" INTEGER NOT NULL".to_string());
        pg_ddl_cols.push(format!("\\\"id\\\" {id_pg_type} PRIMARY KEY"));
        pg_ddl_cols.push("\\\"_seq\\\" BIGINT NOT NULL".to_string());
        for (cname, cty, _) in &cols {
            if *cname == "id" {
                continue;
            }
            let base = match cty {
                CTy::Option(inner) => inner.as_ref(),
                other => other,
            };
            let stype = match base {
                CTy::Int | CTy::Bool => "INTEGER",
                CTy::Float => "REAL",
                CTy::Str => "TEXT",
                _ => "TEXT",
            };
            let pgtype = match base {
                CTy::Int => "BIGINT",
                CTy::Bool => "BOOLEAN",
                CTy::Float => "DOUBLE PRECISION",
                CTy::Str => "TEXT",
                _ => "TEXT",
            };
            ddl_cols.push(format!("\\\"{cname}\\\" {stype}"));
            pg_ddl_cols.push(format!("\\\"{cname}\\\" {pgtype}"));
        }
        let create_sql = format!(
            "CREATE TABLE IF NOT EXISTS \\\"{tname}\\\" ({})",
            ddl_cols.join(", ")
        );
        let pg_create_sql = format!(
            "CREATE TABLE IF NOT EXISTS \\\"{tname}\\\" ({})",
            pg_ddl_cols.join(", ")
        );

        let select_cols: Vec<String> = cols
            .iter()
            .map(|(c, _, _)| format!("\\\"{c}\\\""))
            .collect();
        let select_list = select_cols.join(", ");
        let soft_and = if m.soft_delete {
            " AND \\\"deleted_at\\\" IS NULL"
        } else {
            ""
        };
        let soft_where = if m.soft_delete {
            " WHERE \\\"deleted_at\\\" IS NULL"
        } else {
            ""
        };

        out.push_str(&format!(
            "static _Thread_local sqlite3_stmt *ae_tls_get_M_{mn} = NULL;\nstatic _Thread_local sqlite3_stmt *ae_tls_all_M_{mn} = NULL;\nstatic sqlite3_stmt *ae_st_get_M_{mn} = NULL;\nstatic sqlite3_stmt *ae_st_all_M_{mn} = NULL;\nstatic sqlite3_stmt *ae_st_save_M_{mn} = NULL;\n"
        ));

        out.push_str(&format!(
            "static void ae_db_init_M_{mn}(void) {{\n  if (ae_db_is_pg) {{\n    PGresult *r = ae_pq.exec(ae_pg_conn, \"{pg_create_sql}\");\n    if (r) ae_pq.clear(r);\n    PGresult *mr = ae_pq.exec(ae_pg_conn, \"SELECT COALESCE(MAX(\\\"_seq\\\"), 0) FROM \\\"{tname}\\\"\");\n    if (mr && ae_pq.ntuples(mr) > 0) {{ int64_t mx = strtoll(ae_pq.getvalue(mr, 0, 0), NULL, 10); if (mx > ae_db_seq) ae_db_seq = mx; }}\n    if (mr) ae_pq.clear(mr);\n    return;\n  }}\n  ae_sqlite.exec(ae_db, \"{create_sql}\", NULL, NULL, NULL);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"SELECT COALESCE(MAX(\\\"_seq\\\"), 0) FROM \\\"{tname}\\\"\", -1, &st, NULL) == 0 && st) {{\n    if (ae_sqlite.step(st) == 100) {{ int64_t mx = ae_sqlite.column_int64(st, 0); if (mx > ae_db_seq) ae_db_seq = mx; }}\n    ae_sqlite.finalize(st);\n  }}\n}}\n"
        ));

        out.push_str(&format!(
            "static M_{mn} ae_db_read_M_{mn}(AeArena *__a, sqlite3_stmt *st) {{\n  M_{mn} r;\n  memset(&r, 0, sizeof(r));\n"
        ));
        for (i, (cname, cty, _)) in cols.iter().enumerate() {
            match cty {
                CTy::Int => {
                    out.push_str(&format!("  r.f_{cname} = ae_sqlite.column_int64(st, {i});\n"))
                }
                CTy::Float => out.push_str(&format!(
                    "  r.f_{cname} = ae_sqlite.column_double(st, {i});\n"
                )),
                CTy::Bool => out.push_str(&format!(
                    "  r.f_{cname} = ae_sqlite.column_int64(st, {i}) != 0;\n"
                )),
                CTy::Str => out.push_str(&format!(
                    "  {{ const unsigned char *t = ae_sqlite.column_text(st, {i}); r.f_{cname} = ae_arena_strdup(__a, t ? (const char*)t : \"\"); }}\n"
                )),
                CTy::Option(inner) => match inner.as_ref() {
                    CTy::Int => out.push_str(&format!(
                        "  if (ae_sqlite.column_type(st, {i}) != 5) {{ r.f_{cname}.some = true; r.f_{cname}.val = ae_sqlite.column_int64(st, {i}); }}\n"
                    )),
                    CTy::Float => out.push_str(&format!(
                        "  if (ae_sqlite.column_type(st, {i}) != 5) {{ r.f_{cname}.some = true; r.f_{cname}.val = ae_sqlite.column_double(st, {i}); }}\n"
                    )),
                    CTy::Bool => out.push_str(&format!(
                        "  if (ae_sqlite.column_type(st, {i}) != 5) {{ r.f_{cname}.some = true; r.f_{cname}.val = ae_sqlite.column_int64(st, {i}) != 0; }}\n"
                    )),
                    CTy::Str => out.push_str(&format!(
                        "  if (ae_sqlite.column_type(st, {i}) != 5) {{ const unsigned char *t = ae_sqlite.column_text(st, {i}); r.f_{cname}.some = true; r.f_{cname}.val = ae_arena_strdup(__a, t ? (const char*)t : \"\"); }}\n"
                    )),
                    _ => {}
                },
                _ => {}
            }
        }
        out.push_str("  (void)__a;\n  return r;\n}\n");

        out.push_str(&format!(
            "static M_{mn} ae_db_read_pg_M_{mn}(AeArena *__a, PGresult *res, int row) {{\n  M_{mn} r;\n  memset(&r, 0, sizeof(r));\n"
        ));
        for (i, (cname, cty, _)) in cols.iter().enumerate() {
            match cty {
                CTy::Int => out.push_str(&format!(
                    "  if (!ae_pq.getisnull(res, row, {i})) r.f_{cname} = strtoll(ae_pq.getvalue(res, row, {i}), NULL, 10);\n"
                )),
                CTy::Float => out.push_str(&format!(
                    "  if (!ae_pq.getisnull(res, row, {i})) r.f_{cname} = strtod(ae_pq.getvalue(res, row, {i}), NULL);\n"
                )),
                CTy::Bool => out.push_str(&format!(
                    "  if (!ae_pq.getisnull(res, row, {i})) {{ const char *bv = ae_pq.getvalue(res, row, {i}); r.f_{cname} = (bv[0] == 't' || bv[0] == '1'); }}\n"
                )),
                CTy::Str => out.push_str(&format!(
                    "  r.f_{cname} = ae_arena_strdup(__a, ae_pq.getisnull(res, row, {i}) ? \"\" : ae_pq.getvalue(res, row, {i}));\n"
                )),
                CTy::Option(inner) => match inner.as_ref() {
                    CTy::Int => out.push_str(&format!(
                        "  if (!ae_pq.getisnull(res, row, {i})) {{ r.f_{cname}.some = true; r.f_{cname}.val = strtoll(ae_pq.getvalue(res, row, {i}), NULL, 10); }}\n"
                    )),
                    CTy::Float => out.push_str(&format!(
                        "  if (!ae_pq.getisnull(res, row, {i})) {{ r.f_{cname}.some = true; r.f_{cname}.val = strtod(ae_pq.getvalue(res, row, {i}), NULL); }}\n"
                    )),
                    CTy::Bool => out.push_str(&format!(
                        "  if (!ae_pq.getisnull(res, row, {i})) {{ const char *bv = ae_pq.getvalue(res, row, {i}); r.f_{cname}.some = true; r.f_{cname}.val = (bv[0] == 't' || bv[0] == '1'); }}\n"
                    )),
                    CTy::Str => out.push_str(&format!(
                        "  if (!ae_pq.getisnull(res, row, {i})) {{ r.f_{cname}.some = true; r.f_{cname}.val = ae_arena_strdup(__a, ae_pq.getvalue(res, row, {i})); }}\n"
                    )),
                    _ => {}
                },
                _ => {}
            }
        }
        out.push_str("  (void)__a;\n  return r;\n}\n");

        let mut ins_cols = vec!["\\\"id\\\"".to_string(), "\\\"_seq\\\"".to_string()];
        let mut upd_sets = Vec::new();
        for (cname, _, immutable) in &cols {
            if *cname == "id" {
                continue;
            }
            ins_cols.push(format!("\\\"{cname}\\\""));
            if !*immutable {
                upd_sets.push(format!("\\\"{cname}\\\"=excluded.\\\"{cname}\\\""));
            }
        }
        let phs = vec!["?"; ins_cols.len()].join(", ");
        let pg_phs = (1..=ins_cols.len())
            .map(|i| format!("${i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let upsert_sql = if upd_sets.is_empty() {
            format!(
                "INSERT INTO \\\"{tname}\\\" ({}) VALUES ({phs}) ON CONFLICT(\\\"id\\\") DO NOTHING",
                ins_cols.join(", ")
            )
        } else {
            format!(
                "INSERT INTO \\\"{tname}\\\" ({}) VALUES ({phs}) ON CONFLICT(\\\"id\\\") DO UPDATE SET {}",
                ins_cols.join(", "),
                upd_sets.join(", ")
            )
        };
        let pg_upsert_sql = if upd_sets.is_empty() {
            format!(
                "INSERT INTO \\\"{tname}\\\" ({}) VALUES ({pg_phs}) ON CONFLICT(\\\"id\\\") DO NOTHING",
                ins_cols.join(", ")
            )
        } else {
            format!(
                "INSERT INTO \\\"{tname}\\\" ({}) VALUES ({pg_phs}) ON CONFLICT(\\\"id\\\") DO UPDATE SET {}",
                ins_cols.join(", "),
                upd_sets.join(", ")
            )
        };
        out.push_str(&format!(
            "static M_{mn} ae_db_save_M_{mn}(AeArena *__a, M_{mn} rec) {{\n"
        ));
        if m.timestamps {
            out.push_str("  int64_t __ts = ae_now_ms();\n  if (rec.f_created_at == 0) rec.f_created_at = __ts;\n  rec.f_updated_at = __ts;\n");
        }
        out.push_str("  pthread_mutex_lock(&ae_db_mu);\n  int64_t seq = ++ae_db_seq;\n");
        if id_ty == CTy::Str {
            out.push_str("  if (!rec.f_id || !*rec.f_id) { char tmp[40]; snprintf(tmp, sizeof(tmp), \"id-%lld\", (long long)seq); rec.f_id = ae_arena_strdup(__a, tmp); }\n");
        }
        let n_params = ins_cols.len();
        out.push_str(&format!(
            "  if (ae_db_is_pg) {{\n    const char *pv[{n_params}];\n    char pbuf[{n_params}][64];\n"
        ));
        if id_ty == CTy::Int {
            out.push_str(
                "    snprintf(pbuf[0], 64, \"%lld\", (long long)rec.f_id); pv[0] = pbuf[0];\n",
            );
        } else {
            out.push_str("    pv[0] = rec.f_id ? rec.f_id : \"\";\n");
        }
        out.push_str("    snprintf(pbuf[1], 64, \"%lld\", (long long)seq); pv[1] = pbuf[1];\n");
        let mut pidx = 2usize;
        for (cname, cty, _) in &cols {
            if *cname == "id" {
                continue;
            }
            match cty {
                CTy::Int => out.push_str(&format!("    snprintf(pbuf[{pidx}], 64, \"%lld\", (long long)rec.f_{cname}); pv[{pidx}] = pbuf[{pidx}];\n")),
                CTy::Float => out.push_str(&format!("    snprintf(pbuf[{pidx}], 64, \"%.17g\", rec.f_{cname}); pv[{pidx}] = pbuf[{pidx}];\n")),
                CTy::Bool => out.push_str(&format!("    pv[{pidx}] = rec.f_{cname} ? \"true\" : \"false\";\n")),
                CTy::Str => out.push_str(&format!("    pv[{pidx}] = rec.f_{cname} ? rec.f_{cname} : \"\";\n")),
                CTy::Option(inner) => match inner.as_ref() {
                    CTy::Int => out.push_str(&format!("    if (rec.f_{cname}.some) {{ snprintf(pbuf[{pidx}], 64, \"%lld\", (long long)rec.f_{cname}.val); pv[{pidx}] = pbuf[{pidx}]; }} else pv[{pidx}] = NULL;\n")),
                    CTy::Float => out.push_str(&format!("    if (rec.f_{cname}.some) {{ snprintf(pbuf[{pidx}], 64, \"%.17g\", rec.f_{cname}.val); pv[{pidx}] = pbuf[{pidx}]; }} else pv[{pidx}] = NULL;\n")),
                    CTy::Bool => out.push_str(&format!("    pv[{pidx}] = rec.f_{cname}.some ? (rec.f_{cname}.val ? \"true\" : \"false\") : NULL;\n")),
                    CTy::Str => out.push_str(&format!("    pv[{pidx}] = rec.f_{cname}.some ? (rec.f_{cname}.val ? rec.f_{cname}.val : \"\") : NULL;\n")),
                    _ => out.push_str(&format!("    pv[{pidx}] = NULL;\n")),
                },
                _ => out.push_str(&format!("    pv[{pidx}] = NULL;\n")),
            }
            pidx += 1;
        }
        out.push_str(&format!(
            "    (void)pbuf;\n    PGresult *r = ae_pq.exec_params(ae_pg_conn, \"{pg_upsert_sql}\", {n_params}, NULL, pv, NULL, NULL, 0);\n    if (r) ae_pq.clear(r);\n    __atomic_fetch_add(&ae_db_write_gen, 1, __ATOMIC_RELAXED);\n    __atomic_fetch_add(&ae_stat_db_writes, 1, __ATOMIC_RELAXED);\n    pthread_mutex_unlock(&ae_db_mu);\n    return rec;\n  }}\n"
        ));
        out.push_str(&format!(
            "  if (!ae_st_save_M_{mn}) ae_sqlite.prepare_v2(ae_db, \"{upsert_sql}\", -1, &ae_st_save_M_{mn}, NULL);\n  sqlite3_stmt *st = ae_st_save_M_{mn};\n  if (st) {{\n"
        ));
        if id_ty == CTy::Int {
            out.push_str("    ae_sqlite.bind_int64(st, 1, rec.f_id);\n");
        } else {
            out.push_str(
                "    ae_sqlite.bind_text(st, 1, rec.f_id ? rec.f_id : \"\", -1, AE_SQLITE_TRANSIENT);\n",
            );
        }
        out.push_str("    ae_sqlite.bind_int64(st, 2, seq);\n");
        let mut bidx = 3usize;
        for (cname, cty, _) in &cols {
            if *cname == "id" {
                continue;
            }
            match cty {
                CTy::Int => out.push_str(&format!("    ae_sqlite.bind_int64(st, {bidx}, rec.f_{cname});\n")),
                CTy::Float => out.push_str(&format!("    ae_sqlite.bind_double(st, {bidx}, rec.f_{cname});\n")),
                CTy::Bool => out.push_str(&format!("    ae_sqlite.bind_int64(st, {bidx}, rec.f_{cname} ? 1 : 0);\n")),
                CTy::Str => out.push_str(&format!("    ae_sqlite.bind_text(st, {bidx}, rec.f_{cname} ? rec.f_{cname} : \"\", -1, AE_SQLITE_TRANSIENT);\n")),
                CTy::Option(inner) => match inner.as_ref() {
                    CTy::Int => out.push_str(&format!("    if (rec.f_{cname}.some) ae_sqlite.bind_int64(st, {bidx}, rec.f_{cname}.val); else ae_sqlite.bind_null(st, {bidx});\n")),
                    CTy::Float => out.push_str(&format!("    if (rec.f_{cname}.some) ae_sqlite.bind_double(st, {bidx}, rec.f_{cname}.val); else ae_sqlite.bind_null(st, {bidx});\n")),
                    CTy::Bool => out.push_str(&format!("    if (rec.f_{cname}.some) ae_sqlite.bind_int64(st, {bidx}, rec.f_{cname}.val ? 1 : 0); else ae_sqlite.bind_null(st, {bidx});\n")),
                    CTy::Str => out.push_str(&format!("    if (rec.f_{cname}.some) ae_sqlite.bind_text(st, {bidx}, rec.f_{cname}.val ? rec.f_{cname}.val : \"\", -1, AE_SQLITE_TRANSIENT); else ae_sqlite.bind_null(st, {bidx});\n")),
                    _ => out.push_str(&format!("    ae_sqlite.bind_null(st, {bidx});\n")),
                },
                _ => {}
            }
            bidx += 1;
        }
        out.push_str(
            "    ae_sqlite.step(st);\n    ae_sqlite.reset(st);\n    ae_sqlite.clear_bindings(st);\n  }\n  __atomic_fetch_add(&ae_db_write_gen, 1, __ATOMIC_RELAXED);\n  __atomic_fetch_add(&ae_stat_db_writes, 1, __ATOMIC_RELAXED);\n  pthread_mutex_unlock(&ae_db_mu);\n  (void)__a;\n  return rec;\n}\n",
        );

        let id_c_arg = if id_ty == CTy::Int {
            "int64_t id"
        } else {
            "const char *id"
        };
        let bind_id_1 = if id_ty == CTy::Int {
            "ae_sqlite.bind_int64(st, 1, id);"
        } else {
            "ae_sqlite.bind_text(st, 1, id ? id : \"\", -1, AE_SQLITE_TRANSIENT);"
        };
        let pg_id_1 = if id_ty == CTy::Int {
            "char idb[32]; snprintf(idb, sizeof(idb), \"%lld\", (long long)id); const char *pv[1] = { idb };"
        } else {
            "const char *pv[1] = { id ? id : \"\" };"
        };
        out.push_str(&format!(
            "static AeOpt_M_{mn} ae_db_get_M_{mn}(AeArena *__a, {id_c_arg}) {{\n  AeOpt_M_{mn} out;\n  memset(&out, 0, sizeof(out));\n  if (ae_db_is_pg) {{\n    {pg_id_1}\n    pthread_mutex_lock(&ae_db_mu);\n    PGresult *r = ae_pq.exec_params(ae_pg_conn, \"SELECT {select_list} FROM \\\"{tname}\\\" WHERE \\\"id\\\" = $1{soft_and} LIMIT 1\", 1, NULL, pv, NULL, NULL, 0);\n    if (r && ae_pq.ntuples(r) > 0) {{ out.some = true; out.val = ae_db_read_pg_M_{mn}(__a, r, 0); }}\n    if (r) ae_pq.clear(r);\n    pthread_mutex_unlock(&ae_db_mu);\n    return out;\n  }}\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    if (!ae_tls_get_M_{mn}) ae_sqlite.prepare_v2(rdb, \"SELECT {select_list} FROM \\\"{tname}\\\" WHERE \\\"id\\\" = ?{soft_and} LIMIT 1\", -1, &ae_tls_get_M_{mn}, NULL);\n    sqlite3_stmt *st = ae_tls_get_M_{mn};\n    if (st) {{\n      {bind_id_1}\n      if (ae_sqlite.step(st) == 100) {{ out.some = true; out.val = ae_db_read_M_{mn}(__a, st); }}\n      ae_sqlite.reset(st);\n      ae_sqlite.clear_bindings(st);\n    }}\n    return out;\n  }}\n  pthread_mutex_lock(&ae_db_mu);\n  if (!ae_st_get_M_{mn}) ae_sqlite.prepare_v2(ae_db, \"SELECT {select_list} FROM \\\"{tname}\\\" WHERE \\\"id\\\" = ?{soft_and} LIMIT 1\", -1, &ae_st_get_M_{mn}, NULL);\n  sqlite3_stmt *st = ae_st_get_M_{mn};\n  if (st) {{\n    {bind_id_1}\n    if (ae_sqlite.step(st) == 100) {{ out.some = true; out.val = ae_db_read_M_{mn}(__a, st); }}\n    ae_sqlite.reset(st);\n    ae_sqlite.clear_bindings(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return out;\n}}\n"
        ));

        out.push_str(&format!(
            "static AeListM_{mn} ae_db_all_M_{mn}(AeArena *__a) {{\n  if (ae_db_is_pg) {{\n    pthread_mutex_lock(&ae_db_mu);\n    PGresult *r = ae_pq.exec(ae_pg_conn, \"SELECT {select_list} FROM \\\"{tname}\\\"{soft_where} ORDER BY \\\"_seq\\\" ASC\");\n    int n = r ? ae_pq.ntuples(r) : 0;\n    M_{mn} *arr = n > 0 ? (M_{mn}*)ae_arena_alloc(__a, (size_t)n * sizeof(M_{mn})) : NULL;\n    for (int i = 0; i < n; ++i) arr[i] = ae_db_read_pg_M_{mn}(__a, r, i);\n    if (r) ae_pq.clear(r);\n    pthread_mutex_unlock(&ae_db_mu);\n    return (AeListM_{mn}){{ arr, (size_t)n, (size_t)n }};\n  }}\n  size_t cap = 16, len = 0;\n  M_{mn} *tmp = (M_{mn}*)malloc(cap * sizeof(M_{mn}));\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    if (!ae_tls_all_M_{mn}) ae_sqlite.prepare_v2(rdb, \"SELECT {select_list} FROM \\\"{tname}\\\"{soft_where} ORDER BY \\\"_seq\\\" ASC\", -1, &ae_tls_all_M_{mn}, NULL);\n    sqlite3_stmt *st = ae_tls_all_M_{mn};\n    if (st) {{\n      while (ae_sqlite.step(st) == 100) {{\n        if (len == cap) {{ cap *= 2; tmp = (M_{mn}*)realloc(tmp, cap * sizeof(M_{mn})); }}\n        tmp[len++] = ae_db_read_M_{mn}(__a, st);\n      }}\n      ae_sqlite.reset(st);\n    }}\n  }} else {{\n    pthread_mutex_lock(&ae_db_mu);\n    if (!ae_st_all_M_{mn}) ae_sqlite.prepare_v2(ae_db, \"SELECT {select_list} FROM \\\"{tname}\\\"{soft_where} ORDER BY \\\"_seq\\\" ASC\", -1, &ae_st_all_M_{mn}, NULL);\n    sqlite3_stmt *st = ae_st_all_M_{mn};\n    if (st) {{\n      while (ae_sqlite.step(st) == 100) {{\n        if (len == cap) {{ cap *= 2; tmp = (M_{mn}*)realloc(tmp, cap * sizeof(M_{mn})); }}\n        tmp[len++] = ae_db_read_M_{mn}(__a, st);\n      }}\n      ae_sqlite.reset(st);\n    }}\n    pthread_mutex_unlock(&ae_db_mu);\n  }}\n  M_{mn} *arr = len ? (M_{mn}*)ae_arena_alloc(__a, len * sizeof(M_{mn})) : NULL;\n  if (len) memcpy(arr, tmp, len * sizeof(M_{mn}));\n  free(tmp);\n  return (AeListM_{mn}){{ arr, len, len }};\n}}\n"
        ));

        if m.soft_delete {
            let bind_id_2 = if id_ty == CTy::Int {
                "ae_sqlite.bind_int64(st, 2, id);"
            } else {
                "ae_sqlite.bind_text(st, 2, id ? id : \"\", -1, AE_SQLITE_TRANSIENT);"
            };
            let pg_del_2 = if id_ty == CTy::Int {
                "char idb[32]; snprintf(idb, sizeof(idb), \"%lld\", (long long)id); char tsb[32]; snprintf(tsb, sizeof(tsb), \"%lld\", (long long)ae_now_ms()); const char *pv[2] = { tsb, idb };"
            } else {
                "char tsb[32]; snprintf(tsb, sizeof(tsb), \"%lld\", (long long)ae_now_ms()); const char *pv[2] = { tsb, id ? id : \"\" };"
            };
            out.push_str(&format!(
                "static bool ae_db_delete_M_{mn}({id_c_arg}) {{\n  bool ok = false;\n  pthread_mutex_lock(&ae_db_mu);\n  if (ae_db_is_pg) {{\n    {pg_del_2}\n    PGresult *r = ae_pq.exec_params(ae_pg_conn, \"UPDATE \\\"{tname}\\\" SET \\\"deleted_at\\\" = $1 WHERE \\\"id\\\" = $2 AND \\\"deleted_at\\\" IS NULL\", 2, NULL, pv, NULL, NULL, 0);\n    if (r) {{ ok = strtol(ae_pq.cmd_tuples(r), NULL, 10) > 0; ae_pq.clear(r); }}\n  }} else {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(ae_db, \"UPDATE \\\"{tname}\\\" SET \\\"deleted_at\\\" = ? WHERE \\\"id\\\" = ? AND \\\"deleted_at\\\" IS NULL\", -1, &st, NULL) == 0 && st) {{\n      ae_sqlite.bind_int64(st, 1, ae_now_ms());\n      {bind_id_2}\n      ae_sqlite.step(st);\n      ok = ae_sqlite.changes(ae_db) > 0;\n      ae_sqlite.finalize(st);\n    }}\n  }}\n  if (ok) {{ __atomic_fetch_add(&ae_db_write_gen, 1, __ATOMIC_RELAXED); __atomic_fetch_add(&ae_stat_db_writes, 1, __ATOMIC_RELAXED); }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return ok;\n}}\n"
            ));
        } else {
            out.push_str(&format!(
                "static bool ae_db_delete_M_{mn}({id_c_arg}) {{\n  bool ok = false;\n  pthread_mutex_lock(&ae_db_mu);\n  if (ae_db_is_pg) {{\n    {pg_id_1}\n    PGresult *r = ae_pq.exec_params(ae_pg_conn, \"DELETE FROM \\\"{tname}\\\" WHERE \\\"id\\\" = $1\", 1, NULL, pv, NULL, NULL, 0);\n    if (r) {{ ok = strtol(ae_pq.cmd_tuples(r), NULL, 10) > 0; ae_pq.clear(r); }}\n  }} else {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(ae_db, \"DELETE FROM \\\"{tname}\\\" WHERE \\\"id\\\" = ?\", -1, &st, NULL) == 0 && st) {{\n      {bind_id_1}\n      ae_sqlite.step(st);\n      ok = ae_sqlite.changes(ae_db) > 0;\n      ae_sqlite.finalize(st);\n    }}\n  }}\n  if (ok) {{ __atomic_fetch_add(&ae_db_write_gen, 1, __ATOMIC_RELAXED); __atomic_fetch_add(&ae_stat_db_writes, 1, __ATOMIC_RELAXED); }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return ok;\n}}\n"
            ));
        }

        out.push_str(&format!(
            "static int64_t ae_db_count_M_{mn}(void) {{\n  int64_t c = 0;\n  if (ae_db_is_pg) {{\n    pthread_mutex_lock(&ae_db_mu);\n    PGresult *r = ae_pq.exec(ae_pg_conn, \"SELECT COUNT(*) FROM \\\"{tname}\\\"{soft_where}\");\n    if (r && ae_pq.ntuples(r) > 0) c = strtoll(ae_pq.getvalue(r, 0, 0), NULL, 10);\n    if (r) ae_pq.clear(r);\n    pthread_mutex_unlock(&ae_db_mu);\n    return c;\n  }}\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(rdb, \"SELECT COUNT(*) FROM \\\"{tname}\\\"{soft_where}\", -1, &st, NULL) == 0 && st) {{\n      if (ae_sqlite.step(st) == 100) c = ae_sqlite.column_int64(st, 0);\n      ae_sqlite.finalize(st);\n    }}\n    return c;\n  }}\n  pthread_mutex_lock(&ae_db_mu);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"SELECT COUNT(*) FROM \\\"{tname}\\\"{soft_where}\", -1, &st, NULL) == 0 && st) {{\n    if (ae_sqlite.step(st) == 100) c = ae_sqlite.column_int64(st, 0);\n    ae_sqlite.finalize(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return c;\n}}\n"
        ));

        out.push_str(&format!(
            "static bool ae_db_exists_M_{mn}({id_c_arg}) {{\n  bool ex = false;\n  if (ae_db_is_pg) {{\n    {pg_id_1}\n    pthread_mutex_lock(&ae_db_mu);\n    PGresult *r = ae_pq.exec_params(ae_pg_conn, \"SELECT 1 FROM \\\"{tname}\\\" WHERE \\\"id\\\" = $1{soft_and} LIMIT 1\", 1, NULL, pv, NULL, NULL, 0);\n    ex = (r && ae_pq.ntuples(r) > 0);\n    if (r) ae_pq.clear(r);\n    pthread_mutex_unlock(&ae_db_mu);\n    return ex;\n  }}\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(rdb, \"SELECT 1 FROM \\\"{tname}\\\" WHERE \\\"id\\\" = ?{soft_and} LIMIT 1\", -1, &st, NULL) == 0 && st) {{\n      {bind_id_1}\n      ex = (ae_sqlite.step(st) == 100);\n      ae_sqlite.finalize(st);\n    }}\n    return ex;\n  }}\n  pthread_mutex_lock(&ae_db_mu);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"SELECT 1 FROM \\\"{tname}\\\" WHERE \\\"id\\\" = ?{soft_and} LIMIT 1\", -1, &st, NULL) == 0 && st) {{\n    {bind_id_1}\n    ex = (ae_sqlite.step(st) == 100);\n    ae_sqlite.finalize(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return ex;\n}}\n"
        ));
    }

    out.push_str(&format!(
        "static void ae_db_init_all(void) {{\n{init_calls}}}\n"
    ));
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn emit_c_http_server(
    program: &Program,
    svc_methods: &[(&ServiceDecl, &FnDecl, String, CTy)],
    functions: &HashMap<String, (String, CTy)>,
    before_hooks: &[(&FnDecl, String, CTy)],
    after_hooks: &[(&FnDecl, String, CTy)],
    on_error_hook: Option<&(&FnDecl, String, CTy)>,
    models: &HashMap<&str, &ModelDecl>,
    uses_db: bool,
    has_views: bool,
    has_hooks: bool,
    uses_http_ctx: bool,
) -> Result<String, &'static str> {
    let mut hook_helpers = String::new();
    if has_hooks {
        hook_helpers.push_str("static void ae_run_after_hooks(AeArena *arena, const char *path, int status) {\n  (void)arena; (void)path; (void)status;\n");
        for (f, cname, _) in after_hooks {
            let pat = match f.http_hook.as_ref().map(|h| &h.kind) {
                Some(HttpHookKind::After(Some(p))) => Some(p.as_str()),
                _ => None,
            };
            let call = if f.params.is_empty() {
                format!("{cname}(arena);")
            } else {
                format!("{cname}(arena, (int64_t)status);")
            };
            if let Some(p) = pat {
                hook_helpers.push_str(&format!(
                    "  if (ae_hook_matches({}, path)) {{ {call} }}\n",
                    c_escape(p)
                ));
            } else {
                hook_helpers.push_str(&format!("  {call}\n"));
            }
        }
        hook_helpers.push_str("}\n");

        hook_helpers.push_str("static int ae_finish_err(AeArena *arena, const char *path, int status, const char *msg, AeStrBuf *out) {\n  (void)arena; (void)path;\n  const char *safe_msg = msg ? msg : \"Request failed\";\n");
        if let Some((oe_fn, oe_cname, oe_ret)) = on_error_hook {
            let call = if oe_fn.params.len() >= 3 {
                format!("{oe_cname}(arena, (int64_t)status, safe_msg, path)")
            } else {
                format!("{oe_cname}(arena, (int64_t)status, safe_msg)")
            };
            hook_helpers.push_str(&format!("  {} __oe = {call};\n", oe_ret.c_type()));
            hook_helpers.push_str(&emit_c_json_write("out", "__oe", oe_ret));
        } else {
            hook_helpers.push_str("  ae_sb_puts(out, \"{\\\"error\\\":\", 9);\n  ae_sb_json_str(out, safe_msg);\n  ae_sb_putc(out, '}');\n");
        }
        hook_helpers.push_str("  ae_run_after_hooks(arena, path, status);\n  return status;\n}\n");

        hook_helpers.push_str("static int ae_run_global_before(AeArena *arena, const char *path, const char **err_out) {\n  (void)arena; (void)path; (void)err_out;\n");
        for (f, cname, ret) in before_hooks {
            let pat = match f.http_hook.as_ref().map(|h| &h.kind) {
                Some(HttpHookKind::Before(Some(p))) => Some(p.as_str()),
                _ => None,
            };
            let body = match ret {
                CTy::Result(_) => format!(
                    "{} __hr = {cname}(arena); if (!__hr.ok) {{ int __hs = 400; ae_parse_hook_err(__hr.err, &__hs, err_out); return __hs; }}",
                    ret.c_type()
                ),
                _ => format!("{cname}(arena);"),
            };
            if let Some(p) = pat {
                hook_helpers.push_str(&format!(
                    "  if (ae_hook_matches({}, path)) {{ {body} }}\n",
                    c_escape(p)
                ));
            } else {
                hook_helpers.push_str(&format!("  {{ {body} }}\n"));
            }
        }
        hook_helpers.push_str("  return 0;\n}\n");
    }

    let mut dispatch = String::new();

    // 1. Declarative HTTP routes (@get/@post/@put/@patch/@delete)
    for (route_idx, (s, m, cname, ret_ty)) in svc_methods.iter().enumerate() {
        let Some(route) = &m.http_route else { continue };
        let path_params = route_param_names(&route.path);
        let path_set: HashSet<&str> = path_params.iter().map(|s| s.as_str()).collect();
        let route_segs: Vec<&str> = route
            .path
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();

        if path_params.is_empty() {
            dispatch.push_str(&format!(
                "  if (strcmp(method, {}) == 0 && strcmp(path, {}) == 0) {{\n",
                c_escape(&route.method),
                c_escape(&route.path)
            ));
        } else {
            dispatch.push_str(&format!(
                "  if (strcmp(method, {}) == 0 && nsegs == {}",
                c_escape(&route.method),
                route_segs.len()
            ));
            for (i, seg) in route_segs.iter().enumerate() {
                if !seg.starts_with(':') {
                    dispatch.push_str(&format!(" && strcmp(segs[{i}], {}) == 0", c_escape(seg)));
                }
            }
            dispatch.push_str(") {\n");
        }

        let needs_admin = m.uses.iter().any(|u| u.name == "auth.admin");
        let needs_user = needs_admin || m.uses.iter().any(|u| u.name == "auth.user");
        if needs_user {
            if has_hooks {
                dispatch.push_str("    if (!ae_tls_user.valid) return ae_finish_err(arena, path, 401, \"Unauthorized: missing or invalid bearer token\", out);\n");
            } else {
                dispatch.push_str("    if (!ae_tls_user.valid) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Unauthorized: missing or invalid bearer token\\\"}\", 53); return 401; }\n");
            }
        }
        if needs_admin {
            if has_hooks {
                dispatch.push_str("    if (strcmp(ae_tls_user.role, \"admin\") != 0) return ae_finish_err(arena, path, 403, \"Forbidden: admin role required\", out);\n");
            } else {
                dispatch.push_str("    if (strcmp(ae_tls_user.role, \"admin\") != 0) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Forbidden: admin role required\\\"}\", 41); return 403; }\n");
            }
        }

        if let Some((rpm, _)) = m.rate_limit_rpm {
            if has_hooks {
                dispatch.push_str(&format!(
                    "    if (!ae_rl_check(meta->peer_ip, {route_idx}, {rpm}, &meta->rl_limit, &meta->rl_rem)) {{\n      __atomic_fetch_add(&ae_stat_rate_limited, 1, __ATOMIC_RELAXED);\n      return ae_finish_err(arena, path, 429, \"Too Many Requests\", out);\n    }}\n"
                ));
            } else {
                dispatch.push_str(&format!(
                    "    if (!ae_rl_check(meta->peer_ip, {route_idx}, {rpm}, &meta->rl_limit, &meta->rl_rem)) {{\n      __atomic_fetch_add(&ae_stat_rate_limited, 1, __ATOMIC_RELAXED);\n      ae_sb_puts(out, \"{{\\\"error\\\":\\\"Too Many Requests\\\"}}\", 29);\n      return 429;\n    }}\n"
                ));
            }
        }

        if has_hooks {
            dispatch.push_str("    { const char *__he = NULL; int __hs = ae_run_global_before(arena, path, &__he); if (__hs) return ae_finish_err(arena, path, __hs, __he, out); }\n");
            for (mw_name, _) in s.middlewares.iter().chain(m.middlewares.iter()) {
                let Some((mw_cname, mw_ret)) = functions.get(mw_name) else {
                    return Err(C_LIMIT);
                };
                match mw_ret {
                    CTy::Result(_) => {
                        dispatch.push_str(&format!(
                            "    {{ {} __mr = {mw_cname}(arena); if (!__mr.ok) {{ int __hs = 400; const char *__hm = NULL; ae_parse_hook_err(__mr.err, &__hs, &__hm); return ae_finish_err(arena, path, __hs, __hm, out); }} }}\n",
                            mw_ret.c_type()
                        ));
                    }
                    _ => {
                        dispatch.push_str(&format!("    {mw_cname}(arena);\n"));
                    }
                }
            }
        }

        let cache_ttl = if route.method == "GET" {
            m.cache_ttl_secs.map(|(ttl, _)| ttl)
        } else {
            None
        };
        if cache_ttl.is_some() {
            let after_hit = if has_hooks {
                "      ae_run_after_hooks(arena, path, 200);\n"
            } else {
                ""
            };
            dispatch.push_str(&format!(
                "    char __ckey[256];\n    snprintf(__ckey, sizeof(__ckey), \"%d:%s?%s:%s\", {route_idx}, path, query, ae_tls_user.valid ? ae_tls_user.role : \"anon\");\n    uint64_t __cgen_before = __atomic_load_n(&ae_db_write_gen, __ATOMIC_RELAXED);\n    if (ae_cache_get(__ckey, __cgen_before, out)) {{\n      __atomic_fetch_add(&ae_stat_cache_hits, 1, __ATOMIC_RELAXED);\n      meta->cache_hdr = \"HIT\";\n{after_hit}      return 200;\n    }}\n"
            ));
        }

        let mut call_args = vec!["arena".to_string()];
        let has_body = matches!(route.method.as_str(), "POST" | "PUT" | "PATCH" | "DELETE");
        for (idx, p) in m.params.iter().enumerate() {
            let pty = map_c_ty(&p.ty, models)?;
            let var = format!("arg_{idx}");
            if path_set.contains(p.name.as_str()) {
                let seg_idx = route_segs
                    .iter()
                    .position(|s| s.strip_prefix(':') == Some(p.name.as_str()))
                    .ok_or(C_LIMIT)?;
                dispatch.push_str(&emit_c_parse_value(
                    &var,
                    &format!("ae_url_decode(arena, segs[{seg_idx}])"),
                    &pty,
                    has_hooks,
                )?);
            } else if has_body {
                dispatch.push_str(&emit_c_parse_value(
                    &var,
                    &format!("ae_json_field(arena, body, {})", c_escape(&p.name)),
                    &pty,
                    has_hooks,
                )?);
            } else {
                dispatch.push_str(&emit_c_parse_value(
                    &var,
                    &format!("ae_query_param(arena, query, {})", c_escape(&p.name)),
                    &pty,
                    has_hooks,
                )?);
            }
            call_args.push(var);
        }

        let cache_store = if let Some(ttl) = cache_ttl {
            format!(
                "      __atomic_fetch_add(&ae_stat_cache_misses, 1, __ATOMIC_RELAXED);\n      ae_cache_put(__ckey, out->data, out->len, {ttl}, __cgen_before);\n      meta->cache_hdr = \"MISS\";\n"
            )
        } else {
            String::new()
        };
        let after_ok = if has_hooks {
            "    ae_run_after_hooks(arena, path, 200);\n"
        } else {
            ""
        };

        match ret_ty {
            CTy::Void => {
                dispatch.push_str(&format!(
                    "    {cname}({});\n    ae_sb_puts(out, \"null\", 4);\n{cache_store}{after_ok}    return 200;\n  }}\n",
                    call_args.join(", ")
                ));
            }
            CTy::Option(inner) => {
                let on_none = if has_hooks {
                    "    return ae_finish_err(arena, path, 404, \"Not found\", out);\n"
                } else {
                    "    ae_sb_puts(out, \"{\\\"error\\\":\\\"Not found\\\"}\", 21);\n    return 404;\n"
                };
                dispatch.push_str(&format!(
                    "    {} __r = {cname}({});\n    if (__r.some) {{\n{}{cache_store}{after_ok}      return 200;\n    }}\n{on_none}  }}\n",
                    ret_ty.c_type(),
                    call_args.join(", "),
                    emit_c_json_write("out", "__r.val", inner)
                ));
            }
            CTy::Result(inner) => {
                let on_err = if has_hooks {
                    "    int __es = 400; const char *__em = NULL;\n    ae_parse_hook_err(__r.err, &__es, &__em);\n    return ae_finish_err(arena, path, __es, __em, out);\n"
                } else {
                    "    int __es = 400; const char *__em = NULL;\n    ae_parse_hook_err(__r.err, &__es, &__em);\n    ae_sb_puts(out, \"{\\\"error\\\":\", 9);\n    ae_sb_json_str(out, __em);\n    ae_sb_putc(out, '}');\n    return __es;\n"
                };
                dispatch.push_str(&format!(
                    "    {} __r = {cname}({});\n    if (__r.ok) {{\n{}{cache_store}{after_ok}      return 200;\n    }}\n{on_err}  }}\n",
                    ret_ty.c_type(),
                    call_args.join(", "),
                    emit_c_json_write("out", "__r.val", inner)
                ));
            }
            _ => {
                dispatch.push_str(&format!(
                    "    {} __r = {cname}({});\n{}{cache_store}{after_ok}    return 200;\n  }}\n",
                    ret_ty.c_type(),
                    call_args.join(", "),
                    emit_c_json_write("out", "__r", ret_ty)
                ));
            }
        }
    }

    // 2. Typed RPC dispatcher: POST /_aether/rpc/<Service>/<method> & /_orkalio/rpc/<Service>/<method>
    if !svc_methods.is_empty() {
        dispatch.push_str(
            "  if (strcmp(method, \"POST\") == 0 && nsegs == 4 && (strcmp(segs[0], \"_aether\") == 0 || strcmp(segs[0], \"_orkalio\") == 0) && strcmp(segs[1], \"rpc\") == 0) {\n",
        );
        dispatch.push_str("    const char *__rpc_args = ae_json_field(arena, body, \"args\");\n");
        for (rpc_idx, (s, m, cname, ret_ty)) in svc_methods.iter().enumerate() {
            dispatch.push_str(&format!(
                "    if (strcmp(segs[2], {}) == 0 && strcmp(segs[3], {}) == 0) {{\n",
                c_escape(&s.name),
                c_escape(&m.name)
            ));
            let needs_admin = m.uses.iter().any(|u| u.name == "auth.admin");
            let needs_user = needs_admin || m.uses.iter().any(|u| u.name == "auth.user");
            if needs_user {
                if has_hooks {
                    dispatch.push_str("      if (!ae_tls_user.valid) return ae_finish_err(arena, path, 401, \"Unauthorized: missing or invalid bearer token\", out);\n");
                } else {
                    dispatch.push_str("      if (!ae_tls_user.valid) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Unauthorized: missing or invalid bearer token\\\"}\", 53); return 401; }\n");
                }
            }
            if needs_admin {
                if has_hooks {
                    dispatch.push_str("      if (strcmp(ae_tls_user.role, \"admin\") != 0) return ae_finish_err(arena, path, 403, \"Forbidden: admin role required\", out);\n");
                } else {
                    dispatch.push_str("      if (strcmp(ae_tls_user.role, \"admin\") != 0) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Forbidden: admin role required\\\"}\", 41); return 403; }\n");
                }
            }
            if let Some((rpm, _)) = m.rate_limit_rpm {
                let rl_id = 10000 + rpc_idx;
                if has_hooks {
                    dispatch.push_str(&format!(
                        "      if (!ae_rl_check(meta->peer_ip, {rl_id}, {rpm}, &meta->rl_limit, &meta->rl_rem)) {{\n        __atomic_fetch_add(&ae_stat_rate_limited, 1, __ATOMIC_RELAXED);\n        return ae_finish_err(arena, path, 429, \"Too Many Requests\", out);\n      }}\n"
                    ));
                } else {
                    dispatch.push_str(&format!(
                        "      if (!ae_rl_check(meta->peer_ip, {rl_id}, {rpm}, &meta->rl_limit, &meta->rl_rem)) {{\n        __atomic_fetch_add(&ae_stat_rate_limited, 1, __ATOMIC_RELAXED);\n        ae_sb_puts(out, \"{{\\\"error\\\":\\\"Too Many Requests\\\"}}\", 29);\n        return 429;\n      }}\n"
                    ));
                }
            }
            if has_hooks {
                dispatch.push_str("      { const char *__he = NULL; int __hs = ae_run_global_before(arena, path, &__he); if (__hs) return ae_finish_err(arena, path, __hs, __he, out); }\n");
                for (mw_name, _) in s.middlewares.iter().chain(m.middlewares.iter()) {
                    let Some((mw_cname, mw_ret)) = functions.get(mw_name) else {
                        return Err(C_LIMIT);
                    };
                    match mw_ret {
                        CTy::Result(_) => {
                            dispatch.push_str(&format!(
                                "      {{ {} __mr = {mw_cname}(arena); if (!__mr.ok) {{ int __hs = 400; const char *__hm = NULL; ae_parse_hook_err(__mr.err, &__hs, &__hm); return ae_finish_err(arena, path, __hs, __hm, out); }} }}\n",
                                mw_ret.c_type()
                            ));
                        }
                        _ => {
                            dispatch.push_str(&format!("      {mw_cname}(arena);\n"));
                        }
                    }
                }
            }
            let mut call_args = vec!["arena".to_string()];
            for (idx, p) in m.params.iter().enumerate() {
                let pty = map_c_ty(&p.ty, models)?;
                let var = format!("rarg_{idx}");
                dispatch.push_str(&format!(
                    "      bool __rf_{idx} = false;\n      const char *__rv_{idx} = __rpc_args ? ae_json_array_elem(arena, __rpc_args, {idx}, &__rf_{idx}) : NULL;\n"
                ));
                dispatch.push_str(&emit_c_parse_value(
                    &var,
                    &format!("(__rf_{idx} ? __rv_{idx} : NULL)"),
                    &pty,
                    has_hooks,
                )?);
                call_args.push(var);
            }
            let after_ok = if has_hooks {
                "      ae_run_after_hooks(arena, path, 200);\n"
            } else {
                ""
            };
            match ret_ty {
                CTy::Void => {
                    dispatch.push_str(&format!(
                        "      {cname}({});\n      ae_sb_puts(out, \"{{\\\"result\\\":null}}\", 15);\n{after_ok}      return 200;\n    }}\n",
                        call_args.join(", ")
                    ));
                }
                _ => {
                    dispatch.push_str(&format!(
                        "      {} __r = {cname}({});\n{}{after_ok}      return 200;\n    }}\n",
                        ret_ty.c_type(),
                        call_args.join(", "),
                        emit_c_rpc_json_write("out", "__r", ret_ty)
                    ));
                }
            }
        }
        dispatch.push_str("    ae_sb_puts(out, \"{\\\"error\\\":\\\"Unknown RPC endpoint\\\"}\", 32);\n    return 404;\n  }\n");
    }

    // 3. Pre-gzipped OpenAPI 3.1 & Full-Stack Web SPA assets (zero-CPU gzip fast path + pure-C11 inflate fallback)
    let mut static_blobs = String::new();
    let openapi_compact = crate::openapi::build_openapi_compact_json(program);
    let openapi_gz = super::gzip::gzip_compress(openapi_compact.as_bytes());
    static_blobs.push_str(&c_byte_array("ae_openapi_gz", &openapi_gz));
    static_blobs.push_str(&format!(
        "static AeGzAsset ae_openapi_asset = {{ ae_openapi_gz, {}, {}, NULL }};\n",
        openapi_gz.len(),
        openapi_compact.len()
    ));

    if has_views {
        let bundle = super::web::emit_web(program);
        let min_js = super::minify::minify_js(&bundle.js);
        let min_css = super::minify::minify_css(&bundle.css);
        let html_bytes = bundle.html.as_bytes();
        let js_bytes = min_js.as_bytes();
        let css_bytes = min_css.as_bytes();
        let html_etag = fnv1a_etag(html_bytes);
        let js_etag = fnv1a_etag(js_bytes);
        let css_etag = fnv1a_etag(css_bytes);
        let js_gz = super::gzip::gzip_compress(js_bytes);
        let css_gz = super::gzip::gzip_compress(css_bytes);

        static_blobs.push_str(&c_byte_array("ae_web_html", html_bytes));
        static_blobs.push_str(&format!(
            "static const size_t ae_web_html_len = {};\nstatic const char ae_web_html_etag[] = {};\n",
            html_bytes.len(),
            c_escape(&html_etag)
        ));
        static_blobs.push_str(&c_byte_array("ae_web_js_gz", &js_gz));
        static_blobs.push_str(&format!(
            "static AeGzAsset ae_web_js_asset = {{ ae_web_js_gz, {}, {}, NULL }};\nstatic const char ae_web_js_etag[] = {};\n",
            js_gz.len(),
            js_bytes.len(),
            c_escape(&js_etag)
        ));
        static_blobs.push_str(&c_byte_array("ae_web_css_gz", &css_gz));
        static_blobs.push_str(&format!(
            "static AeGzAsset ae_web_css_asset = {{ ae_web_css_gz, {}, {}, NULL }};\nstatic const char ae_web_css_etag[] = {};\n",
            css_gz.len(),
            css_bytes.len(),
            c_escape(&css_etag)
        ));

        dispatch.push_str(
            r#"  if (strcmp(method, "GET") == 0) {
    if (strcmp(path, "/app.js") == 0) {
      meta->content_type = "application/javascript; charset=utf-8";
      meta->etag = ae_web_js_etag;
      meta->cache_control = "public, max-age=60";
      if (ae_etag_eq(meta->if_none_match, meta->if_none_match_len, ae_web_js_etag)) return 304;
      ae_serve_gz(&ae_web_js_asset, meta);
      return 200;
    }
    if (strcmp(path, "/styles.css") == 0) {
      meta->content_type = "text/css; charset=utf-8";
      meta->etag = ae_web_css_etag;
      meta->cache_control = "public, max-age=60";
      if (ae_etag_eq(meta->if_none_match, meta->if_none_match_len, ae_web_css_etag)) return 304;
      ae_serve_gz(&ae_web_css_asset, meta);
      return 200;
    }
    if (strncmp(path, "/_aether/", 9) != 0 && strncmp(path, "/_orkalio/", 10) != 0 && strncmp(path, "/api/", 5) != 0) {
      meta->content_type = "text/html; charset=utf-8";
      meta->etag = ae_web_html_etag;
      meta->cache_control = "no-cache";
      if (ae_etag_eq(meta->if_none_match, meta->if_none_match_len, ae_web_html_etag)) return 304;
      meta->static_body = (const char*)ae_web_html;
      meta->static_len = ae_web_html_len;
      return 200;
    }
  }
"#,
        );
    }

    let uses_auth = super::js_expr::program_uses_ident(program, "auth")
        || svc_methods.iter().any(|(_, m, _, _)| {
            m.uses
                .iter()
                .any(|u| u.name == "auth" || u.name.starts_with("auth."))
        });
    let uses_rate_limit = svc_methods
        .iter()
        .any(|(_, m, _, _)| m.rate_limit_rpm.is_some());
    let uses_cache = svc_methods
        .iter()
        .any(|(_, m, _, _)| m.cache_ttl_secs.is_some());

    let db_init = if uses_db {
        "  if (!ae_db_open()) { fprintf(stderr, \"[orkalio-native-c11] Failed to open database (SQLite / libpq)\\n\"); return 1; }\n  ae_db_init_all();\n"
    } else {
        ""
    };
    let has_db_flag = if uses_db { "1" } else { "0" };
    let has_views_flag = if has_views { "1" } else { "0" };
    let has_auth_flag = if uses_auth { "1" } else { "0" };
    let has_rl_flag = if uses_rate_limit { "1" } else { "0" };
    let has_cache_flag = if uses_cache { "1" } else { "0" };
    let has_http_ctx_flag = if uses_http_ctx { "1" } else { "0" };

    Ok(C_HTTP_SERVER
        .replace("__C_STATIC_BLOBS__", &static_blobs)
        .replace("__C_HOOK_HELPERS__", &hook_helpers)
        .replace("__C_DISPATCH__", &dispatch)
        .replace("__C_DB_INIT__", db_init)
        .replace("__C_HAS_DB__", has_db_flag)
        .replace("__C_HAS_VIEWS__", has_views_flag)
        .replace("__C_HAS_AUTH__", has_auth_flag)
        .replace("__C_HAS_RATE_LIMIT__", has_rl_flag)
        .replace("__C_HAS_CACHE__", has_cache_flag)
        .replace("__C_HAS_HTTP_CTX__", has_http_ctx_flag))
}

fn emit_c_parse_value(
    var: &str,
    expr: &str,
    ty: &CTy,
    has_hooks: bool,
) -> Result<String, &'static str> {
    let fail = |msg: &str| -> String {
        if has_hooks {
            format!(
                "return ae_finish_err(arena, path, 400, {}, out);",
                c_escape(msg)
            )
        } else {
            let body = format!("{{\"error\":\"{msg}\"}}");
            format!(
                "ae_sb_puts(out, {}, {}); return 400;",
                c_escape(&body),
                body.len()
            )
        }
    };
    match ty {
        CTy::Str => Ok(format!(
            "    const char *{var} = {expr};\n    if (!{var}) {{ {} }}\n",
            fail("missing parameter")
        )),
        CTy::Int => Ok(format!(
            "    const char *{var}_s = {expr};\n    if (!{var}_s) {{ {} }}\n    char *{var}_e = NULL; int64_t {var} = strtoll({var}_s, &{var}_e, 10);\n    if ({var}_e == {var}_s) {{ {} }}\n",
            fail("missing parameter"),
            fail("invalid Int")
        )),
        CTy::Float => Ok(format!(
            "    const char *{var}_s = {expr};\n    if (!{var}_s) {{ {} }}\n    char *{var}_e = NULL; double {var} = strtod({var}_s, &{var}_e);\n    if ({var}_e == {var}_s) {{ {} }}\n",
            fail("missing parameter"),
            fail("invalid Float")
        )),
        CTy::Bool => Ok(format!(
            "    const char *{var}_s = {expr};\n    if (!{var}_s) {{ {} }}\n    bool {var} = (strcmp({var}_s, \"true\") == 0 || strcmp({var}_s, \"1\") == 0);\n",
            fail("missing parameter")
        )),
        CTy::Model(m) => Ok(format!(
            "    const char *{var}_s = {expr};\n    M_{m} {var}; memset(&{var}, 0, sizeof({var}));\n    if (!{var}_s || !ae_parse_M_{m}(arena, {var}_s, &{var})) {{ {} }}\n",
            fail(&format!("invalid {m}"))
        )),
        CTy::ListInt => Ok(format!(
            "    const char *{var}_s = {expr};\n    AeListI64 {var} = {{NULL, 0, 0}};\n    if (!{var}_s || !ae_parse_list_i64(arena, {var}_s, &{var})) {{ {} }}\n",
            fail("invalid List<Int>")
        )),
        CTy::ListFloat => Ok(format!(
            "    const char *{var}_s = {expr};\n    AeListF64 {var} = {{NULL, 0, 0}};\n    if (!{var}_s || !ae_parse_list_f64(arena, {var}_s, &{var})) {{ {} }}\n",
            fail("invalid List<Float>")
        )),
        CTy::ListStr => Ok(format!(
            "    const char *{var}_s = {expr};\n    AeListStr {var} = {{NULL, 0, 0}};\n    if (!{var}_s || !ae_parse_list_str(arena, {var}_s, &{var})) {{ {} }}\n",
            fail("invalid List<String>")
        )),
        CTy::ListModel(m) => Ok(format!(
            "    const char *{var}_s = {expr};\n    AeListM_{m} {var} = {{NULL, 0, 0}};\n    if (!{var}_s || !ae_parse_list_M_{m}(arena, {var}_s, &{var})) {{ {} }}\n",
            fail("invalid List")
        )),
        _ => Err(C_LIMIT),
    }
}

struct CScope<'a> {
    functions: &'a HashMap<String, (String, CTy)>,
    models: &'a HashMap<&'a str, &'a ModelDecl>,
    locals: HashMap<String, (String, CTy)>,
    next_id: usize,
    expected_ret: Option<CTy>,
    helpers: &'a mut String,
    helper_id: &'a mut usize,
}

impl<'a> CScope<'a> {
    fn alloc(&mut self, name: &str, ty: CTy) -> String {
        let cname = format!("v{}", self.next_id);
        self.next_id += 1;
        self.locals.insert(name.to_string(), (cname.clone(), ty));
        cname
    }

    fn fresh(&mut self, prefix: &str) -> String {
        let id = self.next_id;
        self.next_id += 1;
        format!("{prefix}{id}")
    }

    fn emit_fn(
        &mut self,
        f: &'a FnDecl,
        cname: &str,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        let sig = emit_c_sig(f, cname, self.models)?;
        for (i, p) in f.params.iter().enumerate() {
            let pt = map_c_ty(&p.ty, self.models)?;
            self.locals.insert(p.name.clone(), (format!("p{i}"), pt));
        }
        let mut out = format!("{sig} {{\n  (void)__a;\n");
        for c in consts {
            let (val, ty) = self.expr(&c.value)?;
            let var = self.alloc(&c.name, ty.clone());
            out.push_str(&format!("  {} {var} = {val};\n", ty.c_type()));
        }
        let has_ret = f.return_type.as_ref().is_some_and(|t| t.name != "Void");
        out.push_str(&self.block(&f.body, has_ret)?);
        out.push_str("}\n");
        Ok(out)
    }

    fn emit_arm_body(&mut self, body: &Expr, is_tail: bool) -> Result<String, &'static str> {
        match &body.kind {
            ExprKind::Block(b) => self.block(b, is_tail),
            ExprKind::Match { subject, arms } => self.emit_match_stmt(subject, arms, is_tail),
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let (c, _) = self.expr(cond)?;
                let tb = self.block(then_block, is_tail)?;
                if let Some(eb) = else_block {
                    let ebs = self.block(eb, is_tail)?;
                    Ok(format!("  if ({c}) {{\n{tb}  }} else {{\n{ebs}  }}\n"))
                } else {
                    Ok(format!("  if ({c}) {{\n{tb}  }}\n"))
                }
            }
            _ => {
                let (val, ty) = self.expr(body)?;
                if is_tail && ty != CTy::Void {
                    Ok(format!("  return {val};\n"))
                } else {
                    Ok(format!("  {val};\n"))
                }
            }
        }
    }

    fn emit_match_stmt(
        &mut self,
        subject: &Expr,
        arms: &[crate::ast::MatchArm],
        is_tail: bool,
    ) -> Result<String, &'static str> {
        let (subj_val, subj_ty) = self.expr(subject)?;
        let svar = self.fresh("__m");
        let mut out = format!("  {} {svar} = {subj_val};\n", subj_ty.c_type());
        match subj_ty {
            CTy::Option(inner) => {
                let mut some_arm: Option<(&Option<String>, &Expr)> = None;
                let mut none_arm: Option<&Expr> = None;
                for arm in arms {
                    match &arm.pattern {
                        Pattern::Variant { tag, binding, .. } if tag == "Some" || tag == "some" => {
                            some_arm = Some((binding, &arm.body));
                        }
                        Pattern::None(_) => {
                            none_arm = Some(&arm.body);
                        }
                        Pattern::Variant { tag, .. } if tag == "None" || tag == "none" => {
                            none_arm = Some(&arm.body);
                        }
                        Pattern::Wildcard(_) => {
                            if none_arm.is_none() {
                                none_arm = Some(&arm.body);
                            }
                        }
                        _ => return Err(C_LIMIT),
                    }
                }
                out.push_str(&format!("  if ({svar}.some) {{\n"));
                if let Some((binding, body)) = some_arm {
                    let saved = self.locals.clone();
                    if let Some(bname) = binding {
                        let bvar = self.alloc(bname, (*inner).clone());
                        out.push_str(&format!("    {} {bvar} = {svar}.val;\n", inner.c_type()));
                    }
                    out.push_str(&self.emit_arm_body(body, is_tail)?);
                    self.locals = saved;
                }
                out.push_str("  } else {\n");
                if let Some(body) = none_arm {
                    let saved = self.locals.clone();
                    out.push_str(&self.emit_arm_body(body, is_tail)?);
                    self.locals = saved;
                }
                out.push_str("  }\n");
                Ok(out)
            }
            CTy::Result(inner) => {
                let mut ok_arm: Option<(&Option<String>, &Expr)> = None;
                let mut err_arm: Option<(&Option<String>, &Expr)> = None;
                for arm in arms {
                    match &arm.pattern {
                        Pattern::Variant { tag, binding, .. } if tag == "Ok" || tag == "ok" => {
                            ok_arm = Some((binding, &arm.body));
                        }
                        Pattern::Variant { tag, binding, .. } if tag == "Err" || tag == "err" => {
                            err_arm = Some((binding, &arm.body));
                        }
                        Pattern::Wildcard(_) => {
                            if err_arm.is_none() {
                                err_arm = Some((&None, &arm.body));
                            }
                        }
                        _ => return Err(C_LIMIT),
                    }
                }
                out.push_str(&format!("  if ({svar}.ok) {{\n"));
                if let Some((binding, body)) = ok_arm {
                    let saved = self.locals.clone();
                    if let Some(bname) = binding {
                        let bvar = self.alloc(bname, (*inner).clone());
                        out.push_str(&format!("    {} {bvar} = {svar}.val;\n", inner.c_type()));
                    }
                    out.push_str(&self.emit_arm_body(body, is_tail)?);
                    self.locals = saved;
                }
                out.push_str("  } else {\n");
                if let Some((binding, body)) = err_arm {
                    let saved = self.locals.clone();
                    if let Some(bname) = binding {
                        let bvar = self.alloc(bname, CTy::Str);
                        out.push_str(&format!(
                            "    const char* {bvar} = {svar}.err ? {svar}.err : \"\";\n"
                        ));
                    }
                    out.push_str(&self.emit_arm_body(body, is_tail)?);
                    self.locals = saved;
                }
                out.push_str("  }\n");
                Ok(out)
            }
            _ => Err(C_LIMIT),
        }
    }

    fn emit_db_where(
        &mut self,
        model_name: &str,
        filter_args: &[CallArg],
        first_only: bool,
    ) -> Result<(String, CTy), &'static str> {
        let m = self.models.get(model_name).ok_or(C_LIMIT)?;
        let mut col_map: HashMap<&str, CTy> = HashMap::new();
        let mut select_cols = Vec::new();
        for f in &m.fields {
            let ft = map_c_ty(&f.ty, self.models)?;
            if !matches!(ft, CTy::Int | CTy::Float | CTy::Bool | CTy::Str) {
                return Err(C_LIMIT);
            }
            col_map.insert(f.name.as_str(), ft);
            select_cols.push(format!("\\\"{}\\\"", f.name));
        }

        let mut clauses: Vec<String> = Vec::new();
        let mut binds: Vec<(CTy, String)> = Vec::new();
        let mut order_sql = "ORDER BY \\\"_seq\\\" ASC".to_string();
        let mut limit_expr: Option<String> = None;
        let mut offset_expr: Option<String> = None;

        for arg in filter_args {
            let key = arg.name.as_deref().ok_or(C_LIMIT)?;
            if key == "order_by" {
                let ExprKind::Str(spec) = &arg.value.kind else {
                    return Err(C_LIMIT);
                };
                let (col, dir) = if let Some(rest) = spec.strip_prefix('-') {
                    (rest, "DESC")
                } else {
                    (spec.as_str(), "ASC")
                };
                if !col_map.contains_key(col) {
                    return Err(C_LIMIT);
                }
                order_sql = format!("ORDER BY \\\"{col}\\\" {dir}, \\\"_seq\\\" ASC");
                continue;
            }
            if key == "limit" {
                let (v, _) = self.expr(&arg.value)?;
                limit_expr = Some(v);
                continue;
            }
            if key == "offset" {
                let (v, _) = self.expr(&arg.value)?;
                offset_expr = Some(v);
                continue;
            }
            let (col, op) = if let Some(c) = key.strip_suffix("_contains") {
                (c, "contains")
            } else if let Some(c) = key.strip_suffix("_gte") {
                (c, ">=")
            } else if let Some(c) = key.strip_suffix("_lte") {
                (c, "<=")
            } else if let Some(c) = key.strip_suffix("_gt") {
                (c, ">")
            } else if let Some(c) = key.strip_suffix("_lt") {
                (c, "<")
            } else if let Some(c) = key.strip_suffix("_ne") {
                (c, "!=")
            } else {
                (key, "=")
            };
            let cty = col_map.get(col).ok_or(C_LIMIT)?.clone();
            let (val_c, _) = self.expr(&arg.value)?;
            if op == "contains" {
                clauses.push(format!("LOWER(\\\"{col}\\\") LIKE '%' || LOWER(?) || '%'"));
                binds.push((CTy::Str, val_c));
            } else {
                clauses.push(format!("\\\"{col}\\\" {op} ?"));
                binds.push((cty, val_c));
            }
        }

        let mut sql = format!(
            "SELECT {} FROM \\\"{model_name}\\\"",
            select_cols.join(", ")
        );
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push(' ');
        sql.push_str(&order_sql);
        if first_only {
            sql.push_str(" LIMIT 1");
        } else {
            if let Some(lim) = limit_expr {
                sql.push_str(" LIMIT ?");
                binds.push((CTy::Int, lim));
            } else if offset_expr.is_some() {
                sql.push_str(" LIMIT -1");
            }
            if let Some(off) = offset_expr {
                sql.push_str(" OFFSET ?");
                binds.push((CTy::Int, off));
            }
        }

        let qid = *self.helper_id;
        *self.helper_id += 1;
        let fn_name = format!("ae_db_q{qid}");
        let mut params = vec!["AeArena *__a".to_string()];
        let mut call_args = vec!["__a".to_string()];
        let mut bind_stmts = String::new();
        for (i, (bty, expr_c)) in binds.into_iter().enumerate() {
            let p = format!("b{i}");
            let idx = i + 1;
            params.push(format!("{} {p}", bty.c_type()));
            call_args.push(expr_c);
            match bty {
                CTy::Int => bind_stmts.push_str(&format!("      ae_sqlite.bind_int64(st, {idx}, {p});\n")),
                CTy::Float => bind_stmts.push_str(&format!("      ae_sqlite.bind_double(st, {idx}, {p});\n")),
                CTy::Bool => bind_stmts.push_str(&format!("      ae_sqlite.bind_int64(st, {idx}, {p} ? 1 : 0);\n")),
                CTy::Str => bind_stmts.push_str(&format!(
                    "      ae_sqlite.bind_text(st, {idx}, {p} ? {p} : \"\", -1, AE_SQLITE_TRANSIENT);\n"
                )),
                _ => return Err(C_LIMIT),
            }
        }

        if first_only {
            self.helpers.push_str(&format!(
                "static AeOpt_M_{model_name} {fn_name}({}) {{\n  AeOpt_M_{model_name} out; memset(&out, 0, sizeof(out));\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(rdb, \"{sql}\", -1, &st, NULL) == 0 && st) {{\n{bind_stmts}      if (ae_sqlite.step(st) == 100) {{ out.some = true; out.val = ae_db_read_M_{model_name}(__a, st); }}\n      ae_sqlite.finalize(st);\n    }}\n    return out;\n  }}\n  pthread_mutex_lock(&ae_db_mu);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"{sql}\", -1, &st, NULL) == 0 && st) {{\n{bind_stmts}    if (ae_sqlite.step(st) == 100) {{ out.some = true; out.val = ae_db_read_M_{model_name}(__a, st); }}\n    ae_sqlite.finalize(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return out;\n}}\n",
                params.join(", ")
            ));
            Ok((
                format!("{fn_name}({})", call_args.join(", ")),
                CTy::Option(Box::new(CTy::Model(model_name.to_string()))),
            ))
        } else {
            self.helpers.push_str(&format!(
                "static AeListM_{model_name} {fn_name}({}) {{\n  size_t cap = 16, len = 0;\n  M_{model_name} *tmp = (M_{model_name}*)malloc(cap * sizeof(M_{model_name}));\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(rdb, \"{sql}\", -1, &st, NULL) == 0 && st) {{\n{bind_stmts}      while (ae_sqlite.step(st) == 100) {{\n        if (len == cap) {{ cap *= 2; tmp = (M_{model_name}*)realloc(tmp, cap * sizeof(M_{model_name})); }}\n        tmp[len++] = ae_db_read_M_{model_name}(__a, st);\n      }}\n      ae_sqlite.finalize(st);\n    }}\n  }} else {{\n    pthread_mutex_lock(&ae_db_mu);\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(ae_db, \"{sql}\", -1, &st, NULL) == 0 && st) {{\n{bind_stmts}      while (ae_sqlite.step(st) == 100) {{\n        if (len == cap) {{ cap *= 2; tmp = (M_{model_name}*)realloc(tmp, cap * sizeof(M_{model_name})); }}\n        tmp[len++] = ae_db_read_M_{model_name}(__a, st);\n      }}\n      ae_sqlite.finalize(st);\n    }}\n    pthread_mutex_unlock(&ae_db_mu);\n  }}\n  M_{model_name} *arr = len ? (M_{model_name}*)ae_arena_alloc(__a, len * sizeof(M_{model_name})) : NULL;\n  if (len) memcpy(arr, tmp, len * sizeof(M_{model_name}));\n  free(tmp);\n  return (AeListM_{model_name}){{ arr, len, len }};\n}}\n",
                params.join(", ")
            ));
            Ok((
                format!("{fn_name}({})", call_args.join(", ")),
                CTy::ListModel(model_name.to_string()),
            ))
        }
    }

    fn block(&mut self, block: &Block, ret_tail: bool) -> Result<String, &'static str> {
        let saved = self.locals.clone();
        let mut out = String::new();
        for (pos, stmt) in block.stmts.iter().enumerate() {
            let is_tail = ret_tail && pos + 1 == block.stmts.len();
            match stmt {
                Stmt::Let {
                    name,
                    ty: ann,
                    value,
                    ..
                } => {
                    let (val, mut ty) = self.expr(value)?;
                    if let Some(t) = ann {
                        ty = map_c_ty(t, self.models)?;
                    }
                    let var = self.alloc(name, ty.clone());
                    out.push_str(&format!("  {} {var} = {val};\n", ty.c_type()));
                }
                Stmt::Assign { target, value, .. } => {
                    let ExprKind::Ident(name) = &target.kind else {
                        return Err(C_LIMIT);
                    };
                    let (var, _) = self.locals.get(name.as_str()).ok_or(C_LIMIT)?.clone();
                    let (val, _) = self.expr(value)?;
                    out.push_str(&format!("  {var} = {val};\n"));
                }
                Stmt::While { cond, body, .. } => {
                    let (c, _) = self.expr(cond)?;
                    let b = self.block(body, false)?;
                    out.push_str(&format!("  while ({c}) {{\n{b}  }}\n"));
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    let ExprKind::Binary { left, op, right } = &iter.kind else {
                        return Err(C_LIMIT);
                    };
                    let cmp = match op {
                        BinaryOp::Range => "<",
                        BinaryOp::RangeInclusive => "<=",
                        _ => return Err(C_LIMIT),
                    };
                    let (l, _) = self.expr(left)?;
                    let (r, _) = self.expr(right)?;
                    let saved_for = self.locals.clone();
                    let v = self.alloc(var, CTy::Int);
                    let end_v = format!("__end_{}", self.next_id);
                    self.next_id += 1;
                    let b = self.block(body, false)?;
                    self.locals = saved_for;
                    out.push_str(&format!(
                        "  for (int64_t {v} = ({l}), {end_v} = ({r}); {v} {cmp} {end_v}; ++{v}) {{\n{b}  }}\n"
                    ));
                }
                Stmt::Break(_) => out.push_str("  break;\n"),
                Stmt::Continue(_) => out.push_str("  continue;\n"),
                Stmt::Return { value: Some(v), .. } => {
                    let (val, _) = self.expr(v)?;
                    out.push_str(&format!("  return {val};\n"));
                }
                Stmt::Return { value: None, .. } => out.push_str("  return;\n"),
                Stmt::Expr(e) => match &e.kind {
                    ExprKind::If {
                        cond,
                        then_block,
                        else_block,
                    } => {
                        let (c, _) = self.expr(cond)?;
                        let tb = self.block(then_block, is_tail)?;
                        if let Some(eb) = else_block {
                            let ebs = self.block(eb, is_tail)?;
                            out.push_str(&format!("  if ({c}) {{\n{tb}  }} else {{\n{ebs}  }}\n"));
                        } else {
                            out.push_str(&format!("  if ({c}) {{\n{tb}  }}\n"));
                        }
                    }
                    ExprKind::Match { subject, arms } => {
                        out.push_str(&self.emit_match_stmt(subject, arms, is_tail)?);
                    }
                    _ => {
                        let (val, ty) = self.expr(e)?;
                        if is_tail && ty != CTy::Void {
                            out.push_str(&format!("  return {val};\n"));
                        } else {
                            out.push_str(&format!("  {val};\n"));
                        }
                    }
                },
                _ => return Err(C_LIMIT),
            }
        }
        self.locals = saved;
        Ok(out)
    }

    fn expr(&mut self, expr: &Expr) -> Result<(String, CTy), &'static str> {
        match &expr.kind {
            ExprKind::Int(n) => Ok((format!("((int64_t){n}LL)"), CTy::Int)),
            ExprKind::Float(f) => {
                let s = format!("{f:?}");
                let lit = if s.contains('.') || s.contains('e') || s.contains('E') {
                    s
                } else {
                    format!("{s}.0")
                };
                Ok((format!("((double){lit})"), CTy::Float))
            }
            ExprKind::Bool(b) => Ok((if *b { "true" } else { "false" }.into(), CTy::Bool)),
            ExprKind::Str(s) => Ok((c_escape(s), CTy::Str)),
            ExprKind::Ident(n) => {
                if n == "none" || n == "None" {
                    if let Some(CTy::Option(inner)) = &self.expected_ret {
                        let ot = CTy::Option(inner.clone());
                        return Ok((format!("(({}){{ .some = false }})", ot.c_type()), ot));
                    }
                    return Err(C_LIMIT);
                }
                self.locals.get(n.as_str()).cloned().ok_or(C_LIMIT)
            }
            ExprKind::List(items) => {
                if items.is_empty() {
                    return Ok(("(AeListI64){NULL, 0, 0}".into(), CTy::ListInt));
                }
                let mut vals = Vec::with_capacity(items.len());
                let mut first_ty: Option<CTy> = None;
                let mut is_float = false;
                for item in items {
                    let (v, t) = self.expr(item)?;
                    if t == CTy::Float {
                        is_float = true;
                    }
                    if first_ty.is_none() {
                        first_ty = Some(t);
                    }
                    vals.push(v);
                }
                if is_float {
                    Ok((
                        format!(
                            "ae_list_f64_from(__a, (const double[]){{{}}}, {})",
                            vals.join(", "),
                            vals.len()
                        ),
                        CTy::ListFloat,
                    ))
                } else if matches!(first_ty, Some(CTy::Str)) {
                    Ok((
                        format!(
                            "ae_list_str_from(__a, (const char*[]){{{}}}, {})",
                            vals.join(", "),
                            vals.len()
                        ),
                        CTy::ListStr,
                    ))
                } else {
                    Ok((
                        format!(
                            "ae_list_i64_from(__a, (const int64_t[]){{{}}}, {})",
                            vals.join(", "),
                            vals.len()
                        ),
                        CTy::ListInt,
                    ))
                }
            }
            ExprKind::Field { object, field } => {
                if let ExprKind::Ident(root) = &object.kind {
                    if root == "auth" && field == "admin" {
                        return Ok((
                            "(ae_tls_user.valid && strcmp(ae_tls_user.role, \"admin\") == 0)"
                                .into(),
                            CTy::Bool,
                        ));
                    }
                }
                if let ExprKind::Field {
                    object: inner_obj,
                    field: inner_field,
                } = &object.kind
                {
                    if matches!(&inner_obj.kind, ExprKind::Ident(r) if r == "auth")
                        && inner_field == "user"
                    {
                        return match field.as_str() {
                            "id" => Ok((
                                "(ae_tls_user.valid ? ae_tls_user.id : \"\")".into(),
                                CTy::Str,
                            )),
                            "role" => Ok((
                                "(ae_tls_user.valid ? ae_tls_user.role : \"\")".into(),
                                CTy::Str,
                            )),
                            _ => Err(C_LIMIT),
                        };
                    }
                }
                let (obj, ty) = self.expr(object)?;
                match ty {
                    CTy::Model(mname) => {
                        let m = self.models.get(mname.as_str()).ok_or(C_LIMIT)?;
                        let f = m.fields.iter().find(|f| f.name == *field).ok_or(C_LIMIT)?;
                        let fty = map_c_ty(&f.ty, self.models)?;
                        Ok((format!("({obj}).f_{field}"), fty))
                    }
                    _ => Err(C_LIMIT),
                }
            }
            ExprKind::Index { object, index } => {
                let (obj, ty) = self.expr(object)?;
                let (idx, _) = self.expr(index)?;
                match ty {
                    CTy::ListInt => Ok((format!("({obj}).data[{idx}]"), CTy::Int)),
                    CTy::ListFloat => Ok((format!("({obj}).data[{idx}]"), CTy::Float)),
                    CTy::ListStr => Ok((format!("({obj}).data[{idx}]"), CTy::Str)),
                    CTy::ListModel(m) => Ok((format!("({obj}).data[{idx}]"), CTy::Model(m))),
                    _ => Err(C_LIMIT),
                }
            }
            ExprKind::Unary { op, expr } => {
                let (v, ty) = self.expr(expr)?;
                match op {
                    UnaryOp::Neg => Ok((format!("(-({v}))"), ty)),
                    UnaryOp::Not => Ok((format!("(!({v}))"), CTy::Bool)),
                }
            }
            ExprKind::Binary { left, op, right } => {
                let (l, lt) = self.expr(left)?;
                let (r, rt) = self.expr(right)?;
                let res_num = if lt == CTy::Float || rt == CTy::Float {
                    CTy::Float
                } else {
                    CTy::Int
                };
                match op {
                    BinaryOp::Add if lt == CTy::Str || rt == CTy::Str => {
                        let ls = c_to_str(&l, &lt);
                        let rs = c_to_str(&r, &rt);
                        Ok((format!("ae_str_cat(__a, {ls}, {rs})"), CTy::Str))
                    }
                    BinaryOp::Add => Ok((format!("(({l}) + ({r}))"), res_num)),
                    BinaryOp::Sub => Ok((format!("(({l}) - ({r}))"), res_num)),
                    BinaryOp::Mul => Ok((format!("(({l}) * ({r}))"), res_num)),
                    BinaryOp::Div => Ok((format!("(({l}) / ({r}))"), res_num)),
                    BinaryOp::Mod => Ok((format!("(({l}) % ({r}))"), CTy::Int)),
                    BinaryOp::Eq if lt == CTy::Str && rt == CTy::Str => {
                        Ok((format!("(strcmp({l}, {r}) == 0)"), CTy::Bool))
                    }
                    BinaryOp::Neq if lt == CTy::Str && rt == CTy::Str => {
                        Ok((format!("(strcmp({l}, {r}) != 0)"), CTy::Bool))
                    }
                    BinaryOp::Lt if lt == CTy::Str && rt == CTy::Str => {
                        Ok((format!("(strcmp({l}, {r}) < 0)"), CTy::Bool))
                    }
                    BinaryOp::LtEq if lt == CTy::Str && rt == CTy::Str => {
                        Ok((format!("(strcmp({l}, {r}) <= 0)"), CTy::Bool))
                    }
                    BinaryOp::Gt if lt == CTy::Str && rt == CTy::Str => {
                        Ok((format!("(strcmp({l}, {r}) > 0)"), CTy::Bool))
                    }
                    BinaryOp::GtEq if lt == CTy::Str && rt == CTy::Str => {
                        Ok((format!("(strcmp({l}, {r}) >= 0)"), CTy::Bool))
                    }
                    BinaryOp::Eq => Ok((format!("(({l}) == ({r}))"), CTy::Bool)),
                    BinaryOp::Neq => Ok((format!("(({l}) != ({r}))"), CTy::Bool)),
                    BinaryOp::Lt => Ok((format!("(({l}) < ({r}))"), CTy::Bool)),
                    BinaryOp::LtEq => Ok((format!("(({l}) <= ({r}))"), CTy::Bool)),
                    BinaryOp::Gt => Ok((format!("(({l}) > ({r}))"), CTy::Bool)),
                    BinaryOp::GtEq => Ok((format!("(({l}) >= ({r}))"), CTy::Bool)),
                    BinaryOp::And => Ok((format!("(({l}) && ({r}))"), CTy::Bool)),
                    BinaryOp::Or => Ok((format!("(({l}) || ({r}))"), CTy::Bool)),
                    BinaryOp::Range | BinaryOp::RangeInclusive => Err(C_LIMIT),
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let (c, _) = self.expr(cond)?;
                let Some(eb) = else_block else {
                    return Err(C_LIMIT);
                };
                if then_block.stmts.len() == 1 && eb.stmts.len() == 1 {
                    if let (Stmt::Expr(te), Stmt::Expr(ee)) = (&then_block.stmts[0], &eb.stmts[0]) {
                        let (tv, tt) = self.expr(te)?;
                        let (ev, _) = self.expr(ee)?;
                        return Ok((format!("(({c}) ? ({tv}) : ({ev}))"), tt));
                    }
                }
                Err(C_LIMIT)
            }
            ExprKind::Template(parts) => {
                let mut acc = c_escape("");
                for part in parts {
                    let piece = match part {
                        TemplatePart::Literal(s) => c_escape(s),
                        TemplatePart::Expr(e) => {
                            let (v, t) = self.expr(e)?;
                            c_to_str(&v, &t)
                        }
                    };
                    if acc == "\"\"" {
                        acc = piece;
                    } else {
                        acc = format!("ae_str_cat(__a, {acc}, {piece})");
                    }
                }
                Ok((acc, CTy::Str))
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Field { object, field } = &callee.kind {
                    if let ExprKind::Ident(m) = &object.kind {
                        if m == "db" {
                            let model_name = match args.first().map(|a| &a.value.kind) {
                                Some(ExprKind::Str(mn) | ExprKind::Ident(mn))
                                    if self.models.contains_key(mn.as_str()) =>
                                {
                                    mn.clone()
                                }
                                _ => return Err(C_LIMIT),
                            };
                            return match field.as_str() {
                                "save" | "insert" | "upsert" if args.len() == 2 => {
                                    let (rec, _) = self.expr(&args[1].value)?;
                                    Ok((
                                        format!("ae_db_save_M_{model_name}(__a, {rec})"),
                                        CTy::Model(model_name),
                                    ))
                                }
                                "update" if args.len() == 3 => {
                                    let (rec, _) = self.expr(&args[2].value)?;
                                    Ok((
                                        format!("ae_db_save_M_{model_name}(__a, {rec})"),
                                        CTy::Model(model_name),
                                    ))
                                }
                                "find" | "get" if args.len() == 2 => {
                                    let (idv, _) = self.expr(&args[1].value)?;
                                    Ok((
                                        format!("ae_db_get_M_{model_name}(__a, {idv})"),
                                        CTy::Option(Box::new(CTy::Model(model_name))),
                                    ))
                                }
                                "all" if args.len() == 1 => Ok((
                                    format!("ae_db_all_M_{model_name}(__a)"),
                                    CTy::ListModel(model_name),
                                )),
                                "where" if !args.is_empty() => {
                                    self.emit_db_where(&model_name, &args[1..], false)
                                }
                                "first" if !args.is_empty() => {
                                    self.emit_db_where(&model_name, &args[1..], true)
                                }
                                "delete" if args.len() == 2 => {
                                    let (idv, _) = self.expr(&args[1].value)?;
                                    Ok((format!("ae_db_delete_M_{model_name}({idv})"), CTy::Bool))
                                }
                                "count" if args.len() == 1 => {
                                    Ok((format!("ae_db_count_M_{model_name}()"), CTy::Int))
                                }
                                "exists" if args.len() == 2 => {
                                    let (idv, _) = self.expr(&args[1].value)?;
                                    Ok((format!("ae_db_exists_M_{model_name}({idv})"), CTy::Bool))
                                }
                                _ => Err(C_LIMIT),
                            };
                        }
                        if m == "auth" && field == "issue_token" {
                            let mut vals = Vec::new();
                            for a in args {
                                vals.push(self.expr(&a.value)?);
                            }
                            return match vals.len() {
                                1 => Ok((
                                    format!(
                                        "ae_auth_issue_token(__a, {}, \"user\", 604800000LL)",
                                        vals[0].0
                                    ),
                                    CTy::Str,
                                )),
                                2 => Ok((
                                    format!(
                                        "ae_auth_issue_token(__a, {}, {}, 604800000LL)",
                                        vals[0].0, vals[1].0
                                    ),
                                    CTy::Str,
                                )),
                                3 => Ok((
                                    format!(
                                        "ae_auth_issue_token(__a, {}, {}, {})",
                                        vals[0].0, vals[1].0, vals[2].0
                                    ),
                                    CTy::Str,
                                )),
                                _ => Err(C_LIMIT),
                            };
                        }
                        if m == "net" && field == "dns" && args.len() == 1 {
                            let (host, _) = self.expr(&args[0].value)?;
                            return Ok((
                                format!("ae_net_dns(__a, {host})"),
                                CTy::Result(Box::new(CTy::ListStr)),
                            ));
                        }
                        if m == "http" {
                            let mut vals = Vec::new();
                            for a in args {
                                vals.push(self.expr(&a.value)?);
                            }
                            return match field.as_str() {
                                "header" if vals.len() == 1 => Ok((
                                    format!("ae_http_header(__a, {})", vals[0].0),
                                    CTy::Option(Box::new(CTy::Str)),
                                )),
                                "cookie" if vals.len() == 1 => Ok((
                                    format!("ae_http_cookie(__a, {})", vals[0].0),
                                    CTy::Option(Box::new(CTy::Str)),
                                )),
                                "ctx" if vals.len() == 1 => Ok((
                                    format!("ae_http_ctx({})", vals[0].0),
                                    CTy::Option(Box::new(CTy::Str)),
                                )),
                                "set_ctx" if vals.len() == 2 => Ok((
                                    format!(
                                        "ae_http_set_ctx(__a, {}, {})",
                                        vals[0].0,
                                        c_to_str(&vals[1].0, &vals[1].1)
                                    ),
                                    CTy::Void,
                                )),
                                "set_response_header" if vals.len() == 2 => Ok((
                                    format!(
                                        "ae_http_set_response_header(__a, {}, {})",
                                        vals[0].0,
                                        c_to_str(&vals[1].0, &vals[1].1)
                                    ),
                                    CTy::Void,
                                )),
                                "set_cookie" if vals.len() == 2 || vals.len() == 3 => {
                                    let opts = if vals.len() == 3 {
                                        vals[2].0.as_str()
                                    } else {
                                        "NULL"
                                    };
                                    Ok((
                                        format!(
                                            "ae_http_set_cookie(__a, {}, {}, {opts})",
                                            vals[0].0,
                                            c_to_str(&vals[1].0, &vals[1].1)
                                        ),
                                        CTy::Void,
                                    ))
                                }
                                "method" if vals.is_empty() => {
                                    Ok(("ae_http_method()".into(), CTy::Str))
                                }
                                "path" if vals.is_empty() => {
                                    Ok(("ae_http_path()".into(), CTy::Str))
                                }
                                "ip" if vals.is_empty() => Ok(("ae_http_ip(__a)".into(), CTy::Str)),
                                _ => Err(C_LIMIT),
                            };
                        }
                        if m == "log" && matches!(field.as_str(), "info" | "warn" | "error") {
                            let mut vals = Vec::new();
                            for a in args {
                                vals.push(self.expr(&a.value)?);
                            }
                            if vals.len() == 1 {
                                let s = c_to_str(&vals[0].0, &vals[0].1);
                                return Ok((
                                    format!("fprintf(stderr, \"[{field}] %s\\n\", {s})"),
                                    CTy::Void,
                                ));
                            } else if vals.len() == 2 {
                                let s0 = c_to_str(&vals[0].0, &vals[0].1);
                                let s1 = c_to_str(&vals[1].0, &vals[1].1);
                                return Ok((
                                    format!("fprintf(stderr, \"[{field}] %s %s\\n\", {s0}, {s1})"),
                                    CTy::Void,
                                ));
                            }
                            return Err(C_LIMIT);
                        }
                        if m == "math" {
                            let mut vals = Vec::new();
                            for a in args {
                                vals.push(self.expr(&a.value)?);
                            }
                            return match field.as_str() {
                                "sqrt" if vals.len() == 1 => {
                                    Ok((format!("sqrt((double)({}))", vals[0].0), CTy::Float))
                                }
                                "abs" if vals.len() == 1 => {
                                    if vals[0].1 == CTy::Float {
                                        Ok((format!("fabs({})", vals[0].0), CTy::Float))
                                    } else {
                                        Ok((format!("llabs({})", vals[0].0), CTy::Int))
                                    }
                                }
                                _ => Err(C_LIMIT),
                            };
                        }
                        let svc_key = format!("{m}.{field}");
                        if let Some((cname, ret)) = self.functions.get(&svc_key) {
                            let mut cargs = vec!["__a".to_string()];
                            for a in args {
                                cargs.push(self.expr(&a.value)?.0);
                            }
                            return Ok((format!("{cname}({})", cargs.join(", ")), ret.clone()));
                        }
                    }
                    let (obj, ty) = self.expr(object)?;
                    // Simple non-capturing `list.map((row) => fn(row))` on List<Model>
                    if field == "map" && args.len() == 1 {
                        if let (CTy::ListModel(in_m), ExprKind::Lambda { params, body }) =
                            (&ty, &args[0].value.kind)
                        {
                            if params.len() == 1 {
                                let saved = self.locals.clone();
                                self.locals.clear();
                                self.locals.insert(
                                    params[0].clone(),
                                    ("__el".to_string(), CTy::Model(in_m.clone())),
                                );
                                let body_res = self.expr(body);
                                self.locals = saved;
                                if let Ok((body_c, CTy::Model(out_m))) = body_res {
                                    let hid = *self.helper_id;
                                    *self.helper_id += 1;
                                    let fname = format!("ae_map_{hid}");
                                    self.helpers.push_str(&format!(
                                        "static AeListM_{out_m} {fname}(AeArena *__a, AeListM_{in_m} xs) {{\n  M_{out_m} *out = xs.len ? (M_{out_m}*)ae_arena_alloc(__a, xs.len * sizeof(M_{out_m})) : NULL;\n  for (size_t i = 0; i < xs.len; ++i) {{ M_{in_m} __el = xs.data[i]; out[i] = {body_c}; }}\n  return (AeListM_{out_m}){{ out, xs.len, xs.len }};\n}}\n"
                                    ));
                                    return Ok((
                                        format!("{fname}(__a, {obj})"),
                                        CTy::ListModel(out_m),
                                    ));
                                }
                            }
                        }
                    }
                    return match (ty, field.as_str()) {
                        (
                            CTy::ListInt | CTy::ListFloat | CTy::ListStr | CTy::ListModel(_),
                            "len",
                        ) if args.is_empty() => Ok((format!("((int64_t)({obj}).len)"), CTy::Int)),
                        (
                            CTy::ListInt | CTy::ListFloat | CTy::ListStr | CTy::ListModel(_),
                            "is_empty",
                        ) if args.is_empty() => Ok((format!("(({obj}).len == 0)"), CTy::Bool)),
                        (CTy::ListInt, "sum") if args.is_empty() => {
                            Ok((format!("ae_sum_i64(({obj}).data, ({obj}).len)"), CTy::Int))
                        }
                        (CTy::ListFloat, "sum") if args.is_empty() => {
                            Ok((format!("ae_sum_f64(({obj}).data, ({obj}).len)"), CTy::Float))
                        }
                        (CTy::Str, "len") if args.is_empty() => {
                            Ok((format!("((int64_t)strlen({obj}))"), CTy::Int))
                        }
                        (CTy::Str, "trim") if args.is_empty() => {
                            Ok((format!("ae_str_trim(__a, {obj})"), CTy::Str))
                        }
                        (CTy::Str, "toLowerCase" | "to_lower") if args.is_empty() => {
                            Ok((format!("ae_str_lower(__a, {obj})"), CTy::Str))
                        }
                        (CTy::Str, "includes" | "contains") if args.len() == 1 => {
                            let (needle, _) = self.expr(&args[0].value)?;
                            Ok((format!("(strstr({obj}, {needle}) != NULL)"), CTy::Bool))
                        }
                        (CTy::Str, "is_empty") if args.is_empty() => {
                            Ok((format!("(({obj})[0] == '\\0')"), CTy::Bool))
                        }
                        (CTy::Option(_), "is_some") if args.is_empty() => {
                            Ok((format!("(({obj}).some)"), CTy::Bool))
                        }
                        (CTy::Option(_), "is_none") if args.is_empty() => {
                            Ok((format!("(!({obj}).some)"), CTy::Bool))
                        }
                        (CTy::Option(inner), "ok_or") if args.len() == 1 => {
                            let (msg, _) = self.expr(&args[0].value)?;
                            let suf = inner.tag_suffix()?;
                            Ok((
                                format!("ae_opt_to_res_{suf}({obj}, {msg})"),
                                CTy::Result(inner),
                            ))
                        }
                        (CTy::Option(inner), "unwrap_or") if args.len() == 1 => {
                            let (def, _) = self.expr(&args[0].value)?;
                            let suf = inner.tag_suffix()?;
                            Ok((format!("ae_opt_unwrap_{suf}({obj}, {def})"), *inner))
                        }
                        _ => Err(C_LIMIT),
                    };
                }

                let ExprKind::Ident(n) = &callee.kind else {
                    return Err(C_LIMIT);
                };

                if n == "uid" && args.is_empty() {
                    return Ok(("ae_uid(__a)".into(), CTy::Str));
                }
                if n == "now" && args.is_empty() {
                    return Ok(("ae_now_ms()".into(), CTy::Int));
                }

                if let Some(m) = self.models.get(n.as_str()) {
                    let mut by_name: HashMap<String, String> = HashMap::new();
                    for (pos, a) in args.iter().enumerate() {
                        let fname = a
                            .name
                            .clone()
                            .or_else(|| m.fields.get(pos).map(|f| f.name.clone()))
                            .ok_or(C_LIMIT)?;
                        let fty = m
                            .fields
                            .iter()
                            .find(|f| f.name == fname)
                            .and_then(|f| map_c_ty(&f.ty, self.models).ok());
                        let prev = self.expected_ret.clone();
                        if let Some(t) = fty {
                            self.expected_ret = Some(t);
                        }
                        let val_res = self.expr(&a.value);
                        self.expected_ret = prev;
                        let (v, _) = val_res?;
                        by_name.insert(fname, v);
                    }
                    let mut inits = Vec::with_capacity(m.fields.len());
                    for f in &m.fields {
                        let v = if let Some(given) = by_name.remove(&f.name) {
                            given
                        } else if let Some(def) = &f.default {
                            let fty = map_c_ty(&f.ty, self.models)?;
                            let prev = self.expected_ret.replace(fty);
                            let res = self.expr(def);
                            self.expected_ret = prev;
                            res?.0
                        } else if f.name == "id" && f.ty.name == "String" {
                            "\"\"".to_string()
                        } else {
                            return Err(C_LIMIT);
                        };
                        inits.push(format!(".f_{} = {v}", f.name));
                    }
                    return Ok((
                        format!("((M_{}){{ {} }})", m.name, inits.join(", ")),
                        CTy::Model(m.name.clone()),
                    ));
                }

                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.expr(&a.value)?);
                }

                if (n == "ok" || n == "Ok") && vals.len() == 1 {
                    let (v, ty) = vals.into_iter().next().unwrap();
                    let rt = CTy::Result(Box::new(ty));
                    return Ok((
                        format!(
                            "(({}){{ .ok = true, .val = ({v}), .err = NULL }})",
                            rt.c_type()
                        ),
                        rt,
                    ));
                }
                if (n == "err" || n == "Err") && vals.len() == 1 {
                    let (msg, _) = vals.into_iter().next().unwrap();
                    if let Some(rt @ CTy::Result(_)) = &self.expected_ret {
                        return Ok((
                            format!("(({}){{ .ok = false, .err = ({msg}) }})", rt.c_type()),
                            rt.clone(),
                        ));
                    }
                    return Err(C_LIMIT);
                }
                if (n == "some" || n == "Some") && vals.len() == 1 {
                    let (v, ty) = vals.into_iter().next().unwrap();
                    let ot = CTy::Option(Box::new(ty));
                    return Ok((
                        format!("(({}){{ .some = true, .val = ({v}) }})", ot.c_type()),
                        ot,
                    ));
                }

                if n == "print" && vals.len() == 1 {
                    let (v, ty) = &vals[0];
                    return match ty {
                        CTy::Int => {
                            Ok((format!("printf(\"%lld\\n\", (long long)({v}))"), CTy::Void))
                        }
                        CTy::Float => Ok((format!("printf(\"%g\\n\", (double)({v}))"), CTy::Void)),
                        CTy::Bool => Ok((format!("puts(({v}) ? \"true\" : \"false\")"), CTy::Void)),
                        CTy::Str => Ok((format!("puts({v})"), CTy::Void)),
                        _ => Err(C_LIMIT),
                    };
                }
                if n == "len" && vals.len() == 1 {
                    return match vals[0].1 {
                        CTy::Str => Ok((format!("((int64_t)strlen({}))", vals[0].0), CTy::Int)),
                        CTy::ListInt | CTy::ListFloat | CTy::ListStr | CTy::ListModel(_) => {
                            Ok((format!("((int64_t)({}).len)", vals[0].0), CTy::Int))
                        }
                        _ => Err(C_LIMIT),
                    };
                }

                let (cname, ret) = self.functions.get(n.as_str()).ok_or(C_LIMIT)?;
                let mut cargs = vec!["__a".to_string()];
                cargs.extend(vals.into_iter().map(|(v, _)| v));
                Ok((format!("{cname}({})", cargs.join(", ")), ret.clone()))
            }
            _ => Err(C_LIMIT),
        }
    }
}

fn c_to_str(val: &str, ty: &CTy) -> String {
    match ty {
        CTy::Str => val.to_string(),
        CTy::Int => format!("ae_i64_to_str(__a, {val})"),
        CTy::Float => format!("ae_f64_to_str(__a, {val})"),
        CTy::Bool => format!("(({val}) ? \"true\" : \"false\")"),
        _ => "\"\"".to_string(),
    }
}

pub fn build_c(program: &Program, out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let source = emit_c(program)?;
    let dir = out_dir.join("c");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let c_path = dir.join("main.c");
    fs::write(&c_path, &source).map_err(|e| e.to_string())?;
    let mut artifacts = vec![c_path.clone()];

    let bin_name = format!("main{}", std::env::consts::EXE_SUFFIX);
    let bin_path = dir.join(&bin_name);
    let compiler = if Command::new("clang").arg("--version").output().is_ok() {
        Some("clang")
    } else if Command::new("cc").arg("--version").output().is_ok() {
        Some("cc")
    } else {
        None
    };

    if let Some(cc) = compiler {
        let mut cmd = Command::new(cc);
        cmd.arg("-std=c11")
            .arg("-O3")
            .arg("-ffunction-sections")
            .arg("-fdata-sections");
        if cfg!(target_arch = "aarch64") || cfg!(target_arch = "x86_64") {
            cmd.arg("-march=native");
        }
        cmd.arg(&c_path).arg("-o").arg(&bin_path).arg("-lm");
        if cfg!(unix) {
            cmd.arg("-pthread").arg("-ldl");
        }
        if cfg!(target_os = "macos") {
            cmd.arg("-Wl,-dead_strip");
        } else if cfg!(target_os = "linux") {
            cmd.arg("-Wl,--gc-sections").arg("-s");
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Failed invoking {cc}: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "C compilation failed:\n{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        if cfg!(target_os = "macos") {
            let _ = Command::new("strip").arg("-x").arg(&bin_path).status();
        }
        artifacts.push(bin_path);
    }

    Ok(artifacts)
}

const C_PRELUDE: &str = r#"/* Generated by Orkalio C11 + LLVM Full-Stack Native Backend */
#ifdef __APPLE__
#define _DARWIN_C_SOURCE 1
#endif
#ifdef __linux__
#define _GNU_SOURCE 1
#endif
#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <ctype.h>
#include <math.h>
#include <time.h>
#include <netdb.h>
#include <arpa/inet.h>

static uint64_t ae_db_write_gen = 0;
static uint64_t ae_uid_seq = 0;
static uint64_t ae_stat_requests = 0;
static uint64_t ae_stat_errors = 0;
static uint64_t ae_stat_cache_hits = 0;
static uint64_t ae_stat_cache_misses = 0;
static uint64_t ae_stat_rate_limited = 0;
static uint64_t ae_stat_db_writes = 0;
static uint64_t ae_stat_idle_closed = 0;

typedef struct {
  bool valid;
  char id[128];
  char role[32];
} AeAuthUser;
static _Thread_local AeAuthUser ae_tls_user;
static uint8_t ae_auth_secret[128];
static size_t ae_auth_secret_len = 0;

static inline int64_t ae_now_ms(void) {
  struct timespec ts;
  clock_gettime(CLOCK_REALTIME, &ts);
  return (int64_t)ts.tv_sec * 1000LL + (int64_t)(ts.tv_nsec / 1000000L);
}

static inline uint32_t ae_rotr32(uint32_t x, unsigned n) { return (x >> n) | (x << (32u - n)); }

static void ae_sha256(const uint8_t *data, size_t len, uint8_t out[32]) {
  static const uint32_t k[64] = {
    0x428a2f98u,0x71374491u,0xb5c0fbcfu,0xe9b5dba5u,0x3956c25bu,0x59f111f1u,0x923f82a4u,0xab1c5ed5u,
    0xd807aa98u,0x12835b01u,0x243185beu,0x550c7dc3u,0x72be5d74u,0x80deb1feu,0x9bdc06a7u,0xc19bf174u,
    0xe49b69c1u,0xefbe4786u,0x0fc19dc6u,0x240ca1ccu,0x2de92c6fu,0x4a7484aau,0x5cb0a9dcu,0x76f988dau,
    0x983e5152u,0xa831c66du,0xb00327c8u,0xbf597fc7u,0xc6e00bf3u,0xd5a79147u,0x06ca6351u,0x14292967u,
    0x27b70a85u,0x2e1b2138u,0x4d2c6dfcu,0x53380d13u,0x650a7354u,0x766a0abbu,0x81c2c92eu,0x92722c85u,
    0xa2bfe8a1u,0xa81a664bu,0xc24b8b70u,0xc76c51a3u,0xd192e819u,0xd6990624u,0xf40e3585u,0x106aa070u,
    0x19a4c116u,0x1e376c08u,0x2748774cu,0x34b0bcb5u,0x391c0cb3u,0x4ed8aa4au,0x5b9cca4fu,0x682e6ff3u,
    0x748f82eeu,0x78a5636fu,0x84c87814u,0x8cc70208u,0x90befffau,0xa4506cebu,0xbef9a3f7u,0xc67178f2u
  };
  uint32_t h[8] = {
    0x6a09e667u,0xbb67ae85u,0x3c6ef372u,0xa54ff53au,0x510e527fu,0x9b05688cu,0x1f83d9abu,0x5be0cd19u
  };
  size_t total = ((len + 9 + 63) / 64) * 64;
  uint8_t stack_buf[512];
  uint8_t *msg = total <= sizeof(stack_buf) ? stack_buf : (uint8_t*)malloc(total);
  memcpy(msg, data, len);
  msg[len] = 0x80;
  memset(msg + len + 1, 0, total - len - 9);
  uint64_t bits = (uint64_t)len * 8u;
  for (int i = 0; i < 8; ++i) msg[total - 1 - i] = (uint8_t)(bits >> (i * 8));
  for (size_t off = 0; off < total; off += 64) {
    uint32_t w[64];
    for (int i = 0; i < 16; ++i) {
      const uint8_t *p = msg + off + i * 4;
      w[i] = ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3];
    }
    for (int i = 16; i < 64; ++i) {
      uint32_t s0 = ae_rotr32(w[i-15], 7) ^ ae_rotr32(w[i-15], 18) ^ (w[i-15] >> 3);
      uint32_t s1 = ae_rotr32(w[i-2], 17) ^ ae_rotr32(w[i-2], 19) ^ (w[i-2] >> 10);
      w[i] = w[i-16] + s0 + w[i-7] + s1;
    }
    uint32_t a=h[0], b=h[1], c=h[2], d=h[3], e=h[4], f=h[5], g=h[6], hh=h[7];
    for (int i = 0; i < 64; ++i) {
      uint32_t S1 = ae_rotr32(e, 6) ^ ae_rotr32(e, 11) ^ ae_rotr32(e, 25);
      uint32_t ch = (e & f) ^ ((~e) & g);
      uint32_t t1 = hh + S1 + ch + k[i] + w[i];
      uint32_t S0 = ae_rotr32(a, 2) ^ ae_rotr32(a, 13) ^ ae_rotr32(a, 22);
      uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
      uint32_t t2 = S0 + maj;
      hh = g; g = f; f = e; e = d + t1; d = c; c = b; b = a; a = t1 + t2;
    }
    h[0]+=a; h[1]+=b; h[2]+=c; h[3]+=d; h[4]+=e; h[5]+=f; h[6]+=g; h[7]+=hh;
  }
  if (msg != stack_buf) free(msg);
  for (int i = 0; i < 8; ++i) {
    out[i*4+0] = (uint8_t)(h[i] >> 24);
    out[i*4+1] = (uint8_t)(h[i] >> 16);
    out[i*4+2] = (uint8_t)(h[i] >> 8);
    out[i*4+3] = (uint8_t)(h[i]);
  }
}

static void ae_hmac_sha256(const uint8_t *key, size_t klen, const uint8_t *msg, size_t mlen, uint8_t out[32]) {
  uint8_t kblk[64];
  memset(kblk, 0, sizeof(kblk));
  if (klen > 64) { ae_sha256(key, klen, kblk); } else { memcpy(kblk, key, klen); }
  uint8_t ipad[64], opad[64];
  for (int i = 0; i < 64; ++i) { ipad[i] = kblk[i] ^ 0x36; opad[i] = kblk[i] ^ 0x5c; }
  uint8_t stack_in[576];
  uint8_t *inbuf = (64 + mlen) <= sizeof(stack_in) ? stack_in : (uint8_t*)malloc(64 + mlen);
  memcpy(inbuf, ipad, 64);
  memcpy(inbuf + 64, msg, mlen);
  uint8_t inner[32];
  ae_sha256(inbuf, 64 + mlen, inner);
  if (inbuf != stack_in) free(inbuf);
  uint8_t obuf[96];
  memcpy(obuf, opad, 64);
  memcpy(obuf + 64, inner, 32);
  ae_sha256(obuf, 96, out);
}

static size_t ae_b64url_encode(const uint8_t *in, size_t len, char *out) {
  static const char T[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  size_t j = 0;
  for (size_t i = 0; i < len; i += 3) {
    uint32_t v = ((uint32_t)in[i]) << 16;
    if (i + 1 < len) v |= ((uint32_t)in[i + 1]) << 8;
    if (i + 2 < len) v |= (uint32_t)in[i + 2];
    out[j++] = T[(v >> 18) & 63];
    out[j++] = T[(v >> 12) & 63];
    if (i + 1 < len) out[j++] = T[(v >> 6) & 63];
    if (i + 2 < len) out[j++] = T[v & 63];
  }
  out[j] = '\0';
  return j;
}

static int ae_b64url_val(char c) {
  if (c >= 'A' && c <= 'Z') return c - 'A';
  if (c >= 'a' && c <= 'z') return c - 'a' + 26;
  if (c >= '0' && c <= '9') return c - '0' + 52;
  if (c == '-' || c == '+') return 62;
  if (c == '_' || c == '/') return 63;
  return -1;
}

static size_t ae_b64url_decode(const char *in, size_t len, uint8_t *out, size_t cap) {
  size_t j = 0;
  uint32_t val = 0;
  int bits = 0;
  for (size_t i = 0; i < len; ++i) {
    if (in[i] == '=') break;
    int v = ae_b64url_val(in[i]);
    if (v < 0) return 0;
    val = (val << 6) | (uint32_t)v;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      if (j + 1 >= cap) return 0;
      out[j++] = (uint8_t)((val >> bits) & 0xFF);
    }
  }
  out[j] = '\0';
  return j;
}

static void ae_auth_init(void) {
  if (ae_auth_secret_len > 0) return;
  const char *s = getenv("ORKALIO_AUTH_SECRET");
  if (!s || !*s) s = getenv("AETHER_AUTH_SECRET");
  if (s && *s) {
    size_t n = strlen(s);
    if (n > sizeof(ae_auth_secret)) n = sizeof(ae_auth_secret);
    memcpy(ae_auth_secret, s, n);
    ae_auth_secret_len = n;
    return;
  }
  FILE *f = fopen("/dev/urandom", "rb");
  if (f && fread(ae_auth_secret, 1, 32, f) == 32) {
    ae_auth_secret_len = 32;
    fclose(f);
    return;
  }
  if (f) fclose(f);
  memcpy(ae_auth_secret, "orkalio-ephemeral-secret-key-012", 32);
  ae_auth_secret_len = 32;
}

static inline bool ae_ct_eq(const char *a, const char *b, size_t n) {
  unsigned char diff = 0;
  for (size_t i = 0; i < n; ++i) diff |= (unsigned char)(a[i] ^ b[i]);
  return diff == 0;
}

typedef struct {
  uint8_t *buf;
  size_t cap;
  size_t off;
} AeArena;

static inline void ae_arena_init(AeArena *a, size_t cap) {
  a->buf = (uint8_t*)malloc(cap);
  a->cap = a->buf ? cap : 0;
  a->off = 0;
}
static inline void ae_arena_reset(AeArena *a) { a->off = 0; }
static inline void ae_arena_free(AeArena *a) { free(a->buf); a->buf = NULL; a->cap = a->off = 0; }
static inline void *ae_arena_alloc(AeArena *a, size_t n) {
  size_t aligned = (n + 7u) & ~7u;
  if (a->off + aligned <= a->cap) {
    void *p = a->buf + a->off;
    a->off += aligned;
    return p;
  }
  return malloc(n ? n : 1);
}

typedef struct { int64_t *data; size_t len; size_t cap; } AeListI64;
typedef struct { double  *data; size_t len; size_t cap; } AeListF64;
typedef struct { const char **data; size_t len; size_t cap; } AeListStr;
typedef struct { bool some; int64_t val; } AeOpt_I64;
typedef struct { bool some; double  val; } AeOpt_F64;
typedef struct { bool some; bool    val; } AeOpt_Bool;
typedef struct { bool some; const char *val; } AeOpt_Str;
typedef struct { bool ok; int64_t val; const char *err; } AeRes_I64;
typedef struct { bool ok; double  val; const char *err; } AeRes_F64;
typedef struct { bool ok; bool    val; const char *err; } AeRes_Bool;
typedef struct { bool ok; const char *val; const char *err; } AeRes_Str;
typedef struct { bool ok; AeListI64 val; const char *err; } AeRes_ListI64;
typedef struct { bool ok; AeListF64 val; const char *err; } AeRes_ListF64;
typedef struct { bool ok; AeListStr val; const char *err; } AeRes_ListStr;

static inline AeRes_I64  ae_opt_to_res_I64(AeOpt_I64 o, const char *e)   { return o.some ? (AeRes_I64){true, o.val, NULL}  : (AeRes_I64){false, 0, e}; }
static inline AeRes_F64  ae_opt_to_res_F64(AeOpt_F64 o, const char *e)   { return o.some ? (AeRes_F64){true, o.val, NULL}  : (AeRes_F64){false, 0.0, e}; }
static inline AeRes_Bool ae_opt_to_res_Bool(AeOpt_Bool o, const char *e) { return o.some ? (AeRes_Bool){true, o.val, NULL} : (AeRes_Bool){false, false, e}; }
static inline AeRes_Str  ae_opt_to_res_Str(AeOpt_Str o, const char *e)   { return o.some ? (AeRes_Str){true, o.val, NULL}  : (AeRes_Str){false, "", e}; }
static inline int64_t     ae_opt_unwrap_I64(AeOpt_I64 o, int64_t d)       { return o.some ? o.val : d; }
static inline double      ae_opt_unwrap_F64(AeOpt_F64 o, double d)        { return o.some ? o.val : d; }
static inline bool        ae_opt_unwrap_Bool(AeOpt_Bool o, bool d)        { return o.some ? o.val : d; }
static inline const char *ae_opt_unwrap_Str(AeOpt_Str o, const char *d)   { return o.some ? o.val : d; }

static inline const char *ae_arena_strdup(AeArena *a, const char *s) {
  if (!s) return "";
  size_t n = strlen(s) + 1;
  char *p = (char*)ae_arena_alloc(a, n);
  memcpy(p, s, n);
  return p;
}

static inline bool ae_strncaseeq(const char *a, const char *b, size_t n) {
  for (size_t i = 0; i < n; ++i) {
    unsigned char ca = (unsigned char)a[i];
    unsigned char cb = (unsigned char)b[i];
    if (ca >= 'A' && ca <= 'Z') ca += 32;
    if (cb >= 'A' && cb <= 'Z') cb += 32;
    if (ca != cb) return false;
  }
  return true;
}

typedef struct { const char *k; const char *v; } AeKv;
typedef struct {
  const char *method;
  const char *path;
  const char *raw_hdrs;
  size_t raw_hdrs_len;
  uint32_t peer_ip;
  AeKv ctx[16];
  int ctx_len;
  AeKv res_hdrs[16];
  int res_hdrs_len;
  const char *cookies[8];
  int cookies_len;
} AeHttpCtx;
static _Thread_local AeHttpCtx ae_tls_http;

static inline AeOpt_Str ae_http_header(AeArena *a, const char *name) {
  if (!name || !*name || !ae_tls_http.raw_hdrs || ae_tls_http.raw_hdrs_len == 0) {
    return (AeOpt_Str){ false, "" };
  }
  size_t klen = strlen(name);
  const char *p = ae_tls_http.raw_hdrs;
  const char *end = p + ae_tls_http.raw_hdrs_len;
  while (p < end) {
    const char *eol = (const char*)memchr(p, '\r', (size_t)(end - p));
    size_t llen = eol ? (size_t)(eol - p) : (size_t)(end - p);
    const char *colon = (const char*)memchr(p, ':', llen);
    if (colon && (size_t)(colon - p) == klen && ae_strncaseeq(p, name, klen)) {
      const char *v = colon + 1;
      const char *vend = p + llen;
      while (v < vend && (*v == ' ' || *v == '\t')) ++v;
      while (vend > v && (vend[-1] == ' ' || vend[-1] == '\t')) --vend;
      size_t vlen = (size_t)(vend - v);
      char *out = (char*)ae_arena_alloc(a, vlen + 1);
      if (vlen) memcpy(out, v, vlen);
      out[vlen] = '\0';
      return (AeOpt_Str){ true, out };
    }
    if (!eol) break;
    p = (eol + 1 < end && eol[1] == '\n') ? (eol + 2) : (eol + 1);
  }
  return (AeOpt_Str){ false, "" };
}

static inline AeOpt_Str ae_http_cookie(AeArena *a, const char *name) {
  if (!name || !*name) return (AeOpt_Str){ false, "" };
  AeOpt_Str ch = ae_http_header(a, "cookie");
  if (!ch.some) return (AeOpt_Str){ false, "" };
  size_t klen = strlen(name);
  const char *p = ch.val;
  while (*p) {
    while (*p == ' ' || *p == ';' || *p == '\t') ++p;
    if (!*p) break;
    const char *semi = strchr(p, ';');
    const char *seg_end = semi ? semi : (p + strlen(p));
    const char *eq = (const char*)memchr(p, '=', (size_t)(seg_end - p));
    if (eq && (size_t)(eq - p) == klen && memcmp(p, name, klen) == 0) {
      const char *v = eq + 1;
      const char *vend = seg_end;
      while (vend > v && (vend[-1] == ' ' || vend[-1] == '\t')) --vend;
      size_t vlen = (size_t)(vend - v);
      char *out = (char*)ae_arena_alloc(a, vlen + 1);
      if (vlen) memcpy(out, v, vlen);
      out[vlen] = '\0';
      return (AeOpt_Str){ true, out };
    }
    if (!semi) break;
    p = semi + 1;
  }
  return (AeOpt_Str){ false, "" };
}

static inline AeOpt_Str ae_http_ctx(const char *key) {
  if (!key) return (AeOpt_Str){ false, "" };
  for (int i = 0; i < ae_tls_http.ctx_len; ++i) {
    if (strcmp(ae_tls_http.ctx[i].k, key) == 0) {
      return (AeOpt_Str){ true, ae_tls_http.ctx[i].v };
    }
  }
  return (AeOpt_Str){ false, "" };
}

static inline void ae_http_set_ctx(AeArena *a, const char *key, const char *val) {
  if (!key) return;
  const char *dv = ae_arena_strdup(a, val ? val : "");
  for (int i = 0; i < ae_tls_http.ctx_len; ++i) {
    if (strcmp(ae_tls_http.ctx[i].k, key) == 0) {
      ae_tls_http.ctx[i].v = dv;
      return;
    }
  }
  if (ae_tls_http.ctx_len < 16) {
    ae_tls_http.ctx[ae_tls_http.ctx_len].k = ae_arena_strdup(a, key);
    ae_tls_http.ctx[ae_tls_http.ctx_len].v = dv;
    ae_tls_http.ctx_len++;
  }
}

static inline const char *ae_http_clean_hdr(AeArena *a, const char *s) {
  if (!s) return "";
  size_t n = strlen(s);
  char *out = (char*)ae_arena_alloc(a, n + 1);
  size_t j = 0;
  for (size_t i = 0; i < n; ++i) {
    if (s[i] != '\r' && s[i] != '\n') out[j++] = s[i];
  }
  out[j] = '\0';
  return out;
}

static inline void ae_http_set_response_header(AeArena *a, const char *name, const char *val) {
  if (!name || !*name) return;
  const char *ck = ae_http_clean_hdr(a, name);
  const char *cv = ae_http_clean_hdr(a, val ? val : "");
  size_t klen = strlen(ck);
  for (int i = 0; i < ae_tls_http.res_hdrs_len; ++i) {
    if (strlen(ae_tls_http.res_hdrs[i].k) == klen && ae_strncaseeq(ae_tls_http.res_hdrs[i].k, ck, klen)) {
      ae_tls_http.res_hdrs[i].v = cv;
      return;
    }
  }
  if (ae_tls_http.res_hdrs_len < 16) {
    ae_tls_http.res_hdrs[ae_tls_http.res_hdrs_len].k = ck;
    ae_tls_http.res_hdrs[ae_tls_http.res_hdrs_len].v = cv;
    ae_tls_http.res_hdrs_len++;
  }
}

static inline void ae_http_set_cookie(AeArena *a, const char *name, const char *val, const char *opts) {
  if (!name || !*name || ae_tls_http.cookies_len >= 8) return;
  const char *cn = ae_http_clean_hdr(a, name);
  const char *cv = ae_http_clean_hdr(a, val ? val : "");
  const char *co = (opts && *opts) ? ae_http_clean_hdr(a, opts) : "Path=/; HttpOnly; SameSite=Lax";
  size_t n = strlen(cn) + 1 + strlen(cv) + 2 + strlen(co) + 1;
  char *out = (char*)ae_arena_alloc(a, n);
  snprintf(out, n, "%s=%s; %s", cn, cv, co);
  ae_tls_http.cookies[ae_tls_http.cookies_len++] = out;
}

static inline const char *ae_http_method(void) {
  return ae_tls_http.method ? ae_tls_http.method : "";
}

static inline const char *ae_http_path(void) {
  return ae_tls_http.path ? ae_tls_http.path : "";
}

static inline const char *ae_http_ip(AeArena *a) {
  AeOpt_Str xff = ae_http_header(a, "x-forwarded-for");
  if (xff.some && xff.val[0]) {
    const char *comma = strchr(xff.val, ',');
    size_t len = comma ? (size_t)(comma - xff.val) : strlen(xff.val);
    while (len > 0 && (xff.val[len - 1] == ' ' || xff.val[len - 1] == '\t')) --len;
    char *out = (char*)ae_arena_alloc(a, len + 1);
    if (len) memcpy(out, xff.val, len);
    out[len] = '\0';
    return out;
  }
  char ipbuf[INET_ADDRSTRLEN];
  struct in_addr ina;
  ina.s_addr = ae_tls_http.peer_ip;
  if (!inet_ntop(AF_INET, &ina, ipbuf, sizeof(ipbuf))) return "127.0.0.1";
  return ae_arena_strdup(a, ipbuf);
}
static inline const char *ae_uid(AeArena *a) {
  uint64_t seq = __atomic_fetch_add(&ae_uid_seq, 1, __ATOMIC_RELAXED) + 1;
  uint64_t t = (uint64_t)ae_now_ms();
  char *out = (char*)ae_arena_alloc(a, 40);
  snprintf(out, 40, "id-%llx-%llx", (unsigned long long)t, (unsigned long long)seq);
  return out;
}
static inline const char *ae_str_trim(AeArena *a, const char *s) {
  if (!s) return "";
  while (*s == ' ' || *s == '\t' || *s == '\r' || *s == '\n') ++s;
  size_t len = strlen(s);
  while (len > 0 && (s[len-1] == ' ' || s[len-1] == '\t' || s[len-1] == '\r' || s[len-1] == '\n')) --len;
  char *out = (char*)ae_arena_alloc(a, len + 1);
  if (len) memcpy(out, s, len);
  out[len] = '\0';
  return out;
}
static inline const char *ae_str_lower(AeArena *a, const char *s) {
  if (!s) return "";
  size_t len = strlen(s);
  char *out = (char*)ae_arena_alloc(a, len + 1);
  for (size_t i = 0; i < len; ++i) out[i] = (char)tolower((unsigned char)s[i]);
  out[len] = '\0';
  return out;
}

static inline AeListI64 ae_list_i64_from(AeArena *a, const int64_t *src, size_t n) {
  int64_t *p = (int64_t*)ae_arena_alloc(a, n * sizeof(int64_t));
  memcpy(p, src, n * sizeof(int64_t));
  return (AeListI64){ p, n, n };
}
static inline AeListF64 ae_list_f64_from(AeArena *a, const double *src, size_t n) {
  double *p = (double*)ae_arena_alloc(a, n * sizeof(double));
  memcpy(p, src, n * sizeof(double));
  return (AeListF64){ p, n, n };
}
static inline AeListStr ae_list_str_from(AeArena *a, const char **src, size_t n) {
  const char **p = (const char**)ae_arena_alloc(a, n * sizeof(const char*));
  memcpy(p, src, n * sizeof(const char*));
  return (AeListStr){ p, n, n };
}
static inline int64_t ae_sum_i64(const int64_t *restrict p, size_t n) {
  int64_t acc = 0;
  for (size_t i = 0; i < n; ++i) acc += p[i];
  return acc;
}
static inline double ae_sum_f64(const double *restrict p, size_t n) {
  double acc = 0.0;
  for (size_t i = 0; i < n; ++i) acc += p[i];
  return acc;
}

static inline const char *ae_str_cat(AeArena *a, const char *x, const char *y) {
  size_t lx = strlen(x), ly = strlen(y);
  char *out = (char*)ae_arena_alloc(a, lx + ly + 1);
  memcpy(out, x, lx);
  memcpy(out + lx, y, ly + 1);
  return out;
}
static inline AeRes_ListStr ae_net_dns(AeArena *a, const char *host) {
  AeRes_ListStr res;
  memset(&res, 0, sizeof(res));
  if (!host || !*host) { res.ok = false; res.err = "net.dns: host must not be empty"; return res; }
  struct addrinfo hints;
  memset(&hints, 0, sizeof(hints));
  hints.ai_family = AF_UNSPEC;
  hints.ai_socktype = SOCK_STREAM;
  struct addrinfo *ai = NULL;
  int rc = getaddrinfo(host, NULL, &hints, &ai);
  if (rc != 0 || !ai) {
    res.ok = false;
    res.err = ae_arena_strdup(a, gai_strerror(rc));
    return res;
  }
  const char *addrs[64];
  size_t n = 0;
  for (struct addrinfo *rp = ai; rp && n < 64; rp = rp->ai_next) {
    char ipbuf[INET6_ADDRSTRLEN];
    const void *src = NULL;
    if (rp->ai_family == AF_INET) src = &((struct sockaddr_in*)rp->ai_addr)->sin_addr;
    else if (rp->ai_family == AF_INET6) src = &((struct sockaddr_in6*)rp->ai_addr)->sin6_addr;
    if (!src || !inet_ntop(rp->ai_family, src, ipbuf, sizeof(ipbuf))) continue;
    bool dup = false;
    for (size_t i = 0; i < n; ++i) { if (strcmp(addrs[i], ipbuf) == 0) { dup = true; break; } }
    if (!dup) addrs[n++] = ae_arena_strdup(a, ipbuf);
  }
  freeaddrinfo(ai);
  res.ok = true;
  res.val = ae_list_str_from(a, addrs, n);
  return res;
}
static inline size_t ae_fmt_u64(char *dst, uint64_t v) {
  char rev[24];
  size_t n = 0;
  do { rev[n++] = (char)('0' + (v % 10u)); v /= 10u; } while (v);
  for (size_t i = 0; i < n; ++i) dst[i] = rev[n - 1 - i];
  return n;
}
static inline size_t ae_fmt_i64(char *dst, int64_t v) {
  if (v < 0) {
    dst[0] = '-';
    uint64_t u = (uint64_t)(-(v + 1)) + 1u;
    return 1 + ae_fmt_u64(dst + 1, u);
  }
  return ae_fmt_u64(dst, (uint64_t)v);
}
static inline const char *ae_i64_to_str(AeArena *a, int64_t v) {
  char *out = (char*)ae_arena_alloc(a, 24);
  size_t n = ae_fmt_i64(out, v);
  out[n] = '\0';
  return out;
}
static inline const char *ae_f64_to_str(AeArena *a, double v) {
  char *out = (char*)ae_arena_alloc(a, 48);
  snprintf(out, 48, "%g", v);
  return out;
}

typedef struct {
  char *data;
  size_t len;
  size_t cap;
} AeStrBuf;

static inline void ae_sb_init(AeStrBuf *b, size_t cap) {
  b->data = (char*)malloc(cap);
  b->len = 0;
  b->cap = cap;
}
static inline void ae_sb_reserve(AeStrBuf *b, size_t extra) {
  if (b->len + extra + 1 <= b->cap) return;
  size_t ncap = b->cap ? b->cap * 2 : 512;
  while (ncap < b->len + extra + 1) ncap *= 2;
  b->data = (char*)realloc(b->data, ncap);
  b->cap = ncap;
}
static inline void ae_sb_putc(AeStrBuf *b, char c) {
  ae_sb_reserve(b, 1);
  b->data[b->len++] = c;
  b->data[b->len] = '\0';
}
static inline void ae_sb_puts(AeStrBuf *b, const char *s, size_t n) {
  ae_sb_reserve(b, n);
  memcpy(b->data + b->len, s, n);
  b->len += n;
  b->data[b->len] = '\0';
}
static inline void ae_sb_u64(AeStrBuf *b, uint64_t v) {
  ae_sb_reserve(b, 24);
  b->len += ae_fmt_u64(b->data + b->len, v);
  b->data[b->len] = '\0';
}
static inline void ae_sb_i64(AeStrBuf *b, int64_t v) {
  ae_sb_reserve(b, 24);
  b->len += ae_fmt_i64(b->data + b->len, v);
  b->data[b->len] = '\0';
}
static inline void ae_sb_f64(AeStrBuf *b, double v) {
  if (!isfinite(v)) { ae_sb_puts(b, "null", 4); return; }
  char tmp[48];
  int n = snprintf(tmp, sizeof(tmp), "%g", v);
  ae_sb_puts(b, tmp, (size_t)n);
}
static inline void ae_sb_bool(AeStrBuf *b, bool v) {
  if (v) ae_sb_puts(b, "true", 4); else ae_sb_puts(b, "false", 5);
}
static inline void ae_sb_json_str(AeStrBuf *b, const char *s) {
  ae_sb_putc(b, '"');
  const unsigned char *p = (const unsigned char*)(s ? s : "");
  const unsigned char *run = p;
  for (; *p; ++p) {
    if (*p == '"' || *p == '\\' || *p < 0x20) {
      if (p > run) ae_sb_puts(b, (const char*)run, (size_t)(p - run));
      switch (*p) {
        case '"':  ae_sb_puts(b, "\\\"", 2); break;
        case '\\': ae_sb_puts(b, "\\\\", 2); break;
        case '\n': ae_sb_puts(b, "\\n", 2); break;
        case '\r': ae_sb_puts(b, "\\r", 2); break;
        case '\t': ae_sb_puts(b, "\\t", 2); break;
        default:   break;
      }
      run = p + 1;
    }
  }
  if (p > run) ae_sb_puts(b, (const char*)run, (size_t)(p - run));
  ae_sb_putc(b, '"');
}
static inline void ae_sb_list_i64(AeStrBuf *b, AeListI64 xs) {
  ae_sb_putc(b, '[');
  for (size_t i = 0; i < xs.len; ++i) { if (i) ae_sb_putc(b, ','); ae_sb_i64(b, xs.data[i]); }
  ae_sb_putc(b, ']');
}
static inline void ae_sb_list_f64(AeStrBuf *b, AeListF64 xs) {
  ae_sb_putc(b, '[');
  for (size_t i = 0; i < xs.len; ++i) { if (i) ae_sb_putc(b, ','); ae_sb_f64(b, xs.data[i]); }
  ae_sb_putc(b, ']');
}
static inline void ae_sb_list_str(AeStrBuf *b, AeListStr xs) {
  ae_sb_putc(b, '[');
  for (size_t i = 0; i < xs.len; ++i) { if (i) ae_sb_putc(b, ','); ae_sb_json_str(b, xs.data[i]); }
  ae_sb_putc(b, ']');
}
static inline const char *ae_auth_issue_token(AeArena *a, const char *id, const char *role, int64_t ttl_ms) {
  ae_auth_init();
  int64_t now = ae_now_ms();
  int64_t exp = now + ttl_ms;
  char payload[512];
  int plen = snprintf(payload, sizeof(payload), "{\"id\":\"%s\",\"role\":\"%s\",\"iat\":%lld,\"exp\":%lld}",
    id ? id : "", role ? role : "user", (long long)now, (long long)exp);
  if (plen <= 0 || (size_t)plen >= sizeof(payload)) return "";
  char b64_body[768];
  size_t blen = ae_b64url_encode((const uint8_t*)payload, (size_t)plen, b64_body);
  uint8_t mac[32];
  ae_hmac_sha256(ae_auth_secret, ae_auth_secret_len, (const uint8_t*)b64_body, blen, mac);
  char b64_sig[64];
  size_t slen = ae_b64url_encode(mac, 32, b64_sig);
  char *tok = (char*)ae_arena_alloc(a, blen + 1 + slen + 1);
  memcpy(tok, b64_body, blen);
  tok[blen] = '.';
  memcpy(tok + blen + 1, b64_sig, slen + 1);
  return tok;
}

static inline int ae_err_status(const char *msg) {
  if (!msg) return 400;
  char low[256];
  size_t i = 0;
  for (; msg[i] && i + 1 < sizeof(low); ++i) {
    char c = msg[i];
    low[i] = (c >= 'A' && c <= 'Z') ? (char)(c + 32) : c;
  }
  low[i] = '\0';
  if (strstr(low, "not found") || strstr(low, "no encontrad")) return 404;
  if (strstr(low, "unauthorized") || strstr(low, "no autorizado")) return 401;
  if (strstr(low, "forbidden") || strstr(low, "denegado")) return 403;
  if (strstr(low, "conflict")) return 409;
  if (strstr(low, "too many")) return 429;
  return 400;
}

static inline void ae_parse_hook_err(const char *raw, int *out_status, const char **out_msg) {
  const char *s = raw ? raw : "Request failed";
  if ((s[0] == '4' || s[0] == '5') && s[1] >= '0' && s[1] <= '9' && s[2] >= '0' && s[2] <= '9') {
    const char *p = s + 3;
    while (*p == ' ' || *p == '\t') ++p;
    if (*p == ':') {
      ++p;
      while (*p == ' ' || *p == '\t') ++p;
      *out_status = (s[0] - '0') * 100 + (s[1] - '0') * 10 + (s[2] - '0');
      *out_msg = (*p) ? p : s;
      return;
    }
  }
  *out_status = ae_err_status(s);
  *out_msg = s;
}

static inline bool ae_hook_matches(const char *pat, const char *path) {
  if (!pat || !*pat || strcmp(pat, "*") == 0 || strcmp(pat, "/*") == 0) return true;
  size_t plen = strlen(pat);
  if (plen >= 2 && pat[plen - 2] == '/' && pat[plen - 1] == '*') {
    size_t pre = plen - 2;
    return strncmp(path, pat, pre) == 0 && (path[pre] == '\0' || path[pre] == '/');
  }
  return strcmp(path, pat) == 0;
}
"#;

const C_JSON_PARSERS: &str = r#"
static int ae_hex_val(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

static inline const char *ae_json_ws(const char *p) {
  while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') ++p;
  return p;
}

static const char *ae_json_skip_val(const char *p) {
  p = ae_json_ws(p);
  if (*p == '"') {
    ++p;
    while (*p && *p != '"') { if (*p == '\\' && p[1]) p += 2; else ++p; }
    return *p == '"' ? p + 1 : p;
  }
  if (*p == '{' || *p == '[') {
    int depth = 0;
    while (*p) {
      if (*p == '"') {
        ++p;
        while (*p && *p != '"') { if (*p == '\\' && p[1]) p += 2; else ++p; }
        if (*p == '"') ++p;
        continue;
      }
      if (*p == '{' || *p == '[') ++depth;
      else if (*p == '}' || *p == ']') { if (--depth == 0) return p + 1; }
      ++p;
    }
    return p;
  }
  while (*p && *p != ',' && *p != '}' && *p != ']' && !isspace((unsigned char)*p)) ++p;
  return p;
}

static const char *ae_json_extract_val(AeArena *a, const char *p, const char **end_out) {
  p = ae_json_ws(p);
  if (*p == '"') {
    ++p;
    const char *start = p;
    while (*p && *p != '"') { if (*p == '\\' && p[1]) p += 2; else ++p; }
    size_t raw_len = (size_t)(p - start);
    if (end_out) *end_out = (*p == '"') ? p + 1 : p;
    char *out = (char*)ae_arena_alloc(a, raw_len + 4);
    size_t j = 0;
    for (size_t i = 0; i < raw_len; ++i) {
      if (start[i] == '\\' && i + 1 < raw_len) {
        ++i;
        switch (start[i]) {
          case 'n': out[j++] = '\n'; break;
          case 'r': out[j++] = '\r'; break;
          case 't': out[j++] = '\t'; break;
          case 'b': out[j++] = '\b'; break;
          case 'f': out[j++] = '\f'; break;
          case 'u':
            if (i + 4 < raw_len) {
              int h0 = ae_hex_val(start[i+1]), h1 = ae_hex_val(start[i+2]);
              int h2 = ae_hex_val(start[i+3]), h3 = ae_hex_val(start[i+4]);
              if (h0 >= 0 && h1 >= 0 && h2 >= 0 && h3 >= 0) {
                unsigned cp = (unsigned)((h0 << 12) | (h1 << 8) | (h2 << 4) | h3);
                if (cp < 0x80) out[j++] = (char)cp;
                else if (cp < 0x800) { out[j++] = (char)(0xC0 | (cp >> 6)); out[j++] = (char)(0x80 | (cp & 0x3F)); }
                else { out[j++] = (char)(0xE0 | (cp >> 12)); out[j++] = (char)(0x80 | ((cp >> 6) & 0x3F)); out[j++] = (char)(0x80 | (cp & 0x3F)); }
                i += 4;
                break;
              }
            }
            out[j++] = 'u';
            break;
          default: out[j++] = start[i]; break;
        }
      } else {
        out[j++] = start[i];
      }
    }
    out[j] = '\0';
    return out;
  }
  const char *end = ae_json_skip_val(p);
  if (end_out) *end_out = end;
  size_t len = (size_t)(end - p);
  char *out = (char*)ae_arena_alloc(a, len + 1);
  memcpy(out, p, len);
  out[len] = '\0';
  return out;
}

static const char *ae_json_field(AeArena *a, const char *body, const char *key) {
  if (!body || !*body) return NULL;
  const char *p = ae_json_ws(body);
  if (*p != '{') return NULL;
  ++p;
  size_t klen = strlen(key);
  for (;;) {
    p = ae_json_ws(p);
    if (!*p || *p == '}') return NULL;
    if (*p == ',') { ++p; continue; }
    if (*p != '"') return NULL;
    ++p;
    const char *ks = p;
    while (*p && *p != '"') { if (*p == '\\' && p[1]) p += 2; else ++p; }
    size_t found_len = (size_t)(p - ks);
    bool match = (found_len == klen && memcmp(ks, key, klen) == 0);
    if (*p == '"') ++p;
    p = ae_json_ws(p);
    if (*p != ':') return NULL;
    ++p;
    if (match) {
      return ae_json_extract_val(a, p, NULL);
    }
    p = ae_json_skip_val(p);
  }
}

static const char *ae_json_array_elem(AeArena *a, const char *arr, size_t target_idx, bool *found) {
  if (found) *found = false;
  if (!arr) return NULL;
  const char *p = ae_json_ws(arr);
  if (*p != '[') return NULL;
  ++p;
  size_t idx = 0;
  for (;;) {
    p = ae_json_ws(p);
    if (!*p || *p == ']') return NULL;
    if (idx == target_idx) {
      if (found) *found = true;
      return ae_json_extract_val(a, p, NULL);
    }
    p = ae_json_skip_val(p);
    p = ae_json_ws(p);
    if (*p == ',') ++p;
    ++idx;
  }
}

static bool ae_parse_list_i64(AeArena *a, const char *json, AeListI64 *out) {
  out->data = NULL; out->len = 0; out->cap = 0;
  if (!json) return false;
  const char *p = ae_json_ws(json);
  if (*p != '[') return false;
  size_t cap = 8, len = 0;
  int64_t *tmp = (int64_t*)malloc(cap * sizeof(int64_t));
  for (size_t idx = 0; ; ++idx) {
    bool found = false;
    const char *el = ae_json_array_elem(a, json, idx, &found);
    if (!found) break;
    if (len == cap) { cap *= 2; tmp = (int64_t*)realloc(tmp, cap * sizeof(int64_t)); }
    tmp[len++] = el ? strtoll(el, NULL, 10) : 0;
  }
  int64_t *arr = len ? (int64_t*)ae_arena_alloc(a, len * sizeof(int64_t)) : NULL;
  if (len) memcpy(arr, tmp, len * sizeof(int64_t));
  free(tmp);
  out->data = arr; out->len = len; out->cap = len;
  return true;
}

static bool ae_parse_list_f64(AeArena *a, const char *json, AeListF64 *out) {
  out->data = NULL; out->len = 0; out->cap = 0;
  if (!json) return false;
  const char *p = ae_json_ws(json);
  if (*p != '[') return false;
  size_t cap = 8, len = 0;
  double *tmp = (double*)malloc(cap * sizeof(double));
  for (size_t idx = 0; ; ++idx) {
    bool found = false;
    const char *el = ae_json_array_elem(a, json, idx, &found);
    if (!found) break;
    if (len == cap) { cap *= 2; tmp = (double*)realloc(tmp, cap * sizeof(double)); }
    tmp[len++] = el ? strtod(el, NULL) : 0.0;
  }
  double *arr = len ? (double*)ae_arena_alloc(a, len * sizeof(double)) : NULL;
  if (len) memcpy(arr, tmp, len * sizeof(double));
  free(tmp);
  out->data = arr; out->len = len; out->cap = len;
  return true;
}

static bool ae_parse_list_str(AeArena *a, const char *json, AeListStr *out) {
  out->data = NULL; out->len = 0; out->cap = 0;
  if (!json) return false;
  const char *p = ae_json_ws(json);
  if (*p != '[') return false;
  size_t cap = 8, len = 0;
  const char **tmp = (const char**)malloc(cap * sizeof(const char*));
  for (size_t idx = 0; ; ++idx) {
    bool found = false;
    const char *el = ae_json_array_elem(a, json, idx, &found);
    if (!found) break;
    if (len == cap) { cap *= 2; tmp = (const char**)realloc(tmp, cap * sizeof(const char*)); }
    tmp[len++] = el ? el : "";
  }
  const char **arr = len ? (const char**)ae_arena_alloc(a, len * sizeof(const char*)) : NULL;
  if (len) memcpy(arr, tmp, len * sizeof(const char*));
  free(tmp);
  out->data = arr; out->len = len; out->cap = len;
  return true;
}
"#;

const C_SQLITE_RUNTIME: &str = r#"
#include <dlfcn.h>
#include <pthread.h>
#include <sys/stat.h>

typedef struct sqlite3 sqlite3;
typedef struct sqlite3_stmt sqlite3_stmt;
typedef struct pg_conn PGconn;
typedef struct pg_result PGresult;
typedef void (*ae_sqlite_destructor)(void*);
#define AE_SQLITE_TRANSIENT ((ae_sqlite_destructor)-1)

static struct {
  int (*open)(const char*, sqlite3**);
  int (*close)(sqlite3*);
  int (*exec)(sqlite3*, const char*, int(*)(void*,int,char**,char**), void*, char**);
  int (*prepare_v2)(sqlite3*, const char*, int, sqlite3_stmt**, const char**);
  int (*step)(sqlite3_stmt*);
  int (*reset)(sqlite3_stmt*);
  int (*clear_bindings)(sqlite3_stmt*);
  int (*finalize)(sqlite3_stmt*);
  int (*bind_null)(sqlite3_stmt*, int);
  int (*bind_text)(sqlite3_stmt*, int, const char*, int, ae_sqlite_destructor);
  int (*bind_int64)(sqlite3_stmt*, int, int64_t);
  int (*bind_double)(sqlite3_stmt*, int, double);
  int (*column_type)(sqlite3_stmt*, int);
  const unsigned char *(*column_text)(sqlite3_stmt*, int);
  int64_t (*column_int64)(sqlite3_stmt*, int);
  double (*column_double)(sqlite3_stmt*, int);
  int (*changes)(sqlite3*);
} ae_sqlite;

static struct {
  PGconn *(*connectdb)(const char*);
  int (*status)(const PGconn*);
  void (*finish)(PGconn*);
  PGresult *(*exec)(PGconn*, const char*);
  PGresult *(*exec_params)(PGconn*, const char*, int, const unsigned int*, const char *const *, const int*, const int*, int);
  int (*result_status)(const PGresult*);
  int (*ntuples)(const PGresult*);
  char *(*getvalue)(const PGresult*, int, int);
  int (*getisnull)(const PGresult*, int, int);
  char *(*cmd_tuples)(PGresult*);
  void (*clear)(PGresult*);
  char *(*error_message)(const PGconn*);
} ae_pq;

static sqlite3 *ae_db = NULL;
static PGconn *ae_pg_conn = NULL;
static bool ae_db_is_pg = false;
static pthread_mutex_t ae_db_mu = PTHREAD_MUTEX_INITIALIZER;
static int64_t ae_db_seq = 0;
static char ae_db_path_buf[512];
static bool ae_db_is_mem = false;
static _Thread_local sqlite3 *ae_tls_reader_db = NULL;

static inline sqlite3 *ae_db_reader(void) {
  if (ae_db_is_mem || ae_db_is_pg) return NULL;
  if (!ae_tls_reader_db) {
    if (ae_sqlite.open(ae_db_path_buf, &ae_tls_reader_db) == 0 && ae_tls_reader_db) {
      ae_sqlite.exec(ae_tls_reader_db, "PRAGMA busy_timeout=5000; PRAGMA mmap_size=268435456; PRAGMA cache_size=-16000; PRAGMA temp_store=MEMORY;", NULL, NULL, NULL);
    } else {
      ae_tls_reader_db = NULL;
    }
  }
  return ae_tls_reader_db;
}

#define AE_LOAD_SYM(h, dst, sym) do { \
  void *_sym_p = dlsym((h), (sym)); \
  if (!_sym_p) return false; \
  memcpy(&(dst), &_sym_p, sizeof(dst)); \
} while (0)

static bool ae_db_open_pg(const char *url) {
  const char *libs[] = {
    "libpq.5.dylib",
    "/opt/homebrew/opt/libpq/lib/libpq.5.dylib",
    "/usr/local/opt/libpq/lib/libpq.5.dylib",
    "libpq.so.5",
    "libpq.so",
    NULL
  };
  void *h = NULL;
  for (int i = 0; libs[i] && !h; ++i) h = dlopen(libs[i], RTLD_LAZY);
  if (!h) {
    fprintf(stderr, "[orkalio-native-c11] ORKALIO_POSTGRES_URL is set but libpq could not be loaded via dlopen\n");
    return false;
  }
  AE_LOAD_SYM(h, ae_pq.connectdb, "PQconnectdb");
  AE_LOAD_SYM(h, ae_pq.status, "PQstatus");
  AE_LOAD_SYM(h, ae_pq.finish, "PQfinish");
  AE_LOAD_SYM(h, ae_pq.exec, "PQexec");
  AE_LOAD_SYM(h, ae_pq.exec_params, "PQexecParams");
  AE_LOAD_SYM(h, ae_pq.result_status, "PQresultStatus");
  AE_LOAD_SYM(h, ae_pq.ntuples, "PQntuples");
  AE_LOAD_SYM(h, ae_pq.getvalue, "PQgetvalue");
  AE_LOAD_SYM(h, ae_pq.getisnull, "PQgetisnull");
  AE_LOAD_SYM(h, ae_pq.cmd_tuples, "PQcmdTuples");
  AE_LOAD_SYM(h, ae_pq.clear, "PQclear");
  AE_LOAD_SYM(h, ae_pq.error_message, "PQerrorMessage");
  ae_pg_conn = ae_pq.connectdb(url);
  if (!ae_pg_conn || ae_pq.status(ae_pg_conn) != 0) {
    fprintf(stderr, "[orkalio-native-c11] PostgreSQL connection failed: %s\n",
      ae_pg_conn ? ae_pq.error_message(ae_pg_conn) : "out of memory");
    if (ae_pg_conn) { ae_pq.finish(ae_pg_conn); ae_pg_conn = NULL; }
    return false;
  }
  ae_db_is_pg = true;
  return true;
}

static bool ae_db_open(void) {
  if (ae_db || ae_pg_conn) return true;
  const char *pg_url = getenv("ORKALIO_POSTGRES_URL");
  if (pg_url && *pg_url) return ae_db_open_pg(pg_url);

  const char *libs[] = {
    "/usr/lib/libsqlite3.dylib",
    "libsqlite3.dylib",
    "libsqlite3.so.0",
    "libsqlite3.so",
    NULL
  };
  void *h = NULL;
  for (int i = 0; libs[i] && !h; ++i) h = dlopen(libs[i], RTLD_LAZY);
  if (!h) return false;
  AE_LOAD_SYM(h, ae_sqlite.open, "sqlite3_open");
  AE_LOAD_SYM(h, ae_sqlite.close, "sqlite3_close");
  AE_LOAD_SYM(h, ae_sqlite.exec, "sqlite3_exec");
  AE_LOAD_SYM(h, ae_sqlite.prepare_v2, "sqlite3_prepare_v2");
  AE_LOAD_SYM(h, ae_sqlite.step, "sqlite3_step");
  AE_LOAD_SYM(h, ae_sqlite.reset, "sqlite3_reset");
  AE_LOAD_SYM(h, ae_sqlite.clear_bindings, "sqlite3_clear_bindings");
  AE_LOAD_SYM(h, ae_sqlite.finalize, "sqlite3_finalize");
  AE_LOAD_SYM(h, ae_sqlite.bind_null, "sqlite3_bind_null");
  AE_LOAD_SYM(h, ae_sqlite.bind_text, "sqlite3_bind_text");
  AE_LOAD_SYM(h, ae_sqlite.bind_int64, "sqlite3_bind_int64");
  AE_LOAD_SYM(h, ae_sqlite.bind_double, "sqlite3_bind_double");
  AE_LOAD_SYM(h, ae_sqlite.column_type, "sqlite3_column_type");
  AE_LOAD_SYM(h, ae_sqlite.column_text, "sqlite3_column_text");
  AE_LOAD_SYM(h, ae_sqlite.column_int64, "sqlite3_column_int64");
  AE_LOAD_SYM(h, ae_sqlite.column_double, "sqlite3_column_double");
  AE_LOAD_SYM(h, ae_sqlite.changes, "sqlite3_changes");

  const char *mem = getenv("AETHER_DB_MEMORY");
  const char *dbp = getenv("ORKALIO_DB_PATH");
  if (!dbp || !*dbp) dbp = getenv("AETHER_DB_PATH");
  if (mem && strcmp(mem, "1") == 0) {
    dbp = ":memory:";
  } else if (!dbp || !*dbp) {
    mkdir(".aether-data", 0755);
    dbp = ".aether-data/orkalio-c.db";
  }
  ae_db_is_mem = (strcmp(dbp, ":memory:") == 0);
  snprintf(ae_db_path_buf, sizeof(ae_db_path_buf), "%s", dbp);
  if (ae_sqlite.open(dbp, &ae_db) != 0 || !ae_db) return false;
  ae_sqlite.exec(ae_db, "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000; PRAGMA mmap_size=268435456; PRAGMA cache_size=-16000; PRAGMA temp_store=MEMORY;", NULL, NULL, NULL);
  return true;
}

static inline const char *ae_db_driver_name(void) {
  return ae_db_is_pg ? "postgres-libpq" : "sqlite-wal";
}

static inline bool ae_db_ping(void) {
  if (ae_db_is_pg) {
    pthread_mutex_lock(&ae_db_mu);
    PGresult *r = ae_pq.exec(ae_pg_conn, "SELECT 1");
    bool ok = (r != NULL && (ae_pq.result_status(r) == 1 || ae_pq.result_status(r) == 2));
    if (r) ae_pq.clear(r);
    pthread_mutex_unlock(&ae_db_mu);
    return ok;
  }
  sqlite3 *rdb = ae_db_reader();
  if (rdb) {
    sqlite3_stmt *st = NULL;
    bool ok = false;
    if (ae_sqlite.prepare_v2(rdb, "SELECT 1", -1, &st, NULL) == 0 && st) {
      ok = (ae_sqlite.step(st) == 100);
      ae_sqlite.finalize(st);
    }
    return ok;
  }
  pthread_mutex_lock(&ae_db_mu);
  sqlite3_stmt *st = NULL;
  bool ok = false;
  if (ae_db && ae_sqlite.prepare_v2(ae_db, "SELECT 1", -1, &st, NULL) == 0 && st) {
    ok = (ae_sqlite.step(st) == 100);
    ae_sqlite.finalize(st);
  }
  pthread_mutex_unlock(&ae_db_mu);
  return ok;
}
"#;

const C_HTTP_SERVER: &str = r#"
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>
#include <signal.h>
#include <pthread.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/socket.h>
#if defined(__APPLE__) || defined(__FreeBSD__)
#include <sys/event.h>
#define AE_USE_KQUEUE 1
#elif defined(__linux__)
#include <sys/epoll.h>
#define AE_USE_EPOLL 1
#endif

#define AE_HAS_DB __C_HAS_DB__
#define AE_HAS_VIEWS __C_HAS_VIEWS__
#define AE_HAS_AUTH __C_HAS_AUTH__
#define AE_HAS_RATE_LIMIT __C_HAS_RATE_LIMIT__
#define AE_HAS_CACHE __C_HAS_CACHE__
#define AE_HAS_HTTP_CTX __C_HAS_HTTP_CTX__

typedef struct {
  const unsigned char *gz;
  size_t gz_len;
  size_t raw_len;
  char *raw_cache;
} AeGzAsset;
static pthread_mutex_t ae_gz_mu = PTHREAD_MUTEX_INITIALIZER;

typedef struct { const unsigned char *p; size_t pos, len; uint32_t acc; int bits; } AeBitReader;
static inline uint32_t ae_br_bits(AeBitReader *r, int n) {
  while (r->bits < n) {
    uint32_t b = (r->pos < r->len) ? r->p[r->pos++] : 0u;
    r->acc |= b << r->bits;
    r->bits += 8;
  }
  uint32_t out = r->acc & ((1u << n) - 1u);
  r->acc >>= n;
  r->bits -= n;
  return out;
}
static inline uint32_t ae_br_rev(uint32_t v, int n) {
  uint32_t o = 0;
  for (int i = 0; i < n; ++i) { o = (o << 1) | (v & 1u); v >>= 1; }
  return o;
}
static bool ae_gunzip_fixed(const unsigned char *gz, size_t gz_len, char *dst, size_t raw_len) {
  if (gz_len < 18 || gz[0] != 0x1F || gz[1] != 0x8B || gz[2] != 0x08) return false;
  static const uint16_t lbase[29] = {3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258};
  static const uint8_t lextra[29] = {0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0};
  static const uint16_t dbase[30] = {1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577};
  static const uint8_t dextra[30] = {0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13};
  AeBitReader br = { gz + 10, 0, gz_len - 18, 0, 0 };
  (void)ae_br_bits(&br, 1); /* BFINAL */
  if (ae_br_bits(&br, 2) != 1u) return false; /* BTYPE=01 fixed Huffman */
  size_t out = 0;
  for (;;) {
    uint32_t c7 = ae_br_rev(ae_br_bits(&br, 7), 7);
    uint32_t sym;
    if (c7 <= 0x17u) { sym = 256u + c7; }
    else {
      uint32_t c8 = (c7 << 1) | ae_br_bits(&br, 1);
      if (c8 >= 0x30u && c8 <= 0xBFu) sym = c8 - 0x30u;
      else if (c8 >= 0xC0u && c8 <= 0xC7u) sym = 280u + (c8 - 0xC0u);
      else { uint32_t c9 = (c8 << 1) | ae_br_bits(&br, 1); sym = 144u + (c9 - 0x190u); }
    }
    if (sym == 256u) break;
    if (sym < 256u) {
      if (out >= raw_len) return false;
      dst[out++] = (char)sym;
    } else {
      uint32_t li = sym - 257u;
      if (li >= 29u) return false;
      size_t mlen = lbase[li] + ae_br_bits(&br, lextra[li]);
      uint32_t di = ae_br_rev(ae_br_bits(&br, 5), 5);
      if (di >= 30u) return false;
      size_t dist = dbase[di] + ae_br_bits(&br, dextra[di]);
      if (dist > out || out + mlen > raw_len) return false;
      for (size_t k = 0; k < mlen; ++k) dst[out + k] = dst[out - dist + k];
      out += mlen;
    }
  }
  dst[out] = '\0';
  return out == raw_len;
}

__C_STATIC_BLOBS__

static size_t ae_max_req_bytes = 4u * 1024u * 1024u;
static int64_t ae_idle_timeout_ms = 30000LL;
static uint64_t ae_req_seq = 0;
static bool ae_log_json = false;
static char ae_pid_prefix[32];
static size_t ae_pid_prefix_len = 0;

static inline size_t ae_fmt_req_id(char *dst, uint64_t seq) {
  memcpy(dst, ae_pid_prefix, ae_pid_prefix_len);
  char tmp[16];
  int n = 0;
  do { tmp[n++] = "0123456789abcdef"[seq & 15u]; seq >>= 4; } while (seq);
  size_t pos = ae_pid_prefix_len;
  while (n > 0) dst[pos++] = tmp[--n];
  dst[pos] = '\0';
  return pos;
}

static inline void ae_sb_dur_ms(AeStrBuf *b, uint64_t dur_ns) {
  uint64_t cs = (dur_ns + 5000u) / 10000u;
  ae_sb_u64(b, cs / 100u);
  uint64_t frac = cs % 100u;
  char fbuf[3] = { '.', (char)('0' + (frac / 10u)), (char)('0' + (frac % 10u)) };
  ae_sb_puts(b, fbuf, 3);
}

static inline bool ae_etag_eq(const char *val, size_t vlen, const char *etag) {
  if (!val) return false;
  size_t elen = strlen(etag);
  return vlen == elen && memcmp(val, etag, elen) == 0;
}

static inline const char *ae_url_decode(AeArena *a, const char *s) {
  if (!strchr(s, '%') && !strchr(s, '+')) return s;
  size_t len = strlen(s);
  char *out = (char*)ae_arena_alloc(a, len + 1);
  size_t j = 0;
  for (size_t i = 0; i < len; ++i) {
    if (s[i] == '%' && i + 2 < len) {
      int h1 = ae_hex_val(s[i+1]), h2 = ae_hex_val(s[i+2]);
      if (h1 >= 0 && h2 >= 0) { out[j++] = (char)((h1 << 4) | h2); i += 2; continue; }
    } else if (s[i] == '+') { out[j++] = ' '; continue; }
    out[j++] = s[i];
  }
  out[j] = '\0';
  return out;
}

static const char *ae_query_param(AeArena *a, const char *query, const char *key) {
  if (!query || !*query) return NULL;
  size_t klen = strlen(key);
  const char *p = query;
  while (*p) {
    const char *amp = strchr(p, '&');
    size_t plen = amp ? (size_t)(amp - p) : strlen(p);
    if (plen > klen && memcmp(p, key, klen) == 0 && p[klen] == '=') {
      size_t vlen = plen - klen - 1;
      char *raw = (char*)ae_arena_alloc(a, vlen + 1);
      memcpy(raw, p + klen + 1, vlen);
      raw[vlen] = '\0';
      return ae_url_decode(a, raw);
    }
    if (!amp) break;
    p = amp + 1;
  }
  return NULL;
}

typedef struct {
  size_t content_len;
  bool bad_content_len;
  bool has_conn_close;
  bool has_conn_keep_alive;
  bool accept_gzip;
  const char *auth_tok;
  size_t auth_tok_len;
  const char *inm;
  size_t inm_len;
  const char *req_id;
  size_t req_id_len;
} AeParsedHeaders;

/* Single-pass zero-copy HTTP header parser over NUL-terminated header block */
static inline void ae_parse_headers(const char *hdrs, AeParsedHeaders *out) {
  memset(out, 0, sizeof(*out));
  const char *p = hdrs;
  while (p && *p) {
    const char *eol = strchr(p, '\r');
    size_t llen = eol ? (size_t)(eol - p) : strlen(p);
    const char *colon = (const char*)memchr(p, ':', llen);
    if (colon && colon > p) {
      size_t nlen = (size_t)(colon - p);
      const char *v = colon + 1;
      const char *vend = p + llen;
      while (v < vend && (*v == ' ' || *v == '\t')) ++v;
      while (vend > v && (vend[-1] == ' ' || vend[-1] == '\t')) --vend;
      size_t vlen = (size_t)(vend - v);
      unsigned char c0 = (unsigned char)p[0];
      if (c0 >= 'A' && c0 <= 'Z') c0 += 32;
      if (c0 == 'c') {
        if (nlen == 14 && ae_strncaseeq(p, "content-length", 14)) {
          if (vlen == 0) {
            out->bad_content_len = true;
          } else {
            size_t acc = 0;
            bool ok = true;
            for (size_t i = 0; i < vlen; ++i) {
              unsigned char d = (unsigned char)v[i];
              if (d < '0' || d > '9') { ok = false; break; }
              if (acc > (SIZE_MAX - 9u) / 10u) { ok = false; break; }
              acc = acc * 10u + (size_t)(d - '0');
            }
            if (ok) out->content_len = acc;
            else out->bad_content_len = true;
          }
        } else if (nlen == 10 && ae_strncaseeq(p, "connection", 10)) {
          if (vlen >= 5 && ae_strncaseeq(v, "close", 5)) out->has_conn_close = true;
          else if (vlen >= 10 && ae_strncaseeq(v, "keep-alive", 10)) out->has_conn_keep_alive = true;
        }
      } else if (c0 == 'a') {
        if (nlen == 15 && ae_strncaseeq(p, "accept-encoding", 15)) {
          if (vlen >= 4) {
            for (size_t gi = 0; gi + 4 <= vlen; ++gi) {
              if (ae_strncaseeq(v + gi, "gzip", 4)) { out->accept_gzip = true; break; }
            }
          }
        }
#if AE_HAS_AUTH
        else if (nlen == 13 && ae_strncaseeq(p, "authorization", 13)) {
          if (vlen > 7 && ae_strncaseeq(v, "bearer ", 7)) {
            const char *tp = v + 7;
            while (tp < vend && *tp == ' ') ++tp;
            const char *te = tp;
            while (te < vend && *te != ' ') ++te;
            out->auth_tok = tp;
            out->auth_tok_len = (size_t)(te - tp);
          }
        }
#endif
      } else if (c0 == 'i') {
        if (nlen == 13 && ae_strncaseeq(p, "if-none-match", 13) && vlen > 0) {
          out->inm = v;
          out->inm_len = vlen;
        }
      } else if (c0 == 'x') {
        if (nlen == 12 && ae_strncaseeq(p, "x-request-id", 12) && vlen > 0 && vlen < 64) {
          bool valid = true;
          for (size_t ri = 0; ri < vlen; ++ri) {
            unsigned char ch = (unsigned char)v[ri];
            if (!(isalnum(ch) || ch == '_' || ch == '.' || ch == ':' || ch == '-')) { valid = false; break; }
          }
          if (valid) { out->req_id = v; out->req_id_len = vlen; }
        }
      }
    }
    if (!eol) break;
    p = (eol[1] == '\n') ? (eol + 2) : (eol + 1);
  }
}

typedef struct {
  uint32_t peer_ip;
  const char *cache_hdr;
  int64_t rl_limit;
  int64_t rl_rem;
  const char *content_type;
  const char *etag;
  const char *cache_control;
  const char *if_none_match;
  size_t if_none_match_len;
  const char *static_body;
  size_t static_len;
  bool keep_alive;
  bool accept_gzip;
  bool gzip_encoded;
  char req_id[64];
  size_t req_id_len;
  uint64_t dur_ns;
} AeRespMeta;

static inline void ae_serve_gz(AeGzAsset *a, AeRespMeta *meta) {
  if (meta->accept_gzip) {
    meta->static_body = (const char*)a->gz;
    meta->static_len = a->gz_len;
    meta->gzip_encoded = true;
    return;
  }
  char *cached = __atomic_load_n(&a->raw_cache, __ATOMIC_ACQUIRE);
  if (!cached) {
    pthread_mutex_lock(&ae_gz_mu);
    cached = a->raw_cache;
    if (!cached) {
      char *buf = (char*)malloc(a->raw_len + 1);
      if (buf && ae_gunzip_fixed(a->gz, a->gz_len, buf, a->raw_len)) {
        __atomic_store_n(&a->raw_cache, buf, __ATOMIC_RELEASE);
        cached = buf;
      } else {
        free(buf);
      }
    }
    pthread_mutex_unlock(&ae_gz_mu);
  }
  if (cached) {
    meta->static_body = cached;
    meta->static_len = a->raw_len;
    meta->gzip_encoded = false;
  }
}

#if AE_HAS_AUTH
static void ae_auth_verify_token(AeArena *a, const char *tok, size_t tlen, AeAuthUser *u) {
  u->valid = false;
  if (!tok || tlen == 0) return;
  const char *dot = (const char*)memchr(tok, '.', tlen);
  if (!dot || dot == tok) return;
  size_t blen = (size_t)(dot - tok);
  const char *sig = dot + 1;
  size_t slen = tlen - blen - 1;
  if (slen == 0 || slen > 64) return;
  uint8_t mac[32];
  ae_hmac_sha256(ae_auth_secret, ae_auth_secret_len, (const uint8_t*)tok, blen, mac);
  char exp_sig[64];
  size_t elen = ae_b64url_encode(mac, 32, exp_sig);
  if (slen != elen || !ae_ct_eq(sig, exp_sig, elen)) return;
  uint8_t raw[512];
  size_t rlen = ae_b64url_decode(tok, blen, raw, sizeof(raw));
  if (rlen == 0) return;
  const char *id = ae_json_field(a, (const char*)raw, "id");
  const char *role = ae_json_field(a, (const char*)raw, "role");
  if (!id || !role) return;
  const char *exp_s = ae_json_field(a, (const char*)raw, "exp");
  if (exp_s) {
    int64_t exp_ms = strtoll(exp_s, NULL, 10);
    if (exp_ms > 0 && ae_now_ms() > exp_ms) return;
  }
  snprintf(u->id, sizeof(u->id), "%s", id);
  snprintf(u->role, sizeof(u->role), "%s", role);
  u->valid = true;
}
#endif

#if AE_HAS_RATE_LIMIT
typedef struct {
  uint32_t ip;
  int route_id;
  int64_t win_start;
  int64_t count;
} AeRateSlot;
static AeRateSlot ae_rl_slots[4096];
static pthread_mutex_t ae_rl_mu = PTHREAD_MUTEX_INITIALIZER;

static bool ae_rl_check(uint32_t ip, int route_id, int64_t rpm, int64_t *out_lim, int64_t *out_rem) {
  int64_t now = ae_now_ms();
  uint32_t h = (ip * 2654435761u) ^ ((uint32_t)route_id * 40503u);
  size_t idx = h & 4095u;
  bool ok = true;
  int64_t rem = rpm;
  pthread_mutex_lock(&ae_rl_mu);
  AeRateSlot *s = &ae_rl_slots[idx];
  if (s->ip != ip || s->route_id != route_id || (now - s->win_start) >= 60000LL) {
    s->ip = ip;
    s->route_id = route_id;
    s->win_start = now;
    s->count = 1;
    rem = rpm > 0 ? rpm - 1 : 0;
  } else if (s->count >= rpm) {
    ok = false;
    rem = 0;
  } else {
    s->count += 1;
    rem = rpm - s->count;
  }
  pthread_mutex_unlock(&ae_rl_mu);
  *out_lim = rpm;
  *out_rem = rem;
  return ok;
}
#endif

#if AE_HAS_CACHE
typedef struct {
  uint64_t hash;
  uint64_t db_gen;
  int64_t expires_at;
  char key[256];
  char *json;
  size_t json_len;
} AeCacheSlot;
static AeCacheSlot ae_cache_slots[256];
static pthread_mutex_t ae_cache_mu = PTHREAD_MUTEX_INITIALIZER;

static uint64_t ae_fnv1a(const char *s) {
  uint64_t h = 14695981039346656037ULL;
  for (; *s; ++s) { h ^= (unsigned char)*s; h *= 1099511628211ULL; }
  return h;
}

static bool ae_cache_get(const char *key, uint64_t cur_gen, AeStrBuf *out) {
  uint64_t h = ae_fnv1a(key);
  int64_t now = ae_now_ms();
  bool hit = false;
  pthread_mutex_lock(&ae_cache_mu);
  AeCacheSlot *s = &ae_cache_slots[h & 255u];
  if (s->json && s->hash == h && s->db_gen == cur_gen && now <= s->expires_at && strcmp(s->key, key) == 0) {
    ae_sb_puts(out, s->json, s->json_len);
    hit = true;
  }
  pthread_mutex_unlock(&ae_cache_mu);
  return hit;
}

static void ae_cache_put(const char *key, const char *json, size_t len, int64_t ttl_secs, uint64_t db_gen) {
  if (len > 262144) return;
  uint64_t h = ae_fnv1a(key);
  int64_t exp = ae_now_ms() + ttl_secs * 1000LL;
  char *copy = (char*)malloc(len + 1);
  if (!copy) return;
  memcpy(copy, json, len);
  copy[len] = '\0';
  pthread_mutex_lock(&ae_cache_mu);
  AeCacheSlot *s = &ae_cache_slots[h & 255u];
  free(s->json);
  s->hash = h;
  s->db_gen = db_gen;
  s->expires_at = exp;
  snprintf(s->key, sizeof(s->key), "%s", key);
  s->json = copy;
  s->json_len = len;
  pthread_mutex_unlock(&ae_cache_mu);
}
#endif

__C_HOOK_HELPERS__

static inline int ae_dispatch(AeArena *arena, const char *method, char *raw_path, const char *body, AeRespMeta *meta, AeStrBuf *out) {
  if (strcmp(method, "OPTIONS") == 0) return 204;
  char *q = strchr(raw_path, '?');
  const char *query = "";
  if (q) { *q = '\0'; query = q + 1; }
  size_t plen = strlen(raw_path);
  while (plen > 1 && raw_path[plen - 1] == '/') raw_path[--plen] = '\0';
  const char *path = raw_path;
#if AE_HAS_HTTP_CTX
  ae_tls_http.path = path;
#endif
  if (path[1] == '_') {
    if (strcmp(path, "/_aether/health") == 0 || strcmp(path, "/_orkalio/health") == 0) {
#define AE_SB_LIT(b, s) ae_sb_puts((b), (s), sizeof(s) - 1)
      const char *deep_v = ae_query_param(arena, query, "deep");
      bool deep = deep_v && (strcmp(deep_v, "1") == 0 || strcmp(deep_v, "true") == 0);
      bool healthy = true;
      AE_SB_LIT(out, "{\"ok\":");
      size_t ok_pos = out->len;
      AE_SB_LIT(out, "true,\"runtime\":\"orkalio-native-c11\"");
#if AE_HAS_VIEWS
      AE_SB_LIT(out, ",\"mode\":\"fullstack\"");
#endif
#if AE_HAS_DB
      const char *drv = ae_db_driver_name();
      AE_SB_LIT(out, ",\"db\":\"sqlite\",\"db_driver\":");
      ae_sb_json_str(out, drv);
#else
      AE_SB_LIT(out, ",\"db_driver\":\"none\"");
#endif
      if (deep) {
        AE_SB_LIT(out, ",\"checks\":{");
        bool first_chk = true;
#if AE_HAS_DB
        struct timespec dt0, dt1;
        clock_gettime(CLOCK_MONOTONIC, &dt0);
        bool db_ok = ae_db_ping();
        clock_gettime(CLOCK_MONOTONIC, &dt1);
        double db_ms = (double)(dt1.tv_sec - dt0.tv_sec) * 1000.0 + (double)(dt1.tv_nsec - dt0.tv_nsec) / 1e6;
        if (!db_ok) healthy = false;
        char dbbuf[96];
        int dbn = snprintf(dbbuf, sizeof(dbbuf), "\"db\":{\"ok\":%s,\"latency_ms\":%.2f}", db_ok ? "true" : "false", db_ms);
        ae_sb_puts(out, dbbuf, (size_t)dbn);
        first_chk = false;
#endif
        const char *dns_host = ae_query_param(arena, query, "dns");
        if (dns_host && *dns_host) {
          bool safe = true;
          for (const char *p = dns_host; *p; ++p) {
            if (!(isalnum((unsigned char)*p) || *p == '.' || *p == '-')) { safe = false; break; }
          }
          if (safe) {
            if (!first_chk) ae_sb_putc(out, ',');
            struct timespec nt0, nt1;
            clock_gettime(CLOCK_MONOTONIC, &nt0);
            AeRes_ListStr dr = ae_net_dns(arena, dns_host);
            clock_gettime(CLOCK_MONOTONIC, &nt1);
            double dns_ms = (double)(nt1.tv_sec - nt0.tv_sec) * 1000.0 + (double)(nt1.tv_nsec - nt0.tv_nsec) / 1e6;
            if (!dr.ok) healthy = false;
            AE_SB_LIT(out, "\"dns\":{\"ok\":");
            ae_sb_bool(out, dr.ok);
            AE_SB_LIT(out, ",\"host\":");
            ae_sb_json_str(out, dns_host);
            if (dr.ok) {
              AE_SB_LIT(out, ",\"addresses\":");
              ae_sb_list_str(out, dr.val);
            } else {
              AE_SB_LIT(out, ",\"error\":");
              ae_sb_json_str(out, dr.err ? dr.err : "lookup failed");
            }
            char lbuf[32];
            int ln = snprintf(lbuf, sizeof(lbuf), ",\"latency_ms\":%.2f}", dns_ms);
            ae_sb_puts(out, lbuf, (size_t)ln);
          }
        }
        ae_sb_putc(out, '}');
      }
      ae_sb_putc(out, '}');
#undef AE_SB_LIT
      if (!healthy) {
        /* Rewrite leading "true" to "false" */
        AeStrBuf tmp;
        ae_sb_init(&tmp, out->len + 2);
        ae_sb_puts(&tmp, out->data, ok_pos);
        ae_sb_puts(&tmp, "false", 5);
        ae_sb_puts(&tmp, out->data + ok_pos + 4, out->len - ok_pos - 4);
        out->len = 0;
        ae_sb_puts(out, tmp.data, tmp.len);
        free(tmp.data);
        return 503;
      }
      return 200;
    }
    if (strcmp(path, "/_aether/openapi.json") == 0 || strcmp(path, "/_orkalio/openapi.json") == 0) {
      ae_serve_gz(&ae_openapi_asset, meta);
      return 200;
    }
    if (strcmp(path, "/_aether/metrics") == 0 || strcmp(path, "/_orkalio/metrics") == 0) {
      char mbuf[512];
      int mn = snprintf(mbuf, sizeof(mbuf),
        "{\"runtime\":\"orkalio-native-c11\",\"http_requests_total\":%llu,\"http_errors_total\":%llu,\"cache_hits_total\":%llu,\"cache_misses_total\":%llu,\"rate_limited_total\":%llu,\"db_writes_total\":%llu,\"idle_closed_total\":%llu}",
        (unsigned long long)__atomic_load_n(&ae_stat_requests, __ATOMIC_RELAXED),
        (unsigned long long)__atomic_load_n(&ae_stat_errors, __ATOMIC_RELAXED),
        (unsigned long long)__atomic_load_n(&ae_stat_cache_hits, __ATOMIC_RELAXED),
        (unsigned long long)__atomic_load_n(&ae_stat_cache_misses, __ATOMIC_RELAXED),
        (unsigned long long)__atomic_load_n(&ae_stat_rate_limited, __ATOMIC_RELAXED),
        (unsigned long long)__atomic_load_n(&ae_stat_db_writes, __ATOMIC_RELAXED),
        (unsigned long long)__atomic_load_n(&ae_stat_idle_closed, __ATOMIC_RELAXED));
      ae_sb_puts(out, mbuf, (size_t)mn);
      return 200;
    }
  }
  char seg_buf[512];
  size_t cpy = plen < sizeof(seg_buf) - 1 ? plen : sizeof(seg_buf) - 1;
  memcpy(seg_buf, path, cpy);
  seg_buf[cpy] = '\0';
  const char *segs[32];
  int nsegs = 0;
  char *sp = seg_buf;
  while (*sp == '/') ++sp;
  while (*sp && nsegs < 32) {
    segs[nsegs++] = sp;
    char *slash = strchr(sp, '/');
    if (!slash) break;
    *slash = '\0';
    sp = slash + 1;
    while (*sp == '/') ++sp;
  }
__C_DISPATCH__
  ae_sb_puts(out, "{\"error\":\"Not found\"}", 21);
  return 404;
}

static inline void ae_append_http_resp(AeStrBuf *resp, int status, const AeRespMeta *meta, const AeStrBuf *json) {
  const char *ct = meta->content_type ? meta->content_type : "application/json; charset=utf-8";
  const char *body_ptr = meta->static_body ? meta->static_body : json->data;
  size_t body_len = meta->static_body ? meta->static_len : json->len;
  if (status == 204 || status == 304) body_len = 0;

  if (status == 200 && !meta->content_type && meta->keep_alive && !meta->etag && !meta->cache_control && !meta->gzip_encoded) {
    static const char h200[] = "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\n";
    ae_sb_puts(resp, h200, sizeof(h200) - 1);
  } else {
    const char *reason = "OK";
    if (status == 204) reason = "No Content";
    else if (status == 304) reason = "Not Modified";
    else if (status == 400) reason = "Bad Request";
    else if (status == 401) reason = "Unauthorized";
    else if (status == 403) reason = "Forbidden";
    else if (status == 404) reason = "Not Found";
    else if (status == 413) reason = "Payload Too Large";
    else if (status == 429) reason = "Too Many Requests";
    else if (status >= 400) reason = "Error";
    char tmp[64];
    int n = snprintf(tmp, sizeof(tmp), "HTTP/1.1 %d %s\r\n", status, reason);
    ae_sb_puts(resp, tmp, (size_t)n);
    if (status != 204 && status != 304) {
      ae_sb_puts(resp, "Content-Type: ", 14);
      ae_sb_puts(resp, ct, strlen(ct));
      ae_sb_puts(resp, "\r\n", 2);
    }
    static const char hsec[] = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nX-Content-Type-Options: nosniff\r\n";
    ae_sb_puts(resp, hsec, sizeof(hsec) - 1);
    if (meta->keep_alive) ae_sb_puts(resp, "Connection: keep-alive\r\n", 24);
    else ae_sb_puts(resp, "Connection: close\r\n", 19);
    if (meta->etag) {
      ae_sb_puts(resp, "ETag: ", 6);
      ae_sb_puts(resp, meta->etag, strlen(meta->etag));
      ae_sb_puts(resp, "\r\n", 2);
    }
    if (meta->cache_control) {
      ae_sb_puts(resp, "Cache-Control: ", 15);
      ae_sb_puts(resp, meta->cache_control, strlen(meta->cache_control));
      ae_sb_puts(resp, "\r\n", 2);
    }
  }
  if (meta->cache_hdr) {
    ae_sb_puts(resp, "X-Aether-Cache: ", 16);
    ae_sb_puts(resp, meta->cache_hdr, strlen(meta->cache_hdr));
    ae_sb_puts(resp, "\r\n", 2);
  }
  if (meta->rl_limit > 0) {
    ae_sb_puts(resp, "X-RateLimit-Limit: ", 19);
    ae_sb_u64(resp, (uint64_t)meta->rl_limit);
    ae_sb_puts(resp, "\r\nX-RateLimit-Remaining: ", 25);
    ae_sb_u64(resp, (uint64_t)(meta->rl_rem > 0 ? meta->rl_rem : 0));
    ae_sb_puts(resp, "\r\n", 2);
  }
  if (meta->gzip_encoded) {
    ae_sb_puts(resp, "Content-Encoding: gzip\r\nVary: Accept-Encoding\r\n", 47);
  }
  if (meta->req_id_len > 0) {
    ae_sb_puts(resp, "X-Request-Id: ", 14);
    ae_sb_puts(resp, meta->req_id, meta->req_id_len);
    ae_sb_puts(resp, "\r\n", 2);
  }
  ae_sb_puts(resp, "Server-Timing: app;dur=", 23);
  ae_sb_dur_ms(resp, meta->dur_ns);
  ae_sb_puts(resp, "\r\nAccess-Control-Expose-Headers: X-Request-Id, Server-Timing\r\n", 62);
#if AE_HAS_HTTP_CTX
  for (int hi = 0; hi < ae_tls_http.res_hdrs_len; ++hi) {
    ae_sb_puts(resp, ae_tls_http.res_hdrs[hi].k, strlen(ae_tls_http.res_hdrs[hi].k));
    ae_sb_puts(resp, ": ", 2);
    ae_sb_puts(resp, ae_tls_http.res_hdrs[hi].v, strlen(ae_tls_http.res_hdrs[hi].v));
    ae_sb_puts(resp, "\r\n", 2);
  }
  for (int ci = 0; ci < ae_tls_http.cookies_len; ++ci) {
    ae_sb_puts(resp, "Set-Cookie: ", 12);
    ae_sb_puts(resp, ae_tls_http.cookies[ci], strlen(ae_tls_http.cookies[ci]));
    ae_sb_puts(resp, "\r\n", 2);
  }
#endif
  if (status != 204 && status != 304) {
    ae_sb_puts(resp, "Content-Length: ", 16);
    ae_sb_u64(resp, (uint64_t)body_len);
    ae_sb_puts(resp, "\r\n", 2);
  }
  ae_sb_puts(resp, "\r\n", 2);
  if (body_len > 0) ae_sb_puts(resp, body_ptr, body_len);
}

static inline char *ae_find_hdr_end(char *buf, size_t len) {
  if (len < 4) return NULL;
  char *p = buf;
  char *end = buf + len - 3;
  while ((p = (char*)memchr(p, '\r', (size_t)(end - p))) != NULL) {
    if (p[1] == '\n' && p[2] == '\r' && p[3] == '\n') return p;
    ++p;
  }
  return NULL;
}

typedef struct AeConn {
  int fd;
  uint32_t peer_ip;
  int64_t last_active_ms;
  bool close_after_write;
  bool write_armed;
  bool tracked;
  char *rbuf;
  size_t rlen;
  size_t rcap;
  char rbuf_inline[8192];
  char *wbuf;
  size_t wlen;
  size_t woff;
  size_t wcap;
  struct AeConn *prev;
  struct AeConn *next;
} AeConn;

typedef struct {
  int evfd;
  int listen_fd;
  int id;
  pthread_mutex_t mu;
  AeConn *head;
} AeWorker;

static inline AeConn *ae_conn_new(int fd, uint32_t peer_ip, int64_t now_ms) {
  AeConn *c = (AeConn*)malloc(sizeof(AeConn));
  if (!c) return NULL;
  c->fd = fd;
  c->peer_ip = peer_ip;
  c->last_active_ms = now_ms;
  c->close_after_write = false;
  c->write_armed = false;
  c->tracked = false;
  c->rbuf = c->rbuf_inline;
  c->rlen = 0;
  c->rcap = sizeof(c->rbuf_inline);
  c->wbuf = NULL;
  c->wlen = 0;
  c->woff = 0;
  c->wcap = 0;
  c->prev = NULL;
  c->next = NULL;
  return c;
}

static inline void ae_worker_track(AeWorker *w, AeConn *c) {
  pthread_mutex_lock(&w->mu);
  if (!c->tracked) {
    c->tracked = true;
    c->prev = NULL;
    c->next = w->head;
    if (w->head) w->head->prev = c;
    w->head = c;
  }
  pthread_mutex_unlock(&w->mu);
}

static inline void ae_conn_close(AeWorker *w, AeConn *c) {
  pthread_mutex_lock(&w->mu);
  if (c->tracked) {
    if (c->prev) c->prev->next = c->next;
    else w->head = c->next;
    if (c->next) c->next->prev = c->prev;
    c->tracked = false;
  }
  pthread_mutex_unlock(&w->mu);
#if defined(AE_USE_EPOLL)
  epoll_ctl(w->evfd, EPOLL_CTL_DEL, c->fd, NULL);
#endif
  close(c->fd);
  if (c->rbuf != c->rbuf_inline) free(c->rbuf);
  free(c->wbuf);
  free(c);
}

static inline bool ae_conn_grow_read(AeConn *c, size_t min_cap) {
  if (min_cap <= c->rcap) return true;
  if (min_cap > ae_max_req_bytes + 16384u) return false;
  size_t ncap = c->rcap * 2;
  while (ncap < min_cap) ncap *= 2;
  if (ncap > ae_max_req_bytes + 16384u) ncap = ae_max_req_bytes + 16384u;
  if (c->rbuf == c->rbuf_inline) {
    char *heap = (char*)malloc(ncap);
    if (!heap) return false;
    if (c->rlen) memcpy(heap, c->rbuf_inline, c->rlen);
    c->rbuf = heap;
  } else {
    char *heap = (char*)realloc(c->rbuf, ncap);
    if (!heap) return false;
    c->rbuf = heap;
  }
  c->rcap = ncap;
  return true;
}

static inline void ae_conn_set_write_arm(AeWorker *w, AeConn *c, bool arm) {
  if (c->write_armed == arm) return;
  c->write_armed = arm;
#if defined(AE_USE_KQUEUE)
  struct kevent ev;
  EV_SET(&ev, c->fd, EVFILT_WRITE, arm ? (EV_ADD | EV_ENABLE) : EV_DELETE, 0, 0, c);
  kevent(w->evfd, &ev, 1, NULL, 0, NULL);
#elif defined(AE_USE_EPOLL)
  struct epoll_event ev;
  ev.events = arm ? (EPOLLIN | EPOLLOUT) : EPOLLIN;
  ev.data.ptr = c;
  epoll_ctl(w->evfd, EPOLL_CTL_MOD, c->fd, &ev);
#else
  (void)w;
#endif
}

/* True non-blocking write: fast-path direct send(), async queue + EVFILT_WRITE/EPOLLOUT on backpressure */
static inline bool ae_conn_enqueue(AeWorker *w, AeConn *c, const char *data, size_t len) {
  if (len == 0) return true;
  if (c->wlen == 0) {
    ssize_t s = send(c->fd, data, len, 0);
    if (s == (ssize_t)len) return true;
    if (s > 0) { data += (size_t)s; len -= (size_t)s; }
    else if (errno != EAGAIN && errno != EWOULDBLOCK) return false;
  }
  if (c->wlen - c->woff + len > 16u * 1024u * 1024u) return false;
  if (c->woff > 0 && c->wlen > c->woff) {
    memmove(c->wbuf, c->wbuf + c->woff, c->wlen - c->woff);
    c->wlen -= c->woff;
    c->woff = 0;
  } else if (c->woff == c->wlen) {
    c->wlen = c->woff = 0;
  }
  if (c->wlen + len > c->wcap) {
    size_t ncap = c->wcap ? c->wcap * 2 : 16384;
    while (ncap < c->wlen + len) ncap *= 2;
    char *nb = (char*)realloc(c->wbuf, ncap);
    if (!nb) return false;
    c->wbuf = nb;
    c->wcap = ncap;
  }
  memcpy(c->wbuf + c->wlen, data, len);
  c->wlen += len;
  ae_conn_set_write_arm(w, c, true);
  return true;
}

static inline bool ae_conn_flush_write(AeWorker *w, AeConn *c) {
  while (c->woff < c->wlen) {
    ssize_t s = send(c->fd, c->wbuf + c->woff, c->wlen - c->woff, 0);
    if (s > 0) {
      c->woff += (size_t)s;
      continue;
    }
    if (s < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return true;
    return false;
  }
  c->wlen = 0;
  c->woff = 0;
  ae_conn_set_write_arm(w, c, false);
  return true;
}

static inline bool ae_process_conn(AeWorker *w, AeConn *c, AeArena *arena, AeStrBuf *json_out, AeStrBuf *resp_out) {
  resp_out->len = 0;
  size_t consumed = 0;
  for (;;) {
    size_t avail = c->rlen - consumed;
    char *req = c->rbuf + consumed;
    char *hdr_end = ae_find_hdr_end(req, avail);
    if (!hdr_end) {
      if (avail > 16384u) {
        static const char r431[] = "HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
        ae_conn_enqueue(w, c, r431, sizeof(r431) - 1);
        c->close_after_write = true;
        return true;
      }
      break;
    }
    size_t hdr_len = (size_t)(hdr_end - req);
    char *sp1 = (char*)memchr(req, ' ', hdr_len);
    if (!sp1) return false;
    char *tstart = sp1 + 1;
    char *sp2 = (char*)memchr(tstart, ' ', (size_t)(hdr_end - tstart));
    if (!sp2) return false;

    req[hdr_len] = '\0';
    const char *ver_start = sp2 + 1;
    bool is_http10 = (strncmp(ver_start, "HTTP/1.0", 8) == 0);
    const char *hdr_lines = strchr(ver_start, '\r');
    hdr_lines = (hdr_lines && hdr_lines[1] == '\n') ? hdr_lines + 2 : "";

    AeParsedHeaders ph;
    ae_parse_headers(hdr_lines, &ph);
    if (ph.bad_content_len) {
      req[hdr_len] = '\r';
      static const char r400[] = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: 31\r\n\r\n{\"error\":\"Invalid Content-Len\"}";
      ae_conn_enqueue(w, c, r400, sizeof(r400) - 1);
      c->close_after_write = true;
      return true;
    }
    size_t content_len = ph.content_len;
    if (content_len > ae_max_req_bytes) {
      req[hdr_len] = '\r';
      static const char r413[] = "HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: 29\r\n\r\n{\"error\":\"Payload Too Large\"}";
      ae_conn_enqueue(w, c, r413, sizeof(r413) - 1);
      c->close_after_write = true;
      return true;
    }

    size_t total = hdr_len + 4 + content_len;
    if (avail < total) {
      req[hdr_len] = '\r';
      if (consumed + total + 1 > c->rcap) {
        if (consumed > 0) {
          memmove(c->rbuf, c->rbuf + consumed, avail);
          c->rlen = avail;
          consumed = 0;
        }
        if (!ae_conn_grow_read(c, total + 1)) return false;
      }
      break;
    }

    bool keep_alive = !is_http10;
    if (ph.has_conn_close) keep_alive = false;
    else if (ph.has_conn_keep_alive) keep_alive = true;

    req[hdr_len] = '\r';
    *sp1 = '\0';
    *sp2 = '\0';
    char saved_ch = req[total];
    req[total] = '\0';
    const char *body = req + hdr_len + 4;

    ae_arena_reset(arena);
    json_out->len = 0;
    ae_tls_user.valid = false;
#if AE_HAS_AUTH
    if (ph.auth_tok_len > 0) ae_auth_verify_token(arena, ph.auth_tok, ph.auth_tok_len, &ae_tls_user);
#endif
#if AE_HAS_HTTP_CTX
    memset(&ae_tls_http, 0, sizeof(ae_tls_http));
    ae_tls_http.method = req;
    ae_tls_http.path = tstart;
    ae_tls_http.raw_hdrs = hdr_lines;
    ae_tls_http.raw_hdrs_len = (*hdr_lines) ? (size_t)((req + hdr_len) - hdr_lines) : 0u;
    ae_tls_http.peer_ip = c->peer_ip;
#endif
    AeRespMeta meta;
    memset(&meta, 0, sizeof(meta));
    meta.peer_ip = c->peer_ip;
    meta.if_none_match = ph.inm;
    meta.if_none_match_len = ph.inm_len;
    meta.keep_alive = keep_alive;
    meta.accept_gzip = ph.accept_gzip;
    if (ph.req_id_len > 0) {
      memcpy(meta.req_id, ph.req_id, ph.req_id_len);
      meta.req_id[ph.req_id_len] = '\0';
      meta.req_id_len = ph.req_id_len;
    } else {
      uint64_t rseq = __atomic_fetch_add(&ae_req_seq, 1, __ATOMIC_RELAXED) + 1;
      meta.req_id_len = ae_fmt_req_id(meta.req_id, rseq);
    }
    struct timespec rt0, rt1;
    clock_gettime(CLOCK_MONOTONIC, &rt0);
    int status = ae_dispatch(arena, req, tstart, body, &meta, json_out);
    clock_gettime(CLOCK_MONOTONIC, &rt1);
    int64_t dsec = (int64_t)(rt1.tv_sec - rt0.tv_sec);
    int64_t dnsec = (int64_t)(rt1.tv_nsec - rt0.tv_nsec);
    int64_t total_ns = dsec * 1000000000LL + dnsec;
    meta.dur_ns = total_ns > 0 ? (uint64_t)total_ns : 0u;
    __atomic_fetch_add(&ae_stat_requests, 1, __ATOMIC_RELAXED);
    if (status >= 400) __atomic_fetch_add(&ae_stat_errors, 1, __ATOMIC_RELAXED);
    ae_append_http_resp(resp_out, status, &meta, json_out);
    if (ae_log_json) {
      char ipstr[INET_ADDRSTRLEN];
      struct in_addr ina;
      ina.s_addr = c->peer_ip;
      if (!inet_ntop(AF_INET, &ina, ipstr, sizeof(ipstr))) snprintf(ipstr, sizeof(ipstr), "unknown");
      const char *lvl = status >= 500 ? "error" : (status >= 400 ? "warn" : "info");
      fprintf(stdout, "{\"ts_ms\":%lld,\"level\":\"%s\",\"request_id\":\"%s\",\"method\":\"%s\",\"path\":\"%s\",\"status\":%d,\"duration_ms\":%.2f,\"ip\":\"%s\"}\n",
        (long long)ae_now_ms(), lvl, meta.req_id, req, tstart, status, (double)meta.dur_ns / 1e6, ipstr);
      fflush(stdout);
    }

    req[total] = saved_ch;
    consumed += total;
    if (!keep_alive) {
      c->close_after_write = true;
      break;
    }
  }
  if (consumed > 0) {
    if (c->rlen > consumed) memmove(c->rbuf, c->rbuf + consumed, c->rlen - consumed);
    c->rlen -= consumed;
  }
  if (resp_out->len > 0) {
    if (!ae_conn_enqueue(w, c, resp_out->data, resp_out->len)) return false;
  }
  return true;
}

static inline void ae_sweep_idle(AeWorker *w, int64_t now_ms) {
  AeConn *expired = NULL;
  pthread_mutex_lock(&w->mu);
  AeConn *cur = w->head;
  while (cur) {
    AeConn *next = cur->next;
    if ((now_ms - cur->last_active_ms) >= ae_idle_timeout_ms) {
      if (cur->prev) cur->prev->next = cur->next;
      else w->head = cur->next;
      if (cur->next) cur->next->prev = cur->prev;
      cur->tracked = false;
      cur->next = expired;
      cur->prev = NULL;
      expired = cur;
    }
    cur = next;
  }
  pthread_mutex_unlock(&w->mu);
  while (expired) {
    AeConn *nx = expired->next;
    __atomic_fetch_add(&ae_stat_idle_closed, 1, __ATOMIC_RELAXED);
#if defined(AE_USE_EPOLL)
    epoll_ctl(w->evfd, EPOLL_CTL_DEL, expired->fd, NULL);
#endif
    close(expired->fd);
    if (expired->rbuf != expired->rbuf_inline) free(expired->rbuf);
    free(expired->wbuf);
    free(expired);
    expired = nx;
  }
}

static void *ae_reactor_worker(void *arg) {
  AeWorker *w = (AeWorker*)arg;
  AeArena arena;
  ae_arena_init(&arena, 65536);
  AeStrBuf json_out, resp_out;
  ae_sb_init(&json_out, 1024);
  ae_sb_init(&resp_out, 16384);
  int64_t tick_ms = ae_idle_timeout_ms / 2;
  if (tick_ms < 50) tick_ms = 50;
  if (tick_ms > 1000) tick_ms = 1000;
  int64_t last_sweep = ae_now_ms();

#if defined(AE_USE_KQUEUE)
  struct kevent events[128];
  struct timespec ts;
  ts.tv_sec = (time_t)(tick_ms / 1000);
  ts.tv_nsec = (long)((tick_ms % 1000) * 1000000L);
  for (;;) {
    int nev = kevent(w->evfd, NULL, 0, events, 128, &ts);
    int64_t now = ae_now_ms();
    for (int i = 0; i < nev; ++i) {
      AeConn *c = (AeConn*)events[i].udata;
      if (!c) continue;
      c->last_active_ms = now;
      bool dead = (events[i].flags & EV_EOF) != 0;
      if (events[i].filter == EVFILT_WRITE) {
        if (!ae_conn_flush_write(w, c)) dead = true;
        if (c->close_after_write && c->wlen == 0) dead = true;
      } else if (events[i].filter == EVFILT_READ) {
        for (;;) {
          if (c->rlen + 1 >= c->rcap) {
            if (!ae_conn_grow_read(c, c->rcap * 2)) { dead = true; break; }
          }
          ssize_t n = recv(c->fd, c->rbuf + c->rlen, c->rcap - 1 - c->rlen, 0);
          if (n > 0) {
            c->rlen += (size_t)n;
            if (!ae_process_conn(w, c, &arena, &json_out, &resp_out)) { dead = true; break; }
            if (c->close_after_write && c->wlen == 0) { dead = true; break; }
          } else if (n == 0) {
            dead = true;
            break;
          } else {
            if (errno == EAGAIN || errno == EWOULDBLOCK) break;
            dead = true;
            break;
          }
        }
      }
      if (dead) ae_conn_close(w, c);
    }
    if ((now - last_sweep) >= tick_ms) {
      ae_sweep_idle(w, now);
      last_sweep = now;
    }
  }
#elif defined(AE_USE_EPOLL)
  struct epoll_event events[128];
  int one = 1;
  for (;;) {
    int nev = epoll_wait(w->evfd, events, 128, (int)tick_ms);
    int64_t now = ae_now_ms();
    for (int i = 0; i < nev; ++i) {
      AeConn *c = (AeConn*)events[i].data.ptr;
      if (!c) {
        /* Per-worker SO_REUSEPORT non-blocking accept loop */
        for (;;) {
          struct sockaddr_in peer;
          socklen_t plen = sizeof(peer);
          int cfd = accept(w->listen_fd, (struct sockaddr*)&peer, &plen);
          if (cfd < 0) break;
          int fl = fcntl(cfd, F_GETFL, 0);
          if (fl >= 0) fcntl(cfd, F_SETFL, fl | O_NONBLOCK);
          setsockopt(cfd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
          AeConn *nc = ae_conn_new(cfd, (uint32_t)peer.sin_addr.s_addr, now);
          if (!nc) { close(cfd); continue; }
          struct epoll_event cev;
          cev.events = EPOLLIN;
          cev.data.ptr = nc;
          if (epoll_ctl(w->evfd, EPOLL_CTL_ADD, cfd, &cev) < 0) { close(cfd); free(nc); continue; }
          ae_worker_track(w, nc);
        }
        continue;
      }
      ae_worker_track(w, c);
      c->last_active_ms = now;
      bool dead = (events[i].events & (EPOLLERR | EPOLLHUP)) != 0;
      if (!dead && (events[i].events & EPOLLOUT)) {
        if (!ae_conn_flush_write(w, c)) dead = true;
        if (c->close_after_write && c->wlen == 0) dead = true;
      }
      if (!dead && (events[i].events & EPOLLIN)) {
        for (;;) {
          if (c->rlen + 1 >= c->rcap) {
            if (!ae_conn_grow_read(c, c->rcap * 2)) { dead = true; break; }
          }
          ssize_t n = recv(c->fd, c->rbuf + c->rlen, c->rcap - 1 - c->rlen, 0);
          if (n > 0) {
            c->rlen += (size_t)n;
            if (!ae_process_conn(w, c, &arena, &json_out, &resp_out)) { dead = true; break; }
            if (c->close_after_write && c->wlen == 0) { dead = true; break; }
          } else if (n == 0) {
            dead = true;
            break;
          } else {
            if (errno == EAGAIN || errno == EWOULDBLOCK) break;
            dead = true;
            break;
          }
        }
      }
      if (dead) ae_conn_close(w, c);
    }
    if ((now - last_sweep) >= tick_ms) {
      ae_sweep_idle(w, now);
      last_sweep = now;
    }
  }
#else
  (void)w;
#endif
  return NULL;
}

static int ae_bind_listener(const char *host, int port, bool nonblock, bool reuseport, int *actual_port) {
  int srv = socket(AF_INET, SOCK_STREAM, 0);
  if (srv < 0) return -1;
  int one = 1;
  setsockopt(srv, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
#ifdef SO_REUSEPORT
  if (reuseport && setsockopt(srv, SOL_SOCKET, SO_REUSEPORT, &one, sizeof(one)) != 0) {
    close(srv);
    return -1;
  }
#else
  (void)reuseport;
#endif
  if (nonblock) {
    int fl = fcntl(srv, F_GETFL, 0);
    if (fl >= 0) fcntl(srv, F_SETFL, fl | O_NONBLOCK);
  }
  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_family = AF_INET;
  addr.sin_port = htons((uint16_t)port);
  inet_pton(AF_INET, host, &addr.sin_addr);
  if (bind(srv, (struct sockaddr*)&addr, sizeof(addr)) != 0) { close(srv); return -1; }
  if (listen(srv, 4096) != 0) { close(srv); return -1; }
  if (actual_port) {
    socklen_t alen = sizeof(addr);
    getsockname(srv, (struct sockaddr*)&addr, &alen);
    *actual_port = (int)ntohs(addr.sin_port);
  }
  return srv;
}

int main(void) {
  signal(SIGPIPE, SIG_IGN);
  {
    int pn = snprintf(ae_pid_prefix, sizeof(ae_pid_prefix), "req-%d-", (int)getpid());
    ae_pid_prefix_len = (pn > 0 && (size_t)pn < sizeof(ae_pid_prefix)) ? (size_t)pn : 0u;
  }
#if AE_HAS_AUTH
  ae_auth_init();
#endif
  const char *idle_s = getenv("ORKALIO_IDLE_TIMEOUT_MS");
  if (idle_s && atoll(idle_s) >= 100) ae_idle_timeout_ms = (int64_t)atoll(idle_s);
  const char *maxb_s = getenv("ORKALIO_MAX_BODY_BYTES");
  if (maxb_s && atoll(maxb_s) >= 1024) ae_max_req_bytes = (size_t)atoll(maxb_s);
  const char *log_s = getenv("ORKALIO_LOG");
  if (!log_s || !*log_s) log_s = getenv("AETHER_LOG");
  if (log_s && strcmp(log_s, "json") == 0) ae_log_json = true;

__C_DB_INIT__  const char *host = getenv("ORKALIO_HOST");
  if (!host || !*host) host = "127.0.0.1";
  const char *port_s = getenv("PORT");
  int port = (port_s && *port_s) ? atoi(port_s) : 3000;

  long ncpu = sysconf(_SC_NPROCESSORS_ONLN);
  int nworkers = (ncpu > 0 && ncpu <= 16) ? (int)ncpu : (ncpu > 16 ? 16 : 4);
  const char *w_env = getenv("ORKALIO_WORKERS");
  if (w_env && atoi(w_env) > 0 && atoi(w_env) <= 32) nworkers = atoi(w_env);

  AeWorker workers[32];
  memset(workers, 0, sizeof(workers));

#if defined(AE_USE_EPOLL)
  int bound_port = port;
  bool use_reuseport = false;
#ifdef SO_REUSEPORT
  use_reuseport = true;
#endif
  if (use_reuseport) {
    for (int i = 0; i < nworkers; ++i) {
      workers[i].id = i;
      pthread_mutex_init(&workers[i].mu, NULL);
      workers[i].evfd = epoll_create1(0);
      workers[i].listen_fd = ae_bind_listener(host, bound_port, true, true, i == 0 ? &bound_port : NULL);
      if (workers[i].listen_fd < 0) {
        if (i == 0) { perror("bind/listen"); return 1; }
        /* Fallback to single-listener mode if kernel disallows multi-socket SO_REUSEPORT */
        for (int j = 0; j < i; ++j) { close(workers[j].listen_fd); close(workers[j].evfd); }
        use_reuseport = false;
        break;
      }
      struct epoll_event ev;
      ev.events = EPOLLIN;
      ev.data.ptr = NULL;
      epoll_ctl(workers[i].evfd, EPOLL_CTL_ADD, workers[i].listen_fd, &ev);
    }
  }
  if (use_reuseport) {
    printf("[orkalio-native-c11] Listening at http://%s:%d (%d SO_REUSEPORT epoll workers)\n", host, bound_port, nworkers);
    fflush(stdout);
    for (int i = 1; i < nworkers; ++i) {
      pthread_t th;
      pthread_create(&th, NULL, ae_reactor_worker, &workers[i]);
      pthread_detach(th);
    }
    ae_reactor_worker(&workers[0]);
  } else {
    for (int i = 0; i < nworkers; ++i) {
      workers[i].id = i;
      pthread_mutex_init(&workers[i].mu, NULL);
      workers[i].evfd = epoll_create1(0);
      workers[i].listen_fd = -1;
      pthread_t th;
      pthread_create(&th, NULL, ae_reactor_worker, &workers[i]);
      pthread_detach(th);
    }
    int srv = ae_bind_listener(host, port, false, false, &bound_port);
    if (srv < 0) { perror("bind/listen"); return 1; }
    printf("[orkalio-native-c11] Listening at http://%s:%d (%d epoll workers)\n", host, bound_port, nworkers);
    fflush(stdout);
    int one = 1;
    unsigned rr = 0;
    for (;;) {
      struct sockaddr_in peer;
      socklen_t plen = sizeof(peer);
      int cfd = accept(srv, (struct sockaddr*)&peer, &plen);
      if (cfd < 0) continue;
      int fl = fcntl(cfd, F_GETFL, 0);
      if (fl >= 0) fcntl(cfd, F_SETFL, fl | O_NONBLOCK);
      setsockopt(cfd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
      AeConn *c = ae_conn_new(cfd, (uint32_t)peer.sin_addr.s_addr, ae_now_ms());
      if (!c) { close(cfd); continue; }
      AeWorker *w = &workers[(rr++) % (unsigned)nworkers];
      ae_worker_track(w, c);
      struct epoll_event cev;
      cev.events = EPOLLIN;
      cev.data.ptr = c;
      if (epoll_ctl(w->evfd, EPOLL_CTL_ADD, cfd, &cev) < 0) { ae_conn_close(w, c); }
    }
  }
#elif defined(AE_USE_KQUEUE)
  for (int i = 0; i < nworkers; ++i) {
    workers[i].id = i;
    pthread_mutex_init(&workers[i].mu, NULL);
    workers[i].evfd = kqueue();
    workers[i].listen_fd = -1;
    pthread_t th;
    pthread_create(&th, NULL, ae_reactor_worker, &workers[i]);
    pthread_detach(th);
  }
  int bound_port = port;
  int srv = ae_bind_listener(host, port, false, false, &bound_port);
  if (srv < 0) { perror("bind/listen"); return 1; }
  printf("[orkalio-native-c11] Listening at http://%s:%d (%d kqueue reactor workers)\n", host, bound_port, nworkers);
  fflush(stdout);
  int one = 1;
  unsigned rr = 0;
  for (;;) {
    struct sockaddr_in peer;
    socklen_t plen = sizeof(peer);
    int cfd = accept(srv, (struct sockaddr*)&peer, &plen);
    if (cfd < 0) continue;
    int fl = fcntl(cfd, F_GETFL, 0);
    if (fl >= 0) fcntl(cfd, F_SETFL, fl | O_NONBLOCK);
    setsockopt(cfd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
    AeConn *c = ae_conn_new(cfd, (uint32_t)peer.sin_addr.s_addr, ae_now_ms());
    if (!c) { close(cfd); continue; }
    AeWorker *w = &workers[(rr++) % (unsigned)nworkers];
    ae_worker_track(w, c);
    struct kevent ev;
    EV_SET(&ev, cfd, EVFILT_READ, EV_ADD | EV_ENABLE, 0, 0, c);
    if (kevent(w->evfd, &ev, 1, NULL, 0, NULL) < 0) { ae_conn_close(w, c); }
  }
#endif
  return 0;
}
"#;
