//! Ultralight C11 + LLVM (`clang -O3`) native backend (`--target c`).
//!
//! Features:
//! - Linear per-request bump arena allocator (`AeArena`): 1-cycle reset, zero GC pauses.
//! - Auto-vectorizable SIMD loops (`restrict`, `-O3`, NEON/AVX2 on host CPU).
//! - Zero-header `dlopen` SQLite WAL persistence (`uses [db.read, db.write]`) with prepared statements
//!   and thread-safe mutex locking (`db.save`, `db.get`, `db.all`, `db.delete`, `db.count`, `db.exists`).
//! - Multi-threaded POSIX HTTP/1.1 keep-alive server (`pthreads`, `TCP_NODELAY`, `SO_REUSEPORT`)
//!   with compiled JSON writers for `service` programs (`@get`/`@post`/`@put`/`@patch`/`@delete`).
//! - Standalone ~35-50 KB binaries for pure `fn main()` console/compute programs and REST/SQLite APIs.

use super::console;
use crate::ast::{
    BinaryOp, Block, ConstDecl, Expr, ExprKind, FnDecl, Item, ModelDecl, Program, ServiceDecl,
    Stmt, TemplatePart, TypeExpr, UnaryOp,
};
use crate::checker::route_param_names;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const C_LIMIT: &str = "C backend supports pure console programs and HTTP/SQLite services with Int, Float, Bool, String, List, Option, Result, model, db.read/db.write, loops, and JSON. Use --target server or --target console for full runtime features.";

#[derive(Clone, Debug, PartialEq, Eq)]
enum CTy {
    Int,
    Float,
    Bool,
    Str,
    Void,
    ListInt,
    ListFloat,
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
        "String" => Ok(CTy::Str),
        "Void" => Ok(CTy::Void),
        "List" => match t.args.first().map(|e| e.name.as_str()) {
            Some("Int") => Ok(CTy::ListInt),
            Some("Float") => Ok(CTy::ListFloat),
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

pub fn emit_c(program: &Program) -> Result<String, &'static str> {
    let mut models: HashMap<&str, &ModelDecl> = HashMap::new();
    let mut model_order: Vec<&ModelDecl> = Vec::new();
    let mut services: Vec<&ServiceDecl> = Vec::new();
    let mut has_http = false;
    let mut uses_db = false;

    for item in &program.items {
        match item {
            Item::Model(m) => {
                models.insert(m.name.as_str(), m);
                model_order.push(m);
            }
            Item::Service(s) => {
                if s.methods.iter().any(|m| {
                    !m.uses
                        .iter()
                        .all(|u| matches!(u.name.as_str(), "db.read" | "db.write"))
                        || !m.requires.is_empty()
                        || !m.ensures.is_empty()
                        || !m.type_params.is_empty()
                        || m.schedule.is_some()
                        || m.worker_topic.is_some()
                }) {
                    return Err(C_LIMIT);
                }
                if s.methods
                    .iter()
                    .any(|m| m.uses.iter().any(|u| u.name.starts_with("db.")))
                {
                    uses_db = true;
                }
                if s.methods.iter().any(|m| m.http_route.is_some()) {
                    has_http = true;
                }
                services.push(s);
            }
            Item::Fn(f)
                if f.extern_from.is_none()
                    && f.uses
                        .iter()
                        .all(|u| matches!(u.name.as_str(), "db.read" | "db.write"))
                    && f.requires.is_empty()
                    && f.ensures.is_empty()
                    && f.type_params.is_empty() =>
            {
                if f.uses.iter().any(|u| u.name.starts_with("db.")) {
                    uses_db = true;
                }
            }
            Item::Test(_) | Item::Import(_) | Item::Const(_) => {}
            _ => return Err(C_LIMIT),
        }
    }

    if uses_db && !cfg!(unix) {
        return Err(C_LIMIT);
    }

    let is_console_mode = console::entry(program).is_some() && !has_http;
    if !is_console_mode && !has_http {
        return Err(C_LIMIT);
    }

    let mut functions: HashMap<String, (String, CTy)> = HashMap::new();
    let mut fn_list: Vec<(String, &FnDecl, CTy)> = Vec::new();
    let mut fn_counter = 0usize;

    for item in &program.items {
        if let Item::Fn(f) = item {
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
        for (i, f) in m.fields.iter().enumerate() {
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

    // Emit function bodies
    for (cname, f, ret) in &fn_list {
        let mut sc = CScope {
            functions: &functions,
            models: &models,
            locals: HashMap::new(),
            next_id: 0,
            expected_ret: Some(ret.clone()),
        };
        out.push_str(&sc.emit_fn(f, cname, &consts)?);
    }
    for (_, m, cname, ret) in &svc_methods {
        let mut sc = CScope {
            functions: &functions,
            models: &models,
            locals: HashMap::new(),
            next_id: 0,
            expected_ret: Some(ret.clone()),
        };
        out.push_str(&sc.emit_fn(m, cname, &consts)?);
    }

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
        out.push_str(&emit_c_http_server(&svc_methods, &models, uses_db)?);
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
        let mut cols: Vec<(&str, CTy)> = Vec::new();
        let mut scalar_ok = true;
        for f in &m.fields {
            let ft = map_c_ty(&f.ty, models)?;
            if !matches!(ft, CTy::Int | CTy::Float | CTy::Bool | CTy::Str) {
                scalar_ok = false;
                break;
            }
            cols.push((f.name.as_str(), ft));
        }
        if !scalar_ok {
            continue;
        }

        let mn = &m.name;
        init_calls.push_str(&format!("  ae_db_init_M_{mn}();\n"));

        // CREATE TABLE SQL
        let mut ddl_cols = Vec::new();
        let id_sql_type = if id_ty == CTy::Int { "INTEGER" } else { "TEXT" };
        ddl_cols.push(format!("\\\"id\\\" {id_sql_type} PRIMARY KEY"));
        ddl_cols.push("\\\"_seq\\\" INTEGER NOT NULL".to_string());
        for (cname, cty) in &cols {
            if *cname == "id" {
                continue;
            }
            let stype = match cty {
                CTy::Int | CTy::Bool => "INTEGER",
                CTy::Float => "REAL",
                CTy::Str => "TEXT",
                _ => "TEXT",
            };
            ddl_cols.push(format!("\\\"{cname}\\\" {stype}"));
        }
        let create_sql = format!(
            "CREATE TABLE IF NOT EXISTS \\\"{mn}\\\" ({})",
            ddl_cols.join(", ")
        );

        // SELECT columns in exact model field order
        let select_cols: Vec<String> = cols.iter().map(|(c, _)| format!("\\\"{c}\\\"")).collect();
        let select_list = select_cols.join(", ");

        // Prepared statement caches (thread-local lock-free WAL readers + writer cache)
        out.push_str(&format!(
            "static _Thread_local sqlite3_stmt *ae_tls_get_M_{mn} = NULL;\nstatic _Thread_local sqlite3_stmt *ae_tls_all_M_{mn} = NULL;\nstatic sqlite3_stmt *ae_st_get_M_{mn} = NULL;\nstatic sqlite3_stmt *ae_st_all_M_{mn} = NULL;\nstatic sqlite3_stmt *ae_st_save_M_{mn} = NULL;\n"
        ));

        // Init table + sync max _seq
        out.push_str(&format!(
            "static void ae_db_init_M_{mn}(void) {{\n  ae_sqlite.exec(ae_db, \"{create_sql}\", NULL, NULL, NULL);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"SELECT COALESCE(MAX(\\\"_seq\\\"), 0) FROM \\\"{mn}\\\"\", -1, &st, NULL) == 0 && st) {{\n    if (ae_sqlite.step(st) == 100) {{ int64_t mx = ae_sqlite.column_int64(st, 0); if (mx > ae_db_seq) ae_db_seq = mx; }}\n    ae_sqlite.finalize(st);\n  }}\n}}\n"
        ));

        // Row reader helper
        out.push_str(&format!(
            "static M_{mn} ae_db_read_M_{mn}(AeArena *__a, sqlite3_stmt *st) {{\n  M_{mn} r;\n  memset(&r, 0, sizeof(r));\n"
        ));
        for (i, (cname, cty)) in cols.iter().enumerate() {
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
                _ => {}
            }
        }
        out.push_str("  return r;\n}\n");

        // SAVE / UPSERT
        let mut ins_cols = vec!["\\\"id\\\"".to_string(), "\\\"_seq\\\"".to_string()];
        let mut upd_sets = Vec::new();
        for (cname, _) in &cols {
            if *cname == "id" {
                continue;
            }
            ins_cols.push(format!("\\\"{cname}\\\""));
            upd_sets.push(format!("\\\"{cname}\\\"=excluded.\\\"{cname}\\\""));
        }
        let phs = vec!["?"; ins_cols.len()].join(", ");
        let upsert_sql = if upd_sets.is_empty() {
            format!(
                "INSERT INTO \\\"{mn}\\\" ({}) VALUES ({phs}) ON CONFLICT(\\\"id\\\") DO NOTHING",
                ins_cols.join(", ")
            )
        } else {
            format!(
                "INSERT INTO \\\"{mn}\\\" ({}) VALUES ({phs}) ON CONFLICT(\\\"id\\\") DO UPDATE SET {}",
                ins_cols.join(", "),
                upd_sets.join(", ")
            )
        };
        out.push_str(&format!(
            "static M_{mn} ae_db_save_M_{mn}(AeArena *__a, M_{mn} rec) {{\n  pthread_mutex_lock(&ae_db_mu);\n  int64_t seq = ++ae_db_seq;\n"
        ));
        if id_ty == CTy::Str {
            out.push_str("  if (!rec.f_id || !*rec.f_id) { char tmp[40]; snprintf(tmp, sizeof(tmp), \"id-%lld\", (long long)seq); rec.f_id = ae_arena_strdup(__a, tmp); }\n");
        }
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
        for (cname, cty) in &cols {
            if *cname == "id" {
                continue;
            }
            match cty {
                CTy::Int => out.push_str(&format!("    ae_sqlite.bind_int64(st, {bidx}, rec.f_{cname});\n")),
                CTy::Float => out.push_str(&format!("    ae_sqlite.bind_double(st, {bidx}, rec.f_{cname});\n")),
                CTy::Bool => out.push_str(&format!("    ae_sqlite.bind_int64(st, {bidx}, rec.f_{cname} ? 1 : 0);\n")),
                CTy::Str => out.push_str(&format!("    ae_sqlite.bind_text(st, {bidx}, rec.f_{cname} ? rec.f_{cname} : \"\", -1, AE_SQLITE_TRANSIENT);\n")),
                _ => {}
            }
            bidx += 1;
        }
        out.push_str(
            "    ae_sqlite.step(st);\n    ae_sqlite.reset(st);\n    ae_sqlite.clear_bindings(st);\n  }\n  pthread_mutex_unlock(&ae_db_mu);\n  return rec;\n}\n",
        );

        // GET by id (lock-free thread-local mmap WAL reader + cached prepared statement!)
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
        out.push_str(&format!(
            "static AeOpt_M_{mn} ae_db_get_M_{mn}(AeArena *__a, {id_c_arg}) {{\n  AeOpt_M_{mn} out;\n  memset(&out, 0, sizeof(out));\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    if (!ae_tls_get_M_{mn}) ae_sqlite.prepare_v2(rdb, \"SELECT {select_list} FROM \\\"{mn}\\\" WHERE \\\"id\\\" = ? LIMIT 1\", -1, &ae_tls_get_M_{mn}, NULL);\n    sqlite3_stmt *st = ae_tls_get_M_{mn};\n    if (st) {{\n      {bind_id_1}\n      if (ae_sqlite.step(st) == 100) {{ out.some = true; out.val = ae_db_read_M_{mn}(__a, st); }}\n      ae_sqlite.reset(st);\n      ae_sqlite.clear_bindings(st);\n    }}\n    return out;\n  }}\n  pthread_mutex_lock(&ae_db_mu);\n  if (!ae_st_get_M_{mn}) ae_sqlite.prepare_v2(ae_db, \"SELECT {select_list} FROM \\\"{mn}\\\" WHERE \\\"id\\\" = ? LIMIT 1\", -1, &ae_st_get_M_{mn}, NULL);\n  sqlite3_stmt *st = ae_st_get_M_{mn};\n  if (st) {{\n    {bind_id_1}\n    if (ae_sqlite.step(st) == 100) {{ out.some = true; out.val = ae_db_read_M_{mn}(__a, st); }}\n    ae_sqlite.reset(st);\n    ae_sqlite.clear_bindings(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return out;\n}}\n"
        ));

        // ALL rows ordered by _seq ASC (lock-free thread-local mmap WAL reader!)
        out.push_str(&format!(
            "static AeListM_{mn} ae_db_all_M_{mn}(AeArena *__a) {{\n  size_t cap = 16, len = 0;\n  M_{mn} *tmp = (M_{mn}*)malloc(cap * sizeof(M_{mn}));\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    if (!ae_tls_all_M_{mn}) ae_sqlite.prepare_v2(rdb, \"SELECT {select_list} FROM \\\"{mn}\\\" ORDER BY \\\"_seq\\\" ASC\", -1, &ae_tls_all_M_{mn}, NULL);\n    sqlite3_stmt *st = ae_tls_all_M_{mn};\n    if (st) {{\n      while (ae_sqlite.step(st) == 100) {{\n        if (len == cap) {{ cap *= 2; tmp = (M_{mn}*)realloc(tmp, cap * sizeof(M_{mn})); }}\n        tmp[len++] = ae_db_read_M_{mn}(__a, st);\n      }}\n      ae_sqlite.reset(st);\n    }}\n  }} else {{\n    pthread_mutex_lock(&ae_db_mu);\n    if (!ae_st_all_M_{mn}) ae_sqlite.prepare_v2(ae_db, \"SELECT {select_list} FROM \\\"{mn}\\\" ORDER BY \\\"_seq\\\" ASC\", -1, &ae_st_all_M_{mn}, NULL);\n    sqlite3_stmt *st = ae_st_all_M_{mn};\n    if (st) {{\n      while (ae_sqlite.step(st) == 100) {{\n        if (len == cap) {{ cap *= 2; tmp = (M_{mn}*)realloc(tmp, cap * sizeof(M_{mn})); }}\n        tmp[len++] = ae_db_read_M_{mn}(__a, st);\n      }}\n      ae_sqlite.reset(st);\n    }}\n    pthread_mutex_unlock(&ae_db_mu);\n  }}\n  M_{mn} *arr = len ? (M_{mn}*)ae_arena_alloc(__a, len * sizeof(M_{mn})) : NULL;\n  if (len) memcpy(arr, tmp, len * sizeof(M_{mn}));\n  free(tmp);\n  return (AeListM_{mn}){{ arr, len, len }};\n}}\n"
        ));

        // DELETE by id
        out.push_str(&format!(
            "static bool ae_db_delete_M_{mn}({id_c_arg}) {{\n  bool ok = false;\n  pthread_mutex_lock(&ae_db_mu);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"DELETE FROM \\\"{mn}\\\" WHERE \\\"id\\\" = ?\", -1, &st, NULL) == 0 && st) {{\n    {bind_id_1}\n    ae_sqlite.step(st);\n    ok = ae_sqlite.changes(ae_db) > 0;\n    ae_sqlite.finalize(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return ok;\n}}\n"
        ));

        // COUNT (lock-free reader when on WAL disk)
        out.push_str(&format!(
            "static int64_t ae_db_count_M_{mn}(void) {{\n  int64_t c = 0;\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(rdb, \"SELECT COUNT(*) FROM \\\"{mn}\\\"\", -1, &st, NULL) == 0 && st) {{\n      if (ae_sqlite.step(st) == 100) c = ae_sqlite.column_int64(st, 0);\n      ae_sqlite.finalize(st);\n    }}\n    return c;\n  }}\n  pthread_mutex_lock(&ae_db_mu);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"SELECT COUNT(*) FROM \\\"{mn}\\\"\", -1, &st, NULL) == 0 && st) {{\n    if (ae_sqlite.step(st) == 100) c = ae_sqlite.column_int64(st, 0);\n    ae_sqlite.finalize(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return c;\n}}\n"
        ));

        // EXISTS (lock-free reader when on WAL disk)
        out.push_str(&format!(
            "static bool ae_db_exists_M_{mn}({id_c_arg}) {{\n  bool ex = false;\n  sqlite3 *rdb = ae_db_reader();\n  if (rdb) {{\n    sqlite3_stmt *st = NULL;\n    if (ae_sqlite.prepare_v2(rdb, \"SELECT 1 FROM \\\"{mn}\\\" WHERE \\\"id\\\" = ? LIMIT 1\", -1, &st, NULL) == 0 && st) {{\n      {bind_id_1}\n      ex = (ae_sqlite.step(st) == 100);\n      ae_sqlite.finalize(st);\n    }}\n    return ex;\n  }}\n  pthread_mutex_lock(&ae_db_mu);\n  sqlite3_stmt *st = NULL;\n  if (ae_sqlite.prepare_v2(ae_db, \"SELECT 1 FROM \\\"{mn}\\\" WHERE \\\"id\\\" = ? LIMIT 1\", -1, &st, NULL) == 0 && st) {{\n    {bind_id_1}\n    ex = (ae_sqlite.step(st) == 100);\n    ae_sqlite.finalize(st);\n  }}\n  pthread_mutex_unlock(&ae_db_mu);\n  return ex;\n}}\n"
        ));
    }

    out.push_str(&format!(
        "static void ae_db_init_all(void) {{\n{init_calls}}}\n"
    ));
    Ok(out)
}

fn emit_c_http_server(
    svc_methods: &[(&ServiceDecl, &FnDecl, String, CTy)],
    models: &HashMap<&str, &ModelDecl>,
    uses_db: bool,
) -> Result<String, &'static str> {
    let mut dispatch = String::new();
    for (_, m, cname, ret_ty) in svc_methods {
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

        let mut call_args = vec!["arena".to_string()];
        let has_body = matches!(route.method.as_str(), "POST" | "PUT" | "PATCH");
        for (idx, p) in m.params.iter().enumerate() {
            let pty = map_c_ty(&p.ty, models)?;
            let var = format!("arg_{idx}");
            if path_set.contains(p.name.as_str()) {
                let seg_idx = route_segs
                    .iter()
                    .position(|s| s.strip_prefix(':') == Some(p.name.as_str()))
                    .ok_or(C_LIMIT)?;
                dispatch.push_str(&emit_c_parse_scalar(
                    &var,
                    &format!("ae_url_decode(arena, segs[{seg_idx}])"),
                    &pty,
                )?);
            } else if has_body {
                dispatch.push_str(&emit_c_parse_body(&var, &p.name, &pty)?);
            } else {
                dispatch.push_str(&emit_c_parse_scalar(
                    &var,
                    &format!("ae_query_param(arena, query, {})", c_escape(&p.name)),
                    &pty,
                )?);
            }
            call_args.push(var);
        }

        match ret_ty {
            CTy::Void => {
                dispatch.push_str(&format!(
                    "    {cname}({});\n    ae_sb_puts(out, \"null\", 4);\n    return 200;\n  }}\n",
                    call_args.join(", ")
                ));
            }
            CTy::Option(inner) => {
                dispatch.push_str(&format!(
                    "    {} __r = {cname}({});\n    if (__r.some) {{\n{}      return 200;\n    }}\n    ae_sb_puts(out, \"{{\\\"error\\\":\\\"Not found\\\"}}\", 21);\n    return 404;\n  }}\n",
                    ret_ty.c_type(),
                    call_args.join(", "),
                    emit_c_json_write("out", "__r.val", inner)
                ));
            }
            CTy::Result(inner) => {
                dispatch.push_str(&format!(
                    "    {} __r = {cname}({});\n    if (__r.ok) {{\n{}      return 200;\n    }}\n    ae_sb_puts(out, \"{{\\\"error\\\":\", 9);\n    ae_sb_json_str(out, __r.err ? __r.err : \"Request failed\");\n    ae_sb_putc(out, '}}');\n    return ae_err_status(__r.err);\n  }}\n",
                    ret_ty.c_type(),
                    call_args.join(", "),
                    emit_c_json_write("out", "__r.val", inner)
                ));
            }
            _ => {
                dispatch.push_str(&format!(
                    "    {} __r = {cname}({});\n{}    return 200;\n  }}\n",
                    ret_ty.c_type(),
                    call_args.join(", "),
                    emit_c_json_write("out", "__r", ret_ty)
                ));
            }
        }
    }
    let db_init = if uses_db {
        "  if (!ae_db_open()) { fprintf(stderr, \"[orkalio-native-c11] Failed to open SQLite\\n\"); return 1; }\n  ae_db_init_all();\n"
    } else {
        ""
    };
    let health_json = if uses_db {
        "{\\\"ok\\\":true,\\\"runtime\\\":\\\"orkalio-native-c11\\\",\\\"db\\\":\\\"sqlite\\\"}"
    } else {
        "{\\\"ok\\\":true,\\\"runtime\\\":\\\"orkalio-native-c11\\\"}"
    };
    Ok(C_HTTP_SERVER
        .replace("__C_DISPATCH__", &dispatch)
        .replace("__C_DB_INIT__", db_init)
        .replace("__C_HEALTH_JSON__", health_json))
}

fn emit_c_parse_scalar(var: &str, expr: &str, ty: &CTy) -> Result<String, &'static str> {
    match ty {
        CTy::Str => Ok(format!(
            "    const char *{var} = {expr};\n    if (!{var}) {{ ae_sb_puts(out, \"{{\\\"error\\\":\\\"missing parameter\\\"}}\", 29); return 400; }}\n"
        )),
        CTy::Int => Ok(format!(
            "    const char *{var}_s = {expr};\n    if (!{var}_s) {{ ae_sb_puts(out, \"{{\\\"error\\\":\\\"missing parameter\\\"}}\", 29); return 400; }}\n    char *{var}_e = NULL; int64_t {var} = strtoll({var}_s, &{var}_e, 10);\n    if ({var}_e == {var}_s) {{ ae_sb_puts(out, \"{{\\\"error\\\":\\\"invalid Int\\\"}}\", 23); return 400; }}\n"
        )),
        CTy::Float => Ok(format!(
            "    const char *{var}_s = {expr};\n    if (!{var}_s) {{ ae_sb_puts(out, \"{{\\\"error\\\":\\\"missing parameter\\\"}}\", 29); return 400; }}\n    char *{var}_e = NULL; double {var} = strtod({var}_s, &{var}_e);\n    if ({var}_e == {var}_s) {{ ae_sb_puts(out, \"{{\\\"error\\\":\\\"invalid Float\\\"}}\", 25); return 400; }}\n"
        )),
        CTy::Bool => Ok(format!(
            "    const char *{var}_s = {expr};\n    if (!{var}_s) {{ ae_sb_puts(out, \"{{\\\"error\\\":\\\"missing parameter\\\"}}\", 29); return 400; }}\n    bool {var} = (strcmp({var}_s, \"true\") == 0 || strcmp({var}_s, \"1\") == 0);\n"
        )),
        _ => Err(C_LIMIT),
    }
}

fn emit_c_parse_body(var: &str, key: &str, ty: &CTy) -> Result<String, &'static str> {
    let raw = format!("ae_json_field(arena, body, {})", c_escape(key));
    emit_c_parse_scalar(var, &raw, ty)
}

struct CScope<'a> {
    functions: &'a HashMap<String, (String, CTy)>,
    models: &'a HashMap<&'a str, &'a ModelDecl>,
    locals: HashMap<String, (String, CTy)>,
    next_id: usize,
    expected_ret: Option<CTy>,
}

impl<'a> CScope<'a> {
    fn alloc(&mut self, name: &str, ty: CTy) -> String {
        let cname = format!("v{}", self.next_id);
        self.next_id += 1;
        self.locals.insert(name.to_string(), (cname.clone(), ty));
        cname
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
                Stmt::Expr(e) => {
                    if let ExprKind::If {
                        cond,
                        then_block,
                        else_block,
                    } = &e.kind
                    {
                        let (c, _) = self.expr(cond)?;
                        let tb = self.block(then_block, is_tail)?;
                        if let Some(eb) = else_block {
                            let ebs = self.block(eb, is_tail)?;
                            out.push_str(&format!("  if ({c}) {{\n{tb}  }} else {{\n{ebs}  }}\n"));
                        } else {
                            out.push_str(&format!("  if ({c}) {{\n{tb}  }}\n"));
                        }
                    } else {
                        let (val, ty) = self.expr(e)?;
                        if is_tail && ty != CTy::Void {
                            out.push_str(&format!("  return {val};\n"));
                        } else {
                            out.push_str(&format!("  {val};\n"));
                        }
                    }
                }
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
                let mut is_float = false;
                for item in items {
                    let (v, t) = self.expr(item)?;
                    if t == CTy::Float {
                        is_float = true;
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
                    return match (ty, field.as_str()) {
                        (CTy::ListInt | CTy::ListFloat | CTy::ListModel(_), "len")
                            if args.is_empty() =>
                        {
                            Ok((format!("((int64_t)({obj}).len)"), CTy::Int))
                        }
                        (CTy::ListInt | CTy::ListFloat | CTy::ListModel(_), "is_empty")
                            if args.is_empty() =>
                        {
                            Ok((format!("(({obj}).len == 0)"), CTy::Bool))
                        }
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

                if let Some(m) = self.models.get(n.as_str()) {
                    let mut by_name: HashMap<String, String> = HashMap::new();
                    for (pos, a) in args.iter().enumerate() {
                        let fname = a
                            .name
                            .clone()
                            .or_else(|| m.fields.get(pos).map(|f| f.name.clone()))
                            .ok_or(C_LIMIT)?;
                        let (v, _) = self.expr(&a.value)?;
                        by_name.insert(fname, v);
                    }
                    let mut inits = Vec::with_capacity(m.fields.len());
                    for f in &m.fields {
                        let v = if let Some(given) = by_name.remove(&f.name) {
                            given
                        } else if let Some(def) = &f.default {
                            self.expr(def)?.0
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
                        CTy::ListInt | CTy::ListFloat | CTy::ListModel(_) => {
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
        cmd.arg("-std=c11").arg("-O3");
        if cfg!(target_arch = "aarch64") || cfg!(target_arch = "x86_64") {
            cmd.arg("-march=native");
        }
        cmd.arg(&c_path).arg("-o").arg(&bin_path).arg("-lm");
        if cfg!(unix) {
            cmd.arg("-pthread").arg("-ldl");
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
        artifacts.push(bin_path);
    }

    Ok(artifacts)
}

const C_PRELUDE: &str = r#"/* Generated by Orkalio C11 + LLVM backend (Arena Allocator + SIMD + Multi-Core HTTP) */
#ifdef __APPLE__
#define _DARWIN_C_SOURCE 1
#endif
#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>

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
  const unsigned char *p = (const unsigned char*)s;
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
  return 400;
}
"#;

const C_SQLITE_RUNTIME: &str = r#"
#include <dlfcn.h>
#include <pthread.h>
#include <sys/stat.h>

typedef struct sqlite3 sqlite3;
typedef struct sqlite3_stmt sqlite3_stmt;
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
  int (*bind_text)(sqlite3_stmt*, int, const char*, int, ae_sqlite_destructor);
  int (*bind_int64)(sqlite3_stmt*, int, int64_t);
  int (*bind_double)(sqlite3_stmt*, int, double);
  const unsigned char *(*column_text)(sqlite3_stmt*, int);
  int64_t (*column_int64)(sqlite3_stmt*, int);
  double (*column_double)(sqlite3_stmt*, int);
  int (*changes)(sqlite3*);
} ae_sqlite;

static sqlite3 *ae_db = NULL;
static pthread_mutex_t ae_db_mu = PTHREAD_MUTEX_INITIALIZER;
static int64_t ae_db_seq = 0;
static char ae_db_path_buf[512];
static bool ae_db_is_mem = false;
static _Thread_local sqlite3 *ae_tls_reader_db = NULL;

static inline sqlite3 *ae_db_reader(void) {
  if (ae_db_is_mem) return NULL;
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

static bool ae_db_open(void) {
  if (ae_db) return true;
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
  AE_LOAD_SYM(h, ae_sqlite.bind_text, "sqlite3_bind_text");
  AE_LOAD_SYM(h, ae_sqlite.bind_int64, "sqlite3_bind_int64");
  AE_LOAD_SYM(h, ae_sqlite.bind_double, "sqlite3_bind_double");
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
"#;

const C_HTTP_SERVER: &str = r#"
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>
#include <poll.h>
#include <signal.h>
#include <pthread.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/socket.h>
#include <ctype.h>
#if defined(__APPLE__) || defined(__FreeBSD__)
#include <sys/event.h>
#define AE_USE_KQUEUE 1
#elif defined(__linux__)
#include <sys/epoll.h>
#define AE_USE_EPOLL 1
#endif

static int ae_hex_val(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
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

static const char *ae_json_field(AeArena *a, const char *body, const char *key) {
  if (!body || !*body) return NULL;
  size_t klen = strlen(key);
  char pat[128];
  if (klen + 3 >= sizeof(pat)) return NULL;
  pat[0] = '"'; memcpy(pat + 1, key, klen); pat[klen + 1] = '"'; pat[klen + 2] = '\0';
  const char *p = body;
  while ((p = strstr(p, pat)) != NULL) {
    p += klen + 2;
    while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') ++p;
    if (*p != ':') continue;
    ++p;
    while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') ++p;
    if (*p == '"') {
      ++p;
      const char *start = p;
      while (*p && *p != '"') { if (*p == '\\' && p[1]) p += 2; else ++p; }
      size_t len = (size_t)(p - start);
      char *out = (char*)ae_arena_alloc(a, len + 1);
      size_t j = 0;
      for (size_t i = 0; i < len; ++i) {
        if (start[i] == '\\' && i + 1 < len) {
          ++i;
          out[j++] = start[i] == 'n' ? '\n' : start[i] == 'r' ? '\r' : start[i] == 't' ? '\t' : start[i];
        } else out[j++] = start[i];
      }
      out[j] = '\0';
      return out;
    } else {
      const char *start = p;
      while (*p && *p != ',' && *p != '}' && *p != ']' && !isspace((unsigned char)*p)) ++p;
      size_t len = (size_t)(p - start);
      char *out = (char*)ae_arena_alloc(a, len + 1);
      memcpy(out, start, len);
      out[len] = '\0';
      return out;
    }
  }
  return NULL;
}

static inline int ae_dispatch(AeArena *arena, const char *method, char *raw_path, const char *body, AeStrBuf *out) {
  char *q = strchr(raw_path, '?');
  const char *query = "";
  if (q) { *q = '\0'; query = q + 1; }
  size_t plen = strlen(raw_path);
  while (plen > 1 && raw_path[plen - 1] == '/') raw_path[--plen] = '\0';
  const char *path = raw_path;
  if (path[1] == '_' && (strcmp(path, "/_aether/health") == 0 || strcmp(path, "/_orkalio/health") == 0)) {
    const char *h = "__C_HEALTH_JSON__";
    ae_sb_puts(out, h, strlen(h));
    return 200;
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

static inline void ae_append_http_resp(AeStrBuf *resp, int status, const AeStrBuf *json) {
  if (status == 200) {
    static const char h200[] = "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\nContent-Length: ";
    ae_sb_puts(resp, h200, sizeof(h200) - 1);
  } else if (status == 404) {
    static const char h404[] = "HTTP/1.1 404 Not Found\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\nContent-Length: ";
    ae_sb_puts(resp, h404, sizeof(h404) - 1);
  } else if (status == 400) {
    static const char h400[] = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\nContent-Length: ";
    ae_sb_puts(resp, h400, sizeof(h400) - 1);
  } else {
    char tmp[64];
    int n = snprintf(tmp, sizeof(tmp), "HTTP/1.1 %d Error\r\n", status);
    ae_sb_puts(resp, tmp, (size_t)n);
    static const char hcom[] = "Content-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\nContent-Length: ";
    ae_sb_puts(resp, hcom, sizeof(hcom) - 1);
  }
  ae_sb_u64(resp, (uint64_t)json->len);
  ae_sb_puts(resp, "\r\n\r\n", 4);
  ae_sb_puts(resp, json->data, json->len);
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

static inline bool ae_flush_all(int fd, const char *data, size_t len) {
  size_t sent = 0;
  while (sent < len) {
    ssize_t w = send(fd, data + sent, len - sent, 0);
    if (w > 0) {
      sent += (size_t)w;
      continue;
    }
    if (w < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
      struct pollfd pfd = { fd, POLLOUT, 0 };
      if (poll(&pfd, 1, 1000) <= 0) return false;
      continue;
    }
    return false;
  }
  return true;
}

typedef struct {
  int fd;
  size_t filled;
  char rbuf[16384];
} AeConn;

typedef struct {
  int evfd;
  int id;
} AeWorker;

static inline bool ae_process_conn(AeConn *c, AeArena *arena, AeStrBuf *json_out, AeStrBuf *resp_out) {
  resp_out->len = 0;
  size_t consumed = 0;
  for (;;) {
    size_t avail = c->filled - consumed;
    char *req = c->rbuf + consumed;
    char *hdr_end = ae_find_hdr_end(req, avail);
    if (!hdr_end) break;
    size_t hdr_len = (size_t)(hdr_end - req);
    char *sp1 = (char*)memchr(req, ' ', hdr_len);
    if (!sp1) return false;
    char *tstart = sp1 + 1;
    char *sp2 = (char*)memchr(tstart, ' ', (size_t)(hdr_end - tstart));
    if (!sp2) return false;

    size_t content_len = 0;
    if (req[0] == 'P') {
      req[hdr_len] = '\0';
      const char *cl = strstr(sp2 + 1, "Content-Length:");
      if (!cl) cl = strstr(sp2 + 1, "content-length:");
      if (cl) content_len = (size_t)strtoull(cl + 15, NULL, 10);
      req[hdr_len] = '\r';
    }
    size_t total = hdr_len + 4 + content_len;
    if (avail < total) break;

    *sp1 = '\0';
    *sp2 = '\0';
    char saved_ch = req[total];
    req[total] = '\0';
    const char *body = req + hdr_len + 4;

    ae_arena_reset(arena);
    json_out->len = 0;
    int status = ae_dispatch(arena, req, tstart, body, json_out);
    ae_append_http_resp(resp_out, status, json_out);

    req[total] = saved_ch;
    consumed += total;
  }
  if (consumed > 0) {
    if (c->filled > consumed) memmove(c->rbuf, c->rbuf + consumed, c->filled - consumed);
    c->filled -= consumed;
  }
  if (resp_out->len > 0) {
    return ae_flush_all(c->fd, resp_out->data, resp_out->len);
  }
  return true;
}

static void *ae_reactor_worker(void *arg) {
  AeWorker *w = (AeWorker*)arg;
  AeArena arena;
  ae_arena_init(&arena, 65536);
  AeStrBuf json_out, resp_out;
  ae_sb_init(&json_out, 1024);
  ae_sb_init(&resp_out, 16384);

#if defined(AE_USE_KQUEUE)
  struct kevent events[128];
  for (;;) {
    int nev = kevent(w->evfd, NULL, 0, events, 128, NULL);
    if (nev <= 0) continue;
    for (int i = 0; i < nev; ++i) {
      AeConn *c = (AeConn*)events[i].udata;
      if (!c) continue;
      bool dead = (events[i].flags & EV_EOF) != 0;
      for (;;) {
        if (c->filled >= sizeof(c->rbuf) - 1) break;
        ssize_t n = recv(c->fd, c->rbuf + c->filled, sizeof(c->rbuf) - 1 - c->filled, 0);
        if (n > 0) {
          c->filled += (size_t)n;
          if (!ae_process_conn(c, &arena, &json_out, &resp_out)) { dead = true; break; }
        } else if (n == 0) {
          dead = true;
          break;
        } else {
          if (errno == EAGAIN || errno == EWOULDBLOCK) break;
          dead = true;
          break;
        }
      }
      if (dead) {
        close(c->fd);
        free(c);
      }
    }
  }
#elif defined(AE_USE_EPOLL)
  struct epoll_event events[128];
  for (;;) {
    int nev = epoll_wait(w->evfd, events, 128, -1);
    if (nev <= 0) continue;
    for (int i = 0; i < nev; ++i) {
      AeConn *c = (AeConn*)events[i].data.ptr;
      if (!c) continue;
      bool dead = (events[i].events & (EPOLLERR | EPOLLHUP)) != 0;
      for (;;) {
        if (c->filled >= sizeof(c->rbuf) - 1) break;
        ssize_t n = recv(c->fd, c->rbuf + c->filled, sizeof(c->rbuf) - 1 - c->filled, 0);
        if (n > 0) {
          c->filled += (size_t)n;
          if (!ae_process_conn(c, &arena, &json_out, &resp_out)) { dead = true; break; }
        } else if (n == 0) {
          dead = true;
          break;
        } else {
          if (errno == EAGAIN || errno == EWOULDBLOCK) break;
          dead = true;
          break;
        }
      }
      if (dead) {
        epoll_ctl(w->evfd, EPOLL_CTL_DEL, c->fd, NULL);
        close(c->fd);
        free(c);
      }
    }
  }
#else
  (void)w;
#endif
  return NULL;
}

int main(void) {
  signal(SIGPIPE, SIG_IGN);
__C_DB_INIT__  const char *host = getenv("ORKALIO_HOST");
  if (!host || !*host) host = "127.0.0.1";
  const char *port_s = getenv("PORT");
  int port = (port_s && *port_s) ? atoi(port_s) : 3000;

  long ncpu = sysconf(_SC_NPROCESSORS_ONLN);
  int nworkers = (ncpu > 0 && ncpu <= 16) ? (int)ncpu : (ncpu > 16 ? 16 : 4);
  const char *w_env = getenv("ORKALIO_WORKERS");
  if (w_env && atoi(w_env) > 0 && atoi(w_env) <= 32) nworkers = atoi(w_env);

  AeWorker workers[32];
  for (int i = 0; i < nworkers; ++i) {
    workers[i].id = i;
#if defined(AE_USE_KQUEUE)
    workers[i].evfd = kqueue();
#elif defined(AE_USE_EPOLL)
    workers[i].evfd = epoll_create1(0);
#else
    workers[i].evfd = -1;
#endif
    pthread_t th;
    pthread_create(&th, NULL, ae_reactor_worker, &workers[i]);
    pthread_detach(th);
  }

  int srv = socket(AF_INET, SOCK_STREAM, 0);
  int one = 1;
  setsockopt(srv, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
#ifdef SO_REUSEPORT
  setsockopt(srv, SOL_SOCKET, SO_REUSEPORT, &one, sizeof(one));
#endif
  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_family = AF_INET;
  addr.sin_port = htons((uint16_t)port);
  inet_pton(AF_INET, host, &addr.sin_addr);
  if (bind(srv, (struct sockaddr*)&addr, sizeof(addr)) != 0) { perror("bind"); return 1; }
  if (listen(srv, 4096) != 0) { perror("listen"); return 1; }
  socklen_t alen = sizeof(addr);
  getsockname(srv, (struct sockaddr*)&addr, &alen);
  printf("[orkalio-native-c11] Listening at http://%s:%d (%d reactor workers)\n", host, ntohs(addr.sin_port), nworkers);
  fflush(stdout);

  unsigned rr = 0;
  for (;;) {
    int cfd = accept(srv, NULL, NULL);
    if (cfd < 0) continue;
    int fl = fcntl(cfd, F_GETFL, 0);
    if (fl >= 0) fcntl(cfd, F_SETFL, fl | O_NONBLOCK);
    setsockopt(cfd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
    AeConn *c = (AeConn*)malloc(sizeof(AeConn));
    if (!c) { close(cfd); continue; }
    c->fd = cfd;
    c->filled = 0;
    AeWorker *w = &workers[(rr++) % (unsigned)nworkers];
#if defined(AE_USE_KQUEUE)
    struct kevent ev;
    EV_SET(&ev, cfd, EVFILT_READ, EV_ADD | EV_ENABLE, 0, 0, c);
    if (kevent(w->evfd, &ev, 1, NULL, 0, NULL) < 0) { close(cfd); free(c); }
#elif defined(AE_USE_EPOLL)
    struct epoll_event ev;
    ev.events = EPOLLIN;
    ev.data.ptr = c;
    if (epoll_ctl(w->evfd, EPOLL_CTL_ADD, cfd, &ev) < 0) { close(cfd); free(c); }
#else
    close(cfd); free(c);
#endif
  }
  return 0;
}
"#;
