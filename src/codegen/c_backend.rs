//! Ultralight Full-Stack C11 + LLVM (`clang -O3`) Native Backend (`--target c`).
//!
//! Features:
//! - Per-request bump arena with stable allocations and reclaimable overflow blocks.
//! - Multi-core non-blocking `kqueue` (macOS/BSD) & `epoll` + per-worker `SO_REUSEPORT` (Linux) reactor.
//! - True non-blocking async write queue (`EVFILT_WRITE` / `EPOLLOUT`) — zero blocking `poll()`.
//! - Idle / slowloris connection reaper (`ORKALIO_IDLE_TIMEOUT_MS`) & dynamic growable request buffers
//!   up to 4 MB (`413 Payload Too Large` guard), strict `Connection: close` & `OPTIONS` CORS support.
//! - Full depth-tracking JSON body parser supporting nested `model`s, `List<T>`, UTF-8 `\uXXXX`,
//!   and typed RPC `POST /_aether/rpc/<Service>/<method>` (`{"args":[...]}`).
//! - Zero-header `dlopen` SQLite WAL engine with lock-free thread-local `mmap` readers and
//!   parameterized queries shared with a lazily connected PostgreSQL pool.
//! - Full-stack single-binary mode: embeds minified Web SPA (`index.html`, `app.js`, `styles.css`)
//!   with strong `ETag` (`304 Not Modified`) and compile-time OpenAPI 3.1 (`/_aether/openapi.json`).
//! - FIPS-180-4 SHA-256 + RFC 2104 HMAC-SHA256 `@auth`, per-IP `@rate_limit`, DB-invalidated `@cache`,
//!   and atomic `/_aether/metrics`.

use super::console;
use crate::ast::{
    BinaryOp, Block, CallArg, ConstDecl, Expr, ExprKind, FnDecl, HttpHookKind, Item, ModelDecl,
    OnDeletePolicy, Pattern, Program, ScheduleKind, ServiceDecl, Stmt, TemplatePart, TypeExpr,
    UnaryOp,
};
use crate::checker::route_param_names;
use crate::span::Span;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const C_LIMIT: &str = "C backend supports pure console programs, REST/RPC/SQLite/PostgreSQL services, db.sql/db.exec, @worker/@every/@cron/queue.*, WebSockets (on_channel/realtime.*), net.get/net.post, ai.*, file uploads, and full-stack Web+API apps with Int, Float, Bool, String, List (including nested List<List<T>>), Map<V>, Option, Result<T, E>, generic model<T>, generic enum<T>, type aliases, trait, impl, match, HTTP hooks, @auth, @rate_limit, @cache. Use --target server or --target all for JS-only runtime features.";

thread_local! {
    /// The first expression the current `emit_c` could not lower.
    static UNSUPPORTED: Cell<Option<Span>> = const { Cell::new(None) };
}

/// Where the last failed `emit_c` stopped, when it was inside a function body.
pub fn take_unsupported() -> Option<Span> {
    UNSUPPORTED.with(Cell::take)
}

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
    ListEnum(String),
    ListAny(Box<CTy>),
    Map(Box<CTy>),
    Model(String),
    Enum(String),
    Option(Box<CTy>),
    Result(Box<CTy>, Box<CTy>),
}

impl CTy {
    fn result_str(ok: Self) -> Self {
        Self::Result(Box::new(ok), Box::new(Self::Str))
    }

    fn list_of(elem: Self) -> Self {
        match elem {
            Self::Int => Self::ListInt,
            Self::Float => Self::ListFloat,
            Self::Str => Self::ListStr,
            Self::Model(m) => Self::ListModel(m),
            Self::Enum(e) => Self::ListEnum(e),
            other => Self::ListAny(Box::new(other)),
        }
    }

    fn is_predeclared_inner(&self) -> bool {
        matches!(
            self,
            Self::Int
                | Self::Float
                | Self::Bool
                | Self::Str
                | Self::ListInt
                | Self::ListFloat
                | Self::ListStr
                | Self::Model(_)
                | Self::Enum(_)
                | Self::ListModel(_)
                | Self::ListEnum(_)
        )
    }

    fn element(&self) -> Result<Self, &'static str> {
        match self {
            Self::ListInt => Ok(Self::Int),
            Self::ListFloat => Ok(Self::Float),
            Self::ListStr => Ok(Self::Str),
            Self::ListEnum(n) => Ok(Self::Enum(n.clone())),
            Self::ListModel(n) => Ok(Self::Model(n.clone())),
            Self::ListAny(inner) => Ok(*inner.clone()),
            _ => Err(C_LIMIT),
        }
    }

    fn tag_suffix(&self) -> Result<String, &'static str> {
        match self {
            CTy::Int => Ok("I64".into()),
            CTy::Float => Ok("F64".into()),
            CTy::Bool => Ok("Bool".into()),
            CTy::Str => Ok("Str".into()),
            CTy::ListInt => Ok("ListI64".into()),
            CTy::ListFloat => Ok("ListF64".into()),
            CTy::ListStr => Ok("ListStr".into()),
            CTy::ListEnum(n) => Ok(format!("ListE_{n}")),
            CTy::ListModel(m) => Ok(format!("ListM_{m}")),
            CTy::ListAny(inner) => Ok(format!("List_{}", inner.tag_suffix()?)),
            CTy::Map(val) => Ok(format!("Map_{}", val.tag_suffix()?)),
            CTy::Model(m) => Ok(format!("M_{m}")),
            CTy::Enum(m) => Ok(format!("E_{m}")),
            CTy::Option(inner) => Ok(format!("Opt_{}", inner.tag_suffix()?)),
            CTy::Result(ok, err) => {
                if **err == CTy::Str {
                    Ok(format!("Res_{}", ok.tag_suffix()?))
                } else {
                    Ok(format!("Res_{}__E_{}", ok.tag_suffix()?, err.tag_suffix()?))
                }
            }
            CTy::Void => Err(C_LIMIT),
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
            CTy::ListEnum(n) => format!("AeListE_{n}"),
            CTy::ListModel(m) => format!("AeListM_{m}"),
            CTy::ListAny(inner) => format!("AeList_{}", inner.tag_suffix().unwrap_or_default()),
            CTy::Map(val) => format!("AeMap_{}", val.tag_suffix().unwrap_or_default()),
            CTy::Model(n) => format!("M_{n}"),
            CTy::Enum(n) => format!("E_{n}"),
            CTy::Option(inner) => format!("AeOpt_{}", inner.tag_suffix().unwrap_or_default()),
            CTy::Result(ok, err) => {
                if **err == CTy::Str {
                    format!("AeRes_{}", ok.tag_suffix().unwrap_or_default())
                } else {
                    format!(
                        "AeRes_{}__E_{}",
                        ok.tag_suffix().unwrap_or_default(),
                        err.tag_suffix().unwrap_or_default()
                    )
                }
            }
        }
    }
}

#[derive(Default)]
struct CTypeRegistry {
    seen: HashSet<String>,
    typedefs: String,
    helpers: String,
}

impl CTypeRegistry {
    fn register(&mut self, ty: &CTy) {
        match ty {
            CTy::Int
            | CTy::Float
            | CTy::Bool
            | CTy::Str
            | CTy::Void
            | CTy::ListInt
            | CTy::ListFloat
            | CTy::ListStr
            | CTy::ListModel(_)
            | CTy::ListEnum(_)
            | CTy::Model(_)
            | CTy::Enum(_) => {}
            CTy::ListAny(inner) => {
                self.register(inner);
                let Ok(sfx) = inner.tag_suffix() else { return };
                let key = format!("AeList_{sfx}");
                if !self.seen.insert(key.clone()) {
                    return;
                }
                let ict = inner.c_type();
                self.typedefs.push_str(&format!(
                    "typedef struct {{ {ict} *data; size_t len; size_t cap; }} {key};\n\
                     static void ae_json_list_{sfx}(AeStrBuf *, {key});\n\
                     static bool ae_parse_list_{sfx}(AeArena *, const char *, {key} *);\n"
                ));
                let write_el = emit_c_json_write("b", "xs.data[i]", inner);
                let dec_el = emit_c_decode_into("&item", "el", inner, "return false;");
                self.helpers.push_str(&format!(
                    "static void ae_json_list_{sfx}(AeStrBuf *b, {key} xs) {{\n\
                     \x20 ae_sb_putc(b, '[');\n\
                     \x20 for (size_t i = 0; i < xs.len; ++i) {{ if (i) ae_sb_putc(b, ',');\n{write_el}  }}\n\
                     \x20 ae_sb_putc(b, ']');\n\
                     }}\n\
                     static bool ae_parse_list_{sfx}(AeArena *a, const char *json, {key} *out) {{\n\
                     \x20 *out = ({key}){{0}};\n\
                     \x20 if (!json || *ae_json_ws(json) != '[') return false;\n\
                     \x20 for (;;) {{\n\
                     \x20   bool found = false;\n\
                     \x20   const char *el = ae_json_array_elem(a, json, out->len, &found);\n\
                     \x20   if (!found) return true;\n\
                     \x20   {ict} item; memset(&item, 0, sizeof(item));\n\
                     \x20   {dec_el}\n\
                     \x20   AE_PUSH(a, *out, item);\n\
                     \x20 }}\n\
                     }}\n"
                ));
            }
            CTy::Map(val) => {
                let opt_v = CTy::Option(val.clone());
                let list_v = CTy::list_of(*val.clone());
                self.register(val);
                self.register(&opt_v);
                self.register(&list_v);
                let Ok(sfx) = val.tag_suffix() else { return };
                let key = format!("AeMap_{sfx}");
                if !self.seen.insert(key.clone()) {
                    return;
                }
                let vct = val.c_type();
                let oct = opt_v.c_type();
                let lct = list_v.c_type();
                let zero_ret = if **val == CTy::Str {
                    "return \"\";".to_string()
                } else {
                    format!("{vct} z; memset(&z, 0, sizeof(z)); return z;")
                };
                self.typedefs.push_str(&format!(
                    "typedef struct {{ const char *key; {vct} val; }} AeMapEntry_{sfx};\n\
                     typedef struct {{ AeMapEntry_{sfx} *data; size_t len; size_t cap; }} {key};\n\
                     static void ae_json_map_{sfx}(AeStrBuf *, {key});\n\
                     static bool ae_parse_map_{sfx}(AeArena *, const char *, {key} *);\n"
                ));
                let write_v = emit_c_json_write("b", "m.data[i].val", val);
                let dec_v = emit_c_decode_into("&val", "raw", val, "return false;");
                self.helpers.push_str(&format!(
                    "static inline void ae_map_{sfx}_set(AeArena *a, {key} *m, const char *k, {vct} v) {{\n\
                     \x20 if (!k) k = \"\";\n\
                     \x20 for (size_t i = 0; i < m->len; ++i) {{\n\
                     \x20   if (strcmp(m->data[i].key, k) == 0) {{ m->data[i].val = v; return; }}\n\
                     \x20 }}\n\
                     \x20 AeMapEntry_{sfx} e; e.key = ae_arena_strdup(a, k); e.val = v;\n\
                     \x20 AE_PUSH(a, *m, e);\n\
                     }}\n\
                     static inline {oct} ae_map_{sfx}_get({key} m, const char *k) {{\n\
                     \x20 {oct} r; memset(&r, 0, sizeof(r));\n\
                     \x20 if (!k) return r;\n\
                     \x20 for (size_t i = 0; i < m.len; ++i) {{\n\
                     \x20   if (strcmp(m.data[i].key, k) == 0) {{ r.some = true; r.val = m.data[i].val; return r; }}\n\
                     \x20 }}\n\
                     \x20 return r;\n\
                     }}\n\
                     static inline {vct} ae_map_{sfx}_at({key} m, const char *k) {{\n\
                     \x20 if (k) for (size_t i = 0; i < m.len; ++i) {{\n\
                     \x20   if (strcmp(m.data[i].key, k) == 0) return m.data[i].val;\n\
                     \x20 }}\n\
                     \x20 {zero_ret}\n\
                     }}\n\
                     static inline bool ae_map_{sfx}_has({key} m, const char *k) {{\n\
                     \x20 if (!k) return false;\n\
                     \x20 for (size_t i = 0; i < m.len; ++i) if (strcmp(m.data[i].key, k) == 0) return true;\n\
                     \x20 return false;\n\
                     }}\n\
                     static inline bool ae_map_{sfx}_remove({key} *m, const char *k) {{\n\
                     \x20 if (!k) return false;\n\
                     \x20 for (size_t i = 0; i < m->len; ++i) {{\n\
                     \x20   if (strcmp(m->data[i].key, k) == 0) {{\n\
                     \x20     for (size_t j = i + 1; j < m->len; ++j) m->data[j - 1] = m->data[j];\n\
                     \x20     m->len--;\n\
                     \x20     return true;\n\
                     \x20   }}\n\
                     \x20 }}\n\
                     \x20 return false;\n\
                     }}\n\
                     static inline AeListStr ae_map_{sfx}_keys(AeArena *a, {key} m) {{\n\
                     \x20 AeListStr out = {{0}};\n\
                     \x20 for (size_t i = 0; i < m.len; ++i) AE_PUSH(a, out, m.data[i].key);\n\
                     \x20 return out;\n\
                     }}\n\
                     static inline {lct} ae_map_{sfx}_values(AeArena *a, {key} m) {{\n\
                     \x20 {lct} out = {{0}};\n\
                     \x20 for (size_t i = 0; i < m.len; ++i) AE_PUSH(a, out, m.data[i].val);\n\
                     \x20 return out;\n\
                     }}\n\
                     static void ae_json_map_{sfx}(AeStrBuf *b, {key} m) {{\n\
                     \x20 ae_sb_putc(b, '{{');\n\
                     \x20 for (size_t i = 0; i < m.len; ++i) {{\n\
                     \x20   if (i) ae_sb_putc(b, ',');\n\
                     \x20   ae_sb_json_str(b, m.data[i].key);\n\
                     \x20   ae_sb_putc(b, ':');\n\
                     {write_v}  }}\n\
                     \x20 ae_sb_putc(b, '}}');\n\
                     }}\n\
                     static bool ae_parse_map_{sfx}(AeArena *a, const char *json, {key} *out) {{\n\
                     \x20 *out = ({key}){{0}};\n\
                     \x20 if (!json || *ae_json_ws(json) != '{{') return false;\n\
                     \x20 for (size_t idx = 0; ; ++idx) {{\n\
                     \x20   const char *k = NULL, *raw = NULL;\n\
                     \x20   if (!ae_json_obj_entry(a, json, idx, &k, &raw)) return true;\n\
                     \x20   {vct} val; memset(&val, 0, sizeof(val));\n\
                     \x20   {dec_v}\n\
                     \x20   ae_map_{sfx}_set(a, out, k, val);\n\
                     \x20 }}\n\
                     }}\n"
                ));
            }
            CTy::Option(inner) => {
                self.register(inner);
                if inner.is_predeclared_inner() {
                    return;
                }
                let ct = ty.c_type();
                if !self.seen.insert(ct.clone()) {
                    return;
                }
                self.typedefs.push_str(&format!(
                    "typedef struct {{ bool some; {} val; }} {ct};\n",
                    inner.c_type()
                ));
            }
            CTy::Result(ok, err) => {
                self.register(ok);
                self.register(err);
                if **err == CTy::Str && ok.is_predeclared_inner() {
                    return;
                }
                let ct = ty.c_type();
                if !self.seen.insert(ct.clone()) {
                    return;
                }
                self.typedefs.push_str(&format!(
                    "typedef struct {{ bool ok; {} val; {} err; }} {ct};\n",
                    ok.c_type(),
                    err.c_type()
                ));
            }
        }
    }

    fn take_typedefs(&mut self) -> String {
        std::mem::take(&mut self.typedefs)
    }
}

fn emit_c_decode_into(ptr_expr: &str, raw_expr: &str, ty: &CTy, fail: &str) -> String {
    match ty {
        CTy::Str => format!("*({ptr_expr}) = ({raw_expr}) ? ({raw_expr}) : \"\";"),
        CTy::Bool => format!(
            "*({ptr_expr}) = ({raw_expr}) && (!strcmp({raw_expr}, \"true\") || !strcmp({raw_expr}, \"1\"));"
        ),
        CTy::Int => format!("*({ptr_expr}) = ({raw_expr}) ? strtoll({raw_expr}, NULL, 10) : 0;"),
        CTy::Float => format!("*({ptr_expr}) = ({raw_expr}) ? strtod({raw_expr}, NULL) : 0.0;"),
        CTy::Model(m) => {
            format!("if (!({raw_expr}) || !ae_parse_M_{m}(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::Enum(n) => format!(
            "{{ AeOpt_E_{n} __ev = ae_parse_E_{n}(a, {raw_expr}); if (!__ev.some) {{ {fail} }} *({ptr_expr}) = __ev.val; }}"
        ),
        CTy::ListInt => {
            format!("if (!({raw_expr}) || !ae_parse_list_i64(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::ListFloat => {
            format!("if (!({raw_expr}) || !ae_parse_list_f64(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::ListStr => {
            format!("if (!({raw_expr}) || !ae_parse_list_str(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::ListModel(m) => {
            format!("if (!({raw_expr}) || !ae_parse_list_M_{m}(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::ListEnum(n) => {
            format!("if (!({raw_expr}) || !ae_parse_list_E_{n}(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::ListAny(inner) => {
            let sfx = inner.tag_suffix().unwrap_or_default();
            format!("if (!({raw_expr}) || !ae_parse_list_{sfx}(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::Map(val) => {
            let sfx = val.tag_suffix().unwrap_or_default();
            format!("if (!({raw_expr}) || !ae_parse_map_{sfx}(a, {raw_expr}, {ptr_expr})) {{ {fail} }}")
        }
        CTy::Option(inner) => {
            let sub = emit_c_decode_into(&format!("&({ptr_expr})->val"), "__oraw", inner, fail);
            format!(
                "{{ const char *__oraw = ae_option_raw(a, {raw_expr}); if (__oraw) {{ {sub} ({ptr_expr})->some = true; }} else {{ ({ptr_expr})->some = false; }} }}"
            )
        }
        _ => format!("(void)({raw_expr}); (void)({ptr_expr});"),
    }
}

#[derive(Default)]
struct CTypes<'a> {
    records: HashMap<&'a str, &'a ModelDecl>,
    enums: HashMap<&'a str, &'a crate::ast::EnumDecl>,
    gen_models: HashMap<String, ModelDecl>,
    gen_enums: HashMap<String, crate::ast::EnumDecl>,
}

fn has_payload(e: &crate::ast::EnumDecl) -> bool {
    e.variants.iter().any(|v| v.payload.is_some())
}

fn enum_unit(e: &crate::ast::EnumDecl, variant: &str) -> String {
    let n = &e.name;
    if has_payload(e) {
        format!("((E_{n}){{.tag=E_{n}_{variant}}})")
    } else {
        format!("E_{n}_{variant}")
    }
}

fn map_c_ty(t: &TypeExpr, models: &CTypes<'_>) -> Result<CTy, &'static str> {
    match t.name.as_str() {
        "Int" => Ok(CTy::Int),
        "Float" => Ok(CTy::Float),
        "Bool" => Ok(CTy::Bool),
        "String" | "Id" => Ok(CTy::Str),
        "Void" => Ok(CTy::Void),
        "List" => {
            let elem = map_c_ty(t.args.first().ok_or(C_LIMIT)?, models)?;
            let _ = elem.tag_suffix()?;
            Ok(CTy::list_of(elem))
        }
        "Map" => {
            let val = map_c_ty(t.args.last().ok_or(C_LIMIT)?, models)?;
            let _ = val.tag_suffix()?;
            Ok(CTy::Map(Box::new(val)))
        }
        "Option" => {
            let inner = map_c_ty(t.args.first().ok_or(C_LIMIT)?, models)?;
            let _ = inner.tag_suffix()?;
            Ok(CTy::Option(Box::new(inner)))
        }
        "Result" => {
            let ok_ty = map_c_ty(t.args.first().ok_or(C_LIMIT)?, models)?;
            let _ = ok_ty.tag_suffix()?;
            let err_ty = match t.args.get(1) {
                Some(e) => {
                    let et = map_c_ty(e, models)?;
                    let _ = et.tag_suffix()?;
                    et
                }
                None => CTy::Str,
            };
            Ok(CTy::Result(Box::new(ok_ty), Box::new(err_ty)))
        }
        name if models.enums.contains_key(name) => Ok(CTy::Enum(name.to_string())),
        name if models.records.contains_key(name) => Ok(CTy::Model(name.to_string())),
        _ => Err(C_LIMIT),
    }
}

fn collect_type_deps(ty: &TypeExpr, out: &mut Vec<String>) {
    out.push(ty.name.clone());
    for a in &ty.args {
        collect_type_deps(a, out);
    }
}

fn sort_model_order<'a>(models: &[&'a ModelDecl]) -> Vec<&'a ModelDecl> {
    let by_name: HashMap<&str, &'a ModelDecl> =
        models.iter().map(|m| (m.name.as_str(), *m)).collect();
    let mut visited: HashSet<&'a str> = HashSet::new();
    let mut visiting: HashSet<&'a str> = HashSet::new();
    let mut ordered: Vec<&'a ModelDecl> = Vec::with_capacity(models.len());

    fn dfs<'a>(
        m: &'a ModelDecl,
        by_name: &HashMap<&str, &'a ModelDecl>,
        visited: &mut HashSet<&'a str>,
        visiting: &mut HashSet<&'a str>,
        ordered: &mut Vec<&'a ModelDecl>,
    ) {
        if visited.contains(m.name.as_str()) || !visiting.insert(m.name.as_str()) {
            return;
        }
        let mut deps = Vec::new();
        for f in &m.fields {
            collect_type_deps(&f.ty, &mut deps);
        }
        for d in deps {
            if let Some(&dep) = by_name.get(d.as_str()) {
                if dep.name != m.name {
                    dfs(dep, by_name, visited, visiting, ordered);
                }
            }
        }
        visiting.remove(m.name.as_str());
        if visited.insert(m.name.as_str()) {
            ordered.push(m);
        }
    }

    for &m in models {
        dfs(m, &by_name, &mut visited, &mut visiting, &mut ordered);
    }
    ordered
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
fn collect_called_idents_expr(
    e: &Expr,
    impl_calls: &HashMap<crate::span::Span, (String, bool)>,
    out: &mut HashSet<String>,
) {
    match &e.kind {
        ExprKind::Call { callee, args } => {
            if let Some((mangled, _)) = impl_calls.get(&callee.span) {
                out.insert(mangled.clone());
            }
            if let ExprKind::Ident(n) = &callee.kind {
                out.insert(n.clone());
            } else {
                collect_called_idents_expr(callee, impl_calls, out);
            }
            for a in args {
                collect_called_idents_expr(&a.value, impl_calls, out);
            }
        }
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => {
            collect_called_idents_expr(expr, impl_calls, out)
        }
        ExprKind::Binary { left, right, .. } => {
            collect_called_idents_expr(left, impl_calls, out);
            collect_called_idents_expr(right, impl_calls, out);
        }
        ExprKind::Field { object, .. } => collect_called_idents_expr(object, impl_calls, out),
        ExprKind::Index { object, index } => {
            collect_called_idents_expr(object, impl_calls, out);
            collect_called_idents_expr(index, impl_calls, out);
        }
        ExprKind::List(xs) => {
            for x in xs {
                collect_called_idents_expr(x, impl_calls, out);
            }
        }
        ExprKind::Map(ps) => {
            for (k, v) in ps {
                collect_called_idents_expr(k, impl_calls, out);
                collect_called_idents_expr(v, impl_calls, out);
            }
        }
        ExprKind::Template(parts) => {
            for p in parts {
                if let TemplatePart::Expr(ex) = p {
                    collect_called_idents_expr(ex, impl_calls, out);
                }
            }
        }
        ExprKind::Lambda { body, .. } => collect_called_idents_expr(body, impl_calls, out),
        ExprKind::Block(b) | ExprKind::Optimistic(b) => {
            collect_called_idents_block(b, impl_calls, out)
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            collect_called_idents_expr(cond, impl_calls, out);
            collect_called_idents_block(then_block, impl_calls, out);
            if let Some(eb) = else_block {
                collect_called_idents_block(eb, impl_calls, out);
            }
        }
        ExprKind::Match { subject, arms } => {
            collect_called_idents_expr(subject, impl_calls, out);
            for arm in arms {
                collect_called_idents_expr(&arm.body, impl_calls, out);
            }
        }
        _ => {}
    }
}

fn collect_called_idents_block(
    b: &Block,
    impl_calls: &HashMap<crate::span::Span, (String, bool)>,
    out: &mut HashSet<String>,
) {
    for s in &b.stmts {
        match s {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } | Stmt::Expr(value) => {
                collect_called_idents_expr(value, impl_calls, out);
            }
            Stmt::Return { value: Some(v), .. } => collect_called_idents_expr(v, impl_calls, out),
            Stmt::While { cond, body, .. } => {
                collect_called_idents_expr(cond, impl_calls, out);
                collect_called_idents_block(body, impl_calls, out);
            }
            Stmt::For { iter, body, .. } => {
                collect_called_idents_expr(iter, impl_calls, out);
                collect_called_idents_block(body, impl_calls, out);
            }
            _ => {}
        }
    }
}

pub fn can_compile(program: &Program) -> bool {
    emit_c(program).is_ok()
}

pub fn emit_c(orig_program: &Program) -> Result<String, &'static str> {
    take_unsupported();
    let specialized = crate::traits::native_console(orig_program)?;
    let orig_program = specialized.as_ref();
    let (spec_program, gen_models, gen_enums) = super::c_generics::specialize(orig_program);
    let program = &spec_program;
    let mut models = CTypes {
        records: HashMap::new(),
        enums: HashMap::new(),
        gen_models,
        gen_enums,
    };
    let mut model_order: Vec<&ModelDecl> = Vec::new();
    let mut type_reg = CTypeRegistry::default();
    let mut services: Vec<&ServiceDecl> = Vec::new();
    let mut all_fns: HashMap<&str, &FnDecl> = HashMap::new();
    let mut has_http = false;
    let mut has_views = false;
    let mut uses_db = false;

    for item in &program.items {
        match item {
            Item::Enum(e) => {
                models.enums.insert(&e.name, e);
            }
            Item::Model(m) => {
                models.records.insert(m.name.as_str(), m);
                model_order.push(m);
            }
            Item::View(_) => {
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
                                | "time"
                                | "queue"
                                | "ai"
                        )
                    }) || !m.requires.is_empty()
                        || !m.ensures.is_empty()
                        || !m.type_params.is_empty()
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
                if !f.type_params.iter().any(|tp| !tp.bounds.is_empty()) {
                    all_fns.insert(f.name.as_str(), f);
                }
            }
            Item::Test(_)
            | Item::Import(_)
            | Item::Const(_)
            | Item::TypeAlias(_)
            | Item::Trait(_)
            | Item::TraitImpl(_) => {}
        }
    }

    let has_workers = services
        .iter()
        .any(|s| s.methods.iter().any(|m| m.worker_topic.is_some()));
    let has_every = services.iter().any(|s| {
        s.methods.iter().any(|m| {
            matches!(
                m.schedule.as_ref().map(|sc| &sc.kind),
                Some(ScheduleKind::EverySeconds(_))
            )
        })
    });
    let has_cron = services.iter().any(|s| {
        s.methods.iter().any(|m| {
            matches!(
                m.schedule.as_ref().map(|sc| &sc.kind),
                Some(ScheduleKind::CronExpr(_))
            )
        })
    });
    let has_on_channel = program
        .items
        .iter()
        .any(|it| matches!(it, Item::View(v) if !v.on_channel.is_empty()));
    let uses_queue = has_workers || super::js_expr::program_uses_ident(program, "queue");
    let uses_ai = super::js_expr::program_uses_ident(program, "ai");
    let uses_ws = has_on_channel || super::js_expr::program_uses_ident(program, "realtime");
    let uses_net_http = uses_ai || super::js_expr::program_uses_ident(program, "net");
    if uses_queue {
        uses_db = true;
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
                collect_called_idents_block(&m.body, &program.impl_calls, &mut seeds);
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
                collect_called_idents_block(&f.body, &program.impl_calls, &mut next);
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
                            | "time"
                            | "queue"
                            | "ai"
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

    let model_order = sort_model_order(&model_order);

    let mut out = String::new();
    out.push_str(C_PRELUDE);

    let mut codecs = String::new();
    for item in &program.items {
        if let Item::Enum(e) = item {
            emit_enum(e, &models, &mut type_reg, &mut out, &mut codecs)?;
        }
    }

    // Emit model structs, typed containers (List/Option/Result), & compiled arena JSON writers
    for m in &model_order {
        for f in &m.fields {
            let ft = map_c_ty(&f.ty, &models)?;
            type_reg.register(&ft);
        }
        out.push_str(&type_reg.take_typedefs());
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

    // Emit JSON object/list parsers (supporting nested models, List<T>, and Map<V> in POST/RPC bodies!)
    out.push_str(C_JSON_PARSERS);
    for m in &model_order {
        out.push_str(&emit_c_model_json_parser(m, &models)?);
    }

    out.push_str(&codecs);

    // Emit zero-header dlopen SQLite WAL / libpq engine + per-model prepared CRUD functions
    if uses_db {
        out.push_str(C_SQLITE_RUNTIME);
        out.push_str(&emit_c_sqlite_models(&model_order, &models, uses_queue)?);
    }
    if uses_net_http {
        out.push_str(C_NET_HTTP_RUNTIME);
    }
    if uses_ws {
        out.push_str(C_WS_RUNTIME);
    }
    if uses_ai {
        out.push_str(C_AI_RUNTIME);
        for m in &model_order {
            let mn = &m.name;
            let schema_fields: Vec<String> = m
                .fields
                .iter()
                .map(|f| format!("\"{}\": \"{}\"", f.name, f.ty.display()))
                .collect();
            let schema_hint = format!(
                "Return ONLY a valid JSON object matching {{{}}} with no markdown or extra text.",
                schema_fields.join(", ")
            );
            out.push_str(&format!(
                r#"static AeRes_M_{mn} ae_ai_extract_M_{mn}(AeArena *a, const char *prompt, const char *sys_opt, const char *model_opt, double temp) {{
  AeRes_M_{mn} res; memset(&res, 0, sizeof(res));
  const char *schema_sys = {schema};
  const char *full_sys = (sys_opt && *sys_opt) ? ae_str_cat(a, ae_str_cat(a, sys_opt, "\n"), schema_sys) : schema_sys;
  AeRes_Str raw = ae_ai_complete(a, prompt, full_sys, model_opt, temp, 0);
  if (!raw.ok) {{ res.err = raw.err ? raw.err : "ai.extract failed"; return res; }}
  const char *cleaned = ae_ai_strip_json(a, raw.val);
  if (!ae_parse_M_{mn}(a, cleaned, &res.val)) {{
    res.err = "ai.extract: response JSON did not match model {mn}";
    return res;
  }}
  res.ok = true;
  res.err = "";
  return res;
}}
"#,
                schema = c_escape(&schema_hint)
            ));
        }
    }
    if uses_queue {
        out.push_str(C_QUEUE_RUNTIME);
    }
    if has_cron {
        out.push_str(C_CRON_RUNTIME);
    }

    let mut fn_params: HashMap<String, Vec<CTy>> = HashMap::new();
    for (_, f, ret) in &fn_list {
        type_reg.register(ret);
        let mut pts = Vec::with_capacity(f.params.len());
        for p in &f.params {
            let pt = map_c_ty(&p.ty, &models)?;
            type_reg.register(&pt);
            pts.push(pt);
        }
        fn_params.insert(f.name.clone(), pts);
    }
    for (s, m, _, ret) in &svc_methods {
        type_reg.register(ret);
        let mut pts = Vec::with_capacity(m.params.len());
        for p in &m.params {
            let pt = map_c_ty(&p.ty, &models)?;
            type_reg.register(&pt);
            pts.push(pt);
        }
        fn_params.insert(format!("{}.{}", s.name, m.name), pts);
    }

    // Emit function bodies first so any local Map/ListAny/Option/Result types are registered.
    let mut fn_bodies = String::new();
    for (cname, f, ret) in &fn_list {
        let mut sc = CScope {
            functions: &functions,
            fn_params: &fn_params,
            models: &models,
            reg: &mut type_reg,
            impl_calls: &program.impl_calls,
            transactions: &program.transactions,
            callback: None,
            locals: HashMap::new(),
            next_id: 0,
            expected_ret: Some(ret.clone()),
            function_ret: ret.clone(),
            pending: String::new(),
        };
        fn_bodies.push_str(&sc.emit_fn(f, cname, &consts)?);
    }
    for (_, m, cname, ret) in &svc_methods {
        let mut sc = CScope {
            functions: &functions,
            fn_params: &fn_params,
            models: &models,
            reg: &mut type_reg,
            impl_calls: &program.impl_calls,
            transactions: &program.transactions,
            callback: None,
            locals: HashMap::new(),
            next_id: 0,
            expected_ret: Some(ret.clone()),
            function_ret: ret.clone(),
            pending: String::new(),
        };
        fn_bodies.push_str(&sc.emit_fn(m, cname, &consts)?);
    }

    for m in model_order.iter().filter(|m| has_rules(m)) {
        let mut sc = CScope {
            functions: &functions,
            fn_params: &fn_params,
            models: &models,
            reg: &mut type_reg,
            impl_calls: &program.impl_calls,
            transactions: &program.transactions,
            callback: None,
            locals: HashMap::new(),
            next_id: 0,
            expected_ret: None,
            function_ret: CTy::Void,
            pending: String::new(),
        };
        fn_bodies.push_str(&sc.emit_model_check(m, &consts)?);
    }

    let uses_password = [
        "ae_auth_hash_password(",
        "ae_auth_verify_password(",
        "ae_auth_hmac_sha256(",
        "ae_auth_timing_safe_eq(",
    ]
    .iter()
    .any(|helper| fn_bodies.contains(helper));
    if uses_password {
        out.push_str(C_PASSWORD_RUNTIME);
    }

    // Emit all demand-driven container typedefs + helpers (Map, nested List, custom Result/Option).
    out.push_str(&type_reg.take_typedefs());
    out.push_str(&type_reg.helpers);

    // Forward declarations so functions can call each other in any order
    for (cname, f, _) in &fn_list {
        out.push_str(&emit_c_sig(f, cname, &models)?);
        out.push_str(";\n");
    }
    for (_, m, cname, _) in &svc_methods {
        out.push_str(&emit_c_sig(m, cname, &models)?);
        out.push_str(";\n");
    }
    out.push_str(&fn_bodies);

    // Emit native queue worker dispatcher and background thread (@worker + @every)
    let mut worker_topics: Vec<String> = Vec::new();
    if uses_queue {
        out.push_str("static bool ae_queue_dispatch(AeArena *arena, const char *topic, const char *payload, int64_t *max_retries_out, const char **err_out) {\n  (void)arena; (void)topic; (void)payload; (void)max_retries_out; (void)err_out;\n");
        for (_, m, cname, ret) in &svc_methods {
            if let Some((topic, _)) = &m.worker_topic {
                worker_topics.push(topic.clone());
                let retries = m.worker_retries.map(|(n, _)| n.max(1)).unwrap_or(3);
                let call = if m.params.is_empty() {
                    format!("{cname}(arena)")
                } else {
                    format!("{cname}(arena, payload)")
                };
                out.push_str(&format!(
                    "  if (strcmp(topic, {}) == 0) {{\n    *max_retries_out = {retries}LL;\n",
                    c_escape(topic)
                ));
                match ret {
                    CTy::Result(_, err_t) => {
                        if **err_t == CTy::Str {
                            out.push_str(&format!(
                                "    {} __wr = {call};\n    if (!__wr.ok) {{ *err_out = __wr.err ? __wr.err : \"worker failed\"; return false; }}\n    return true;\n  }}\n",
                                ret.c_type()
                            ));
                        } else {
                            out.push_str(&format!(
                                "    {} __wr = {call};\n    if (!__wr.ok) {{ *err_out = \"worker failed\"; return false; }}\n    return true;\n  }}\n",
                                ret.c_type()
                            ));
                        }
                    }
                    CTy::Void => {
                        out.push_str(&format!("    {call};\n    return true;\n  }}\n"));
                    }
                    _ => {
                        out.push_str(&format!("    (void)({call});\n    return true;\n  }}\n"));
                    }
                }
            }
        }
        out.push_str("  *err_out = \"no worker registered for topic\";\n  return false;\n}\n");
    }

    let has_bg = has_workers || has_every || has_cron;
    if has_bg {
        let every_jobs: Vec<(i64, String)> = svc_methods
            .iter()
            .filter_map(
                |(_, m, cname, _)| match m.schedule.as_ref().map(|sc| &sc.kind) {
                    Some(ScheduleKind::EverySeconds(sec)) => Some(((*sec).max(1), cname.clone())),
                    _ => None,
                },
            )
            .collect();
        let cron_jobs: Vec<(String, String)> = svc_methods
            .iter()
            .filter_map(
                |(_, m, cname, _)| match m.schedule.as_ref().map(|sc| &sc.kind) {
                    Some(ScheduleKind::CronExpr(expr)) => Some((expr.clone(), cname.clone())),
                    _ => None,
                },
            )
            .collect();
        out.push_str("static void *ae_bg_thread(void *arg) {\n  (void)arg;\n  AeArena arena; ae_arena_init(&arena, 65536);\n");
        if !every_jobs.is_empty() {
            out.push_str(&format!(
                "  int64_t last_run[{}] = {{0}};\n",
                every_jobs.len()
            ));
        }
        if !cron_jobs.is_empty() {
            out.push_str(&format!(
                "  int64_t last_cron_min[{}] = {{{}}};\n",
                cron_jobs.len(),
                vec!["-1LL"; cron_jobs.len()].join(", ")
            ));
        }
        out.push_str("  struct timespec ts = { 0, 250000000L };\n  for (;;) {\n    ae_arena_reset(&arena);\n");
        if has_workers {
            out.push_str("    ae_queue_drain(&arena, NULL);\n");
        }
        if !every_jobs.is_empty() {
            out.push_str("    int64_t now = ae_now_ms();\n");
            for (idx, (sec, cname)) in every_jobs.iter().enumerate() {
                let period_ms = sec * 1000;
                out.push_str(&format!(
                    "    if (last_run[{idx}] == 0 || (now - last_run[{idx}]) >= {period_ms}LL) {{ last_run[{idx}] = now; ae_arena_reset(&arena); (void){cname}(&arena); }}\n"
                ));
            }
        }
        if !cron_jobs.is_empty() {
            out.push_str("    {\n      time_t now_s = time(NULL);\n      struct tm tm_now;\n      localtime_r(&now_s, &tm_now);\n      int64_t min_key = (int64_t)(now_s / 60);\n");
            for (idx, (expr, cname)) in cron_jobs.iter().enumerate() {
                out.push_str(&format!(
                    "      if (last_cron_min[{idx}] != min_key && ae_cron_match({}, &tm_now)) {{ last_cron_min[{idx}] = min_key; ae_arena_reset(&arena); (void){cname}(&arena); }}\n",
                    c_escape(expr)
                ));
            }
            out.push_str("    }\n");
        }
        out.push_str("    nanosleep(&ts, NULL);\n  }\n  return NULL;\n}\n");
        out.push_str(
            "static void ae_bg_start(void) {\n  const char *dis = getenv(\"ONZA_DISABLE_JOBS\");\n  if (!dis || !*dis) dis = getenv(\"ORKALIO_DISABLE_JOBS\");\n  if (!dis || !*dis) dis = getenv(\"AETHER_DISABLE_JOBS\");\n  if (dis && strcmp(dis, \"1\") == 0) return;\n  pthread_t th;\n  if (pthread_create(&th, NULL, ae_bg_thread, NULL) == 0) pthread_detach(th);\n}\n",
        );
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
            uses_queue,
            uses_ws,
            has_bg,
            &worker_topics,
            has_views,
            has_hooks,
            uses_http_ctx,
            uses_db
                || uses_password
                || fn_bodies.contains("ae_fail(")
                || fn_bodies.contains("ae_require("),
        )?);
    }

    Ok(out)
}

fn emit_c_sig(f: &FnDecl, cname: &str, models: &CTypes<'_>) -> Result<String, &'static str> {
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
        CTy::Enum(n) => format!("  ae_json_E_{n}({buf}, {val});\n"),
        CTy::ListEnum(n) => format!("  ae_json_list_E_{n}({buf}, {val});\n"),
        CTy::Str => format!("  ae_sb_json_str({buf}, {val});\n"),
        CTy::ListInt => format!("  ae_sb_list_i64({buf}, {val});\n"),
        CTy::ListFloat => format!("  ae_sb_list_f64({buf}, {val});\n"),
        CTy::ListStr => format!("  ae_sb_list_str({buf}, {val});\n"),
        CTy::ListModel(m) => format!("  ae_json_list_M_{m}({buf}, {val});\n"),
        CTy::ListAny(inner) => format!(
            "  ae_json_list_{}({buf}, {val});\n",
            inner.tag_suffix().unwrap_or_default()
        ),
        CTy::Map(v) => format!(
            "  ae_json_map_{}({buf}, {val});\n",
            v.tag_suffix().unwrap_or_default()
        ),
        CTy::Model(m) => format!("  ae_json_M_{m}({buf}, {val});\n"),
        CTy::Option(inner) => format!(
            "  if (({val}).some) {{\n  ae_sb_some_open({buf});\n{}  ae_sb_some_close({buf});\n  }} else {{ ae_sb_none({buf}); }}\n",
            emit_c_json_write(buf, &format!("({val}).val"), inner)
        ),
        CTy::Result(inner, err_t) => {
            if **err_t == CTy::Str {
                format!(
                    "  if (({val}).ok) {{\n{}  }} else {{ ae_sb_puts({buf}, \"{{\\\"error\\\":\", 9); ae_sb_json_str({buf}, ({val}).err ? ({val}).err : \"Error\"); ae_sb_putc({buf}, '}}'); }}\n",
                    emit_c_json_write(buf, &format!("({val}).val"), inner)
                )
            } else {
                format!(
                    "  if (({val}).ok) {{\n{}  }} else {{ ae_sb_puts({buf}, \"{{\\\"error\\\":\", 9);\n{}  ae_sb_putc({buf}, '}}'); }}\n",
                    emit_c_json_write(buf, &format!("({val}).val"), inner),
                    emit_c_json_write(buf, &format!("({val}).err"), err_t)
                )
            }
        }
        CTy::Void => format!("  ae_sb_puts({buf}, \"null\", 4);\n"),
    }
}

/// Views read an `Option` as the language represents it. A REST response has null instead.
fn emit_c_rpc_json_write(buf: &str, val: &str, ty: &CTy) -> String {
    format!(
        "    ({buf})->tagged = true;\n{}    ({buf})->tagged = false;\n",
        emit_c_rpc_result(buf, val, ty)
    )
}

fn emit_c_rpc_result(buf: &str, val: &str, ty: &CTy) -> String {
    match ty {
        CTy::Result(inner, err_t) => {
            let err_write = if **err_t == CTy::Str {
                format!("      ae_sb_json_str({buf}, ({val}).err ? ({val}).err : \"Request failed\");\n")
            } else {
                emit_c_json_write(buf, &format!("({val}).err"), err_t)
            };
            format!(
                "    ae_sb_puts({buf}, \"{{\\\"result\\\":\", 10);\n    if (({val}).ok) {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"Ok\\\",\\\"value\\\":\", 21);\n{}      ae_sb_puts({buf}, \"}}}}\", 2);\n    }} else {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"Err\\\",\\\"error\\\":\", 22);\n{err_write}      ae_sb_puts({buf}, \"}}}}\", 2);\n    }}\n",
                emit_c_json_write(buf, &format!("({val}).val"), inner)
            )
        }
        CTy::Option(inner) => format!(
            "    ae_sb_puts({buf}, \"{{\\\"result\\\":\", 10);\n    if (({val}).some) {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"Some\\\",\\\"value\\\":\", 23);\n{}      ae_sb_puts({buf}, \"}}}}\", 2);\n    }} else {{\n      ae_sb_puts({buf}, \"{{\\\"_tag\\\":\\\"None\\\"}}}}\", 16);\n    }}\n",
            emit_c_json_write(buf, &format!("({val}).val"), inner)
        ),
        _ => format!(
            "    ae_sb_puts({buf}, \"{{\\\"result\\\":\", 10);\n{}    ae_sb_putc({buf}, '}}');\n",
            emit_c_json_write(buf, val, ty)
        ),
    }
}

// Unit enums are plain C enums. Mixed enums carry a typed arena copy behind
// their tag, so payload models can be declared later, even in another module.
fn emit_enum(
    e: &crate::ast::EnumDecl,
    types: &CTypes<'_>,
    reg: &mut CTypeRegistry,
    out: &mut String,
    codecs: &mut String,
) -> Result<(), &'static str> {
    let n = &e.name;
    let mixed = has_payload(e);
    out.push_str("typedef enum {");
    for v in &e.variants {
        out.push_str(&format!(" E_{n}_{},", v.name));
    }
    let tag = if mixed {
        out.push_str(&format!(
            " }} Tag_{n};\ntypedef struct {{ Tag_{n} tag; const void *payload; }} E_{n};\n"
        ));
        "v.tag"
    } else {
        out.push_str(&format!(" }} E_{n};\n"));
        "v"
    };
    out.push_str(&format!(
        r#"typedef struct {{ bool some; E_{n} val; }} AeOpt_E_{n};
typedef struct {{ bool ok; E_{n} val; const char *err; }} AeRes_E_{n};
typedef struct {{ E_{n} *data; size_t len, cap; }} AeListE_{n};
typedef struct {{ bool some; AeListE_{n} val; }} AeOpt_ListE_{n};
typedef struct {{ bool ok; AeListE_{n} val; const char *err; }} AeRes_ListE_{n};
static AeOpt_E_{n} ae_parse_E_{n}(AeArena *, const char *);
static void ae_json_E_{n}(AeStrBuf *, E_{n});
static bool ae_parse_list_E_{n}(AeArena *, const char *, AeListE_{n} *);
static void ae_json_list_E_{n}(AeStrBuf *, AeListE_{n});
static inline const char *ae_str_E_{n}(E_{n} v) {{
  switch ({tag}) {{
"#
    ));
    let mut parse = String::new();
    let mut write = String::new();
    for variant in &e.variants {
        let key = &variant.name;
        let lit = c_escape(key);
        out.push_str(&format!("    case E_{n}_{key}: return {lit};\n"));
        if let Some(payload) = &variant.payload {
            let ty = map_c_ty(payload, types)?;
            reg.register(&ty);
            let ct = ty.c_type();
            let decode =
                emit_c_decode_into("p", "raw", &ty, &format!("return (AeOpt_E_{n}){{0}};"));
            parse.push_str(&format!(
                r#"  if (kind && !strcmp(kind, {lit})) {{
    const char *raw = ae_json_field(a, s, "value");
    if (!raw) return (AeOpt_E_{n}){{0}};
    {ct} *p = ae_arena_alloc(a, sizeof(*p));
    {decode}
    return (AeOpt_E_{n}){{true, {{ E_{n}_{key}, p }} }};
  }}
"#
            ));
            let encode = emit_c_json_write("b", &format!("(*({ct} const *)v.payload)"), &ty);
            write.push_str(&format!(
                r#"  if (v.tag == E_{n}_{key}) {{
    ae_sb_puts(b, "{{\"_tag\":", 8);
    ae_sb_json_str(b, {lit});
    ae_sb_puts(b, ",\"value\":", 9);
{encode}    ae_sb_putc(b, '}}');
    return;
  }}
"#
            ));
        } else {
            let unit = enum_unit(e, key);
            parse.push_str(&format!(
                "  if (!strcmp(s,{lit})) return (AeOpt_E_{n}){{true,{unit}}};\n"
            ));
        }
    }
    out.push_str("  }\n  return \"\";\n}\n");
    let kind = if mixed {
        r#"const char *kind = ae_json_field(a, s, "_tag");"#
    } else {
        "(void)a;"
    };
    let store = if mixed {
        format!(
            r#"if (v.payload) {{
    AeStrBuf b; ae_sb_init(&b, 64);
    ae_json_E_{n}(&b, v);
    const char *s = ae_arena_strdup(a, b.data);
    free(b.data);
    return s;
  }}"#
        )
    } else {
        "(void)a;".to_string()
    };
    codecs.push_str(&format!(
        r#"static AeOpt_E_{n} ae_parse_E_{n}(AeArena *a, const char *s) {{
  if (!s) return (AeOpt_E_{n}){{0}};
  {kind}
{parse}  return (AeOpt_E_{n}){{0}};
}}
static void ae_json_E_{n}(AeStrBuf *b, E_{n} v) {{
{write}  ae_sb_json_str(b, ae_str_E_{n}(v));
}}
static inline const char *ae_db_E_{n}(AeArena *a, E_{n} v) {{
  {store}
  return ae_str_E_{n}(v);
}}
static bool ae_parse_list_E_{n}(AeArena *a, const char *s, AeListE_{n} *out) {{
  if (!s || *ae_json_ws(s) != '[') return false;
  *out = (AeListE_{n}){{0}};
  for (;;) {{
    bool found = false;
    const char *item = ae_json_array_elem(a, s, out->len, &found);
    if (!found) return true;
    AeOpt_E_{n} v = ae_parse_E_{n}(a, item);
    if (!v.some) return false;
    AE_PUSH(a, *out, v.val);
  }}
}}
static void ae_json_list_E_{n}(AeStrBuf *b, AeListE_{n} xs) {{
  ae_sb_putc(b, '[');
  for (size_t i=0; i<xs.len; ++i) {{ if (i) ae_sb_putc(b, ','); ae_json_E_{n}(b, xs.data[i]); }}
  ae_sb_putc(b, ']');
}}
"#
    ));
    Ok(())
}

/// Whether a model has fields with a `where` clause.
fn has_rules(m: &ModelDecl) -> bool {
    m.fields.iter().any(|f| f.constraint.is_some())
}

fn emit_c_model_json_parser(m: &ModelDecl, models: &CTypes<'_>) -> Result<String, &'static str> {
    let mn = &m.name;
    let mut out = if has_rules(m) {
        format!("static const char *ae_check_M_{mn}(AeArena *__a, const M_{mn} *v);\n")
    } else {
        String::new()
    };
    out.push_str(&format!(
        "static bool ae_parse_M_{mn}(AeArena *a, const char *json, M_{mn} *out) {{\n  if (!json) return false;\n  memset(out, 0, sizeof(*out));\n"
    ));
    for f in &m.fields {
        let ft = map_c_ty(&f.ty, models)?;
        let fname = &f.name;
        let key = c_escape(fname);
        out.push_str(&format!(
            "  {{ const char *raw = ae_json_field(a, json, {key});\n"
        ));
        match ft {
            CTy::Enum(n) => {
                let default = match &f.default {
                    Some(Expr {
                        kind: ExprKind::Field { field, .. },
                        ..
                    }) => c_escape(field),
                    _ => "NULL".into(),
                };
                out.push_str(&format!("    AeOpt_E_{n} value = ae_parse_E_{n}(a, raw ? raw : {default}); if (!value.some) return false; out->f_{fname} = value.val;\n  }}\n"));
            }
            CTy::Option(inner) => {
                let parse: String = match *inner {
                    CTy::Str => "raw".into(),
                    CTy::Int => "strtoll(raw, NULL, 10)".into(),
                    CTy::Float => "strtod(raw, NULL)".into(),
                    CTy::Bool => "(!strcmp(raw, \"true\") || !strcmp(raw, \"1\"))".into(),
                    CTy::Model(n) => {
                        out.push_str(&format!("    raw=ae_option_raw(a, raw); if (raw) {{ if (!ae_parse_M_{n}(a, raw, &out->f_{fname}.val)) return false; out->f_{fname}.some=true; }}\n  }}\n"));
                        continue;
                    }
                    CTy::Enum(n) => {
                        out.push_str(&format!("    raw=ae_option_raw(a, raw); out->f_{fname}=ae_parse_E_{n}(a,raw); if (raw && !out->f_{fname}.some) return false;\n  }}\n"));
                        continue;
                    }
                    _ => return Err(C_LIMIT),
                };
                out.push_str(&format!("    raw = ae_option_raw(a, raw); if (raw) {{ out->f_{fname}.some = true; out->f_{fname}.val = {parse}; }}\n  }}\n"));
            }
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
                    "    if (raw && !ae_parse_M_{sub}(a, raw, &out->f_{fname})) return false;\n  }}\n"
                ));
            }
            CTy::ListEnum(n) => {
                out.push_str(&format!("    if (raw && !ae_parse_list_E_{n}(a, raw, &out->f_{fname})) return false;\n  }}\n"));
            }
            CTy::ListModel(sub) => {
                out.push_str(&format!(
                    "    if (raw && !ae_parse_list_M_{sub}(a, raw, &out->f_{fname})) return false;\n  }}\n"
                ));
            }
            CTy::ListAny(inner) => {
                let sfx = inner.tag_suffix()?;
                out.push_str(&format!(
                    "    if (raw && !ae_parse_list_{sfx}(a, raw, &out->f_{fname})) return false;\n  }}\n"
                ));
            }
            CTy::Map(val) => {
                let sfx = val.tag_suffix()?;
                out.push_str(&format!(
                    "    if (raw && !ae_parse_map_{sfx}(a, raw, &out->f_{fname})) return false;\n  }}\n"
                ));
            }
            _ => {
                out.push_str("    (void)raw;\n  }\n");
            }
        }
    }
    if has_rules(m) {
        out.push_str(&format!("  if (ae_check_M_{mn}(a, out)) return false;\n"));
    }
    out.push_str("  return true;\n}\n");
    out.push_str(&format!(
        "static bool ae_parse_list_M_{mn}(AeArena *a, const char *json, AeListM_{mn} *out) {{\n  out->data = NULL; out->len = 0; out->cap = 0;\n  if (!json) return false;\n  size_t cap = 8, len = 0;\n  M_{mn} *tmp = (M_{mn}*)malloc(cap * sizeof(M_{mn}));\n  for (size_t idx = 0; ; ++idx) {{\n    bool found = false;\n    const char *el = ae_json_array_elem(a, json, idx, &found);\n    if (!found) break;\n    M_{mn} item; memset(&item, 0, sizeof(item));\n    if (!ae_parse_M_{mn}(a, el, &item)) {{ free(tmp); return false; }}\n    if (len == cap) {{ cap *= 2; tmp = (M_{mn}*)realloc(tmp, cap * sizeof(M_{mn})); }}\n    tmp[len++] = item;\n  }}\n  M_{mn} *arr = len ? (M_{mn}*)ae_arena_alloc(a, len * sizeof(M_{mn})) : NULL;\n  if (len) memcpy(arr, tmp, len * sizeof(M_{mn}));\n  free(tmp);\n  out->data = arr; out->len = len; out->cap = len;\n  return true;\n}}\n"
    ));
    Ok(out)
}

fn sql_name(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn db_param(value: &str, ty: &CTy) -> Result<String, &'static str> {
    Ok(match ty {
        CTy::Option(inner) => format!(
            "({value}.some ? {} : NULL)",
            db_param(&format!("{value}.val"), inner)?
        ),
        CTy::Bool => format!("({value} ? \"1\" : \"0\")"),
        CTy::Float => format!("ae_db_float(__a, {value})"),
        CTy::Enum(n) => format!("ae_db_E_{n}(__a, {value})"),
        CTy::Int | CTy::Str => c_to_str(value, ty),
        _ => return Err(C_LIMIT),
    })
}

// Each engine reads a JSON list of texts through its own table function.
const SQLITE_LIST: &str = "json_each(";
const POSTGRES_LIST: &str = "json_array_elements_text(";

// Both engines accept $1, $2, ... in first-use order. Only identifiers from
// checked declarations enter the SQL. Values are bound separately.
#[derive(Default)]
struct SqlParams(Vec<String>);

impl SqlParams {
    fn bind(&mut self, value: &str, ty: &CTy) -> Result<String, &'static str> {
        self.0.push(db_param(value, ty)?);
        Ok(format!("${}", self.0.len()))
    }
}

fn emit_c_sqlite_models(
    model_order: &[&ModelDecl],
    models: &CTypes<'_>,
    uses_queue: bool,
) -> Result<String, &'static str> {
    let mut out = String::new();
    let mut pg_init = String::new();
    let mut pg_links: Vec<String> = Vec::new();
    let mut ddl_stmts: Vec<String> = Vec::new();
    let mut seq_selects: Vec<String> = Vec::new();
    for m in model_order {
        let is_table = m.has_db_id()
            || m.fields
                .iter()
                .any(|f| f.name == "id" && f.ty.name == "Int");
        let mut ddl = vec!["\"_seq\" BIGINT NOT NULL".to_string()];
        let mut pg_ddl = ddl.clone();
        let mut indexes = Vec::new();
        let mut read = String::new();
        let mut read_by_name = String::new();
        let n = &m.name;
        let mut all_sql_fields = true;
        for (i, f) in m.fields.iter().enumerate() {
            let ty = match map_c_ty(&f.ty, models) {
                Ok(t) => t,
                Err(e) => {
                    if is_table {
                        return Err(e);
                    }
                    all_sql_fields = false;
                    break;
                }
            };
            let base = if let CTy::Option(t) = &ty {
                t.as_ref()
            } else {
                &ty
            };
            let (sql_type, decode, decode_ci) = match base {
                CTy::Str => (
                    "TEXT",
                    format!("ae_arena_strdup(a, ae_db_text(q, {i}))"),
                    "ae_arena_strdup(a, ae_db_text(q, ci))".to_string(),
                ),
                CTy::Int => (
                    "BIGINT",
                    format!("ae_db_int(q, {i})"),
                    "ae_db_int(q, ci)".to_string(),
                ),
                CTy::Bool => (
                    "BOOLEAN",
                    format!("ae_db_bool(q, {i})"),
                    "ae_db_bool(q, ci)".to_string(),
                ),
                CTy::Float => (
                    "DOUBLE PRECISION",
                    format!("ae_db_double(q, {i})"),
                    "ae_db_double(q, ci)".to_string(),
                ),
                CTy::Enum(name) => (
                    "TEXT",
                    format!("ae_parse_E_{name}(a, ae_db_text(q, {i})).val"),
                    format!("ae_parse_E_{name}(a, ae_db_text(q, ci)).val"),
                ),
                _ => {
                    all_sql_fields = false;
                    break;
                }
            };
            let col = sql_name(&f.name);
            let constraint = if f.name == "id" {
                " PRIMARY KEY"
            } else if f.unique {
                " UNIQUE"
            } else {
                ""
            };
            let reference = f.foreign_key.as_ref().and_then(|fk| {
                let target = model_order.iter().find(|t| t.name == fk.target_model)?;
                let action = match fk.on_delete {
                    OnDeletePolicy::Cascade => "CASCADE",
                    OnDeletePolicy::SetNull => "SET NULL",
                    OnDeletePolicy::Restrict => "RESTRICT",
                };
                Some(format!(
                    " REFERENCES {}(\"id\") ON DELETE {action}",
                    sql_name(target.table_name())
                ))
            });
            let table = sql_name(m.table_name());
            if let Some(reference) = &reference {
                // PostgreSQL needs the target first, which cycles cannot offer. NOT VALID
                // starts enforcing without failing on rows written before the constraint.
                let name = sql_name(&format!("fk_{}_{}", m.table_name(), f.name));
                pg_links.push(format!(
                    "DO $$ BEGIN ALTER TABLE {table} ADD CONSTRAINT {name} FOREIGN KEY ({col}){reference} NOT VALID; EXCEPTION WHEN duplicate_object THEN NULL; END $$"
                ));
            }
            if f.indexed && !f.unique {
                indexes.push(format!(
                    "CREATE INDEX IF NOT EXISTS {} ON {table} ({col})",
                    sql_name(&format!("idx_{}_{}", m.table_name(), f.name))
                ));
            }
            pg_ddl.push(format!("{col} {sql_type}{constraint}"));
            ddl.push(format!(
                "{col} {sql_type}{constraint}{}",
                reference.unwrap_or_default()
            ));
            let dest = format!("r.f_{}", f.name);
            if matches!(ty, CTy::Option(_)) {
                read.push_str(&format!(
                    "  if (!ae_db_null(q, {i})) {{ {dest}.some=true; {dest}.val={decode}; }}\n"
                ));
                read_by_name.push_str(&format!(
                    "  {{ int ci = ae_db_col_idx(q, {}); if (ci >= 0 && !ae_db_null(q, ci)) {{ {dest}.some=true; {dest}.val={decode_ci}; }} }}\n",
                    c_escape(&f.name)
                ));
            } else {
                read.push_str(&format!("  {dest}={decode};\n"));
                let fallback = match base {
                    CTy::Str => " \"\"",
                    _ => "",
                };
                if !fallback.is_empty() {
                    read_by_name.push_str(&format!(
                        "  {{ int ci = ae_db_col_idx(q, {}); {dest} = (ci >= 0 && !ae_db_null(q, ci)) ? {decode_ci} :{fallback}; }}\n",
                        c_escape(&f.name)
                    ));
                } else {
                    read_by_name.push_str(&format!(
                        "  {{ int ci = ae_db_col_idx(q, {}); if (ci >= 0 && !ae_db_null(q, ci)) {{ {dest}={decode_ci}; }} }}\n",
                        c_escape(&f.name)
                    ));
                }
            }
        }
        if !all_sql_fields || ddl.len() != m.fields.len() + 1 {
            continue;
        }
        if is_table {
            let table = sql_name(m.table_name());
            let create_sql = format!("CREATE TABLE IF NOT EXISTS {table} ({})", ddl.join(", "));
            let seq_sql = format!("SELECT COALESCE(MAX(\"_seq\"),0) FROM {table}");
            pg_init.push_str(&format!(
                "  ae_db_init_table({}, {});\n",
                c_escape(&format!(
                    "CREATE TABLE IF NOT EXISTS {table} ({})",
                    pg_ddl.join(", ")
                )),
                c_escape(&seq_sql)
            ));
            ddl_stmts.push(create_sql);
            for index in &indexes {
                pg_init.push_str(&format!(
                    "  ae_db_init_table({}, \"SELECT 0\");\n",
                    c_escape(index)
                ));
            }
            ddl_stmts.append(&mut indexes);
            seq_selects.push(format!(
                "SELECT COALESCE(MAX(\"_seq\"),0) AS s FROM {table}"
            ));
            out.push_str(&format!(
                "static inline M_{n} ae_db_read_M_{n}(AeArena *a, AeQuery *q) {{\n  M_{n} r={{0}};\n{read}  return r;\n}}\n"
            ));
        }
        out.push_str(&format!(
            "static inline M_{n} ae_db_read_M_{n}_by_name(AeArena *a, AeQuery *q) {{\n  M_{n} r={{0}};\n  (void)a; (void)q;\n{read_by_name}  return r;\n}}\n"
        ));
    }

    for link in &pg_links {
        pg_init.push_str(&format!(
            "  ae_db_init_table({}, \"SELECT 0\");\n",
            c_escape(link)
        ));
    }

    if uses_queue {
        let jobs_sql = "CREATE TABLE IF NOT EXISTS \"onza:jobs\" (\"id\" TEXT PRIMARY KEY, \"topic\" TEXT NOT NULL, \"payload\" TEXT NOT NULL, \"status\" TEXT NOT NULL, \"attempts\" BIGINT NOT NULL, \"max_attempts\" BIGINT NOT NULL, \"last_error\" TEXT NOT NULL, \"created_at\" BIGINT NOT NULL, \"updated_at\" BIGINT NOT NULL)";
        pg_init.push_str(&format!(
            "  ae_db_init_table({}, \"SELECT 0\");\n",
            c_escape(jobs_sql)
        ));
        ddl_stmts.push(jobs_sql.to_string());
    }

    // Deterministic positive 31-bit FNV-1a schema hash for O(1) warm-boot SQLite user_version check.
    let mut h: u32 = 2166136261;
    for stmt in &ddl_stmts {
        for &b in stmt.as_bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16777619);
        }
        h ^= b';' as u32;
        h = h.wrapping_mul(16777619);
    }
    let schema_ver: u32 = (h & 0x7fff_ffff) | 1;

    let mut batch_sql = String::from("PRAGMA journal_mode=WAL;");
    for stmt in &ddl_stmts {
        batch_sql.push(' ');
        batch_sql.push_str(stmt);
        batch_sql.push(';');
    }
    batch_sql.push_str(&format!(" PRAGMA user_version = {schema_ver};"));

    if seq_selects.is_empty() {
        out.push_str("static inline void ae_db_ensure_seq(void) {}\n");
    } else {
        let union_sql = format!("SELECT MAX(s) FROM ({})", seq_selects.join(" UNION ALL "));
        out.push_str(&format!(
            "static void ae_db_ensure_seq(void) {{\n\
  if (__atomic_load_n(&ae_db_seq_ready, __ATOMIC_ACQUIRE) || ae_db_is_pg) return;\n\
  if (!ae_tx_depth) pthread_mutex_lock(&ae_sqlite_mu);\n\
  if (!__atomic_load_n(&ae_db_seq_ready, __ATOMIC_RELAXED)) {{\n\
    sqlite3_stmt *st = NULL;\n\
    if (ae_sqlite.prepare_v2(ae_db, {}, -1, &st, NULL) == 0 && st) {{\n\
      if (ae_sqlite.step(st) == 100) {{\n\
        int64_t mx = ae_sqlite.column_int64(st, 0);\n\
        if (mx > ae_db_seq) ae_db_seq = mx;\n\
      }}\n\
      ae_sqlite.finalize(st);\n\
    }}\n\
    __atomic_store_n(&ae_db_seq_ready, 1, __ATOMIC_RELEASE);\n\
  }}\n\
  if (!ae_tx_depth) pthread_mutex_unlock(&ae_sqlite_mu);\n\
}}\n",
            c_escape(&union_sql)
        ));
    }

    out.push_str(&format!(
        "static void ae_db_init_all(void) {{\n\
  if (ae_db_is_pg) {{\n\
{pg_init}    __atomic_store_n(&ae_db_seq_ready, 1, __ATOMIC_RELEASE);\n\
    return;\n\
  }}\n\
  if (!ae_db_is_mem && ae_db_sqlite_user_version() == {schema_ver}LL) return;\n\
  ae_sqlite.exec(ae_db, {}, NULL, NULL, NULL);\n\
}}\n",
        c_escape(&batch_sql)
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
    models: &CTypes<'_>,
    uses_db: bool,
    uses_queue: bool,
    uses_ws: bool,
    has_bg: bool,
    worker_topics: &[String],
    has_views: bool,
    has_hooks: bool,
    uses_http_ctx: bool,
    can_fail: bool,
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
                CTy::Result(_, _) => format!(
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
                dispatch.push_str("    if (!ae_tls_user.valid) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Unauthorized: missing or invalid bearer token\\\"}\", 57); return 401; }\n");
            }
        }
        if needs_admin {
            if has_hooks {
                dispatch.push_str("    if (strcmp(ae_tls_user.role, \"admin\") != 0) return ae_finish_err(arena, path, 403, \"Forbidden: admin role required\", out);\n");
            } else {
                dispatch.push_str("    if (strcmp(ae_tls_user.role, \"admin\") != 0) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Forbidden: admin role required\\\"}\", 42); return 403; }\n");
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
                    CTy::Result(_, _) => {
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
                "    char __ckey[256];\n    int __klen = snprintf(__ckey, sizeof(__ckey), \"%d:%s?%s\", {route_idx}, path, query);\n    bool __shared = !ae_tls_user.valid && __klen >= 0 && (size_t)__klen < sizeof(__ckey);\n    ae_tls_http.private_response = false; /* hooks run even on a hit */\n    uint64_t __cgen_before = __atomic_load_n(&ae_db_write_gen, __ATOMIC_RELAXED);\n    if (__shared && ae_cache_get(__ckey, __cgen_before, out)) {{\n      __atomic_fetch_add(&ae_stat_cache_hits, 1, __ATOMIC_RELAXED);\n      meta->cache_hdr = \"HIT\";\n{after_hit}      return 200;\n    }}\n"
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
                let raw_src = format!(
                    "ae_request_param(arena, body, query, {})",
                    c_escape(&p.name)
                );
                if let Some(def) = &p.default {
                    let def_c = emit_c_const_expr(def, &pty, models)?;
                    let parsed_var = format!("{var}_p");
                    let parse_body =
                        emit_c_parse_value(&parsed_var, &format!("{var}_raw"), &pty, has_hooks)?;
                    dispatch.push_str(&format!(
                        "    {} {var} = {def_c};\n    const char *{var}_raw = {raw_src};\n    if ({var}_raw && strcmp({var}_raw, \"null\") != 0) {{\n{parse_body}      {var} = {parsed_var};\n    }}\n",
                        pty.c_type()
                    ));
                } else {
                    dispatch.push_str(&emit_c_parse_value(&var, &raw_src, &pty, has_hooks)?);
                }
            } else {
                let raw_src = format!("ae_query_param(arena, query, {})", c_escape(&p.name));
                if let Some(def) = &p.default {
                    let def_c = emit_c_const_expr(def, &pty, models)?;
                    let parsed_var = format!("{var}_p");
                    let parse_body =
                        emit_c_parse_value(&parsed_var, &format!("{var}_raw"), &pty, has_hooks)?;
                    dispatch.push_str(&format!(
                        "    {} {var} = {def_c};\n    const char *{var}_raw = {raw_src};\n    if ({var}_raw) {{\n{parse_body}      {var} = {parsed_var};\n    }}\n",
                        pty.c_type()
                    ));
                } else {
                    dispatch.push_str(&emit_c_parse_value(&var, &raw_src, &pty, has_hooks)?);
                }
            }
            call_args.push(var);
        }

        let cache_store = if let Some(ttl) = cache_ttl {
            format!(
                "      __atomic_fetch_add(&ae_stat_cache_misses, 1, __ATOMIC_RELAXED);\n      if (__shared && !ae_tls_http.private_response) ae_cache_put(__ckey, out->data, out->len, {ttl}, __cgen_before);\n      meta->cache_hdr = \"MISS\";\n"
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
            CTy::Result(inner, err_t) => {
                let on_err = if **err_t == CTy::Str {
                    if has_hooks {
                        "    int __es = 400; const char *__em = NULL;\n    ae_parse_hook_err(__r.err, &__es, &__em);\n    return ae_finish_err(arena, path, __es, __em, out);\n".to_string()
                    } else {
                        "    int __es = 400; const char *__em = NULL;\n    ae_parse_hook_err(__r.err, &__es, &__em);\n    ae_sb_puts(out, \"{\\\"error\\\":\", 9);\n    ae_sb_json_str(out, __em);\n    ae_sb_putc(out, '}');\n    return __es;\n".to_string()
                    }
                } else {
                    format!(
                        "    ae_sb_puts(out, \"{{\\\"error\\\":\", 9);\n{}    ae_sb_putc(out, '}}');\n    return 400;\n",
                        emit_c_json_write("out", "__r.err", err_t)
                    )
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

    // 2. Typed RPC dispatcher: POST /_onza/rpc/<Service>/<method>, /_orkalio/rpc/..., & /_aether/rpc/...
    if !svc_methods.is_empty() {
        dispatch.push_str(
            "  if (strcmp(method, \"POST\") == 0 && nsegs == 4 && (strcmp(segs[0], \"_aether\") == 0 || strcmp(segs[0], \"_orkalio\") == 0 || strcmp(segs[0], \"_onza\") == 0) && strcmp(segs[1], \"rpc\") == 0) {\n",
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
                    dispatch.push_str("      if (!ae_tls_user.valid) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Unauthorized: missing or invalid bearer token\\\"}\", 57); return 401; }\n");
                }
            }
            if needs_admin {
                if has_hooks {
                    dispatch.push_str("      if (strcmp(ae_tls_user.role, \"admin\") != 0) return ae_finish_err(arena, path, 403, \"Forbidden: admin role required\", out);\n");
                } else {
                    dispatch.push_str("      if (strcmp(ae_tls_user.role, \"admin\") != 0) { ae_sb_puts(out, \"{\\\"error\\\":\\\"Forbidden: admin role required\\\"}\", 42); return 403; }\n");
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
                        CTy::Result(_, _) => {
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
    if (strncmp(path, "/_aether/", 9) != 0 && strncmp(path, "/_orkalio/", 10) != 0 && strncmp(path, "/_onza/", 7) != 0 && strncmp(path, "/api/", 5) != 0) {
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
        "  if (!ae_db_open()) { fprintf(stderr, \"[onza-native-c11] Failed to open database (SQLite / libpq)\\n\"); return 1; }\n  ae_db_init_all();\n"
    } else {
        ""
    };
    let bg_start = if has_bg { "  ae_bg_start();\n" } else { "" };
    let worker_topics_json = format!(
        "[{}]",
        worker_topics
            .iter()
            .map(|t| crate::json::escape_str(t))
            .collect::<Vec<_>>()
            .join(",")
    );
    let has_db_flag = if uses_db { "1" } else { "0" };
    let has_queue_flag = if uses_queue { "1" } else { "0" };
    let has_ws_flag = if uses_ws { "1" } else { "0" };
    let has_views_flag = if has_views { "1" } else { "0" };
    let has_auth_flag = if uses_auth { "1" } else { "0" };
    let has_rl_flag = if uses_rate_limit { "1" } else { "0" };
    let has_cache_flag = if uses_cache { "1" } else { "0" };
    let has_http_ctx_flag = if uses_http_ctx { "1" } else { "0" };

    let failure = if has_hooks {
        "if (!formatting_error) { formatting_error=true; return ae_finish_err(arena, raw_path, ae_failure, message, out); }"
    } else {
        ""
    };
    let guard = if can_fail {
        let fmt_decl = if has_hooks {
            "  volatile bool formatting_error = false;\n"
        } else {
            ""
        };
        let abort = if uses_db { "    ae_tx_abort();\n" } else { "" };
        format!(
            r#"{fmt_decl}  ae_in_request = true;
  if (setjmp(ae_request_exit)) {{
{abort}    out->len = 0;
    const char *message = ae_failure == 400 && ae_failure_text ? ae_failure_text
      : ae_failure == 409 ? "A record with this unique value already exists"
      : ae_failure == AE_FAIL_LINK ? "A linked record is missing or still in use"
      : "Internal server error";
    if (ae_failure == AE_FAIL_LINK) ae_failure = 409;
    {failure}
    ae_sb_puts(out, "{{\"error\":", 9);
    ae_sb_json_str(out, message);
    ae_sb_putc(out, '}}');
    return ae_failure;
  }}"#
        )
    } else {
        String::new()
    };
    Ok(C_HTTP_SERVER
        .replace("__C_FAILURE_GUARD__", &guard)
        .replace("__C_STATIC_BLOBS__", &static_blobs)
        .replace("__C_HOOK_HELPERS__", &hook_helpers)
        .replace("__C_DISPATCH__", &dispatch)
        .replace("__C_DB_INIT__", db_init)
        .replace("__C_BG_START__", bg_start)
        .replace("__C_HAS_DB__", has_db_flag)
        .replace("__C_HAS_QUEUE__", has_queue_flag)
        .replace("__C_HAS_WS__", has_ws_flag)
        .replace("__C_WORKER_TOPICS__", &c_escape(&worker_topics_json))
        .replace("__C_HAS_VIEWS__", has_views_flag)
        .replace("__C_HAS_AUTH__", has_auth_flag)
        .replace("__C_HAS_RATE_LIMIT__", has_rl_flag)
        .replace("__C_HAS_CACHE__", has_cache_flag)
        .replace("__C_HAS_HTTP_CTX__", has_http_ctx_flag))
}

fn emit_c_const_expr(expr: &Expr, ty: &CTy, models: &CTypes<'_>) -> Result<String, &'static str> {
    match &expr.kind {
        ExprKind::Int(v) => Ok(if *ty == CTy::Float {
            format!("{v}.0")
        } else {
            format!("{v}LL")
        }),
        ExprKind::Float(v) => Ok(format!("{v:?}")),
        ExprKind::Bool(v) => Ok(if *v { "true".into() } else { "false".into() }),
        ExprKind::Str(s) => Ok(c_escape(s)),
        ExprKind::Ident(s) if matches!(s.as_str(), "none" | "None") => {
            Ok(format!("(({}){{0}})", ty.c_type()))
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => match &inner.kind {
            ExprKind::Int(v) => Ok(if *ty == CTy::Float {
                format!("-{v}.0")
            } else {
                format!("(-{v}LL)")
            }),
            ExprKind::Float(v) => Ok(format!("(-{v:?})")),
            _ => Err(C_LIMIT),
        },
        ExprKind::Field { object, field } => {
            if let ExprKind::Ident(ename) = &object.kind {
                if let Some(e) = models.enums.get(ename.as_str()) {
                    if let Some(pos) = e.variants.iter().position(|v| v.name == *field) {
                        if e.variants[pos].payload.is_none() {
                            return Ok(if has_payload(e) {
                                format!("((E_{ename}){{.tag={pos}}})")
                            } else {
                                format!("((E_{ename}){pos})")
                            });
                        }
                    }
                }
            }
            Err(C_LIMIT)
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Ident(n) = &callee.kind {
                if matches!(n.as_str(), "some" | "Some") && args.len() == 1 {
                    if let CTy::Option(inner) = ty {
                        let iv = emit_c_const_expr(&args[0].value, inner, models)?;
                        return Ok(format!("(({}){{.some=true, .val={iv}}})", ty.c_type()));
                    }
                }
            }
            Err(C_LIMIT)
        }
        _ => Err(C_LIMIT),
    }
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
        CTy::Option(inner) => {
            let name = format!("{var}_item");
            let parse = emit_c_parse_value(&name,&format!("{var}_raw"),inner,has_hooks)?;
            Ok(format!("    {} {var} = {{0}};\n    const char *{var}_raw = ae_option_raw(arena, {expr});\n    if ({var}_raw) {{\n{parse}      {var}.some = true; {var}.val = {name};\n    }}\n",ty.c_type()))
        }
        CTy::Enum(n) => Ok(format!("    AeOpt_E_{n} {var}_opt = ae_parse_E_{n}(arena, {expr});\n    if (!{var}_opt.some) {{ {} }}\n    E_{n} {var} = {var}_opt.val;\n",fail(&format!("invalid {n}")))),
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
        CTy::ListEnum(n) => Ok(format!("    AeListE_{n} {var}; if (!ae_parse_list_E_{n}(arena, {expr}, &{var})) {{ {} }}\n",fail("invalid enum list"))),
        CTy::ListModel(m) => Ok(format!(
            "    const char *{var}_s = {expr};\n    AeListM_{m} {var} = {{NULL, 0, 0}};\n    if (!{var}_s || !ae_parse_list_M_{m}(arena, {var}_s, &{var})) {{ {} }}\n",
            fail("invalid List")
        )),
        CTy::ListAny(inner) => {
            let sfx = inner.tag_suffix()?;
            Ok(format!(
                "    const char *{var}_s = {expr};\n    AeList_{sfx} {var} = {{NULL, 0, 0}};\n    if (!{var}_s || !ae_parse_list_{sfx}(arena, {var}_s, &{var})) {{ {} }}\n",
                fail("invalid List")
            ))
        }
        CTy::Map(val) => {
            let sfx = val.tag_suffix()?;
            Ok(format!(
                "    const char *{var}_s = {expr};\n    AeMap_{sfx} {var} = {{NULL, 0, 0}};\n    if (!{var}_s || !ae_parse_map_{sfx}(arena, {var}_s, &{var})) {{ {} }}\n",
                fail("invalid Map")
            ))
        }
        _ => Err(C_LIMIT),
    }
}

struct CScope<'a> {
    functions: &'a HashMap<String, (String, CTy)>,
    fn_params: &'a HashMap<String, Vec<CTy>>,
    models: &'a CTypes<'a>,
    reg: &'a mut CTypeRegistry,
    impl_calls: &'a HashMap<crate::span::Span, (String, bool)>,
    locals: HashMap<String, (String, CTy)>,
    next_id: usize,
    expected_ret: Option<CTy>,
    function_ret: CTy,
    transactions: &'a HashMap<Span, String>,
    /// Inside a `db.transaction` callback, `return` and `?` leave the callback only.
    callback: Option<CallbackExit>,
    // C11 has no statement expressions. Collect declarations and control flow
    // at the evaluation site, including inside branches and loop conditions.
    pending: String,
}

#[derive(Clone)]
struct CallbackExit {
    dest: String,
    label: String,
}

impl<'a> CScope<'a> {
    fn leave(&self, value: &str) -> String {
        match &self.callback {
            Some(exit) => format!("{{ {} = {value}; goto {}; }}", exit.dest, exit.label),
            None => format!("return {value};"),
        }
    }

    /// The callback runs in place: `ok` commits, `err` rolls back.
    fn transaction(&mut self, args: &[CallArg]) -> Result<(String, CTy), &'static str> {
        let [arg] = args else { return Err(C_LIMIT) };
        let ExprKind::Lambda { params, body } = &arg.value.kind else {
            return Err(C_LIMIT);
        };
        if !params.is_empty() {
            return Err(C_LIMIT);
        }
        let known = self
            .transactions
            .get(&arg.value.span)
            .and_then(|text| {
                crate::parser::parse_type_text(&text.replace(", Unknown>", ", String>"))
            })
            .and_then(|ty| map_c_ty(&ty, self.models).ok());
        let ty = match (&self.expected_ret, known) {
            (Some(ty @ CTy::Result(_, _)), _) => ty.clone(),
            (_, Some(ty @ CTy::Result(_, _))) => ty,
            _ => return Err(C_LIMIT),
        };
        self.reg.register(&ty);
        let dest = self.fresh("tx");
        let label = format!("{dest}_end");
        let locals = self.locals.clone();
        let outer = std::mem::take(&mut self.pending);
        let ret = std::mem::replace(&mut self.function_ret, ty.clone());
        let hint = self.expected_ret.replace(ty.clone());
        let exit = self.callback.replace(CallbackExit {
            dest: dest.clone(),
            label: label.clone(),
        });
        let lowered = match &body.kind {
            ExprKind::Block(block) => self.statements(&block.stmts, true),
            _ => self.statement_expr(body, true),
        };
        self.callback = exit;
        self.expected_ret = hint;
        self.function_ret = ret;
        self.locals = locals;
        let inner = std::mem::replace(&mut self.pending, outer);
        lowered?;
        self.pending.push_str(&format!(
            "  {} {dest} = {{0}};\n  ae_tx_begin();\n  {{\n{inner}  }}\n  {label}: ;\n  ae_tx_end({dest}.ok);\n",
            ty.c_type()
        ));
        Ok((dest, ty))
    }

    fn alloc(&mut self, name: &str, ty: CTy) -> String {
        self.reg.register(&ty);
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
        self.declare_consts(consts)?;
        out.push_str(&std::mem::take(&mut self.pending));
        let has_ret = f.return_type.as_ref().is_some_and(|t| t.name != "Void");
        out.push_str(&self.block(&f.body, has_ret)?);
        out.push_str("}\n");
        Ok(out)
    }

    /// Statements that stop when `value` breaks the `where` clause of its field.
    fn field_rule(
        &mut self,
        m: &ModelDecl,
        f: &crate::ast::ModelField,
        value: &str,
        stop: impl Fn(&str) -> String,
    ) -> Result<(), &'static str> {
        let Some(rule) = &f.constraint else {
            return Ok(());
        };
        let ty = map_c_ty(&f.ty, self.models)?;
        // A clause only sees its own field.
        let hidden = self.locals.insert(f.name.clone(), (value.to_string(), ty));
        let holds = self.typed_expr(rule, CTy::Bool);
        match hidden {
            Some(local) => self.locals.insert(f.name.clone(), local),
            None => self.locals.remove(&f.name),
        };
        let message = c_escape(&format!("Model constraint failed on {}.{}", m.name, f.name));
        self.pending
            .push_str(&format!("  if (!({})) {}\n", holds?, stop(&message)));
        Ok(())
    }

    fn emit_model_check(
        &mut self,
        m: &ModelDecl,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        self.declare_consts(consts)?;
        for f in &m.fields {
            self.field_rule(m, f, &format!("v->f_{}", f.name), |text| {
                format!("return {text};")
            })?;
        }
        Ok(format!(
            "static const char *ae_check_M_{0}(AeArena *__a, const M_{0} *v) {{\n  (void)__a;\n{1}  return NULL;\n}}\n",
            m.name,
            std::mem::take(&mut self.pending)
        ))
    }

    fn check_record(&mut self, model: &str, record: &str) {
        if self.models.records.get(model).is_some_and(|m| has_rules(m)) {
            self.pending.push_str(&format!(
                "  ae_require(ae_check_M_{model}(__a, &{record}));\n"
            ));
        }
    }

    fn declare_consts(&mut self, consts: &[&'a ConstDecl]) -> Result<(), &'static str> {
        for c in consts {
            let (val, ty) = self.expr(&c.value)?;
            let var = self.alloc(&c.name, ty.clone());
            self.pending
                .push_str(&format!("  {} {var} = {val};\n", ty.c_type()));
        }
        Ok(())
    }

    fn materialize(&mut self, value: &str, ty: &CTy) -> String {
        let name = self.fresh("tmp");
        self.pending
            .push_str(&format!("  {} {name} = {value};\n", ty.c_type()));
        name
    }

    fn typed_expr(&mut self, e: &Expr, hint: CTy) -> Result<String, &'static str> {
        self.reg.register(&hint);
        let prev = self.expected_ret.replace(hint);
        let res = self.expr(e);
        self.expected_ret = prev;
        Ok(res?.0)
    }

    fn branch_value(&mut self, block: &Block, dest: &str) -> Result<(String, CTy), &'static str> {
        let (last, prefix) = block.stmts.split_last().ok_or(C_LIMIT)?;
        let saved = self.locals.clone();
        let outer = std::mem::take(&mut self.pending);
        self.statements(prefix, false)?;
        let ty = if let Stmt::Expr(e) = last {
            let (v, ty) = self.expr(e)?;
            self.pending.push_str(&format!("  {dest} = {v};\n"));
            ty
        } else if matches!(
            last,
            Stmt::Return { .. } | Stmt::Continue(_) | Stmt::Break(_)
        ) {
            self.statements(std::slice::from_ref(last), false)?;
            CTy::Void
        } else {
            return Err(C_LIMIT);
        };
        self.locals = saved;
        Ok((std::mem::replace(&mut self.pending, outer), ty))
    }

    fn emit_match(
        &mut self,
        subject: &Expr,
        arms: &[crate::ast::MatchArm],
        dest: Option<&str>,
        tail: bool,
    ) -> Result<CTy, &'static str> {
        let (v, ty) = self.expr(subject)?;
        let name = self.materialize(&v, &ty);
        let mut branches = String::new();
        let mut result = CTy::Void;
        for (i, arm) in arms.iter().enumerate() {
            let saved = self.locals.clone();
            let outer = std::mem::take(&mut self.pending);
            let types = self.models;
            let mut bind = |binding: &Option<String>, ty: CTy, value: String| {
                if let Some(b) = binding {
                    let var = self.alloc(b, ty.clone());
                    self.pending
                        .push_str(&format!("  {} {var} = {value};\n", ty.c_type()));
                }
            };
            let cond = match (&ty, &arm.pattern) {
                (_, Pattern::Wildcard(_)) => "true".into(),
                (
                    CTy::Enum(n),
                    Pattern::EnumVariant {
                        variant, binding, ..
                    },
                ) => {
                    let e = types.enums[n.as_str()];
                    if let Some(payload) = e
                        .variants
                        .iter()
                        .find(|v| v.name == *variant)
                        .and_then(|v| v.payload.as_ref())
                    {
                        let t = map_c_ty(payload, types)?;
                        let value = format!("*({} const *){name}.payload", t.c_type());
                        bind(binding, t, value);
                    }
                    let field = if has_payload(e) { ".tag" } else { "" };
                    format!("{name}{field} == E_{n}_{variant}")
                }
                (CTy::Option(_), Pattern::None(_)) => format!("!{name}.some"),
                (CTy::Option(t), Pattern::Variant { tag, binding, .. })
                    if tag.eq_ignore_ascii_case("some") =>
                {
                    bind(binding, *t.clone(), format!("{name}.val"));
                    format!("{name}.some")
                }
                (CTy::Option(_), Pattern::Variant { tag, .. })
                    if tag.eq_ignore_ascii_case("none") =>
                {
                    format!("!{name}.some")
                }
                (CTy::Result(t, _), Pattern::Variant { tag, binding, .. })
                    if tag.eq_ignore_ascii_case("ok") =>
                {
                    bind(binding, *t.clone(), format!("{name}.val"));
                    format!("{name}.ok")
                }
                (CTy::Result(_, err_t), Pattern::Variant { tag, binding, .. })
                    if tag.eq_ignore_ascii_case("err") =>
                {
                    bind(binding, *err_t.clone(), format!("{name}.err"));
                    format!("!{name}.ok")
                }
                (CTy::Bool, Pattern::Bool(b, _)) => format!("{name} == {b}"),
                (CTy::Int, Pattern::Int(v, _)) => format!("{name} == {v}LL"),
                (CTy::Str, Pattern::Str(v, _)) => format!("!strcmp({name}, {})", c_escape(v)),
                _ => return Err(C_LIMIT),
            };
            if let Some(dst) = dest {
                let t = if let ExprKind::Block(block) = &arm.body.kind {
                    let (body, t) = self.branch_value(block, dst)?;
                    self.pending.push_str(&body);
                    t
                } else {
                    let (value, t) = self.expr(&arm.body)?;
                    self.pending.push_str(&format!("  {dst} = {value};\n"));
                    t
                };
                if t != CTy::Void {
                    result = t;
                }
            } else {
                self.statement_expr(&arm.body, tail)?;
            }
            let body = std::mem::replace(&mut self.pending, outer);
            self.locals = saved;
            if i > 0 {
                branches.push_str(" else ");
            }
            // The type checker requires an exhaustive match.
            if i + 1 < arms.len() {
                branches.push_str(&format!("if ({cond}) "));
            }
            branches.push_str(&format!("{{\n{body}  }}"));
        }
        if let Some(dst) = dest {
            self.pending
                .push_str(&format!("  {} {dst};\n", result.c_type()));
        }
        self.pending.push_str(&format!("  {branches}\n"));
        Ok(result)
    }

    fn db_filters(
        &mut self,
        m: &ModelDecl,
        args: &[CallArg],
        params: &mut SqlParams,
        method: &str,
    ) -> Result<String, &'static str> {
        use crate::checker::{parse_db_filter_key, DbFilterOp};
        let mut clauses = Vec::new();
        if m.soft_delete {
            clauses.push("\"deleted_at\" IS NULL".to_string());
        }
        let mut order = "\"_seq\" ASC".to_string();
        let mut limit = None;
        let mut offset = None;
        for arg in args {
            let key = arg.name.as_deref().ok_or(C_LIMIT)?;
            if !m.fields.iter().any(|f| f.name == key) {
                match key {
                    "order_by" => {
                        let ExprKind::Str(spec) = &arg.value.kind else {
                            return Err(C_LIMIT);
                        };
                        let (col, dir) = spec
                            .strip_prefix('-')
                            .map_or((spec.as_str(), "ASC"), |v| (v, "DESC"));
                        if !m.fields.iter().any(|f| f.name == col) {
                            return Err(C_LIMIT);
                        }
                        order = format!("{} {dir}, \"_seq\" ASC", sql_name(col));
                        continue;
                    }
                    "limit" | "offset" => {
                        let (v, t) = self.expr(&arg.value)?;
                        let v = self.materialize(&v, &t);
                        let page = format!("({v}<0 ? 0 : {v})");
                        if key == "limit" {
                            limit = Some(page);
                        } else {
                            offset = Some(page);
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            let (name, op) = parse_db_filter_key(key, &m.fields);
            let field = m.fields.iter().find(|f| f.name == name).ok_or(C_LIMIT)?;
            let col = sql_name(name);
            if op == DbFilterOp::In {
                let ExprKind::List(items) = &arg.value.kind else {
                    clauses.push(self.db_in_list(&col, &arg.value, params)?);
                    continue;
                };
                let mut names = Vec::new();
                for item in items {
                    let (v, t) = self.expr(item)?;
                    names.push(params.bind(&self.materialize(&v, &t), &t)?);
                }
                clauses.push(if names.is_empty() {
                    "1=0".into()
                } else {
                    format!("{col} IN ({})", names.join(", "))
                });
                continue;
            }
            let prev = self.expected_ret.replace(map_c_ty(&field.ty, self.models)?);
            let (v, t) = self.expr(&arg.value)?;
            self.expected_ret = prev;
            let bind = params.bind(&self.materialize(&v, &t), &t)?;
            let op = match op {
                DbFilterOp::Contains => {
                    clauses.push(format!("LOWER({col}) LIKE '%' || LOWER({bind}) || '%'"));
                    continue;
                }
                DbFilterOp::Eq if matches!(t, CTy::Option(_)) => "IS NOT DISTINCT FROM",
                DbFilterOp::Ne if matches!(t, CTy::Option(_)) => "IS DISTINCT FROM",
                DbFilterOp::Eq => "=",
                DbFilterOp::Ne => "<>",
                DbFilterOp::Gt => ">",
                DbFilterOp::Gte => ">=",
                DbFilterOp::Lt => "<",
                DbFilterOp::Lte => "<=",
                DbFilterOp::In => unreachable!(),
            };
            clauses.push(format!("{col} {op} {bind}"));
        }
        let mut sql = String::new();
        if !clauses.is_empty() {
            sql.push_str(&format!(" WHERE {}", clauses.join(" AND ")));
        }
        if matches!(method, "count" | "delete_where") {
            return Ok(sql);
        }
        sql.push_str(&format!(" ORDER BY {order}"));
        if method == "first" {
            sql.push_str(" LIMIT 1");
        } else {
            if let Some(l) = limit {
                sql.push_str(&format!(" LIMIT {}", params.bind(&l, &CTy::Int)?));
            } else if offset.is_some() {
                sql.push_str(" LIMIT 9223372036854775807");
            }
            if let Some(o) = offset {
                sql.push_str(&format!(" OFFSET {}", params.bind(&o, &CTy::Int)?));
            }
        }
        Ok(sql)
    }

    /// `field_in: values` for a list known only at run time. The statement stays
    /// cached because the whole list travels as one JSON parameter.
    fn db_in_list(
        &mut self,
        col: &str,
        list: &Expr,
        params: &mut SqlParams,
    ) -> Result<String, &'static str> {
        let (value, ty) = self.expr(list)?;
        let (item, sql_type) = match &ty {
            CTy::ListStr => (CTy::Str, "TEXT"),
            CTy::ListInt => (CTy::Int, "BIGINT"),
            CTy::ListFloat => (CTy::Float, "DOUBLE PRECISION"),
            CTy::ListEnum(name) => (CTy::Enum(name.clone()), "TEXT"),
            _ => return Err(C_LIMIT),
        };
        let list = self.materialize(&value, &ty);
        let texts = self.fresh("in");
        let i = self.fresh("i");
        let text = db_param(&format!("{list}.data[{i}]"), &item)?;
        self.pending.push_str(&format!(
            "  const char **{texts} = {list}.len ? (const char**)ae_arena_alloc(__a, {list}.len * sizeof(const char*)) : NULL;\n  for (size_t {i} = 0; {i} < {list}.len; ++{i}) {texts}[{i}] = {text};\n"
        ));
        let bind = params.bind(&format!("ae_db_list(__a, {texts}, {list}.len)"), &CTy::Str)?;
        Ok(format!(
            "{col} IN (SELECT CAST(value AS {sql_type}) FROM {SQLITE_LIST}{bind}))"
        ))
    }

    fn bind_sql_params(&mut self, expr: &Expr) -> Result<(String, String), &'static str> {
        if let ExprKind::List(items) = &expr.kind {
            if items.is_empty() {
                return Ok(("0".to_string(), "NULL".to_string()));
            }
            let mut bound = Vec::with_capacity(items.len());
            for item in items {
                let (v, t) = self.expr(item)?;
                bound.push(db_param(&v, &t)?);
            }
            let cnt = bound.len().to_string();
            let vals = format!("(const char*[]){{{}}}", bound.join(", "));
            return Ok((cnt, vals));
        }
        let (list_val, list_ty) = self.expr(expr)?;
        let lv = self.materialize(&list_val, &list_ty);
        match list_ty {
            CTy::ListStr => Ok((format!("(int){lv}.len"), format!("{lv}.data"))),
            CTy::ListInt | CTy::ListFloat => {
                let arr = self.fresh("sqlp");
                let idx = self.fresh("si");
                let conv = if list_ty == CTy::ListInt {
                    format!("ae_i64_to_str(__a, {lv}.data[{idx}])")
                } else {
                    format!("ae_db_float(__a, {lv}.data[{idx}])")
                };
                self.pending.push_str(&format!(
                    "  const char **{arr} = {lv}.len ? (const char**)ae_arena_alloc(__a, {lv}.len * sizeof(const char*)) : NULL;\n  for (size_t {idx} = 0; {idx} < {lv}.len; ++{idx}) {arr}[{idx}] = {conv};\n"
                ));
                Ok((format!("(int){lv}.len"), arr))
            }
            _ => Err(C_LIMIT),
        }
    }

    fn db_call(
        &mut self,
        name: &str,
        method: &str,
        args: &[CallArg],
    ) -> Result<(String, CTy), &'static str> {
        let m = *self.models.records.get(name).ok_or(C_LIMIT)?;
        let table = sql_name(m.table_name());
        let cols = m
            .fields
            .iter()
            .map(|f| sql_name(&f.name))
            .collect::<Vec<_>>()
            .join(", ");
        let model = CTy::Model(name.into());
        let opt = CTy::Option(Box::new(model.clone()));
        let mut params = SqlParams::default();
        let mut record = None;
        let guard = if m.soft_delete {
            " AND \"deleted_at\" IS NULL"
        } else {
            ""
        };
        let id = if matches!(
            method,
            "find" | "get" | "exists" | "delete" | "patch" | "update"
        ) {
            let (v, t) = self.expr(&args.first().ok_or(C_LIMIT)?.value)?;
            Some((self.materialize(&v, &t), t))
        } else {
            None
        };
        let by_id = |params: &mut SqlParams| -> Result<String, &'static str> {
            let (v, t) = id.as_ref().ok_or(C_LIMIT)?;
            let bind = params.bind(v, t)?;
            Ok(format!(" WHERE \"id\" = {bind}{guard}"))
        };
        let (sql, ret, write) = match method {
            "all" | "where" | "first" | "count" => {
                let (projection, ty) = match method {
                    "count" => ("COUNT(*)", CTy::Int),
                    "first" => (cols.as_str(), opt),
                    _ => (cols.as_str(), CTy::ListModel(name.into())),
                };
                let suffix = self.db_filters(m, args, &mut params, method)?;
                (
                    format!("SELECT {projection} FROM {table}{suffix}"),
                    ty,
                    false,
                )
            }
            "find" | "get" | "exists" => {
                let (projection, ty) = if method == "exists" {
                    ("1", CTy::Bool)
                } else {
                    (cols.as_str(), opt)
                };
                let suffix = by_id(&mut params)?;
                (
                    format!("SELECT {projection} FROM {table}{suffix} LIMIT 1"),
                    ty,
                    false,
                )
            }
            "delete" | "delete_where" => {
                let query = if m.soft_delete {
                    let now = params.bind("ae_now_ms()", &CTy::Int)?;
                    format!("UPDATE {table} SET \"deleted_at\"={now}")
                } else {
                    format!("DELETE FROM {table}")
                };
                let (suffix, ty) = if method == "delete" {
                    (by_id(&mut params)?, CTy::Bool)
                } else {
                    (self.db_filters(m, args, &mut params, method)?, CTy::Int)
                };
                (format!("{query}{suffix}"), ty, true)
            }
            "patch" | "update" => {
                let mut sets = Vec::new();
                let ty = if method == "update" {
                    let (v, t) = self.expr(&args.get(1).ok_or(C_LIMIT)?.value)?;
                    let rec = self.materialize(&v, &t);
                    if m.timestamps {
                        self.pending
                            .push_str(&format!("  {rec}.f_updated_at=ae_now_ms();\n"));
                    }
                    for f in m.fields.iter().filter(|f| f.name != "id" && !f.immutable) {
                        let bind = params.bind(
                            &format!("{rec}.f_{}", f.name),
                            &map_c_ty(&f.ty, self.models)?,
                        )?;
                        sets.push(format!("{}={bind}", sql_name(&f.name)));
                    }
                    record = Some(rec);
                    model
                } else {
                    for arg in args.iter().skip(1) {
                        let key = arg.name.as_deref().ok_or(C_LIMIT)?;
                        let f = m
                            .fields
                            .iter()
                            .find(|f| f.name == key && !f.immutable && key != "id")
                            .ok_or(C_LIMIT)?;
                        if m.timestamps && key == "updated_at" {
                            continue;
                        }
                        let ty = map_c_ty(&f.ty, self.models)?;
                        let v = self.typed_expr(&arg.value, ty.clone())?;
                        let v = self.materialize(&v, &ty);
                        self.field_rule(m, f, &v, |text| format!("ae_require({text});"))?;
                        let bind = params.bind(&v, &ty)?;
                        sets.push(format!("{}={bind}", sql_name(key)));
                    }
                    if m.timestamps {
                        let now = params.bind("ae_now_ms()", &CTy::Int)?;
                        sets.push(format!("\"updated_at\"={now}"));
                    }
                    opt
                };
                if sets.is_empty() {
                    sets.push("\"id\"=\"id\"".into());
                }
                let suffix = by_id(&mut params)?;
                let returning = if method == "patch" {
                    format!(" RETURNING {cols}")
                } else {
                    String::new()
                };
                (
                    format!("UPDATE {table} SET {}{suffix}{returning}", sets.join(", ")),
                    ty,
                    true,
                )
            }
            "insert" | "upsert" | "save" => {
                let (v, t) = self.expr(&args.first().ok_or(C_LIMIT)?.value)?;
                let rec = self.materialize(&v, &t);
                if m.timestamps {
                    self.pending.push_str(&format!("  {rec}.f_updated_at=ae_now_ms(); if (!{rec}.f_created_at) {rec}.f_created_at={rec}.f_updated_at;\n"));
                }
                self.pending.push_str("  ae_db_ensure_seq();\n");
                let seq = self.materialize(
                    "__atomic_add_fetch(&ae_db_seq, 1, __ATOMIC_RELAXED)",
                    &CTy::Int,
                );
                if m.has_db_id() {
                    self.pending.push_str(&format!("  if (!{rec}.f_id || !*{rec}.f_id) {rec}.f_id=ae_str_cat(__a, \"id-\", ae_i64_to_str(__a, {seq}));\n"));
                }
                let mut values = vec![params.bind(&seq, &CTy::Int)?];
                let mut updates = Vec::new();
                for f in &m.fields {
                    values.push(params.bind(
                        &format!("{rec}.f_{}", f.name),
                        &map_c_ty(&f.ty, self.models)?,
                    )?);
                    if f.name != "id" && !f.immutable {
                        let key = sql_name(&f.name);
                        updates.push(format!("{key}=excluded.{key}"));
                    }
                }
                let mut sql = format!(
                    "INSERT INTO {table} (\"_seq\", {cols}) VALUES ({})",
                    values.join(", ")
                );
                if method != "insert" {
                    sql.push_str(" ON CONFLICT(\"id\") DO ");
                    if updates.is_empty() {
                        sql.push_str("NOTHING");
                    } else {
                        sql.push_str(&format!("UPDATE SET {}", updates.join(", ")));
                    }
                }
                record = Some(rec);
                (sql, model, true)
            }
            _ => return Err(C_LIMIT),
        };
        let q = self.fresh("query");
        let count = params.0.len();
        let values = if count == 0 {
            "NULL".to_string()
        } else {
            format!("(const char*[]){{{}}}", params.0.join(", "))
        };
        let sql = if sql.contains(SQLITE_LIST) {
            format!(
                "ae_db_is_pg ? {} : {}",
                c_escape(&sql.replace(SQLITE_LIST, POSTGRES_LIST)),
                c_escape(&sql)
            )
        } else {
            c_escape(&sql)
        };
        self.pending.push_str(&format!("  static _Thread_local sqlite3_stmt *st_{q};\n  AeQuery {q}=ae_db_query(&st_{q}, {sql}, {write}, {count}, {values});\n"));
        let dest = self.fresh("rows");
        let read = format!("ae_db_read_M_{name}(__a, &{q})");
        let finish = format!("ae_db_finish(&{q})");
        let code = match &ret {
            CTy::Model(_) => format!("{finish};"),
            CTy::Bool if write => format!("bool {dest} = {finish} > 0;"),
            CTy::Int if write => format!("int64_t {dest} = {finish};"),
            CTy::Bool => format!("bool {dest} = ae_db_next(&{q}); {finish};"),
            CTy::Int => format!("int64_t {dest} = ae_db_next(&{q}) ? ae_db_int(&{q}, 0) : 0; {finish};"),
            CTy::Option(_) => format!(
                "{} {dest} = {{0}};\n  if (ae_db_next(&{q})) {{ {dest}.some = true; {dest}.val = {read}; }}\n  {finish};",
                ret.c_type()
            ),
            CTy::ListModel(_) => format!(
                "{} {dest} = {{0}};\n  while (ae_db_next(&{q})) {{ AE_PUSH(__a, {dest}, {read}); }}\n  {finish};",
                ret.c_type()
            ),
            _ => return Err(C_LIMIT),
        };
        self.pending.push_str(&format!("  {code}\n"));
        Ok((record.unwrap_or(dest), ret))
    }

    fn block(&mut self, block: &Block, tail: bool) -> Result<String, &'static str> {
        let saved = self.locals.clone();
        let outer = std::mem::take(&mut self.pending);
        self.statements(&block.stmts, tail)?;
        self.locals = saved;
        Ok(std::mem::replace(&mut self.pending, outer))
    }

    fn statement_expr(&mut self, e: &Expr, tail: bool) -> Result<(), &'static str> {
        match &e.kind {
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let (c, _) = self.expr(cond)?;
                let tb = self.block(then_block, tail)?;
                self.pending
                    .push_str(&format!("  if ((bool)({c})) {{\n{tb}  }}"));
                if let Some(eb) = else_block {
                    let body = self.block(eb, tail)?;
                    self.pending.push_str(&format!(" else {{\n{body}  }}"));
                }
                self.pending.push('\n');
            }
            ExprKind::Block(b) => {
                let body = self.block(b, tail)?;
                self.pending.push_str(&format!("  {{\n{body}  }}\n"));
            }
            ExprKind::Match { subject, arms } => {
                self.emit_match(subject, arms, None, tail)?;
            }
            _ => {
                let (val, ty) = self.expr(e)?;
                if tail && ty != CTy::Void {
                    let leave = self.leave(&val);
                    self.pending.push_str(&format!("  {leave}\n"));
                } else {
                    self.pending.push_str(&format!("  (void)({val});\n"));
                }
            }
        }
        Ok(())
    }

    fn statements(&mut self, stmts: &[Stmt], ret_tail: bool) -> Result<(), &'static str> {
        for (pos, stmt) in stmts.iter().enumerate() {
            let is_tail = ret_tail && pos + 1 == stmts.len();
            match stmt {
                Stmt::Let {
                    name,
                    ty: ann,
                    value,
                    ..
                } => {
                    let (val, ty) = if let Some(t) = ann {
                        let ty = map_c_ty(t, self.models)?;
                        (self.typed_expr(value, ty.clone())?, ty)
                    } else {
                        let prev = self.expected_ret.take();
                        let res = self.expr(value);
                        self.expected_ret = prev;
                        res?
                    };
                    if ty == CTy::Void {
                        self.pending.push_str(&format!("  {val};\n"));
                        continue;
                    }
                    if name == "_" {
                        self.pending.push_str(&format!("  (void)({val});\n"));
                        continue;
                    }
                    let var = self.alloc(name, ty.clone());
                    self.pending
                        .push_str(&format!("  {} {var} = {val};\n", ty.c_type()));
                }
                Stmt::Assign { target, value, .. } => {
                    let ExprKind::Ident(name) = &target.kind else {
                        return Err(C_LIMIT);
                    };
                    let (var, ty) = self.locals.get(name.as_str()).ok_or(C_LIMIT)?.clone();
                    let val = self.typed_expr(value, ty)?;
                    self.pending.push_str(&format!("  {var} = {val};\n"));
                }
                Stmt::While { cond, body, .. } => {
                    self.pending.push_str("  for (;;) {\n");
                    let (c, _) = self.expr(cond)?;
                    let b = self.block(body, false)?;
                    self.pending
                        .push_str(&format!("  if (!({c})) break;\n{b}  }}\n"));
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    let saved = self.locals.clone();
                    if let ExprKind::Binary { left, op, right } = &iter.kind {
                        let cmp = match op {
                            BinaryOp::Range => "<",
                            BinaryOp::RangeInclusive => "<=",
                            _ => return Err(C_LIMIT),
                        };
                        let (l, _) = self.expr(left)?;
                        let (r, _) = self.expr(right)?;
                        let v = self.alloc(var, CTy::Int);
                        let end_v = self.fresh("end");
                        self.pending.push_str(&format!("  for (int64_t {v} = ({l}), {end_v} = ({r}); {v} {cmp} {end_v}; ++{v}) {{\n"));
                    } else {
                        let (value, ty) = self.expr(iter)?;
                        let xs = self.materialize(&value, &ty);
                        let elem = ty.element()?;
                        let v = self.alloc(var, elem.clone());
                        let i = self.fresh("i");
                        self.pending.push_str(&format!("  for (size_t {i}=0; {i}<{xs}.len; ++{i}) {{\n    {} {v} = {xs}.data[{i}];\n",elem.c_type()));
                    }
                    let b = self.block(body, false)?;
                    self.locals = saved;
                    self.pending.push_str(&format!("{b}  }}\n"));
                }
                Stmt::Break(_) => self.pending.push_str("  break;\n"),
                Stmt::Continue(_) => self.pending.push_str("  continue;\n"),
                Stmt::Return { value: Some(v), .. } => {
                    let val = self.typed_expr(v, self.function_ret.clone())?;
                    let leave = self.leave(&val);
                    self.pending.push_str(&format!("  {leave}\n"));
                }
                Stmt::Return { value: None, .. } => self.pending.push_str("  return;\n"),
                Stmt::Expr(e) => self.statement_expr(e, is_tail)?,
                _ => return Err(C_LIMIT),
            }
        }
        Ok(())
    }

    fn list_method(
        &mut self,
        obj: &str,
        ty: CTy,
        field: &str,
        args: &[CallArg],
    ) -> Result<(String, CTy), &'static str> {
        let elem = ty.element()?;
        if field == "push" {
            let v = self.typed_expr(&args.first().ok_or(C_LIMIT)?.value, elem.clone())?;
            let item = self.materialize(&v, &elem);
            self.pending
                .push_str(&format!("  AE_PUSH(__a, ({obj}), {item});\n"));
            return Ok(("0".into(), CTy::Void));
        }
        let xs = self.materialize(obj, &ty);
        if matches!(field, "first" | "last") {
            let idx = if field == "first" {
                "0".to_string()
            } else {
                format!("{xs}.len-1")
            };
            let opt = CTy::Option(Box::new(elem));
            let ct = opt.c_type();
            return Ok((
                format!("({xs}.len ? ({ct}){{true,{xs}.data[{idx}]}} : ({ct}){{0}})"),
                opt,
            ));
        }
        if field == "take" {
            if args.len() != 1 {
                return Err(C_LIMIT);
            }
            let n_expr = self.typed_expr(&args[0].value, CTy::Int)?;
            let dest = self.fresh("take");
            let nv = self.fresh("n");
            let cty = ty.c_type();
            let ecty = elem.c_type();
            self.pending.push_str(&format!(
                "  int64_t {nv} = ({n_expr});\n  size_t {nv}_u = {nv} <= 0 ? 0u : ((size_t){nv} < {xs}.len ? (size_t){nv} : {xs}.len);\n  {cty} {dest} = {{ {nv}_u ? ({ecty}*)ae_arena_copy(__a, {xs}.data, {nv}_u * sizeof({ecty})) : NULL, {nv}_u, {nv}_u }};\n"
            ));
            return Ok((dest, ty));
        }
        if field == "skip" {
            if args.len() != 1 {
                return Err(C_LIMIT);
            }
            let n_expr = self.typed_expr(&args[0].value, CTy::Int)?;
            let dest = self.fresh("skip");
            let nv = self.fresh("n");
            let cty = ty.c_type();
            let ecty = elem.c_type();
            self.pending.push_str(&format!(
                "  int64_t {nv} = ({n_expr});\n  size_t {nv}_off = {nv} <= 0 ? 0u : ((size_t){nv} < {xs}.len ? (size_t){nv} : {xs}.len);\n  size_t {nv}_rem = {xs}.len - {nv}_off;\n  {cty} {dest} = {{ {nv}_rem ? ({ecty}*)ae_arena_copy(__a, {xs}.data + {nv}_off, {nv}_rem * sizeof({ecty})) : NULL, {nv}_rem, {nv}_rem }};\n"
            ));
            return Ok((dest, ty));
        }
        if field == "concat" {
            let mut parts = vec![xs];
            for arg in args {
                let prev = self.expected_ret.replace(ty.clone());
                let part = self.expr(&arg.value);
                self.expected_ret = prev;
                let (v, t) = part?;
                if t != ty {
                    return Err(C_LIMIT);
                }
                parts.push(self.materialize(&v, &t));
            }
            let dest = self.fresh("joined");
            let len = parts
                .iter()
                .map(|p| format!("{p}.len"))
                .collect::<Vec<_>>()
                .join(" + ");
            self.pending.push_str(&format!(
                "  {0} {dest} = {{ NULL, {len}, {len} }};\n  if ({dest}.len) {dest}.data = ({1}*)ae_arena_alloc(__a, {dest}.len * sizeof({1}));\n",
                ty.c_type(),
                elem.c_type()
            ));
            let mut at = "0".to_string();
            for part in &parts {
                self.pending.push_str(&format!(
                    "  if ({part}.len) memcpy({dest}.data + ({at}), {part}.data, {part}.len * sizeof({}));\n",
                    elem.c_type()
                ));
                at.push_str(&format!(" + {part}.len"));
            }
            return Ok((dest, ty));
        }
        if field == "reverse" {
            if !args.is_empty() {
                return Err(C_LIMIT);
            }
            let dest = self.fresh("rev");
            let ri = self.fresh("ri");
            let cty = ty.c_type();
            let ecty = elem.c_type();
            self.pending.push_str(&format!(
                "  {cty} {dest} = {{ {xs}.len ? ({ecty}*)ae_arena_alloc(__a, {xs}.len * sizeof({ecty})) : NULL, {xs}.len, {xs}.len }};\n  for (size_t {ri} = 0; {ri} < {xs}.len; ++{ri}) {{ {dest}.data[{ri}] = {xs}.data[{xs}.len - 1u - {ri}]; }}\n"
            ));
            return Ok((dest, ty));
        }
        if field == "sorted" {
            let dest = self.fresh("sorted");
            let cty = ty.c_type();
            let ecty = elem.c_type();
            let gi = self.fresh("gi");
            let gap = self.fresh("gap");
            let i = self.fresh("i");
            let j = self.fresh("j");
            let cur = self.fresh("cur");
            let (pa_name, pb_name, setup, cmp_cond) = if args.is_empty() {
                let pa = self.fresh("a");
                let pb = self.fresh("b");
                let cond = match elem {
                    CTy::Int | CTy::Float => format!("({pa} > {pb})"),
                    CTy::Str => format!("(strcmp({pa}, {pb}) > 0)"),
                    _ => return Err(C_LIMIT),
                };
                (pa, pb, String::new(), cond)
            } else if args.len() == 1 {
                let ExprKind::Lambda { params, body } = &args[0].value.kind else {
                    return Err(C_LIMIT);
                };
                if params.len() != 2 {
                    return Err(C_LIMIT);
                }
                let saved = self.locals.clone();
                let pa = self.alloc(&params[0], elem.clone());
                let pb = self.alloc(&params[1], elem.clone());
                let start = self.pending.len();
                let (val, vt) = self.expr(body)?;
                let setup = self.pending.split_off(start);
                self.locals = saved;
                if !matches!(vt, CTy::Int | CTy::Float) {
                    return Err(C_LIMIT);
                }
                (pa, pb, setup, format!("(({val}) > 0)"))
            } else {
                return Err(C_LIMIT);
            };
            self.pending.push_str(&format!(
                "  {cty} {dest} = {{ {xs}.len ? ({ecty}*)ae_arena_copy(__a, {xs}.data, {xs}.len * sizeof({ecty})) : NULL, {xs}.len, {xs}.len }};\n\
  if ({dest}.len > 1) {{\n\
    static const size_t __ae_gaps[] = {{ 701, 301, 132, 57, 23, 10, 4, 1 }};\n\
    for (size_t {gi} = 0; {gi} < 8; ++{gi}) {{\n\
      size_t {gap} = __ae_gaps[{gi}];\n\
      for (size_t {i} = {gap}; {i} < {dest}.len; ++{i}) {{\n\
        {ecty} {cur} = {dest}.data[{i}];\n\
        size_t {j} = {i};\n\
        for (; {j} >= {gap}; {j} -= {gap}) {{\n\
          {ecty} {pa_name} = {dest}.data[{j} - {gap}];\n\
          {ecty} {pb_name} = {cur};\n\
{setup}          if (!{cmp_cond}) break;\n\
          {dest}.data[{j}] = {pa_name};\n\
        }}\n\
        {dest}.data[{j}] = {cur};\n\
      }}\n\
    }}\n\
  }}\n"
            ));
            return Ok((dest, ty));
        }
        if matches!(field, "contains" | "index_of") && args.len() == 1 {
            let wanted = self.typed_expr(&args[0].value, elem.clone())?;
            let wanted = self.materialize(&wanted, &elem);
            let (i, at) = (self.fresh("i"), self.fresh("at"));
            let same = same_value(&format!("{xs}.data[{i}]"), &wanted, &elem)?;
            self.pending.push_str(&format!(
                "  int64_t {at} = -1;\n  for (size_t {i}=0; {i}<{xs}.len; ++{i}) {{ if ({same}) {{ {at} = (int64_t){i}; break; }} }}\n"
            ));
            return Ok(if field == "contains" {
                (format!("({at} >= 0)"), CTy::Bool)
            } else {
                (at, CTy::Int)
            });
        }
        if field == "unique" && args.is_empty() {
            let (dest, i, j) = (self.fresh("unique"), self.fresh("i"), self.fresh("j"));
            let same = same_value(
                &format!("{dest}.data[{j}]"),
                &format!("{xs}.data[{i}]"),
                &elem,
            )?;
            self.pending.push_str(&format!(
                "  {} {dest} = {{{xs}.len ? ae_arena_alloc(__a, {xs}.len * sizeof(*{xs}.data)) : NULL, 0, {xs}.len}};\n  for (size_t {i}=0; {i}<{xs}.len; ++{i}) {{\n    size_t {j} = 0;\n    while ({j} < {dest}.len && !({same})) ++{j};\n    if ({j} == {dest}.len) {dest}.data[{dest}.len++] = {xs}.data[{i}];\n  }}\n",
                ty.c_type()
            ));
            return Ok((dest, ty));
        }
        if field == "join" && args.len() <= 1 {
            if !matches!(
                elem,
                CTy::Int | CTy::Float | CTy::Bool | CTy::Str | CTy::Enum(_)
            ) {
                return Err(C_LIMIT);
            }
            let by = match args.first() {
                Some(arg) => self.typed_expr(&arg.value, CTy::Str)?,
                None => "\",\"".into(),
            };
            let (parts, i) = (self.fresh("parts"), self.fresh("i"));
            self.pending.push_str(&format!(
                "  const char **{parts} = {xs}.len ? ae_arena_alloc(__a, {xs}.len * sizeof(*{parts})) : NULL;\n  for (size_t {i}=0; {i}<{xs}.len; ++{i}) {parts}[{i}] = {};\n",
                c_to_str(&format!("{xs}.data[{i}]"), &elem)
            ));
            return Ok((
                format!("ae_str_join(__a, {parts}, {xs}.len, {by})"),
                CTy::Str,
            ));
        }
        if field == "reduce" && args.len() == 2 {
            let ExprKind::Lambda { params, body } = &args[1].value.kind else {
                return Err(C_LIMIT);
            };
            let [total, item] = params.as_slice() else {
                return Err(C_LIMIT);
            };
            let (first, acc) = self.expr(&args[0].value)?;
            let i = self.fresh("i");
            let saved = self.locals.clone();
            let name = self.alloc(total, acc.clone());
            let el = self.alloc(item, elem.clone());
            let start = self.pending.len();
            let value = self.typed_expr(body, acc.clone())?;
            let setup = self.pending.split_off(start);
            self.locals = saved;
            self.pending.push_str(&format!(
                "  {} {name} = {first};\n  for (size_t {i}=0; {i}<{xs}.len; ++{i}) {{\n    {} {el} = {xs}.data[{i}];\n    (void){el};\n{setup}    {name} = {value};\n  }}\n",
                acc.c_type(),
                elem.c_type()
            ));
            return Ok((name, acc));
        }
        let ExprKind::Lambda { params, body } = &args.first().ok_or(C_LIMIT)?.value.kind else {
            return Err(C_LIMIT);
        };
        if params.len() != 1 {
            return Err(C_LIMIT);
        }
        let i = self.fresh("i");
        let dest = self.fresh("items");
        let saved = self.locals.clone();
        let el = self.alloc(&params[0], elem.clone());
        let start = self.pending.len();
        let (val, vt) = self.expr(body)?;
        let setup = self.pending.split_off(start);
        self.locals = saved;
        let (ret, init, step) = match field {
            "map" | "filter" => {
                let (list, item) = if field == "filter" {
                    (ty, format!("if ({val}) {dest}.data[{dest}.len++] = {el};"))
                } else {
                    let list = CTy::list_of(vt);
                    self.reg.register(&list);
                    (list, format!("{dest}.data[{dest}.len++] = {val};"))
                };
                let init = format!(
                    "{{ae_arena_alloc(__a, {xs}.len * sizeof(*{dest}.data)), 0, {xs}.len}}"
                );
                (list, init, item)
            }
            "any" | "some" => (
                CTy::Bool,
                "false".into(),
                format!("if ({val}) {{ {dest}=true; break; }}"),
            ),
            "all" | "every" => (
                CTy::Bool,
                "true".into(),
                format!("if (!({val})) {{ {dest}=false; break; }}"),
            ),
            "find_index" => (
                CTy::Int,
                "-1".into(),
                format!("if ({val}) {{ {dest}=(int64_t){i}; break; }}"),
            ),
            "find" => {
                let opt = CTy::Option(Box::new(elem.clone()));
                self.reg.register(&opt);
                (
                    opt,
                    "{0}".into(),
                    format!("if ({val}) {{ {dest}.some=true; {dest}.val={el}; break; }}"),
                )
            }
            _ => return Err(C_LIMIT),
        };
        self.pending.push_str(&format!("  {} {dest} = {init};\n  for (size_t {i}=0; {i}<{xs}.len; ++{i}) {{\n    {} {el} = {xs}.data[{i}];\n{setup}    {step}\n  }}\n",ret.c_type(),elem.c_type()));
        Ok((dest, ret))
    }

    fn expr(&mut self, expr: &Expr) -> Result<(String, CTy), &'static str> {
        let result = self.lower_expr(expr);
        UNSUPPORTED.with(|at| match (&result, at.get()) {
            // The innermost expression fails first and is the one worth pointing at.
            (Err(_), None) => at.set(Some(expr.span)),
            // A caller tried one lowering and recovered with another.
            (Ok(_), Some(s)) if s.start >= expr.span.start && s.end <= expr.span.end => {
                at.set(None)
            }
            _ => {}
        });
        result
    }

    fn lower_expr(&mut self, expr: &Expr) -> Result<(String, CTy), &'static str> {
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
            ExprKind::Map(entries) => {
                let val_hint = match &self.expected_ret {
                    Some(CTy::Map(v)) => Some(*v.clone()),
                    _ => None,
                };
                if entries.is_empty() {
                    let vty = val_hint.unwrap_or(CTy::Str);
                    let mty = CTy::Map(Box::new(vty));
                    self.reg.register(&mty);
                    return Ok((format!("(({}){{0}})", mty.c_type()), mty));
                }
                let mut pairs: Vec<(String, String)> = Vec::with_capacity(entries.len());
                let mut inferred_vty: Option<CTy> = val_hint.clone();
                for (k_expr, v_expr) in entries {
                    let (k, _) = self.expr(k_expr)?;
                    let (v, vt) = if let Some(ref vh) = inferred_vty {
                        let prev = self.expected_ret.replace(vh.clone());
                        let res = self.expr(v_expr);
                        self.expected_ret = prev;
                        res?
                    } else {
                        self.expr(v_expr)?
                    };
                    if inferred_vty.is_none() {
                        inferred_vty = Some(vt);
                    }
                    pairs.push((k, v));
                }
                let vty = inferred_vty.unwrap_or(CTy::Str);
                let sfx = vty.tag_suffix()?;
                let mty = CTy::Map(Box::new(vty));
                self.reg.register(&mty);
                let dest = self.fresh("map");
                self.pending
                    .push_str(&format!("  {} {dest} = {{0}};\n", mty.c_type()));
                for (k, v) in pairs {
                    self.pending
                        .push_str(&format!("  ae_map_{sfx}_set(__a, &{dest}, {k}, {v});\n"));
                }
                Ok((dest, mty))
            }
            ExprKind::List(items) => {
                if items.is_empty() {
                    let ty = self
                        .expected_ret
                        .clone()
                        .filter(|t| t.element().is_ok())
                        .unwrap_or(CTy::ListInt);
                    self.reg.register(&ty);
                    return Ok((format!("({}){{0}}", ty.c_type()), ty));
                }
                let elem_hint = self.expected_ret.as_ref().and_then(|t| t.element().ok());
                let mut vals = Vec::with_capacity(items.len());
                let mut first_ty: Option<CTy> = None;
                let mut is_float = false;
                for item in items {
                    let hint = first_ty.as_ref().or(elem_hint.as_ref()).cloned();
                    let (v, t) = if let Some(eh) = hint {
                        let prev = self.expected_ret.replace(eh);
                        let res = self.expr(item);
                        self.expected_ret = prev;
                        res?
                    } else {
                        self.expr(item)?
                    };
                    if t == CTy::Float {
                        is_float = true;
                    }
                    if first_ty.is_none() {
                        first_ty = Some(t);
                    }
                    vals.push(v);
                }
                let elem_ty = if is_float && matches!(first_ty, Some(CTy::Int | CTy::Float)) {
                    CTy::Float
                } else {
                    first_ty.unwrap_or(CTy::Int)
                };
                match elem_ty {
                    CTy::Enum(m) => {
                        let n = vals.len();
                        Ok((format!("((AeListE_{m}){{ae_arena_copy(__a, (E_{m}[]){{{}}}, {n} * sizeof(E_{m})), {n}, {n}}})",vals.join(", ")),CTy::ListEnum(m)))
                    }
                    CTy::Model(m) => {
                        let n = vals.len();
                        Ok((format!("((AeListM_{m}){{ae_arena_copy(__a, (M_{m}[]){{{}}}, {n} * sizeof(M_{m})), {n}, {n}}})",vals.join(", ")),CTy::ListModel(m)))
                    }
                    CTy::Float => Ok((
                        format!(
                            "ae_list_f64_from(__a, (const double[]){{{}}}, {})",
                            vals.join(", "),
                            vals.len()
                        ),
                        CTy::ListFloat,
                    )),
                    CTy::Str => Ok((
                        format!(
                            "ae_list_str_from(__a, (const char*[]){{{}}}, {})",
                            vals.join(", "),
                            vals.len()
                        ),
                        CTy::ListStr,
                    )),
                    CTy::Int => Ok((
                        format!(
                            "ae_list_i64_from(__a, (const int64_t[]){{{}}}, {})",
                            vals.join(", "),
                            vals.len()
                        ),
                        CTy::ListInt,
                    )),
                    other => {
                        let n = vals.len();
                        let ect = other.c_type();
                        let lty = CTy::list_of(other);
                        self.reg.register(&lty);
                        let lct = lty.c_type();
                        Ok((
                            format!(
                                "(({lct}){{ae_arena_copy(__a, ({ect}[]){{{}}}, {n} * sizeof({ect})), {n}, {n}}})",
                                vals.join(", ")
                            ),
                            lty,
                        ))
                    }
                }
            }
            ExprKind::Field { object, field } => {
                if let ExprKind::Ident(root) = &object.kind {
                    if let Some(e) = self.models.enums.get(root.as_str()) {
                        return Ok((enum_unit(e, field), CTy::Enum(root.clone())));
                    }
                    if self.models.gen_enums.contains_key(root.as_str()) {
                        if let Some(CTy::Enum(spec)) = &self.expected_ret {
                            if spec.starts_with(&format!("{root}__G__")) {
                                if let Some(&e) = self.models.enums.get(spec.as_str()) {
                                    return Ok((enum_unit(e, field), CTy::Enum(spec.clone())));
                                }
                            }
                        }
                    }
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
                        let m = self.models.records.get(mname.as_str()).ok_or(C_LIMIT)?;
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
                    CTy::ListEnum(n) => Ok((format!("({obj}).data[{idx}]"), CTy::Enum(n))),
                    CTy::ListModel(m) => Ok((format!("({obj}).data[{idx}]"), CTy::Model(m))),
                    CTy::ListAny(inner) => Ok((format!("({obj}).data[{idx}]"), *inner)),
                    CTy::Map(val) => {
                        let sfx = val.tag_suffix()?;
                        Ok((format!("ae_map_{sfx}_at({obj}, {idx})"), *val))
                    }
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
                let start = self.pending.len();
                let (r, rt) = self.expr(right)?;
                if matches!(op, BinaryOp::And | BinaryOp::Or) && self.pending.len() != start {
                    let rhs = self.pending.split_off(start);
                    let temp = self.materialize(&l, &CTy::Bool);
                    let invert = if *op == BinaryOp::Or { "!" } else { "" };
                    self.pending.push_str(&format!(
                        "  if ({invert}{temp}) {{\n{rhs}  {temp} = {r};\n  }}\n"
                    ));
                    return Ok((temp, CTy::Bool));
                }
                if let CTy::Enum(n) = &lt {
                    if has_payload(self.models.enums[n.as_str()])
                        && matches!(op, BinaryOp::Eq | BinaryOp::Neq)
                    {
                        let cmp = if *op == BinaryOp::Eq { "==" } else { "!=" };
                        return Ok((
                            format!("(strcmp(ae_db_E_{n}(__a,{l}), ae_db_E_{n}(__a,{r})) {cmp} 0)"),
                            CTy::Bool,
                        ));
                    }
                }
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
            ExprKind::Try(e) => {
                let (v, t) = self.expr(e)?;
                let name = self.materialize(&v, &t);
                let ret = self.function_ret.c_type();
                let inner = match (t, &self.function_ret) {
                    (CTy::Result(inner, _), CTy::Result(_, _)) => {
                        let leave = self.leave(&format!("({ret}){{.err={name}.err}}"));
                        self.pending
                            .push_str(&format!("  if (!{name}.ok) {leave}\n"));
                        inner
                    }
                    (CTy::Option(inner), CTy::Option(_)) => {
                        let leave = self.leave(&format!("({ret}){{0}}"));
                        self.pending
                            .push_str(&format!("  if (!{name}.some) {leave}\n"));
                        inner
                    }
                    _ => return Err(C_LIMIT),
                };
                Ok((format!("{name}.val"), *inner))
            }
            ExprKind::Match { subject, arms } => {
                let dest = self.fresh("match");
                let ty = self.emit_match(subject, arms, Some(&dest), false)?;
                Ok((dest, ty))
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let (c, _) = self.expr(cond)?;
                let dest = self.fresh("branch");
                let (tb, t) = self.branch_value(then_block, &dest)?;
                let (eb, e) = self.branch_value(else_block.as_ref().ok_or(C_LIMIT)?, &dest)?;
                let ty = if t == CTy::Void { e } else { t };
                self.pending.push_str(&format!(
                    "  {} {dest};\n  if ((bool)({c})) {{\n{tb}  }} else {{\n{eb}  }}\n",
                    ty.c_type()
                ));
                Ok((dest, ty))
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
                if let Some((mangled, has_self)) = self.impl_calls.get(&callee.span).cloned() {
                    if let Some((cname, ret)) = self.functions.get(&mangled).cloned() {
                        let mut cargs = vec!["__a".to_string()];
                        if has_self {
                            if let ExprKind::Field { object, .. } = &callee.kind {
                                cargs.push(self.expr(object)?.0);
                            }
                        }
                        for a in args {
                            cargs.push(self.expr(&a.value)?.0);
                        }
                        return Ok((format!("{cname}({})", cargs.join(", ")), ret));
                    }
                    return Err(C_LIMIT);
                }
                if let ExprKind::Field { object, field } = &callee.kind {
                    if let ExprKind::Ident(m) = &object.kind {
                        let resolved_enum =
                            self.models.enums.get(m.as_str()).copied().or_else(|| {
                                if !self.models.gen_enums.contains_key(m.as_str()) {
                                    return None;
                                }
                                if let Some(CTy::Enum(spec)) = &self.expected_ret {
                                    if spec.starts_with(&format!("{m}__G__")) {
                                        return self.models.enums.get(spec.as_str()).copied();
                                    }
                                }
                                None
                            });
                        if let Some(e) = resolved_enum {
                            let em = e.name.clone();
                            if field == "parse" && args.len() == 1 {
                                let (v, _) = self.expr(&args[0].value)?;
                                return Ok((
                                    format!("ae_parse_E_{em}(__a, {v})"),
                                    CTy::Option(Box::new(CTy::Enum(em))),
                                ));
                            }
                            if field == "values" && args.is_empty() {
                                let values = e
                                    .variants
                                    .iter()
                                    .filter(|v| v.payload.is_none())
                                    .map(|v| enum_unit(e, &v.name))
                                    .collect::<Vec<_>>();
                                let n = values.len();
                                return Ok((format!("((AeListE_{em}){{ae_arena_copy(__a,(E_{em}[]){{{}}},{n}*sizeof(E_{em})),{n},{n}}})",values.join(", ")),CTy::ListEnum(em)));
                            }
                            let variant = e
                                .variants
                                .iter()
                                .find(|v| v.name == *field)
                                .ok_or(C_LIMIT)?;
                            let payload =
                                map_c_ty(variant.payload.as_ref().ok_or(C_LIMIT)?, self.models)?;
                            let value = self
                                .typed_expr(&args.first().ok_or(C_LIMIT)?.value, payload.clone())?;
                            let tmp = self.materialize(&value, &payload);
                            return Ok((format!("((E_{em}){{E_{em}_{field},ae_arena_copy(__a,&{tmp},sizeof({tmp}))}})"),CTy::Enum(em)));
                        }
                        if m == "db" {
                            if field == "transaction" {
                                return self.transaction(args);
                            }
                            if field == "exec" {
                                let (sql_expr, _) =
                                    self.expr(&args.first().ok_or(C_LIMIT)?.value)?;
                                let (cnt, vals) = match args.get(1) {
                                    Some(p) => self.bind_sql_params(&p.value)?,
                                    None => ("0".to_string(), "NULL".to_string()),
                                };
                                return Ok((
                                    format!("ae_db_exec_raw(__a, {sql_expr}, {cnt}, {vals})"),
                                    CTy::Int,
                                ));
                            }
                            let model_name = match args.first().map(|a| &a.value.kind) {
                                Some(ExprKind::Str(mn) | ExprKind::Ident(mn))
                                    if self.models.records.contains_key(mn.as_str()) =>
                                {
                                    mn.clone()
                                }
                                _ => return Err(C_LIMIT),
                            };
                            if field == "sql" {
                                let (sql_expr, _) =
                                    self.expr(&args.get(1).ok_or(C_LIMIT)?.value)?;
                                let (cnt, vals) = match args.get(2) {
                                    Some(p) => self.bind_sql_params(&p.value)?,
                                    None => ("0".to_string(), "NULL".to_string()),
                                };
                                let q = self.fresh("rawq");
                                let dest = self.fresh("rows");
                                let ret = CTy::ListModel(model_name.clone());
                                self.pending.push_str(&format!(
                                    "  AeQuery {q} = ae_db_query_raw(__a, {sql_expr}, false, {cnt}, {vals});\n  {} {dest} = {{0}};\n  while (ae_db_next(&{q})) {{ AE_PUSH(__a, {dest}, ae_db_read_M_{model_name}_by_name(__a, &{q})); }}\n  ae_db_finish_raw(&{q});\n",
                                    ret.c_type()
                                ));
                                return Ok((dest, ret));
                            }
                            return self.db_call(&model_name, field, &args[1..]);
                        }
                        if m == "queue" {
                            let opt_topic = if let Some(a0) = args.first() {
                                self.expr(&a0.value)?.0
                            } else {
                                "NULL".to_string()
                            };
                            return match field.as_str() {
                                "enqueue" if args.len() == 2 => {
                                    let (topic, _) = self.expr(&args[0].value)?;
                                    let (payload, _) = self.expr(&args[1].value)?;
                                    Ok((
                                        format!("ae_queue_enqueue(__a, {topic}, {payload})"),
                                        CTy::Str,
                                    ))
                                }
                                "pending" => {
                                    Ok((format!("ae_queue_pending(__a, {opt_topic})"), CTy::Int))
                                }
                                "dead_letters" => Ok((
                                    format!("ae_queue_dead_letters(__a, {opt_topic})"),
                                    CTy::Int,
                                )),
                                "retry" => {
                                    Ok((format!("ae_queue_retry(__a, {opt_topic})"), CTy::Bool))
                                }
                                "drain" => {
                                    Ok((format!("ae_queue_drain(__a, {opt_topic})"), CTy::Int))
                                }
                                _ => Err(C_LIMIT),
                            };
                        }
                        if m == "time" {
                            return match field.as_str() {
                                "now" if args.is_empty() => Ok(("ae_now_ms()".into(), CTy::Int)),
                                "iso" if args.is_empty() => {
                                    Ok(("ae_time_iso(__a)".into(), CTy::Str))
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
                        if m == "auth" {
                            let (helper, arity, ty) = match field.as_str() {
                                "hash_password" => ("ae_auth_hash_password(__a, ", 1, CTy::Str),
                                "verify_password" => ("ae_auth_verify_password(", 2, CTy::Bool),
                                "hmac_sha256" => ("ae_auth_hmac_sha256(__a, ", 2, CTy::Str),
                                "timing_safe_eq" => ("ae_auth_timing_safe_eq(", 2, CTy::Bool),
                                _ => return Err(C_LIMIT),
                            };
                            if args.len() != arity {
                                return Err(C_LIMIT);
                            }
                            let mut vals = Vec::with_capacity(arity);
                            for a in args {
                                vals.push(self.expr(&a.value)?.0);
                            }
                            return Ok((format!("{helper}{})", vals.join(", ")), ty));
                        }
                        if m == "net" && field == "dns" && args.len() == 1 {
                            let (host, _) = self.expr(&args[0].value)?;
                            return Ok((
                                format!("ae_net_dns(__a, {host})"),
                                CTy::result_str(CTy::ListStr),
                            ));
                        }
                        if m == "net" && (field == "get" || field == "post") {
                            let mut pos_vals: Vec<String> = Vec::new();
                            let mut timeout_ms = "15000LL".to_string();
                            let mut auth_hdr = "NULL".to_string();
                            let mut content_type = "NULL".to_string();
                            for a in args {
                                match a.name.as_deref() {
                                    Some("timeout_ms") => {
                                        timeout_ms = self.expr(&a.value)?.0;
                                    }
                                    Some("auth") => {
                                        auth_hdr = self.expr(&a.value)?.0;
                                    }
                                    Some("content_type") => {
                                        content_type = self.expr(&a.value)?.0;
                                    }
                                    Some(_) => return Err(C_LIMIT),
                                    None => {
                                        let (v, ty) = self.expr(&a.value)?;
                                        pos_vals.push(c_to_str(&v, &ty));
                                    }
                                }
                            }
                            let url = pos_vals.first().ok_or(C_LIMIT)?.clone();
                            let (http_method, body_expr) = if field == "get" {
                                ("\"GET\"", "NULL".to_string())
                            } else {
                                ("\"POST\"", pos_vals.get(1).ok_or(C_LIMIT)?.clone())
                            };
                            return Ok((
                                format!(
                                    "ae_net_http(__a, {http_method}, {url}, {body_expr}, {timeout_ms}, {auth_hdr}, {content_type})"
                                ),
                                CTy::result_str(CTy::Str),
                            ));
                        }
                        if m == "realtime" {
                            let mut vals = Vec::new();
                            for a in args {
                                vals.push(self.expr(&a.value)?);
                            }
                            return match field.as_str() {
                                "publish" if vals.len() == 2 => Ok((
                                    format!(
                                        "(ae_ws_broadcast({}, {}) >= 0)",
                                        c_to_str(&vals[0].0, &vals[0].1),
                                        c_to_str(&vals[1].0, &vals[1].1)
                                    ),
                                    CTy::Bool,
                                )),
                                "presence" if vals.len() == 1 => Ok((
                                    format!("ae_ws_presence({})", c_to_str(&vals[0].0, &vals[0].1)),
                                    CTy::Int,
                                )),
                                _ => Err(C_LIMIT),
                            };
                        }
                        if m == "ai" {
                            return match field.as_str() {
                                "complete" => {
                                    let mut prompt = None;
                                    let mut sys_opt = "NULL".to_string();
                                    let mut model_opt = "NULL".to_string();
                                    let mut temp = "-1.0".to_string();
                                    let mut max_toks = "0LL".to_string();
                                    for a in args {
                                        match a.name.as_deref() {
                                            Some("system") => sys_opt = self.expr(&a.value)?.0,
                                            Some("model") => model_opt = self.expr(&a.value)?.0,
                                            Some("temperature") => temp = self.expr(&a.value)?.0,
                                            Some("max_tokens") => max_toks = self.expr(&a.value)?.0,
                                            Some(_) => return Err(C_LIMIT),
                                            None => {
                                                let (v, ty) = self.expr(&a.value)?;
                                                if prompt.is_none() {
                                                    prompt = Some(c_to_str(&v, &ty));
                                                }
                                            }
                                        }
                                    }
                                    let p = prompt.ok_or(C_LIMIT)?;
                                    Ok((
                                        format!("ae_ai_complete(__a, {p}, {sys_opt}, {model_opt}, (double)({temp}), (int64_t)({max_toks}))"),
                                        CTy::result_str(CTy::Str),
                                    ))
                                }
                                "stream" => {
                                    let mut prompt = None;
                                    let mut ch_opt = "NULL".to_string();
                                    let mut sys_opt = "NULL".to_string();
                                    let mut model_opt = "NULL".to_string();
                                    for a in args {
                                        match a.name.as_deref() {
                                            Some("channel") => ch_opt = self.expr(&a.value)?.0,
                                            Some("system") => sys_opt = self.expr(&a.value)?.0,
                                            Some("model") => model_opt = self.expr(&a.value)?.0,
                                            Some(_) => return Err(C_LIMIT),
                                            None => {
                                                let (v, ty) = self.expr(&a.value)?;
                                                if prompt.is_none() {
                                                    prompt = Some(c_to_str(&v, &ty));
                                                }
                                            }
                                        }
                                    }
                                    let p = prompt.ok_or(C_LIMIT)?;
                                    Ok((
                                        format!("ae_ai_stream(__a, {p}, {ch_opt}, {sys_opt}, {model_opt})"),
                                        CTy::result_str(CTy::Str),
                                    ))
                                }
                                "extract" => {
                                    let mut model_name = None;
                                    let mut prompt = None;
                                    let mut sys_opt = "NULL".to_string();
                                    let mut llm_opt = "NULL".to_string();
                                    let mut temp = "-1.0".to_string();
                                    let mut pos_idx = 0usize;
                                    for a in args {
                                        match a.name.as_deref() {
                                            Some("system") => sys_opt = self.expr(&a.value)?.0,
                                            Some("model") => llm_opt = self.expr(&a.value)?.0,
                                            Some("temperature") => temp = self.expr(&a.value)?.0,
                                            Some(_) => return Err(C_LIMIT),
                                            None => {
                                                if pos_idx == 0 {
                                                    if let ExprKind::Str(mn) = &a.value.kind {
                                                        model_name = Some(mn.clone());
                                                    } else {
                                                        return Err(C_LIMIT);
                                                    }
                                                } else if pos_idx == 1 {
                                                    let (v, ty) = self.expr(&a.value)?;
                                                    prompt = Some(c_to_str(&v, &ty));
                                                }
                                                pos_idx += 1;
                                            }
                                        }
                                    }
                                    let mn = model_name.ok_or(C_LIMIT)?;
                                    if !self.models.records.contains_key(mn.as_str()) {
                                        return Err(C_LIMIT);
                                    }
                                    let p = prompt.ok_or(C_LIMIT)?;
                                    Ok((
                                        format!("ae_ai_extract_M_{mn}(__a, {p}, {sys_opt}, {llm_opt}, (double)({temp}))"),
                                        CTy::result_str(CTy::Model(mn)),
                                    ))
                                }
                                "cosine" if args.len() == 2 => {
                                    let (a, _) = self.expr(&args[0].value)?;
                                    let (b, _) = self.expr(&args[1].value)?;
                                    Ok((format!("ae_ai_cosine({a}, {b})"), CTy::Float))
                                }
                                _ => Err(C_LIMIT),
                            };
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
                                "floor" if vals.len() == 1 => Ok((
                                    format!("((int64_t)floor((double)({})))", vals[0].0),
                                    CTy::Int,
                                )),
                                "ceil" if vals.len() == 1 => Ok((
                                    format!("((int64_t)ceil((double)({})))", vals[0].0),
                                    CTy::Int,
                                )),
                                "round" if vals.len() == 1 => Ok((
                                    format!("((int64_t)llround((double)({})))", vals[0].0),
                                    CTy::Int,
                                )),
                                _ => Err(C_LIMIT),
                            };
                        }
                        let svc_key = format!("{m}.{field}");
                        if let Some((cname, ret)) = self.functions.get(&svc_key).cloned() {
                            let param_tys = self.fn_params.get(&svc_key);
                            let mut cargs = vec!["__a".to_string()];
                            for (idx, a) in args.iter().enumerate() {
                                if let Some(pt) = param_tys.and_then(|v| v.get(idx)) {
                                    cargs.push(self.typed_expr(&a.value, pt.clone())?);
                                } else {
                                    cargs.push(self.expr(&a.value)?.0);
                                }
                            }
                            return Ok((format!("{cname}({})", cargs.join(", ")), ret));
                        }
                    }
                    let (obj, ty) = self.expr(object)?;
                    if field == "to_string" && args.is_empty() {
                        return Ok((c_to_str(&obj, &ty), CTy::Str));
                    }
                    if let CTy::Model(m) = &ty {
                        if field == "with" {
                            let copy = self.materialize(&obj, &ty);
                            for arg in args {
                                let key = arg.name.as_deref().ok_or(C_LIMIT)?;
                                let f = self.models.records[m.as_str()]
                                    .fields
                                    .iter()
                                    .find(|f| f.name == key)
                                    .ok_or(C_LIMIT)?;
                                let value =
                                    self.typed_expr(&arg.value, map_c_ty(&f.ty, self.models)?)?;
                                self.pending
                                    .push_str(&format!("  {copy}.f_{key} = {value};\n"));
                            }
                            self.check_record(m, &copy);
                            return Ok((copy, ty));
                        }
                    }
                    if ty.element().is_ok()
                        && matches!(
                            field.as_str(),
                            "first"
                                | "last"
                                | "push"
                                | "take"
                                | "skip"
                                | "concat"
                                | "reverse"
                                | "sorted"
                                | "map"
                                | "filter"
                                | "any"
                                | "all"
                                | "every"
                                | "some"
                                | "find"
                                | "find_index"
                                | "index_of"
                                | "contains"
                                | "unique"
                                | "join"
                                | "reduce"
                        )
                    {
                        return self.list_method(&obj, ty, field, args);
                    }
                    if let CTy::Map(val) = &ty {
                        let sfx = val.tag_suffix()?;
                        self.reg.register(&ty);
                        return match field.as_str() {
                            "len" if args.is_empty() => {
                                Ok((format!("((int64_t)({obj}).len)"), CTy::Int))
                            }
                            "is_empty" if args.is_empty() => {
                                Ok((format!("(({obj}).len == 0)"), CTy::Bool))
                            }
                            "get" if args.len() == 1 => {
                                let (k, _) = self.expr(&args[0].value)?;
                                let ot = CTy::Option(val.clone());
                                self.reg.register(&ot);
                                Ok((format!("ae_map_{sfx}_get({obj}, {k})"), ot))
                            }
                            "has" if args.len() == 1 => {
                                let (k, _) = self.expr(&args[0].value)?;
                                Ok((format!("ae_map_{sfx}_has({obj}, {k})"), CTy::Bool))
                            }
                            "set" if args.len() == 2 => {
                                let (k, _) = self.expr(&args[0].value)?;
                                let v = self.typed_expr(&args[1].value, *val.clone())?;
                                self.pending.push_str(&format!(
                                    "  ae_map_{sfx}_set(__a, &({obj}), {k}, {v});\n"
                                ));
                                Ok(("0".into(), CTy::Void))
                            }
                            "remove" if args.len() == 1 => {
                                let (k, _) = self.expr(&args[0].value)?;
                                Ok((format!("ae_map_{sfx}_remove(&({obj}), {k})"), CTy::Bool))
                            }
                            "keys" if args.is_empty() => {
                                Ok((format!("ae_map_{sfx}_keys(__a, {obj})"), CTy::ListStr))
                            }
                            "values" if args.is_empty() => {
                                let lt = CTy::list_of(*val.clone());
                                self.reg.register(&lt);
                                Ok((format!("ae_map_{sfx}_values(__a, {obj})"), lt))
                            }
                            _ => Err(C_LIMIT),
                        };
                    }
                    return match (ty, field.as_str()) {
                        (
                            CTy::ListInt
                            | CTy::ListFloat
                            | CTy::ListStr
                            | CTy::ListEnum(_)
                            | CTy::ListModel(_)
                            | CTy::ListAny(_),
                            "len",
                        ) if args.is_empty() => Ok((format!("((int64_t)({obj}).len)"), CTy::Int)),
                        (
                            CTy::ListInt
                            | CTy::ListFloat
                            | CTy::ListStr
                            | CTy::ListEnum(_)
                            | CTy::ListModel(_)
                            | CTy::ListAny(_),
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
                        (CTy::Str, "replace" | "replace_all" | "replaceAll") if args.len() == 2 => {
                            let (from, _) = self.expr(&args[0].value)?;
                            let (to, _) = self.expr(&args[1].value)?;
                            Ok((
                                format!("ae_str_replace(__a, {obj}, {from}, {to})"),
                                CTy::Str,
                            ))
                        }
                        (CTy::Str, "to_upper" | "toUpperCase") if args.is_empty() => {
                            Ok((format!("ae_str_upper(__a, {obj})"), CTy::Str))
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
                        (CTy::Str, "starts_with" | "startsWith") if args.len() == 1 => {
                            let (pfx, _) = self.expr(&args[0].value)?;
                            Ok((format!("ae_str_starts_with({obj}, {pfx})"), CTy::Bool))
                        }
                        (CTy::Str, "ends_with" | "endsWith") if args.len() == 1 => {
                            let (sfx, _) = self.expr(&args[0].value)?;
                            Ok((format!("ae_str_ends_with({obj}, {sfx})"), CTy::Bool))
                        }
                        (CTy::Str, "index_of" | "indexOf") if args.len() == 1 => {
                            let (needle, _) = self.expr(&args[0].value)?;
                            Ok((format!("ae_str_index_of({obj}, {needle})"), CTy::Int))
                        }
                        (CTy::Str, "char_at" | "charAt") if args.len() == 1 => {
                            let (idx, _) = self.expr(&args[0].value)?;
                            Ok((format!("ae_str_char_at(__a, {obj}, {idx})"), CTy::Str))
                        }
                        (CTy::Str, "pad_start" | "padStart")
                            if args.len() == 1 || args.len() == 2 =>
                        {
                            let (w, _) = self.expr(&args[0].value)?;
                            let fill = if let Some(a) = args.get(1) {
                                self.expr(&a.value)?.0
                            } else {
                                "\" \"".to_string()
                            };
                            Ok((
                                format!("ae_str_pad(__a, {obj}, {w}, {fill}, true)"),
                                CTy::Str,
                            ))
                        }
                        (CTy::Str, "pad_end" | "padEnd") if args.len() == 1 || args.len() == 2 => {
                            let (w, _) = self.expr(&args[0].value)?;
                            let fill = if let Some(a) = args.get(1) {
                                self.expr(&a.value)?.0
                            } else {
                                "\" \"".to_string()
                            };
                            Ok((
                                format!("ae_str_pad(__a, {obj}, {w}, {fill}, false)"),
                                CTy::Str,
                            ))
                        }
                        (CTy::Int | CTy::Float, "to_fixed" | "toFixed") if args.len() <= 1 => {
                            let digits = if let Some(a) = args.first() {
                                self.expr(&a.value)?.0
                            } else {
                                "0LL".to_string()
                            };
                            Ok((
                                format!("ae_num_to_fixed(__a, (double)({obj}), {digits})"),
                                CTy::Str,
                            ))
                        }
                        (
                            t @ (CTy::ListInt
                            | CTy::ListFloat
                            | CTy::ListStr
                            | CTy::ListEnum(_)
                            | CTy::ListModel(_)
                            | CTy::ListAny(_)),
                            "appended",
                        ) if args.len() == 1 => {
                            let elem_ty = t.element()?;
                            let val = self.typed_expr(&args[0].value, elem_ty)?;
                            let src = self.materialize(&obj, &t);
                            let dst = self.fresh("app");
                            self.pending.push_str(&format!(
                                "  {} {dst} = {{0}};\n  if ({src}.len > 0) {{ {dst}.data = ae_arena_alloc(__a, ({src}.len + 1) * sizeof(*{src}.data)); memcpy({dst}.data, {src}.data, {src}.len * sizeof(*{src}.data)); {dst}.len = {src}.len; {dst}.cap = {src}.len + 1; }}\n  AE_PUSH(__a, {dst}, {val});\n",
                                t.c_type()
                            ));
                            Ok((dst, t))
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
                        (CTy::Result(_, _), "is_ok") if args.is_empty() => {
                            Ok((format!("({obj}).ok"), CTy::Bool))
                        }
                        (CTy::Result(_, _), "is_err") if args.is_empty() => {
                            Ok((format!("!({obj}).ok"), CTy::Bool))
                        }
                        (CTy::Option(inner), "ok_or") if args.len() == 1 => {
                            let opt = self.materialize(&obj, &CTy::Option(inner.clone()));
                            let (msg, err_ty) = self.expr(&args[0].value)?;
                            let ret = CTy::Result(inner, Box::new(err_ty));
                            self.reg.register(&ret);
                            Ok((
                                format!(
                                    "(({}){{.ok={opt}.some, .val={opt}.val, .err=({msg})}})",
                                    ret.c_type()
                                ),
                                ret,
                            ))
                        }
                        (t @ (CTy::Option(_) | CTy::Result(_, _)), "unwrap_or" | "unwrap") => {
                            let tmp = self.materialize(&obj, &t);
                            let (flag, inner) = match t {
                                CTy::Option(inner) => ("some", inner),
                                CTy::Result(inner, _) => ("ok", inner),
                                _ => unreachable!(),
                            };
                            if let Some(arg) = args.first() {
                                let def = self.typed_expr(&arg.value, *inner.clone())?;
                                Ok((format!("({tmp}.{flag} ? {tmp}.val : ({def}))"), *inner))
                            } else {
                                self.pending
                                    .push_str(&format!("  if (!{tmp}.{flag}) ae_fail(500);\n"));
                                Ok((format!("{tmp}.val"), *inner))
                            }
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
                if matches!(n.as_str(), "floor" | "ceil" | "round" | "abs") && args.len() == 1 {
                    let (v, ty) = self.expr(&args[0].value)?;
                    return match n.as_str() {
                        "floor" => Ok((format!("((int64_t)floor((double)({v})))"), CTy::Int)),
                        "ceil" => Ok((format!("((int64_t)ceil((double)({v})))"), CTy::Int)),
                        "round" => Ok((format!("((int64_t)floor((double)({v}) + 0.5))"), CTy::Int)),
                        "abs" if ty == CTy::Float => Ok((format!("fabs({v})"), CTy::Float)),
                        _ => Ok((format!("llabs((long long)({v}))"), CTy::Int)),
                    };
                }
                if n == "now" && args.is_empty() {
                    return Ok(("ae_now_ms()".into(), CTy::Int));
                }
                if matches!(n.as_str(), "min" | "max") && !args.is_empty() {
                    let mut vals = Vec::with_capacity(args.len());
                    for a in args {
                        let (v, ty) = self.expr(&a.value)?;
                        if !matches!(ty, CTy::Int | CTy::Float) {
                            return Err(C_LIMIT);
                        }
                        vals.push((self.materialize(&v, &ty), ty));
                    }
                    let ty = if vals.iter().any(|(_, t)| *t == CTy::Float) {
                        CTy::Float
                    } else {
                        CTy::Int
                    };
                    let best = self.materialize(&vals[0].0, &ty);
                    let cmp = if n == "min" { "<" } else { ">" };
                    for (v, _) in &vals[1..] {
                        self.pending
                            .push_str(&format!("  if ({v} {cmp} {best}) {best} = {v};\n"));
                    }
                    return Ok((best, ty));
                }

                let resolved_model = self.models.records.get(n.as_str()).copied().or_else(|| {
                    if !self.models.gen_models.contains_key(n.as_str()) {
                        return None;
                    }
                    if let Some(CTy::Model(spec)) = &self.expected_ret {
                        if spec.starts_with(&format!("{n}__G__")) {
                            return self.models.records.get(spec.as_str()).copied();
                        }
                    }
                    None
                });
                if let Some(m) = resolved_model {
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
                    let ty = CTy::Model(m.name.clone());
                    let mut record = format!("((M_{}){{ {} }})", m.name, inits.join(", "));
                    if has_rules(m) {
                        record = self.materialize(&record, &ty);
                        self.check_record(&m.name, &record);
                    }
                    return Ok((record, ty));
                }

                if (n == "ok" || n == "Ok") && args.len() == 1 {
                    let (ok_hint, err_ty) = match &self.expected_ret {
                        Some(CTy::Result(ok_t, err_t)) => (Some(*ok_t.clone()), *err_t.clone()),
                        _ => (None, CTy::Str),
                    };
                    let (v, ty) = if let Some(oh) = ok_hint {
                        let prev = self.expected_ret.replace(oh.clone());
                        let res = self.expr(&args[0].value);
                        self.expected_ret = prev;
                        let (val, _) = res?;
                        (val, oh)
                    } else {
                        self.expr(&args[0].value)?
                    };
                    let rt = CTy::Result(Box::new(ty), Box::new(err_ty));
                    self.reg.register(&rt);
                    return Ok((
                        format!("(({}){{ .ok = true, .val = ({v}) }})", rt.c_type()),
                        rt,
                    ));
                }
                if (n == "err" || n == "Err") && args.len() == 1 {
                    if let Some(rt) = self.expected_ret.clone() {
                        if let CTy::Result(_, err_t) = &rt {
                            let msg = self.typed_expr(&args[0].value, (**err_t).clone())?;
                            self.reg.register(&rt);
                            return Ok((
                                format!("(({}){{ .ok = false, .err = ({msg}) }})", rt.c_type()),
                                rt,
                            ));
                        }
                    }
                    return Err(C_LIMIT);
                }
                if (n == "some" || n == "Some") && args.len() == 1 {
                    let inner_hint = match &self.expected_ret {
                        Some(CTy::Option(inner)) => Some(*inner.clone()),
                        _ => None,
                    };
                    let (v, ty) = if let Some(ih) = inner_hint {
                        let prev = self.expected_ret.replace(ih.clone());
                        let res = self.expr(&args[0].value);
                        self.expected_ret = prev;
                        let (val, _) = res?;
                        (val, ih)
                    } else {
                        self.expr(&args[0].value)?
                    };
                    let ot = CTy::Option(Box::new(ty));
                    self.reg.register(&ot);
                    return Ok((
                        format!("(({}){{ .some = true, .val = ({v}) }})", ot.c_type()),
                        ot,
                    ));
                }

                if let Some((cname, ret)) = self.functions.get(n.as_str()).cloned() {
                    let param_tys = self.fn_params.get(n.as_str());
                    let mut cargs = vec!["__a".to_string()];
                    for (idx, a) in args.iter().enumerate() {
                        if let Some(pt) = param_tys.and_then(|v| v.get(idx)) {
                            cargs.push(self.typed_expr(&a.value, pt.clone())?);
                        } else {
                            cargs.push(self.expr(&a.value)?.0);
                        }
                    }
                    return Ok((format!("{cname}({})", cargs.join(", ")), ret));
                }

                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.expr(&a.value)?);
                }

                if n == "print" && vals.len() == 1 {
                    let (v, ty) = &vals[0];
                    return match ty {
                        CTy::Int => {
                            Ok((format!("printf(\"%lld\\n\", (long long)({v}))"), CTy::Void))
                        }
                        CTy::Float => Ok((format!("ae_print_f64({v})"), CTy::Void)),
                        CTy::Bool => Ok((format!("puts(({v}) ? \"true\" : \"false\")"), CTy::Void)),
                        CTy::Enum(n) => Ok((format!("puts(ae_str_E_{n}({v}))"), CTy::Void)),
                        CTy::Str => Ok((format!("puts({v})"), CTy::Void)),
                        _ => Err(C_LIMIT),
                    };
                }
                if n == "len" && vals.len() == 1 {
                    return match vals[0].1 {
                        CTy::Str => Ok((format!("((int64_t)strlen({}))", vals[0].0), CTy::Int)),
                        CTy::ListInt
                        | CTy::ListFloat
                        | CTy::ListStr
                        | CTy::ListEnum(_)
                        | CTy::ListModel(_)
                        | CTy::ListAny(_)
                        | CTy::Map(_) => Ok((format!("((int64_t)({}).len)", vals[0].0), CTy::Int)),
                        _ => Err(C_LIMIT),
                    };
                }

                Err(C_LIMIT)
            }
            _ => Err(C_LIMIT),
        }
    }
}

/// `a == b` in C for the values a list can be searched for.
fn same_value(a: &str, b: &str, ty: &CTy) -> Result<String, &'static str> {
    match ty {
        CTy::Int | CTy::Float | CTy::Bool => Ok(format!("{a} == {b}")),
        CTy::Str => Ok(format!("strcmp({a}, {b}) == 0")),
        _ => Err(C_LIMIT),
    }
}

fn c_to_str(val: &str, ty: &CTy) -> String {
    match ty {
        CTy::Enum(n) => format!("ae_str_E_{n}({val})"),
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

const C_PRELUDE: &str = r#"/* Generated by Onza C11 + LLVM Full-Stack Native Backend */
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
#include <setjmp.h>
#include <string.h>
#include <ctype.h>
#include <math.h>
#include <time.h>
#include <netdb.h>
#include <arpa/inet.h>
#ifndef _WIN32
#include <dlfcn.h>
#include <pthread.h>
#include <sys/stat.h>
#endif

/* Failures from operations without a Result return type unwind only after
   releasing driver resources. Console and startup errors terminate normally. */
static _Thread_local jmp_buf ae_request_exit;
static _Thread_local int ae_failure;
static _Thread_local bool ae_in_request;
/* A 409 with another message. Never sent as a status. */
#define AE_FAIL_LINK 4091
static _Thread_local const char *ae_failure_text;
static _Noreturn void ae_fail(int status) {
  if (!ae_in_request) { fprintf(stderr, "Onza runtime error (%d)\n", status); exit(1); }
  ae_failure = status;
  longjmp(ae_request_exit, 1);
}
/* A value that breaks a model's `where` rule. The text comes from the compiler. */
static inline void ae_require(const char *broken) {
  if (!broken) return;
  if (!ae_in_request) { fprintf(stderr, "%s\n", broken); exit(1); }
  ae_failure_text = broken;
  ae_fail(400);
}

static uint64_t ae_db_write_gen = 0;
static uint64_t ae_uid_seq = 0;
static uint64_t ae_stat_requests = 0;
static uint64_t ae_stat_errors = 0;
static uint64_t ae_stat_cache_hits = 0;
static uint64_t ae_stat_cache_misses = 0;
static uint64_t ae_stat_rate_limited = 0;
static uint64_t ae_stat_db_writes = 0;
static uint64_t ae_stat_idle_closed = 0;
static uint64_t ae_stat_jobs_completed = 0;
static uint64_t ae_stat_jobs_dead = 0;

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

static inline bool ae_random_bytes(uint8_t *out, size_t len) {
  FILE *f = fopen("/dev/urandom", "rb");
  if (!f) return false;
  bool ok = fread(out, 1, len, f) == len;
  fclose(f);
  return ok;
}

static void ae_auth_init(void) {
  if (ae_auth_secret_len > 0) return;
  const char *s = getenv("ONZA_AUTH_SECRET");
  if (!s || !*s) s = getenv("ORKALIO_AUTH_SECRET");
  if (!s || !*s) s = getenv("AETHER_AUTH_SECRET");
  if (s && *s) {
    size_t n = strlen(s);
    if (n > sizeof(ae_auth_secret)) n = sizeof(ae_auth_secret);
    memcpy(ae_auth_secret, s, n);
    ae_auth_secret_len = n;
    return;
  }
  /* A known fallback would let anyone sign tokens. */
  if (!ae_random_bytes(ae_auth_secret, 32)) {
    fprintf(stderr, "Set ONZA_AUTH_SECRET: no system randomness is available to sign tokens\n");
    exit(1);
  }
  ae_auth_secret_len = 32;
}

static inline bool ae_ct_eq(const char *a, const char *b, size_t n) {
  unsigned char diff = 0;
  for (size_t i = 0; i < n; ++i) diff |= (unsigned char)(a[i] ^ b[i]);
  return diff == 0;
}

/* Never move an earlier allocation. Spill blocks belong to this request. */
typedef struct AeSpill {
  struct AeSpill *next;
  size_t left;
  unsigned char data[];
} AeSpill;

typedef struct {
  uint8_t *buf;
  size_t cap;
  size_t off;
  AeSpill *spill;
} AeArena;

static inline void ae_arena_init(AeArena *a, size_t cap) {
  a->buf = (uint8_t*)malloc(cap);
  a->cap = a->buf ? cap : 0;
  a->off = 0;
  a->spill = NULL;
}
static inline void ae_arena_reset(AeArena *a) {
  while (a->spill) {
    AeSpill *block = a->spill;
    a->spill = block->next;
    free(block);
  }
  a->off = 0;
}
static inline void ae_arena_free(AeArena *a) { ae_arena_reset(a); free(a->buf); }
static inline void *ae_arena_alloc(AeArena *a, size_t n) {
  if (n > SIZE_MAX - 7 - sizeof(AeSpill)) abort();
  size_t aligned = (n + 7) & ~(size_t)7;
  if (aligned <= a->cap - a->off && a->buf) {
    void *p = a->buf + a->off;
    a->off += aligned;
    return p;
  }
  if (!a->spill || aligned > a->spill->left) {
    size_t size = aligned < 16384 ? 16384 : aligned;
    AeSpill *block = malloc(sizeof(*block) + size);
    if (!block) abort();
    block->next = a->spill;
    block->left = size;
    a->spill = block;
  }
  a->spill->left -= aligned;
  return a->spill->data + a->spill->left;
}
static inline void *ae_arena_copy(AeArena *a, const void *src, size_t n) {
  void *dst = ae_arena_alloc(a, n);
  if (n) memcpy(dst, src, n);
  return dst;
}
static inline void *ae_grow(AeArena *a, const void *src, size_t *cap, size_t width) {
  if (*cap > SIZE_MAX / 2 / width) abort();
  size_t next = *cap ? *cap * 2 : 4;
  void *dst = ae_arena_alloc(a, next * width);
  if (*cap) memcpy(dst, src, *cap * width);
  *cap = next;
  return dst;
}
#define AE_PUSH(a, xs, item) do { \
  if ((xs).len == (xs).cap) (xs).data = ae_grow(a, (xs).data, &(xs).cap, sizeof(*(xs).data)); \
  (xs).data[(xs).len++] = (item); \
} while (0)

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

typedef struct { bool some; AeListI64 val; } AeOpt_ListI64;
typedef struct { bool some; AeListF64 val; } AeOpt_ListF64;
typedef struct { bool some; AeListStr val; } AeOpt_ListStr;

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
  AeKv *ctx;
  size_t ctx_len, ctx_cap;
  bool private_response;
  AeKv *res_hdrs;
  size_t res_hdrs_len, res_hdrs_cap;
  const char **cookies;
  size_t cookies_len, cookies_cap;
} AeHttpCtx;
static _Thread_local AeHttpCtx ae_tls_http;

static inline AeOpt_Str ae_http_header(AeArena *a, const char *name) {
  ae_tls_http.private_response = true;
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
  ae_tls_http.private_response = true;
  if (!key) return (AeOpt_Str){ false, "" };
  for (size_t i = 0; i < ae_tls_http.ctx_len; ++i) {
    if (strcmp(ae_tls_http.ctx[i].k, key) == 0) {
      return (AeOpt_Str){ true, ae_tls_http.ctx[i].v };
    }
  }
  return (AeOpt_Str){ false, "" };
}

static inline void ae_http_set_ctx(AeArena *a, const char *key, const char *val) {
  if (!key) return;
  const char *dv = ae_arena_strdup(a, val ? val : "");
  for (size_t i = 0; i < ae_tls_http.ctx_len; ++i) {
    if (strcmp(ae_tls_http.ctx[i].k, key) == 0) {
      ae_tls_http.ctx[i].v = dv;
      return;
    }
  }
  if (ae_tls_http.ctx_len == ae_tls_http.ctx_cap)
    ae_tls_http.ctx = ae_grow(a, ae_tls_http.ctx, &ae_tls_http.ctx_cap, sizeof(*ae_tls_http.ctx));
  ae_tls_http.ctx[ae_tls_http.ctx_len++] = (AeKv){ ae_arena_strdup(a, key), dv };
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
  ae_tls_http.private_response = true;
  if (!name || !*name) return;
  const char *ck = ae_http_clean_hdr(a, name);
  const char *cv = ae_http_clean_hdr(a, val ? val : "");
  size_t klen = strlen(ck);
  for (size_t i = 0; i < ae_tls_http.res_hdrs_len; ++i) {
    if (strlen(ae_tls_http.res_hdrs[i].k) == klen && ae_strncaseeq(ae_tls_http.res_hdrs[i].k, ck, klen)) {
      ae_tls_http.res_hdrs[i].v = cv;
      return;
    }
  }
  if (ae_tls_http.res_hdrs_len == ae_tls_http.res_hdrs_cap)
    ae_tls_http.res_hdrs = ae_grow(a, ae_tls_http.res_hdrs, &ae_tls_http.res_hdrs_cap, sizeof(*ae_tls_http.res_hdrs));
  ae_tls_http.res_hdrs[ae_tls_http.res_hdrs_len++] = (AeKv){ ck, cv };
}

static inline void ae_http_set_cookie(AeArena *a, const char *name, const char *val, const char *opts) {
  ae_tls_http.private_response = true;
  if (!name || !*name) return;
  if (ae_tls_http.cookies_len == ae_tls_http.cookies_cap)
    ae_tls_http.cookies = ae_grow(a, ae_tls_http.cookies, &ae_tls_http.cookies_cap, sizeof(*ae_tls_http.cookies));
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
  ae_tls_http.private_response = true;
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

static inline const char *ae_str_upper(AeArena *a, const char *s) {
  char *out = ae_arena_copy(a, s, strlen(s) + 1);
  for (char *p = out; *p; ++p) *p = (char)toupper((unsigned char)*p);
  return out;
}
static inline const char *ae_str_replace(AeArena *a, const char *s, const char *from, const char *to) {
  size_t n = strlen(s), x = strlen(from), y = strlen(to), count = 0;
  if (!x) return s;
  const char *p = s;
  while ((p = strstr(p, from))) { ++count; p += x; }
  if (!count) return s;
  if (y > x && count > (SIZE_MAX - n - 1) / (y - x)) abort();
  char *out = ae_arena_alloc(a, n - count*x + count*y + 1), *dst = out;
  while ((p = strstr(s, from))) {
    memcpy(dst, s, (size_t)(p-s)); dst += p-s;
    memcpy(dst, to, y); dst += y; s = p+x;
  }
  strcpy(dst, s);
  return out;
}
static inline const char *ae_str_join(AeArena *a, const char **parts, size_t n, const char *by) {
  size_t gap = strlen(by), size = 1;
  for (size_t i = 0; i < n; ++i) size += strlen(parts[i]) + (i ? gap : 0);
  char *out = ae_arena_alloc(a, size), *dst = out;
  for (size_t i = 0; i < n; ++i) {
    size_t len = strlen(parts[i]);
    if (i) { memcpy(dst, by, gap); dst += gap; }
    memcpy(dst, parts[i], len); dst += len;
  }
  *dst = '\0';
  return out;
}
static inline bool ae_str_starts_with(const char *s, const char *pfx) {
  size_t lp = strlen(pfx);
  return strncmp(s, pfx, lp) == 0;
}
static inline bool ae_str_ends_with(const char *s, const char *sfx) {
  size_t ls = strlen(s), lf = strlen(sfx);
  return ls >= lf && memcmp(s + ls - lf, sfx, lf) == 0;
}
static inline int64_t ae_str_index_of(const char *s, const char *needle) {
  const char *p = strstr(s, needle);
  return p ? (int64_t)(p - s) : -1;
}
static inline const char *ae_str_char_at(AeArena *a, const char *s, int64_t idx) {
  size_t n = strlen(s);
  if (idx < 0 || (size_t)idx >= n) return "";
  char *out = (char*)ae_arena_alloc(a, 2);
  out[0] = s[idx];
  out[1] = '\0';
  return out;
}
static inline const char *ae_str_pad(AeArena *a, const char *s, int64_t width, const char *fill, bool start) {
  size_t n = strlen(s);
  if (width <= 0 || (size_t)width <= n) return s;
  size_t target = (size_t)width;
  size_t pad = target - n;
  size_t flen = (fill && fill[0]) ? strlen(fill) : 1;
  const char *fsrc = (fill && fill[0]) ? fill : " ";
  char *out = (char*)ae_arena_alloc(a, target + 1);
  if (start) {
    for (size_t i = 0; i < pad; ++i) out[i] = fsrc[i % flen];
    memcpy(out + pad, s, n);
  } else {
    memcpy(out, s, n);
    for (size_t i = 0; i < pad; ++i) out[n + i] = fsrc[i % flen];
  }
  out[target] = '\0';
  return out;
}
static inline const char *ae_num_to_fixed(AeArena *a, double v, int64_t digits) {
  if (digits < 0) digits = 0;
  if (digits > 20) digits = 20;
  char buf[128];
  int n = snprintf(buf, sizeof(buf), "%.*f", (int)digits, v);
  if (n < 0) return "0";
  size_t len = (size_t)n < sizeof(buf) ? (size_t)n : sizeof(buf) - 1;
  char *out = (char*)ae_arena_alloc(a, len + 1);
  memcpy(out, buf, len);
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
static inline const char *ae_time_iso(AeArena *a) {
  struct timespec ts;
  clock_gettime(CLOCK_REALTIME, &ts);
  struct tm tm_utc;
  gmtime_r(&ts.tv_sec, &tm_utc);
  char *out = (char*)ae_arena_alloc(a, 32);
  snprintf(out, 32, "%04d-%02d-%02dT%02d:%02d:%02d.%03ldZ",
    tm_utc.tm_year + 1900, tm_utc.tm_mon + 1, tm_utc.tm_mday,
    tm_utc.tm_hour, tm_utc.tm_min, tm_utc.tm_sec, ts.tv_nsec / 1000000L);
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
/* The shortest text that reads back as the same number, laid out as in JavaScript. */
static inline size_t ae_fmt_f64(char *dst, double v) {
  if (!isfinite(v)) return (size_t)snprintf(dst, 16, "%s", isnan(v) ? "NaN" : v < 0 ? "-Infinity" : "Infinity");
  if (fabs(v) < 9007199254740992.0 && v == floor(v)) return ae_fmt_i64(dst, (int64_t)v);
  char raw[40], digits[24], *out = dst;
  for (int places = 14; places < 17; ++places) {
    snprintf(raw, sizeof(raw), "%.*e", places, v);
    if (strtod(raw, NULL) == v) break;
  }
  const char *at = raw;
  int n = 0;
  if (*at == '-') *out++ = *at++;
  for (; *at && *at != 'e'; ++at) if (*at != '.') digits[n++] = *at;
  int exp = *at ? atoi(at + 1) : 0;
  while (n > 1 && digits[n - 1] == '0') --n;
  if (exp >= -6 && exp < 21) {
    if (exp < 0) *out++ = '0';
    for (int i = 0; i <= exp; ++i) *out++ = i < n ? digits[i] : '0';
    int from = exp < 0 ? 0 : exp + 1;
    if (from < n) *out++ = '.';
    for (int i = exp + 1; i < 0; ++i) *out++ = '0';
    for (int i = from; i < n; ++i) *out++ = digits[i];
    return (size_t)(out - dst);
  }
  *out++ = digits[0];
  if (n > 1) *out++ = '.';
  for (int i = 1; i < n; ++i) *out++ = digits[i];
  *out++ = 'e';
  *out++ = exp < 0 ? '-' : '+';
  return (size_t)(out - dst) + ae_fmt_u64(out, (uint64_t)abs(exp));
}
static inline const char *ae_f64_to_str(AeArena *a, double v) {
  char *out = (char*)ae_arena_alloc(a, 48);
  out[ae_fmt_f64(out, v)] = '\0';
  return out;
}
static inline void ae_print_f64(double v) {
  char text[48];
  printf("%.*s\n", (int)ae_fmt_f64(text, v), text);
}

typedef struct {
  char *data;
  size_t len;
  size_t cap;
  bool tagged; /* Write Option values as {"_tag":...} instead of null or the value. */
} AeStrBuf;

static inline void ae_sb_init(AeStrBuf *b, size_t cap) {
  b->data = (char*)malloc(cap);
  b->len = 0;
  b->cap = cap;
  b->tagged = false;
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
  ae_sb_reserve(b, 48);
  b->len += ae_fmt_f64(b->data + b->len, v);
  b->data[b->len] = '\0';
}
static inline void ae_sb_some_open(AeStrBuf *b) {
  if (b->tagged) ae_sb_puts(b, "{\"_tag\":\"Some\",\"value\":", 23);
}
static inline void ae_sb_some_close(AeStrBuf *b) {
  if (b->tagged) ae_sb_putc(b, '}');
}
static inline void ae_sb_none(AeStrBuf *b) {
  if (b->tagged) ae_sb_puts(b, "{\"_tag\":\"None\"}", 15);
  else ae_sb_puts(b, "null", 4);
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
        default: {
          char esc[8];
          snprintf(esc, sizeof(esc), "\\u%04x", (unsigned)*p);
          ae_sb_puts(b, esc, 6);
          break;
        }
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
  if (!id) id = "";
  if (!role) role = "user";
  /* The verifier keeps both in fixed buffers. Never let two ids share a prefix. */
  if (strlen(id) >= sizeof(ae_tls_user.id) || strlen(role) >= sizeof(ae_tls_user.role)) return "";
  int64_t now = ae_now_ms();
  AeStrBuf json = {0};
  ae_sb_puts(&json, "{\"id\":", 6);
  ae_sb_json_str(&json, id);
  ae_sb_puts(&json, ",\"role\":", 8);
  ae_sb_json_str(&json, role);
  ae_sb_puts(&json, ",\"iat\":", 7);
  ae_sb_i64(&json, now);
  ae_sb_puts(&json, ",\"exp\":", 7);
  ae_sb_i64(&json, now + ttl_ms);
  ae_sb_putc(&json, '}');
  char *tok = (char*)ae_arena_alloc(a, json.len * 4 / 3 + 4 + 1 + 48);
  size_t blen = ae_b64url_encode((const uint8_t*)json.data, json.len, tok);
  free(json.data);
  uint8_t mac[32];
  ae_hmac_sha256(ae_auth_secret, ae_auth_secret_len, (const uint8_t*)tok, blen, mac);
  tok[blen] = '.';
  ae_b64url_encode(mac, 32, tok + blen + 1);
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

const C_PASSWORD_RUNTIME: &str = include_str!("c_password.c");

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

static const char *ae_option_raw(AeArena *a, const char *raw) {
  if (!raw || !strcmp(raw, "null")) return NULL;
  if (*raw == '{') {
    const char *tag = ae_json_field(a, raw, "_tag");
    if (tag && !strcmp(tag, "None")) return NULL;
    if (tag && !strcmp(tag, "Some")) return ae_json_field(a, raw, "value");
  }
  return raw;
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

static bool ae_json_obj_entry(AeArena *a, const char *obj, size_t target_idx, const char **key_out, const char **val_out) {
  if (!obj) return false;
  const char *p = ae_json_ws(obj);
  if (*p != '{') return false;
  ++p;
  size_t idx = 0;
  for (;;) {
    p = ae_json_ws(p);
    if (!*p || *p == '}') return false;
    if (*p == ',') { ++p; continue; }
    if (*p != '"') return false;
    const char *key_str = ae_json_extract_val(a, p, &p);
    p = ae_json_ws(p);
    if (*p != ':') return false;
    ++p;
    if (idx == target_idx) {
      if (key_out) *key_out = key_str ? key_str : "";
      if (val_out) *val_out = ae_json_extract_val(a, p, NULL);
      return true;
    }
    p = ae_json_skip_val(p);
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
  int (*open_v2)(const char*, sqlite3**, int, const char*);
  int (*close)(sqlite3*);
  int (*exec)(sqlite3*, const char*, int(*)(void*,int,char**,char**), void*, char**);
  int (*prepare_v2)(sqlite3*, const char*, int, sqlite3_stmt**, const char**);
  int (*step)(sqlite3_stmt*);
  int (*reset)(sqlite3_stmt*);
  int (*clear_bindings)(sqlite3_stmt*);
  int (*finalize)(sqlite3_stmt*);
  int (*bind_null)(sqlite3_stmt*, int);
  int (*bind_text)(sqlite3_stmt*, int, const char*, int, ae_sqlite_destructor);
  int (*column_type)(sqlite3_stmt*, int);
  int (*column_count)(sqlite3_stmt*);
  const char *(*column_name)(sqlite3_stmt*, int);
  const unsigned char *(*column_text)(sqlite3_stmt*, int);
  int64_t (*column_int64)(sqlite3_stmt*, int);
  double (*column_double)(sqlite3_stmt*, int);
  int (*changes)(sqlite3*);
  int (*extended_errcode)(sqlite3*);
} ae_sqlite;

static struct {
  PGconn *(*connectdb)(const char*);
  int (*status)(const PGconn*);
  void (*finish)(PGconn*);
  PGresult *(*exec_params)(PGconn*, const char*, int, const unsigned int*, const char *const *, const int*, const int*, int);
  int (*result_status)(const PGresult*);
  int (*ntuples)(const PGresult*);
  int (*nfields)(const PGresult*);
  char *(*fname)(const PGresult*, int);
  char *(*getvalue)(const PGresult*, int, int);
  int (*getisnull)(const PGresult*, int, int);
  char *(*cmd_tuples)(PGresult*);
  void (*clear)(PGresult*);
  char *(*result_error_field)(const PGresult*, int);
} ae_pq;

static sqlite3 *ae_db = NULL;
#define AE_PG_POOL_SIZE 8
#define AE_PG_POOL_MAX 128
static struct {
  pthread_mutex_t mu;
  pthread_cond_t available;
  const char *url;
  PGconn *idle[AE_PG_POOL_MAX];
  size_t count;
} ae_pg_pool = { .mu = PTHREAD_MUTEX_INITIALIZER, .available = PTHREAD_COND_INITIALIZER };

/* Each idle entry is a permit. NULL entries open lazily, outside the lock.
   A PGresult owns its data independently of the connection. */
static PGconn *ae_pg_checkout(void) {
  pthread_mutex_lock(&ae_pg_pool.mu);
  while (!ae_pg_pool.count) pthread_cond_wait(&ae_pg_pool.available, &ae_pg_pool.mu);
  PGconn *conn = ae_pg_pool.idle[--ae_pg_pool.count];
  pthread_mutex_unlock(&ae_pg_pool.mu);
  if (conn && ae_pq.status(conn) != 0) { ae_pq.finish(conn); conn = NULL; }
  return conn ? conn : ae_pq.connectdb(ae_pg_pool.url);
}

static void ae_pg_checkin(PGconn *conn) {
  if (conn && ae_pq.status(conn) != 0) { ae_pq.finish(conn); conn = NULL; }
  pthread_mutex_lock(&ae_pg_pool.mu);
  ae_pg_pool.idle[ae_pg_pool.count++] = conn;
  pthread_cond_signal(&ae_pg_pool.available);
  pthread_mutex_unlock(&ae_pg_pool.mu);
}

/* One transaction per thread. Nested calls become savepoints. */
static _Thread_local int ae_tx_depth;
static _Thread_local bool ae_tx_changed;
static _Thread_local PGconn *ae_tx_pg;

static PGresult *ae_pg_query(const char *sql, int n, const char *const *values, bool write) {
  if (ae_tx_pg) return ae_pq.exec_params(ae_tx_pg, sql, n, NULL, values, NULL, NULL, 0);
  for (int attempt = 0; attempt < 2; ++attempt) {
    PGconn *conn = ae_pg_checkout();
    if (!conn || ae_pq.status(conn) != 0) { ae_pg_checkin(conn); return NULL; }
    PGresult *r = ae_pq.exec_params(conn, sql, n, NULL, values, NULL, NULL, 0);
    bool broken = ae_pq.status(conn) != 0;
    ae_pg_checkin(conn);
    /* A disconnect after sending a write has an unknown outcome. Never replay it. */
    if (!broken || write || attempt || (r && ae_pq.result_status(r) == 2)) return r;
    if (r) ae_pq.clear(r);
  }
  return NULL;
}

static bool ae_db_is_pg = false;
static pthread_mutex_t ae_sqlite_mu = PTHREAD_MUTEX_INITIALIZER;
static int64_t ae_db_seq = 0;
static int ae_db_seq_ready = 0;
static char ae_db_path_buf[512];
static bool ae_db_is_mem = false;
static _Thread_local sqlite3 *ae_tls_reader_db = NULL;

static inline sqlite3 *ae_db_reader(void) {
  if (ae_db_is_mem || ae_db_is_pg) return NULL;
  if (!ae_tls_reader_db) {
    /* SQLITE_OPEN_READONLY (0x1) | SQLITE_OPEN_NOMUTEX (0x8000): lock-free per-thread WAL reader */
    int rc = ae_sqlite.open_v2
      ? ae_sqlite.open_v2(ae_db_path_buf, &ae_tls_reader_db, 1 | 0x00008000, NULL)
      : ae_sqlite.open(ae_db_path_buf, &ae_tls_reader_db);
    if (rc == 0 && ae_tls_reader_db) {
      ae_sqlite.exec(ae_tls_reader_db, "PRAGMA mmap_size=268435456;", NULL, NULL, NULL);
    } else {
      if (ae_tls_reader_db) { ae_sqlite.close(ae_tls_reader_db); ae_tls_reader_db = NULL; }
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
    fprintf(stderr, "[onza-native-c11] ONZA_POSTGRES_URL is set but libpq could not be loaded via dlopen\n");
    return false;
  }
  AE_LOAD_SYM(h, ae_pq.connectdb, "PQconnectdb");
  AE_LOAD_SYM(h, ae_pq.status, "PQstatus");
  AE_LOAD_SYM(h, ae_pq.finish, "PQfinish");
  AE_LOAD_SYM(h, ae_pq.exec_params, "PQexecParams");
  AE_LOAD_SYM(h, ae_pq.result_status, "PQresultStatus");
  AE_LOAD_SYM(h, ae_pq.ntuples, "PQntuples");
  AE_LOAD_SYM(h, ae_pq.nfields, "PQnfields");
  AE_LOAD_SYM(h, ae_pq.fname, "PQfname");
  AE_LOAD_SYM(h, ae_pq.getvalue, "PQgetvalue");
  AE_LOAD_SYM(h, ae_pq.getisnull, "PQgetisnull");
  AE_LOAD_SYM(h, ae_pq.cmd_tuples, "PQcmdTuples");
  AE_LOAD_SYM(h, ae_pq.clear, "PQclear");
  AE_LOAD_SYM(h, ae_pq.result_error_field, "PQresultErrorField");
  const char *env = getenv("ONZA_PG_POOL");
  if (!env || !*env) env = getenv("ORKALIO_PG_POOL");
  char *end = NULL;
  long size = env ? strtol(env, &end, 10) : 0;
  ae_pg_pool.count = (size > 0 && size <= AE_PG_POOL_MAX && end && !*end) ? (size_t)size : AE_PG_POOL_SIZE;
  ae_pg_pool.url = url;
  PGconn *first = ae_pg_checkout();
  bool ok = first && ae_pq.status(first) == 0;
  ae_pg_checkin(first);
  if (!ok) { fprintf(stderr, "[onza-native-c11] PostgreSQL connection failed\n"); return false; }
  ae_db_is_pg = true;
  return true;
}

static bool ae_db_open(void) {
  if (ae_db || ae_db_is_pg) return true;
  const char *pg_url = getenv("ONZA_POSTGRES_URL");
  if (!pg_url || !*pg_url) pg_url = getenv("ORKALIO_POSTGRES_URL");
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
  { void *_p_v2 = dlsym(h, "sqlite3_open_v2"); if (_p_v2) memcpy(&ae_sqlite.open_v2, &_p_v2, sizeof(ae_sqlite.open_v2)); }
  AE_LOAD_SYM(h, ae_sqlite.close, "sqlite3_close");
  AE_LOAD_SYM(h, ae_sqlite.exec, "sqlite3_exec");
  AE_LOAD_SYM(h, ae_sqlite.prepare_v2, "sqlite3_prepare_v2");
  AE_LOAD_SYM(h, ae_sqlite.step, "sqlite3_step");
  AE_LOAD_SYM(h, ae_sqlite.reset, "sqlite3_reset");
  AE_LOAD_SYM(h, ae_sqlite.clear_bindings, "sqlite3_clear_bindings");
  AE_LOAD_SYM(h, ae_sqlite.finalize, "sqlite3_finalize");
  AE_LOAD_SYM(h, ae_sqlite.bind_null, "sqlite3_bind_null");
  AE_LOAD_SYM(h, ae_sqlite.bind_text, "sqlite3_bind_text");
  AE_LOAD_SYM(h, ae_sqlite.column_type, "sqlite3_column_type");
  AE_LOAD_SYM(h, ae_sqlite.column_count, "sqlite3_column_count");
  AE_LOAD_SYM(h, ae_sqlite.column_name, "sqlite3_column_name");
  AE_LOAD_SYM(h, ae_sqlite.column_text, "sqlite3_column_text");
  AE_LOAD_SYM(h, ae_sqlite.column_int64, "sqlite3_column_int64");
  AE_LOAD_SYM(h, ae_sqlite.column_double, "sqlite3_column_double");
  AE_LOAD_SYM(h, ae_sqlite.changes, "sqlite3_changes");
  AE_LOAD_SYM(h, ae_sqlite.extended_errcode, "sqlite3_extended_errcode");

  const char *mem = getenv("ONZA_DB_MEMORY");
  if (!mem || !*mem) mem = getenv("ORKALIO_DB_MEMORY");
  if (!mem || !*mem) mem = getenv("AETHER_DB_MEMORY");
  const char *dbp = getenv("ONZA_DB_PATH");
  if (!dbp || !*dbp) dbp = getenv("ORKALIO_DB_PATH");
  if (!dbp || !*dbp) dbp = getenv("AETHER_DB_PATH");
  if (mem && strcmp(mem, "1") == 0) {
    snprintf(ae_db_path_buf, sizeof(ae_db_path_buf), ":memory:");
  } else if (dbp && *dbp) {
    snprintf(ae_db_path_buf, sizeof(ae_db_path_buf), "%s", dbp);
  } else {
    const char *ddir = getenv("ONZA_DATA_DIR");
    if (!ddir || !*ddir) ddir = getenv("ORKALIO_DATA_DIR");
    if (!ddir || !*ddir) ddir = getenv("AETHER_DATA_DIR");
    if (!ddir || !*ddir) {
      struct stat st_onza, st_leg;
      ddir = (stat(".onza-data", &st_onza) != 0 && stat(".aether-data", &st_leg) == 0) ? ".aether-data" : ".onza-data";
    }
    mkdir(ddir, 0755);
    snprintf(ae_db_path_buf, sizeof(ae_db_path_buf), "%s/onza-c.db", ddir);
  }
  ae_db_is_mem = (strcmp(ae_db_path_buf, ":memory:") == 0);
  /* SQLITE_OPEN_READWRITE (2) | SQLITE_OPEN_CREATE (4) | SQLITE_OPEN_NOMUTEX (0x8000): writes serialized by ae_sqlite_mu */
  int open_rc = ae_sqlite.open_v2
    ? ae_sqlite.open_v2(ae_db_path_buf, &ae_db, 2 | 4 | 0x00008000, NULL)
    : ae_sqlite.open(ae_db_path_buf, &ae_db);
  if (open_rc != 0 || !ae_db) return false;
  ae_sqlite.exec(ae_db, "PRAGMA busy_timeout=5000; PRAGMA synchronous=NORMAL; PRAGMA mmap_size=268435456; PRAGMA foreign_keys=ON;", NULL, NULL, NULL);
  return true;
}

/* Cached responses and live views may only see committed data. */
static inline void ae_db_changed(void) {
  if (ae_tx_depth) { ae_tx_changed = true; return; }
  __atomic_fetch_add(&ae_db_write_gen, 1, __ATOMIC_RELAXED);
  __atomic_fetch_add(&ae_stat_db_writes, 1, __ATOMIC_RELAXED);
}

static inline bool ae_tx_command(const char *sql) {
  if (!ae_db_is_pg) return ae_sqlite.exec(ae_db, sql, NULL, NULL, NULL) == 0;
  PGresult *r = ae_tx_pg ? ae_pq.exec_params(ae_tx_pg, sql, 0, NULL, NULL, NULL, NULL, 0) : NULL;
  bool ok = r && ae_pq.result_status(r) == 1;
  if (r) ae_pq.clear(r);
  return ok;
}

static inline void ae_tx_release(void) {
  ae_tx_depth = 0;
  if (ae_db_is_pg) {
    PGconn *conn = ae_tx_pg;
    ae_tx_pg = NULL;
    ae_pg_checkin(conn);
  } else {
    pthread_mutex_unlock(&ae_sqlite_mu);
  }
}

/* A failed operation unwinds past the callback. Its writes must not survive. */
static inline void ae_tx_abort(void) {
  if (!ae_tx_depth) return;
  ae_tx_command("ROLLBACK");
  ae_tx_release();
}

static inline void ae_tx_begin(void) {
  bool ok;
  if (ae_tx_depth) {
    char sql[32];
    snprintf(sql, sizeof(sql), "SAVEPOINT ae_%d", ae_tx_depth);
    ok = ae_tx_command(sql);
  } else {
    if (ae_db_is_pg) ae_tx_pg = ae_pg_checkout();
    else pthread_mutex_lock(&ae_sqlite_mu);
    ae_tx_changed = false;
    ok = ae_tx_command(ae_db_is_pg ? "BEGIN" : "BEGIN IMMEDIATE");
    if (!ok && ae_db_is_pg) {
      /* The pooled connection may be one the server has closed. Nothing ran yet. */
      ae_pg_checkin(ae_tx_pg);
      ae_tx_pg = ae_pg_checkout();
      ok = ae_tx_command("BEGIN");
    }
    if (!ok) { ae_tx_release(); ae_fail(500); }
  }
  if (!ok) { ae_tx_abort(); ae_fail(500); }
  ++ae_tx_depth;
}

static inline void ae_tx_end(bool commit) {
  if (ae_tx_depth > 1) {
    char sql[64];
    int n = ae_tx_depth - 1;
    if (commit) snprintf(sql, sizeof(sql), "RELEASE SAVEPOINT ae_%d", n);
    else snprintf(sql, sizeof(sql), "ROLLBACK TO SAVEPOINT ae_%d", n);
    if (!ae_tx_command(sql)) { ae_tx_abort(); ae_fail(500); }
    --ae_tx_depth;
    return;
  }
  if (!commit) { ae_tx_abort(); return; }
  if (!ae_tx_command("COMMIT")) { ae_tx_abort(); ae_fail(500); }
  ae_tx_release();
  if (ae_tx_changed) ae_db_changed();
}

static int64_t ae_db_sqlite_user_version(void) {
  sqlite3_stmt *st = NULL;
  int64_t ver = 0;
  if (ae_sqlite.prepare_v2(ae_db, "PRAGMA user_version", -1, &st, NULL) == 0 && st) {
    if (ae_sqlite.step(st) == 100) ver = ae_sqlite.column_int64(st, 0);
    ae_sqlite.finalize(st);
  }
  return ver;
}

typedef struct {
  sqlite3_stmt *st;
  PGresult *pg;
  int row, rc;
  bool write, locked, once;
} AeQuery;

static inline const char *ae_db_float(AeArena *a, double value) {
  char *out = ae_arena_alloc(a, 48);
  snprintf(out, 48, "%.17g", value);
  return out;
}

/* Same answers as the JavaScript server: a repeated unique value and a broken
   link are conflicts the caller can fix, everything else is internal. */
static inline int ae_pg_failure(PGresult *r) {
  const char *state = ae_pq.result_error_field(r, 'C');
  if (!state) return 500;
  if (strcmp(state, "23505") == 0) return 409;
  return strcmp(state, "23503") == 0 || strcmp(state, "23001") == 0 ? AE_FAIL_LINK : 500;
}
/* Call with the writer lock held: the code belongs to the last statement. */
static inline int ae_sqlite_failure(int rc) {
  if ((rc & 255) != 19) return 500;
  int code = ae_sqlite.extended_errcode(ae_db);
  if (code == 2067 || code == 1555) return 409;
  /* ON DELETE RESTRICT is reported as a trigger failure. */
  return code == 787 || code == 1811 ? AE_FAIL_LINK : 500;
}

static AeQuery ae_db_query(sqlite3_stmt **cache, const char *sql, bool write, int n, const char *const *values) {
  AeQuery q = { .row = -1, .write = write };
  if (ae_db_is_pg) {
    q.pg = ae_pg_query(sql, n, values, write);
    if (!q.pg) ae_fail(500);
    int status = ae_pq.result_status(q.pg);
    if (status != 1 && status != 2) {
      int code = ae_pg_failure(q.pg);
      ae_pq.clear(q.pg);
      ae_fail(code);
    }
    return q;
  }
  sqlite3 *db = write || ae_tx_depth ? NULL : ae_db_reader();
  if (!db) {
    if (!ae_tx_depth) { pthread_mutex_lock(&ae_sqlite_mu); q.locked = true; }
    db = ae_db;
    /* A read inside a transaction must see its own writes. The cached statement
       belongs to this thread's reader connection, so prepare another one. */
    if (ae_tx_depth && !write && !ae_db_is_mem) { q.once = true; cache = &q.st; }
  }
  if (!*cache) q.rc = ae_sqlite.prepare_v2(db, sql, -1, cache, NULL);
  q.st = *cache;
  for (int i = 0; !q.rc && i < n; ++i) {
    q.rc = values[i] ? ae_sqlite.bind_text(q.st, i+1, values[i], -1, AE_SQLITE_TRANSIENT)
                     : ae_sqlite.bind_null(q.st, i+1);
  }
  return q;
}

static inline bool ae_db_next(AeQuery *q) {
  if (q->pg) return ++q->row < ae_pq.ntuples(q->pg);
  if (!q->rc || q->rc == 100) q->rc = ae_sqlite.step(q->st);
  return q->rc == 100;
}

static inline bool ae_db_null(AeQuery *q, int i) {
  return q->pg ? ae_pq.getisnull(q->pg, q->row, i) : ae_sqlite.column_type(q->st, i) == 5;
}
static inline const char *ae_db_text(AeQuery *q, int i) {
  return q->pg ? ae_pq.getvalue(q->pg, q->row, i) : (const char*)ae_sqlite.column_text(q->st, i);
}
static inline bool ae_db_bool(AeQuery *q, int i) {
  const char *v = ae_db_text(q, i);
  return v && (*v == '1' || *v == 't');
}
static inline int64_t ae_db_int(AeQuery *q, int i) {
  return q->pg ? strtoll(ae_db_text(q, i), NULL, 10) : ae_sqlite.column_int64(q->st, i);
}
static inline double ae_db_double(AeQuery *q, int i) {
  return q->pg ? strtod(ae_db_text(q, i), NULL) : ae_sqlite.column_double(q->st, i);
}
/* Rows changed by a write, or 0 for a read. */
static int64_t ae_db_finish(AeQuery *q) {
  int64_t changed = 0;
  if (q->pg) {
    changed = q->write ? strtoll(ae_pq.cmd_tuples(q->pg), NULL, 10) : 0;
    ae_pq.clear(q->pg);
  } else {
    /* Finish UPDATE ... RETURNING before releasing the writer lock. */
    while (!q->rc || q->rc == 100) q->rc = ae_sqlite.step(q->st);
    if (q->once) { ae_sqlite.finalize(q->st); q->st = NULL; }
    if (q->st) { ae_sqlite.reset(q->st); ae_sqlite.clear_bindings(q->st); }
    changed = q->write ? (int64_t)ae_sqlite.changes(ae_db) : 0;
    int failure = q->rc == 101 ? 0 : ae_sqlite_failure(q->rc);
    if (q->locked) pthread_mutex_unlock(&ae_sqlite_mu);
    if (failure) ae_fail(failure);
  }
  if (changed > 0) ae_db_changed();
  return changed;
}
/* ["a","b"]: one bound parameter for a list of any length. */
static inline const char *ae_db_list(AeArena *a, const char *const *items, size_t n) {
  AeStrBuf b;
  ae_sb_init(&b, 256);
  ae_sb_putc(&b, '[');
  for (size_t i = 0; i < n; ++i) {
    if (i) ae_sb_putc(&b, ',');
    ae_sb_json_str(&b, items[i]);
  }
  ae_sb_putc(&b, ']');
  ae_sb_putc(&b, '\0');
  const char *text = ae_arena_strdup(a, b.data);
  free(b.data);
  return text;
}
static inline void ae_db_init_table(const char *create, const char *seq) {
  sqlite3_stmt *st = NULL;
  AeQuery q = ae_db_query(&st, create, true, 0, NULL);
  ae_db_finish(&q);
  if (st) { ae_sqlite.finalize(st); st = NULL; }
  q = ae_db_query(&st, seq, false, 0, NULL);
  if (ae_db_next(&q)) {
    int64_t max = ae_db_int(&q, 0);
    if (max > ae_db_seq) ae_db_seq = max;
  }
  ae_db_finish(&q);
  if (st) ae_sqlite.finalize(st);
}

static inline const char *ae_db_driver_name(void) {
  return ae_db_is_pg ? "postgres-libpq" : "sqlite-wal";
}

static inline bool ae_db_ping(void) {
  if (ae_db_is_pg) {
    PGresult *r = ae_pg_query("SELECT 1", 0, NULL, false);
    bool ok = (r != NULL && (ae_pq.result_status(r) == 1 || ae_pq.result_status(r) == 2));
    if (r) ae_pq.clear(r);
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
  pthread_mutex_lock(&ae_sqlite_mu);
  sqlite3_stmt *st = NULL;
  bool ok = false;
  if (ae_db && ae_sqlite.prepare_v2(ae_db, "SELECT 1", -1, &st, NULL) == 0 && st) {
    ok = (ae_sqlite.step(st) == 100);
    ae_sqlite.finalize(st);
  }
  pthread_mutex_unlock(&ae_sqlite_mu);
  return ok;
}

/* Rewrites unquoted `?` placeholders into `$1`, `$2`, ... so both SQLite and libpq accept the same SQL. */
static const char *ae_sql_rewrite_params(AeArena *a, const char *sql) {
  if (!sql || !strchr(sql, '?')) return sql ? sql : "";
  size_t len = strlen(sql);
  char *out = (char*)ae_arena_alloc(a, len * 4 + 16);
  size_t j = 0;
  int idx = 0;
  bool in_sq = false, in_dq = false;
  for (size_t i = 0; i < len; ++i) {
    char c = sql[i];
    if (c == '\'' && !in_dq) {
      in_sq = !in_sq;
      out[j++] = c;
    } else if (c == '"' && !in_sq) {
      in_dq = !in_dq;
      out[j++] = c;
    } else if (c == '?' && !in_sq && !in_dq) {
      idx++;
      int n = snprintf(out + j, 12, "$%d", idx);
      if (n > 0) j += (size_t)n;
    } else {
      out[j++] = c;
    }
  }
  out[j] = '\0';
  return out;
}

static inline int ae_db_col_idx(AeQuery *q, const char *name) {
  if (q->pg) {
    int nf = ae_pq.nfields(q->pg);
    for (int i = 0; i < nf; ++i) {
      const char *cn = ae_pq.fname(q->pg, i);
      if (cn && strcmp(cn, name) == 0) return i;
    }
    return -1;
  }
  if (!q->st) return -1;
  int nc = ae_sqlite.column_count(q->st);
  for (int i = 0; i < nc; ++i) {
    const char *cn = ae_sqlite.column_name(q->st, i);
    if (cn && strcmp(cn, name) == 0) return i;
  }
  return -1;
}

static AeQuery ae_db_query_raw(AeArena *a, const char *sql, bool write, int n, const char *const *values) {
  const char *norm = ae_sql_rewrite_params(a, sql);
  AeQuery q = { .row = -1, .write = write };
  if (ae_db_is_pg) {
    q.pg = ae_pg_query(norm, n, values, write);
    if (!q.pg) ae_fail(500);
    int status = ae_pq.result_status(q.pg);
    if (status != 1 && status != 2) {
      int code = ae_pg_failure(q.pg);
      ae_pq.clear(q.pg);
      ae_fail(code);
    }
    return q;
  }
  sqlite3 *db = write || ae_tx_depth ? NULL : ae_db_reader();
  if (!db) {
    if (!ae_tx_depth) { pthread_mutex_lock(&ae_sqlite_mu); q.locked = true; }
    db = ae_db;
  }
  q.rc = ae_sqlite.prepare_v2(db, norm, -1, &q.st, NULL);
  for (int i = 0; !q.rc && i < n; ++i) {
    q.rc = values[i] ? ae_sqlite.bind_text(q.st, i + 1, values[i], -1, AE_SQLITE_TRANSIENT)
                     : ae_sqlite.bind_null(q.st, i + 1);
  }
  return q;
}

static int64_t ae_db_finish_raw(AeQuery *q) {
  int64_t changed = 0;
  if (q->pg) {
    changed = q->write ? strtoll(ae_pq.cmd_tuples(q->pg), NULL, 10) : 0;
    ae_pq.clear(q->pg);
  } else {
    while (q->st && (!q->rc || q->rc == 100)) q->rc = ae_sqlite.step(q->st);
    if (q->st) { ae_sqlite.finalize(q->st); q->st = NULL; }
    changed = q->write ? (int64_t)ae_sqlite.changes(ae_db) : 0;
    int failure = q->rc == 101 || q->rc == 0 ? 0 : ae_sqlite_failure(q->rc);
    if (q->locked) pthread_mutex_unlock(&ae_sqlite_mu);
    if (failure) ae_fail(failure);
  }
  if (changed > 0) ae_db_changed();
  return changed;
}

static inline int64_t ae_db_exec_raw(AeArena *a, const char *sql, int n, const char *const *values) {
  AeQuery q = ae_db_query_raw(a, sql, true, n, values);
  return ae_db_finish_raw(&q);
}
"#;

const C_NET_HTTP_RUNTIME: &str = r#"
/* Zero-header dlopen outbound HTTP/HTTPS client via system libcurl (macOS & Linux). */
typedef struct curl_slist AeCurlSlist;
static struct {
  bool ready;
  bool tried;
  void *(*init)(void);
  int (*setopt)(void*, int, ...);
  int (*perform)(void*);
  int (*getinfo)(void*, int, ...);
  void (*cleanup)(void*);
  const char *(*strerror)(int);
  AeCurlSlist *(*slist_append)(AeCurlSlist*, const char*);
  void (*slist_free_all)(AeCurlSlist*);
} ae_curl;
static pthread_mutex_t ae_curl_mu = PTHREAD_MUTEX_INITIALIZER;

static bool ae_curl_load(void) {
  if (__atomic_load_n(&ae_curl.ready, __ATOMIC_ACQUIRE)) return true;
  pthread_mutex_lock(&ae_curl_mu);
  if (!ae_curl.tried) {
    ae_curl.tried = true;
    const char *libs[] = {
      "libcurl.4.dylib",
      "/usr/lib/libcurl.4.dylib",
      "libcurl.dylib",
      "libcurl.so.4",
      "libcurl.so",
      NULL
    };
    void *h = NULL;
    for (int i = 0; libs[i] && !h; ++i) h = dlopen(libs[i], RTLD_LAZY);
    if (h) {
      void *p_init = dlsym(h, "curl_easy_init");
      void *p_setopt = dlsym(h, "curl_easy_setopt");
      void *p_perf = dlsym(h, "curl_easy_perform");
      void *p_info = dlsym(h, "curl_easy_getinfo");
      void *p_clean = dlsym(h, "curl_easy_cleanup");
      void *p_err = dlsym(h, "curl_easy_strerror");
      void *p_app = dlsym(h, "curl_slist_append");
      void *p_free = dlsym(h, "curl_slist_free_all");
      if (p_init && p_setopt && p_perf && p_info && p_clean && p_err && p_app && p_free) {
        memcpy(&ae_curl.init, &p_init, sizeof(ae_curl.init));
        memcpy(&ae_curl.setopt, &p_setopt, sizeof(ae_curl.setopt));
        memcpy(&ae_curl.perform, &p_perf, sizeof(ae_curl.perform));
        memcpy(&ae_curl.getinfo, &p_info, sizeof(ae_curl.getinfo));
        memcpy(&ae_curl.cleanup, &p_clean, sizeof(ae_curl.cleanup));
        memcpy(&ae_curl.strerror, &p_err, sizeof(ae_curl.strerror));
        memcpy(&ae_curl.slist_append, &p_app, sizeof(ae_curl.slist_append));
        memcpy(&ae_curl.slist_free_all, &p_free, sizeof(ae_curl.slist_free_all));
        __atomic_store_n(&ae_curl.ready, true, __ATOMIC_RELEASE);
      }
    }
  }
  bool ok = ae_curl.ready;
  pthread_mutex_unlock(&ae_curl_mu);
  return ok;
}

static size_t ae_curl_write_cb(const char *ptr, size_t size, size_t nmemb, void *userdata) {
  size_t total = size * nmemb;
  AeStrBuf *sb = (AeStrBuf*)userdata;
  if (sb->len + total > 16u * 1024u * 1024u) return 0;
  ae_sb_puts(sb, ptr, total);
  return total;
}

static AeRes_Str ae_net_http(
  AeArena *a,
  const char *method,
  const char *url,
  const char *body,
  int64_t timeout_ms,
  const char *auth,
  const char *content_type
) {
  AeRes_Str res = { .ok = false, .val = "", .err = "net: failed" };
  if (!url || !*url) { res.err = "net: url must not be empty"; return res; }
  if (!ae_curl_load()) { res.err = "net: libcurl could not be loaded via dlopen"; return res; }
  void *easy = ae_curl.init();
  if (!easy) { res.err = "net: curl_easy_init failed"; return res; }

  AeStrBuf sb;
  ae_sb_init(&sb, 1024);
  AeCurlSlist *hdrs = NULL;

  ae_curl.setopt(easy, 10002, url);
  ae_curl.setopt(easy, 20011, (void*)ae_curl_write_cb);
  ae_curl.setopt(easy, 10001, (void*)&sb);
  ae_curl.setopt(easy, 52, 1L);
  ae_curl.setopt(easy, 155, (long)(timeout_ms > 0 ? timeout_ms : 15000LL));
  if (method && strcmp(method, "GET") != 0) {
    ae_curl.setopt(easy, 10036, method);
  }
  if (body) {
    size_t blen = strlen(body);
    ae_curl.setopt(easy, 10015, body);
    ae_curl.setopt(easy, 60, (long)blen);
    const char *ct = (content_type && *content_type) ? content_type : "application/json";
    const char *ct_hdr = ae_str_cat(a, "Content-Type: ", ct);
    hdrs = ae_curl.slist_append(hdrs, ct_hdr);
  } else if (content_type && *content_type) {
    const char *ct_hdr = ae_str_cat(a, "Content-Type: ", content_type);
    hdrs = ae_curl.slist_append(hdrs, ct_hdr);
  }
  if (auth && *auth) {
    const char *auth_val = (strncmp(auth, "Bearer ", 7) == 0 || strncmp(auth, "Basic ", 6) == 0)
      ? ae_str_cat(a, "Authorization: ", auth)
      : ae_str_cat(a, "Authorization: Bearer ", auth);
    hdrs = ae_curl.slist_append(hdrs, auth_val);
  }
  if (hdrs) ae_curl.setopt(easy, 10023, hdrs);

  int rc = ae_curl.perform(easy);
  long status = 0;
  if (rc == 0) ae_curl.getinfo(easy, 0x200002, &status);

  if (hdrs) ae_curl.slist_free_all(hdrs);
  ae_curl.cleanup(easy);

  if (rc != 0) {
    res.ok = false;
    res.err = ae_arena_strdup(a, ae_curl.strerror(rc));
    free(sb.data);
    return res;
  }
  char *copied = (char*)ae_arena_alloc(a, sb.len + 1);
  if (sb.len) memcpy(copied, sb.data, sb.len);
  copied[sb.len] = '\0';
  free(sb.data);

  if (status >= 400) {
    char pfx[48];
    snprintf(pfx, sizeof(pfx), "HTTP %ld: ", status);
    res.ok = false;
    res.err = ae_str_cat(a, pfx, copied);
    return res;
  }
  res.ok = true;
  res.val = copied;
  res.err = "";
  return res;
}
"#;

const C_WS_RUNTIME: &str = r#"
#define AE_WS_RUNTIME_INCLUDED 1
#include <pthread.h>

/* RFC 6455 SHA-1 + Base64 + cross-worker pub/sub ring buffer for Onza native WebSockets */
static void ae_sha1(const uint8_t *data, size_t len, uint8_t digest[20]) {
  uint32_t h0 = 0x67452301u, h1 = 0xEFCDAB89u, h2 = 0x98BADCFEu, h3 = 0x10325476u, h4 = 0xC3D2E1F0u;
  uint64_t bitlen = (uint64_t)len * 8ULL;
  size_t padded = ((len + 9 + 63) / 64) * 64;
  uint8_t *buf = (uint8_t*)calloc(padded, 1);
  if (!buf) { memset(digest, 0, 20); return; }
  if (len) memcpy(buf, data, len);
  buf[len] = 0x80u;
  for (int i = 0; i < 8; ++i) buf[padded - 1 - (size_t)i] = (uint8_t)(bitlen >> (i * 8));
  for (size_t off = 0; off < padded; off += 64) {
    uint32_t w[80];
    for (int i = 0; i < 16; ++i) {
      w[i] = ((uint32_t)buf[off + (size_t)i * 4] << 24)
           | ((uint32_t)buf[off + (size_t)i * 4 + 1] << 16)
           | ((uint32_t)buf[off + (size_t)i * 4 + 2] << 8)
           | ((uint32_t)buf[off + (size_t)i * 4 + 3]);
    }
    for (int i = 16; i < 80; ++i) {
      uint32_t x = w[i-3] ^ w[i-8] ^ w[i-14] ^ w[i-16];
      w[i] = (x << 1) | (x >> 31);
    }
    uint32_t a = h0, b = h1, c = h2, d = h3, e = h4;
    for (int i = 0; i < 80; ++i) {
      uint32_t f, k;
      if (i < 20) { f = (b & c) | ((~b) & d); k = 0x5A827999u; }
      else if (i < 40) { f = b ^ c ^ d; k = 0x6ED9EBA1u; }
      else if (i < 60) { f = (b & c) | (b & d) | (c & d); k = 0x8F1BBCDCu; }
      else { f = b ^ c ^ d; k = 0xCA62C1D6u; }
      uint32_t tmp = ((a << 5) | (a >> 27)) + f + e + k + w[i];
      e = d; d = c; c = (b << 30) | (b >> 2); b = a; a = tmp;
    }
    h0 += a; h1 += b; h2 += c; h3 += d; h4 += e;
  }
  free(buf);
  uint32_t hs[5] = { h0, h1, h2, h3, h4 };
  for (int i = 0; i < 5; ++i) {
    digest[i*4] = (uint8_t)(hs[i] >> 24);
    digest[i*4+1] = (uint8_t)(hs[i] >> 16);
    digest[i*4+2] = (uint8_t)(hs[i] >> 8);
    digest[i*4+3] = (uint8_t)(hs[i]);
  }
}

static size_t ae_b64_std(const uint8_t *in, size_t len, char *out) {
  static const char tbl[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  size_t j = 0;
  for (size_t i = 0; i < len; i += 3) {
    uint32_t v = ((uint32_t)in[i]) << 16;
    if (i + 1 < len) v |= ((uint32_t)in[i+1]) << 8;
    if (i + 2 < len) v |= (uint32_t)in[i+2];
    out[j++] = tbl[(v >> 18) & 63];
    out[j++] = tbl[(v >> 12) & 63];
    out[j++] = (i + 1 < len) ? tbl[(v >> 6) & 63] : '=';
    out[j++] = (i + 2 < len) ? tbl[v & 63] : '=';
  }
  out[j] = '\0';
  return j;
}

#define AE_WS_RING_CAP 256
#define AE_WS_MAX_ROOMS 64

typedef struct {
  uint64_t seq;
  char channel[64];
  char *frame_json;
  size_t frame_len;
} AeWsMsg;

typedef struct {
  char name[64];
  int count;
} AeWsRoom;

static pthread_mutex_t ae_ws_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t ae_ws_seq = 0;
static AeWsMsg ae_ws_ring[AE_WS_RING_CAP];
static AeWsRoom ae_ws_rooms[AE_WS_MAX_ROOMS];

static int ae_ws_room_delta(const char *ch, int delta) {
  const char *name = (ch && *ch) ? ch : "default";
  pthread_mutex_lock(&ae_ws_mu);
  int slot = -1;
  for (int i = 0; i < AE_WS_MAX_ROOMS; ++i) {
    if (ae_ws_rooms[i].count > 0 && strcmp(ae_ws_rooms[i].name, name) == 0) { slot = i; break; }
    if (ae_ws_rooms[i].count == 0 && slot < 0) slot = i;
  }
  int cnt = 0;
  if (slot >= 0) {
    if (ae_ws_rooms[slot].count == 0 && delta > 0) {
      snprintf(ae_ws_rooms[slot].name, sizeof(ae_ws_rooms[slot].name), "%s", name);
    }
    ae_ws_rooms[slot].count += delta;
    if (ae_ws_rooms[slot].count < 0) ae_ws_rooms[slot].count = 0;
    cnt = ae_ws_rooms[slot].count;
  }
  pthread_mutex_unlock(&ae_ws_mu);
  return cnt;
}

static int64_t ae_ws_presence(const char *ch) {
  const char *name = (ch && *ch) ? ch : "default";
  int64_t cnt = 0;
  pthread_mutex_lock(&ae_ws_mu);
  for (int i = 0; i < AE_WS_MAX_ROOMS; ++i) {
    if (ae_ws_rooms[i].count > 0 && strcmp(ae_ws_rooms[i].name, name) == 0) {
      cnt = ae_ws_rooms[i].count;
      break;
    }
  }
  pthread_mutex_unlock(&ae_ws_mu);
  return cnt;
}

static int64_t ae_ws_broadcast(const char *ch, const char *payload) {
  const char *name = (ch && *ch) ? ch : "default";
  const char *msg = payload ? payload : "";
  int64_t pres = ae_ws_presence(name);
  AeStrBuf sb;
  ae_sb_init(&sb, 128 + strlen(msg));
  ae_sb_puts(&sb, "{\"channel\":", 11);
  ae_sb_json_str(&sb, name);
  ae_sb_puts(&sb, ",\"payload\":", 11);
  ae_sb_json_str(&sb, msg);
  ae_sb_puts(&sb, ",\"presence\":", 12);
  ae_sb_i64(&sb, pres);
  ae_sb_puts(&sb, ",\"ts\":", 6);
  ae_sb_i64(&sb, ae_now_ms());
  ae_sb_putc(&sb, '}');

  pthread_mutex_lock(&ae_ws_mu);
  uint64_t next_seq = ae_ws_seq + 1;
  AeWsMsg *slot = &ae_ws_ring[next_seq % AE_WS_RING_CAP];
  free(slot->frame_json);
  slot->frame_json = sb.data;
  slot->frame_len = sb.len;
  snprintf(slot->channel, sizeof(slot->channel), "%s", name);
  slot->seq = next_seq;
  __atomic_store_n(&ae_ws_seq, next_seq, __ATOMIC_RELEASE);
  pthread_mutex_unlock(&ae_ws_mu);
  return pres;
}

static void ae_ws_stats_json(AeStrBuf *out, const char *filter_ch) {
  ae_sb_puts(out, "{\"channels\":{", 13);
  int total = 0;
  bool first = true;
  pthread_mutex_lock(&ae_ws_mu);
  for (int i = 0; i < AE_WS_MAX_ROOMS; ++i) {
    if (ae_ws_rooms[i].count <= 0) continue;
    total += ae_ws_rooms[i].count;
    if (filter_ch && *filter_ch && strcmp(ae_ws_rooms[i].name, filter_ch) != 0) continue;
    if (!first) ae_sb_putc(out, ',');
    first = false;
    ae_sb_json_str(out, ae_ws_rooms[i].name);
    ae_sb_putc(out, ':');
    ae_sb_i64(out, ae_ws_rooms[i].count);
  }
  pthread_mutex_unlock(&ae_ws_mu);
  ae_sb_puts(out, "},\"total\":", 10);
  ae_sb_i64(out, total);
  ae_sb_putc(out, '}');
}

static void ae_ws_encode_frame(AeStrBuf *out, uint8_t opcode, const char *data, size_t len) {
  uint8_t hdr[10];
  size_t hlen = 0;
  hdr[hlen++] = (uint8_t)(0x80u | (opcode & 0x0Fu));
  if (len < 126u) {
    hdr[hlen++] = (uint8_t)len;
  } else if (len < 65536u) {
    hdr[hlen++] = 126u;
    hdr[hlen++] = (uint8_t)(len >> 8);
    hdr[hlen++] = (uint8_t)(len & 0xFFu);
  } else {
    hdr[hlen++] = 127u;
    for (int i = 7; i >= 0; --i) hdr[hlen++] = (uint8_t)(((uint64_t)len) >> (i * 8));
  }
  ae_sb_puts(out, (const char*)hdr, hlen);
  if (len > 0) ae_sb_puts(out, data, len);
}
"#;

const C_AI_RUNTIME: &str = r#"
/* Native C11 AI completion, structured model extraction, streaming & cosine similarity */
static const char *ae_ai_strip_json(AeArena *a, const char *s) {
  if (!s) return "";
  while (*s == ' ' || *s == '\t' || *s == '\r' || *s == '\n') ++s;
  if (strncmp(s, "```", 3) == 0) {
    s += 3;
    while (*s && *s != '\n') ++s;
    if (*s == '\n') ++s;
    const char *end = strstr(s, "```");
    if (end) {
      size_t n = (size_t)(end - s);
      char *out = (char*)ae_arena_alloc(a, n + 1);
      memcpy(out, s, n);
      out[n] = '\0';
      return out;
    }
  }
  return s;
}

static AeRes_Str ae_ai_complete(
  AeArena *a, const char *prompt, const char *sys_opt, const char *model_opt, double temp, int64_t max_toks
) {
  AeRes_Str res = { false, "", "" };
  const char *mock = getenv("ONZA_AI_MOCK_RESPONSE");
  if (!mock || !*mock) mock = getenv("AETHER_AI_MOCK_RESPONSE");
  if (mock && *mock) {
    res.ok = true;
    res.val = ae_arena_strdup(a, mock);
    return res;
  }
  const char *base = getenv("AI_BASE_URL");
  if (!base || !*base) base = getenv("OPENAI_BASE_URL");
  const char *key = getenv("AI_API_KEY");
  if (!key || !*key) key = getenv("OPENAI_API_KEY");
  if ((!base || !*base) && (!key || !*key)) {
    res.err = "ai: missing OPENAI_API_KEY or AI_API_KEY (or set AI_BASE_URL for local Ollama)";
    return res;
  }
  const char *url_base = (base && *base) ? base : "https://api.openai.com/v1";
  size_t blen = strlen(url_base);
  while (blen > 0 && url_base[blen - 1] == '/') blen--;
  char *bclean = (char*)ae_arena_alloc(a, blen + 1);
  memcpy(bclean, url_base, blen);
  bclean[blen] = '\0';
  const char *endpoint = strstr(bclean, "/chat/completions") ? bclean : ae_str_cat(a, bclean, "/chat/completions");
  const char *mdl = (model_opt && *model_opt) ? model_opt : getenv("AI_MODEL");
  if (!mdl || !*mdl) mdl = "gpt-4o-mini";

  AeStrBuf body;
  ae_sb_init(&body, 256);
  ae_sb_puts(&body, "{\"model\":", 9);
  ae_sb_json_str(&body, mdl);
  ae_sb_puts(&body, ",\"messages\":[", 13);
  if (sys_opt && *sys_opt) {
    ae_sb_puts(&body, "{\"role\":\"system\",\"content\":", 27);
    ae_sb_json_str(&body, sys_opt);
    ae_sb_puts(&body, "},", 2);
  }
  ae_sb_puts(&body, "{\"role\":\"user\",\"content\":", 25);
  ae_sb_json_str(&body, prompt ? prompt : "");
  ae_sb_puts(&body, "}]", 2);
  if (temp >= 0.0) {
    char tbuf[48];
    int tn = snprintf(tbuf, sizeof(tbuf), ",\"temperature\":%.4f", temp);
    if (tn > 0) ae_sb_puts(&body, tbuf, (size_t)tn);
  }
  if (max_toks > 0) {
    ae_sb_puts(&body, ",\"max_tokens\":", 14);
    ae_sb_i64(&body, max_toks);
  }
  ae_sb_putc(&body, '}');

  const char *auth_hdr = (key && *key) ? ae_str_cat(a, "Bearer ", key) : NULL;
  AeRes_Str http = ae_net_http(a, "POST", endpoint, body.data, 30000LL, auth_hdr, "application/json");
  free(body.data);
  if (!http.ok) return http;

  const char *choices = ae_json_field(a, http.val, "choices");
  if (choices) {
    bool found = false;
    const char *c0 = ae_json_array_elem(a, choices, 0, &found);
    if (found && c0) {
      const char *msg = ae_json_field(a, c0, "message");
      if (msg) {
        const char *content = ae_json_field(a, msg, "content");
        if (content) { res.ok = true; res.val = content; return res; }
      }
    }
  }
  const char *direct = ae_json_field(a, http.val, "response");
  if (direct) { res.ok = true; res.val = direct; return res; }
  res.err = "ai: unexpected provider JSON response";
  return res;
}

static AeRes_Str ae_ai_stream(
  AeArena *a, const char *prompt, const char *channel_opt, const char *sys_opt, const char *model_opt
) {
  AeRes_Str res = ae_ai_complete(a, prompt, sys_opt, model_opt, -1.0, 0);
#ifdef AE_WS_RUNTIME_INCLUDED
  if (res.ok && channel_opt && *channel_opt) {
    (void)ae_ws_broadcast(channel_opt, res.val);
  }
#else
  (void)channel_opt;
#endif
  return res;
}

static double ae_ai_cosine(AeListF64 a, AeListF64 b) {
  size_t n = a.len < b.len ? a.len : b.len;
  if (n == 0) return 0.0;
  double dot = 0.0, na = 0.0, nb = 0.0;
  for (size_t i = 0; i < n; ++i) {
    dot += a.data[i] * b.data[i];
    na += a.data[i] * a.data[i];
    nb += b.data[i] * b.data[i];
  }
  double denom = sqrt(na) * sqrt(nb);
  return denom > 0.0 ? dot / denom : 0.0;
}
"#;

const C_CRON_RUNTIME: &str = r#"
/* Zero-dependency 5-field POSIX @cron matcher (min hour dom month dow) */
static bool ae_cron_field_match(const char *field, size_t flen, int val, int min_v, int max_v, bool map7) {
  size_t pos = 0;
  while (pos < flen) {
    size_t start = pos;
    while (pos < flen && field[pos] != ',') ++pos;
    size_t plen = pos - start;
    if (pos < flen && field[pos] == ',') ++pos;
    if (plen == 0) continue;

    int step = 1;
    const char *part = field + start;
    const char *slash = (const char*)memchr(part, '/', plen);
    size_t rlen = plen;
    if (slash) {
      rlen = (size_t)(slash - part);
      step = atoi(slash + 1);
      if (step <= 0) continue;
    }
    int lo = min_v, hi = max_v;
    if (rlen == 1 && part[0] == '*') {
      lo = min_v; hi = max_v;
    } else {
      const char *dash = (const char*)memchr(part, '-', rlen);
      if (dash) {
        lo = atoi(part);
        hi = atoi(dash + 1);
      } else {
        lo = atoi(part);
        hi = slash ? max_v : lo;
      }
    }
    if (map7 && lo == 7) lo = 0;
    if (map7 && hi == 7) hi = 0;
    if (lo <= hi) {
      if (val >= lo && val <= hi && ((val - lo) % step == 0)) return true;
    } else if (map7) {
      if (val >= lo || val <= hi) return true;
    }
  }
  return false;
}

static bool ae_cron_match(const char *expr, const struct tm *t) {
  if (!expr || !t) return false;
  const char *fields[5];
  size_t flens[5];
  int nf = 0;
  const char *p = expr;
  while (*p && nf < 5) {
    while (*p == ' ' || *p == '\t') ++p;
    if (!*p) break;
    fields[nf] = p;
    while (*p && *p != ' ' && *p != '\t') ++p;
    flens[nf] = (size_t)(p - fields[nf]);
    nf++;
  }
  if (nf != 5) return false;
  return ae_cron_field_match(fields[0], flens[0], t->tm_min, 0, 59, false)
      && ae_cron_field_match(fields[1], flens[1], t->tm_hour, 0, 23, false)
      && ae_cron_field_match(fields[2], flens[2], t->tm_mday, 1, 31, false)
      && ae_cron_field_match(fields[3], flens[3], t->tm_mon + 1, 1, 12, false)
      && ae_cron_field_match(fields[4], flens[4], t->tm_wday, 0, 6, true);
}
"#;

const C_QUEUE_RUNTIME: &str = r#"
/* Durable SQLite / PostgreSQL background job queue runtime */
static pthread_mutex_t ae_queue_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t ae_job_seq = 0;
static bool ae_queue_dispatch(AeArena *arena, const char *topic, const char *payload, int64_t *max_retries_out, const char **err_out);

static const char *ae_queue_enqueue(AeArena *a, const char *topic, const char *payload) {
  uint64_t seq = __atomic_add_fetch(&ae_job_seq, 1, __ATOMIC_RELAXED);
  char idbuf[64];
  snprintf(idbuf, sizeof(idbuf), "job-%lld-%llu", (long long)ae_now_ms(), (unsigned long long)seq);
  const char *id = ae_arena_strdup(a, idbuf);
  const char *now = ae_i64_to_str(a, ae_now_ms());
  const char *vals[9] = { id, topic ? topic : "", payload ? payload : "", "pending", "0", "3", "", now, now };
  ae_db_exec_raw(
    a,
    "INSERT INTO \"onza:jobs\" (\"id\",\"topic\",\"payload\",\"status\",\"attempts\",\"max_attempts\",\"last_error\",\"created_at\",\"updated_at\") VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    9,
    vals
  );
  return id;
}

static int64_t ae_queue_count_status(AeArena *a, const char *status, const char *topic) {
  AeQuery q;
  if (topic && *topic) {
    const char *vals[2] = { status, topic };
    q = ae_db_query_raw(a, "SELECT COUNT(*) FROM \"onza:jobs\" WHERE \"status\"=$1 AND \"topic\"=$2", false, 2, vals);
  } else {
    const char *vals[1] = { status };
    q = ae_db_query_raw(a, "SELECT COUNT(*) FROM \"onza:jobs\" WHERE \"status\"=$1", false, 1, vals);
  }
  int64_t cnt = ae_db_next(&q) ? ae_db_int(&q, 0) : 0;
  ae_db_finish_raw(&q);
  return cnt;
}

static int64_t ae_queue_pending(AeArena *a, const char *topic) {
  return ae_queue_count_status(a, "pending", topic);
}

static int64_t ae_queue_dead_letters(AeArena *a, const char *topic) {
  return ae_queue_count_status(a, "dead", topic);
}

static bool ae_queue_retry(AeArena *a, const char *topic) {
  const char *now = ae_i64_to_str(a, ae_now_ms());
  int64_t n = 0;
  if (topic && *topic) {
    const char *vals[2] = { now, topic };
    n = ae_db_exec_raw(a, "UPDATE \"onza:jobs\" SET \"status\"='pending', \"attempts\"=0, \"last_error\"='', \"updated_at\"=$1 WHERE \"status\"='dead' AND \"topic\"=$2", 2, vals);
  } else {
    const char *vals[1] = { now };
    n = ae_db_exec_raw(a, "UPDATE \"onza:jobs\" SET \"status\"='pending', \"attempts\"=0, \"last_error\"='', \"updated_at\"=$1 WHERE \"status\"='dead'", 1, vals);
  }
  return n > 0;
}

/* The background thread has no request to fail. A rejected write is a failed attempt. */
static bool ae_queue_run(AeArena *a, const char *topic, const char *payload, int64_t *max_retries, const char **err) {
  if (ae_in_request) return ae_queue_dispatch(a, topic, payload, max_retries, err);
  if (setjmp(ae_request_exit)) {
    ae_tx_abort();
    ae_in_request = false;
    *err = "operation failed";
    return false;
  }
  ae_in_request = true;
  bool ok = ae_queue_dispatch(a, topic, payload, max_retries, err);
  ae_in_request = false;
  return ok;
}

static int64_t ae_queue_drain(AeArena *a, const char *topic) {
  int64_t processed = 0;
  for (int iter = 0; iter < 256; ++iter) {
    pthread_mutex_lock(&ae_queue_mu);
    AeQuery q;
    if (topic && *topic) {
      const char *vals[1] = { topic };
      q = ae_db_query_raw(a, "SELECT \"id\",\"topic\",\"payload\",\"attempts\",\"max_attempts\" FROM \"onza:jobs\" WHERE \"status\"='pending' AND \"topic\"=$1 ORDER BY \"created_at\" ASC LIMIT 1", false, 1, vals);
    } else {
      q = ae_db_query_raw(a, "SELECT \"id\",\"topic\",\"payload\",\"attempts\",\"max_attempts\" FROM \"onza:jobs\" WHERE \"status\"='pending' ORDER BY \"created_at\" ASC LIMIT 1", false, 0, NULL);
    }
    if (!ae_db_next(&q)) {
      ae_db_finish_raw(&q);
      pthread_mutex_unlock(&ae_queue_mu);
      break;
    }
    const char *jid = ae_arena_strdup(a, ae_db_text(&q, 0));
    const char *jtopic = ae_arena_strdup(a, ae_db_text(&q, 1));
    const char *jpayload = ae_arena_strdup(a, ae_db_text(&q, 2));
    int64_t attempts = ae_db_int(&q, 3);
    int64_t max_att = ae_db_int(&q, 4);
    ae_db_finish_raw(&q);

    const char *now0 = ae_i64_to_str(a, ae_now_ms());
    const char *claim_vals[2] = { now0, jid };
    ae_db_exec_raw(a, "UPDATE \"onza:jobs\" SET \"status\"='running', \"updated_at\"=$1 WHERE \"id\"=$2", 2, claim_vals);
    pthread_mutex_unlock(&ae_queue_mu);

    int64_t worker_max = max_att > 0 ? max_att : 3;
    const char *err = NULL;
    bool ok = ae_queue_run(a, jtopic, jpayload, &worker_max, &err);
    const char *now1 = ae_i64_to_str(a, ae_now_ms());
    if (ok) {
      const char *done_vals[3] = { ae_i64_to_str(a, attempts + 1), now1, jid };
      ae_db_exec_raw(a, "UPDATE \"onza:jobs\" SET \"status\"='done', \"attempts\"=$1, \"last_error\"='', \"updated_at\"=$2 WHERE \"id\"=$3", 3, done_vals);
      __atomic_fetch_add(&ae_stat_jobs_completed, 1, __ATOMIC_RELAXED);
    } else {
      int64_t next_att = attempts + 1;
      const char *next_status = next_att >= worker_max ? "dead" : "pending";
      const char *fail_vals[5] = { next_status, ae_i64_to_str(a, next_att), err ? err : "failed", now1, jid };
      ae_db_exec_raw(a, "UPDATE \"onza:jobs\" SET \"status\"=$1, \"attempts\"=$2, \"last_error\"=$3, \"updated_at\"=$4 WHERE \"id\"=$5", 5, fail_vals);
      if (next_att >= worker_max) __atomic_fetch_add(&ae_stat_jobs_dead, 1, __ATOMIC_RELAXED);
    }
    processed++;
  }
  return processed;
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
#define AE_HAS_QUEUE __C_HAS_QUEUE__
#define AE_HAS_WS __C_HAS_WS__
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

static size_t ae_max_req_bytes = 5u * 1024u * 1024u;
static int64_t ae_idle_timeout_ms = 30000LL;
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

static const char *ae_query_param(AeArena *a, const char *query, const char *key);
/* A field of the JSON body, or the query parameter with that name. */
static inline const char *ae_request_param(AeArena *a, const char *body, const char *query, const char *key) {
  const char *value = ae_json_field(a, body, key);
  return value ? value : ae_query_param(a, query, key);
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
  const char *content_type;
  size_t content_type_len;
  const char *x_filename;
  size_t x_filename_len;
  const char *ws_key;
  size_t ws_key_len;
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
        } else if (nlen == 12 && ae_strncaseeq(p, "content-type", 12) && vlen > 0) {
          out->content_type = v;
          out->content_type_len = vlen;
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
        } else if (nlen == 11 && ae_strncaseeq(p, "x-file-name", 11) && vlen > 0) {
          out->x_filename = v;
          out->x_filename_len = vlen;
        }
      } else if (c0 == 's') {
        if (nlen == 17 && ae_strncaseeq(p, "sec-websocket-key", 17) && vlen > 0 && vlen < 128) {
          out->ws_key = v;
          out->ws_key_len = vlen;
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
  bool is_head;
  bool accept_gzip;
  bool gzip_encoded;
  char req_id[64];
  size_t req_id_len;
  uint64_t dur_ns;
  size_t req_body_len;
  const char *req_ct;
  size_t req_ct_len;
  const char *req_fname;
  size_t req_fname_len;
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
  uint8_t raw[1152];
  size_t rlen = ae_b64url_decode(tok, blen, raw, sizeof(raw));
  if (rlen == 0) return;
  const char *id = ae_json_field(a, (const char*)raw, "id");
  const char *role = ae_json_field(a, (const char*)raw, "role");
  if (!id || !role || strlen(id) >= sizeof(u->id) || strlen(role) >= sizeof(u->role)) return;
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

static _Thread_local int64_t ae_tls_now_ms = 0;

#if AE_HAS_CACHE
#define AE_CACHE_SHARDS 64u
typedef struct {
  uint64_t hash;
  uint64_t db_gen;
  int64_t expires_at;
  char key[256];
  char *json;
  size_t json_len;
  size_t json_cap;
} AeCacheSlot;
static AeCacheSlot ae_cache_slots[256];
static pthread_mutex_t ae_cache_locks[AE_CACHE_SHARDS];
static void ae_cache_init(void) {
  for (size_t i = 0; i < AE_CACHE_SHARDS; ++i) pthread_mutex_init(&ae_cache_locks[i], NULL);
}

static uint64_t ae_fnv1a(const char *s) {
  uint64_t h = 14695981039346656037ULL;
  for (; *s; ++s) { h ^= (unsigned char)*s; h *= 1099511628211ULL; }
  return h;
}

static bool ae_cache_get(const char *key, uint64_t cur_gen, AeStrBuf *out) {
  uint64_t h = ae_fnv1a(key);
  int64_t now = ae_tls_now_ms ? ae_tls_now_ms : ae_now_ms();
  bool hit = false;
  pthread_mutex_t *mu = &ae_cache_locks[h & (AE_CACHE_SHARDS - 1u)];
  pthread_mutex_lock(mu);
  AeCacheSlot *s = &ae_cache_slots[h & 255u];
  if (s->json && s->hash == h && s->db_gen == cur_gen && now <= s->expires_at && strcmp(s->key, key) == 0) {
    ae_sb_puts(out, s->json, s->json_len);
    hit = true;
  }
  pthread_mutex_unlock(mu);
  return hit;
}

static void ae_cache_put(const char *key, const char *json, size_t len, int64_t ttl_secs, uint64_t db_gen) {
  if (len > 262144) return;
  uint64_t h = ae_fnv1a(key);
  int64_t exp = (ae_tls_now_ms ? ae_tls_now_ms : ae_now_ms()) + ttl_secs * 1000LL;
  pthread_mutex_t *mu = &ae_cache_locks[h & (AE_CACHE_SHARDS - 1u)];
  pthread_mutex_lock(mu);
  AeCacheSlot *s = &ae_cache_slots[h & 255u];
  if (s->json_cap < len + 1) {
    size_t ncap = s->json_cap ? s->json_cap * 2 : 1024;
    while (ncap < len + 1) ncap *= 2;
    char *nb = (char*)realloc(s->json, ncap);
    if (!nb) { pthread_mutex_unlock(mu); return; }
    s->json = nb;
    s->json_cap = ncap;
  }
  memcpy(s->json, json, len);
  s->json[len] = '\0';
  if (s->hash != h || strcmp(s->key, key) != 0) snprintf(s->key, sizeof(s->key), "%s", key);
  s->hash = h;
  s->db_gen = db_gen;
  s->expires_at = exp;
  s->json_len = len;
  pthread_mutex_unlock(mu);
}
#endif

__C_HOOK_HELPERS__

static const void *ae_memmem_local(const void *hay, size_t hlen, const void *needle, size_t nlen) {
  if (nlen == 0) return hay;
  if (hlen < nlen) return NULL;
  const unsigned char *h = (const unsigned char*)hay;
  const unsigned char *nd = (const unsigned char*)needle;
  for (size_t i = 0; i + nlen <= hlen; ++i) {
    if (h[i] == nd[0] && memcmp(h + i, nd, nlen) == 0) return h + i;
  }
  return NULL;
}

static const char *ae_mime_for_name(const char *name) {
  const char *dot = name ? strrchr(name, '.') : NULL;
  if (!dot) return "application/octet-stream";
  if (ae_strncaseeq(dot, ".png", 5)) return "image/png";
  if (ae_strncaseeq(dot, ".jpg", 5) || ae_strncaseeq(dot, ".jpeg", 6)) return "image/jpeg";
  if (ae_strncaseeq(dot, ".gif", 5)) return "image/gif";
  if (ae_strncaseeq(dot, ".webp", 6)) return "image/webp";
  if (ae_strncaseeq(dot, ".svg", 5)) return "image/svg+xml";
  if (ae_strncaseeq(dot, ".pdf", 5)) return "application/pdf";
  if (ae_strncaseeq(dot, ".txt", 5)) return "text/plain; charset=utf-8";
  if (ae_strncaseeq(dot, ".json", 6)) return "application/json; charset=utf-8";
  if (ae_strncaseeq(dot, ".csv", 5)) return "text/csv; charset=utf-8";
  if (ae_strncaseeq(dot, ".mp4", 5)) return "video/mp4";
  if (ae_strncaseeq(dot, ".mp3", 5)) return "audio/mpeg";
  return "application/octet-stream";
}

static void ae_mkdir_p(const char *dir) {
  char tmp[512];
  size_t len = strlen(dir);
  if (len == 0 || len >= sizeof(tmp)) return;
  memcpy(tmp, dir, len + 1);
  for (char *p = tmp + 1; *p; ++p) {
    if (*p == '/') {
      *p = '\0';
      mkdir(tmp, 0700);
      *p = '/';
    }
  }
  mkdir(tmp, 0700);
}

static const char *ae_upload_dir_for_req(AeArena *a, AeRespMeta *meta, int *err_status) {
  const char *base = getenv("ONZA_UPLOADS_DIR");
  if (!base || !*base) base = getenv("ORKALIO_UPLOADS_DIR");
  if (!base || !*base) base = getenv("AETHER_UPLOADS_DIR");
  if (!base || !*base) {
    const char *ddir = getenv("ONZA_DATA_DIR");
    if (!ddir || !*ddir) ddir = getenv("ORKALIO_DATA_DIR");
    if (!ddir || !*ddir) ddir = getenv("AETHER_DATA_DIR");
    if (!ddir || !*ddir) ddir = ".onza-data";
    base = ae_str_cat(a, ddir, "/uploads");
  }
  const char *acc = getenv("ONZA_UPLOAD_ACCESS");
  if (!acc || !*acc) acc = getenv("ORKALIO_UPLOAD_ACCESS");
  if (!acc || !*acc) acc = getenv("AETHER_UPLOAD_ACCESS");
  bool is_priv = (acc && strcmp(acc, "private") == 0);
  if (!is_priv) return base;
  meta->cache_control = "private, no-store";
  if (!ae_tls_user.valid || !ae_tls_user.id[0]) {
    *err_status = 401;
    return NULL;
  }
  uint8_t digest[32];
  ae_sha256((const uint8_t*)ae_tls_user.id, strlen(ae_tls_user.id), digest);
  char hex[65];
  static const char hx[] = "0123456789abcdef";
  for (int i = 0; i < 32; ++i) { hex[i * 2] = hx[digest[i] >> 4]; hex[i * 2 + 1] = hx[digest[i] & 15]; }
  hex[64] = '\0';
  return ae_str_cat(a, ae_str_cat(a, base, "/.private/"), hex);
}

static int ae_handle_upload(AeArena *a, const char *query, const char *body, AeRespMeta *meta, AeStrBuf *out) {
  int err_status = 0;
  const char *dir = ae_upload_dir_for_req(a, meta, &err_status);
  if (!dir) {
    ae_sb_puts(out, "{\"error\":\"Sign in to access files\"}", 35);
    return err_status ? err_status : 401;
  }
  const char *data = body;
  size_t data_len = meta->req_body_len;
  const char *raw_name = ae_query_param(a, query, "filename");
  if (!raw_name && meta->req_fname && meta->req_fname_len > 0) {
    char *fn = (char*)ae_arena_alloc(a, meta->req_fname_len + 1);
    memcpy(fn, meta->req_fname, meta->req_fname_len);
    fn[meta->req_fname_len] = '\0';
    raw_name = fn;
  }
  const char *part_ct = NULL;
  if (meta->req_ct && meta->req_ct_len > 19 && ae_strncaseeq(meta->req_ct, "multipart/form-data", 19)) {
    const char *bpos = (const char*)ae_memmem_local(meta->req_ct, meta->req_ct_len, "boundary=", 9);
    if (bpos) {
      bpos += 9;
      const char *bend = meta->req_ct + meta->req_ct_len;
      if (bpos < bend && *bpos == '"') bpos++;
      const char *be = bpos;
      while (be < bend && *be != ';' && *be != '"' && *be != ' ') ++be;
      size_t blen = (size_t)(be - bpos);
      if (blen > 0 && blen < 120) {
        char marker[128];
        marker[0] = '-'; marker[1] = '-';
        memcpy(marker + 2, bpos, blen);
        size_t mlen = blen + 2;
        const char *p = (const char*)ae_memmem_local(body, meta->req_body_len, marker, mlen);
        while (p) {
          size_t off = (size_t)(p - body) + mlen;
          if (off + 2 <= meta->req_body_len && body[off] == '-' && body[off + 1] == '-') break;
          const char *hend = (const char*)ae_memmem_local(body + off, meta->req_body_len - off, "\r\n\r\n", 4);
          if (!hend) break;
          size_t hlen = (size_t)(hend - (body + off));
          const char *dstart = hend + 4;
          size_t rem = meta->req_body_len - (size_t)(dstart - body);
          const char *nextm = (const char*)ae_memmem_local(dstart, rem, marker, mlen);
          size_t dlen = nextm ? (size_t)(nextm - dstart) : rem;
          if (dlen >= 2 && dstart[dlen - 2] == '\r' && dstart[dlen - 1] == '\n') dlen -= 2;
          const char *fnm = (const char*)ae_memmem_local(body + off, hlen, "filename=\"", 10);
          if (fnm) {
            fnm += 10;
            const char *fne = (const char*)memchr(fnm, '"', (size_t)((body + off + hlen) - fnm));
            if (fne && fne > fnm) {
              size_t flen = (size_t)(fne - fnm);
              char *fn = (char*)ae_arena_alloc(a, flen + 1);
              memcpy(fn, fnm, flen);
              fn[flen] = '\0';
              raw_name = fn;
            }
            data = dstart;
            data_len = dlen;
            break;
          }
          p = nextm;
        }
      }
    }
  }
  if (!raw_name || !*raw_name) raw_name = "upload.bin";
  const char *slash = strrchr(raw_name, '/');
  if (slash) raw_name = slash + 1;
  const char *bslash = strrchr(raw_name, '\\');
  if (bslash) raw_name = bslash + 1;
  char safe[84];
  size_t si = 0;
  for (size_t i = 0; raw_name[i] && si < 80; ++i) {
    unsigned char ch = (unsigned char)raw_name[i];
    if (isalnum(ch) || ch == '.' || ch == '_' || ch == '-') {
      if (ch == '.' && si > 0 && safe[si - 1] == '.') safe[si++] = '_';
      else safe[si++] = (char)ch;
    } else {
      safe[si++] = '_';
    }
  }
  safe[si] = '\0';
  if (si == 0 || strcmp(safe, ".") == 0 || strcmp(safe, "..") == 0) snprintf(safe, sizeof(safe), "upload.bin");

  uint8_t hash[32];
  ae_sha256((const uint8_t*)data, data_len, hash);
  char hhex[17];
  static const char hx[] = "0123456789abcdef";
  for (int i = 0; i < 8; ++i) { hhex[i * 2] = hx[hash[i] >> 4]; hhex[i * 2 + 1] = hx[hash[i] & 15]; }
  hhex[16] = '\0';

  const char *key = ae_str_cat(a, ae_str_cat(a, hhex, "-"), safe);
  ae_mkdir_p(dir);
  const char *full_path = ae_str_cat(a, ae_str_cat(a, dir, "/"), key);
  FILE *fp = fopen(full_path, "wb");
  if (!fp) {
    ae_sb_puts(out, "{\"error\":\"Failed to persist uploaded file\"}", 43);
    return 500;
  }
  if (data_len > 0 && fwrite(data, 1, data_len, fp) != data_len) {
    fclose(fp);
    ae_sb_puts(out, "{\"error\":\"Failed to write uploaded bytes\"}", 42);
    return 500;
  }
  fclose(fp);
  const char *mime = part_ct ? part_ct : ae_mime_for_name(safe);
  const char *url = ae_str_cat(a, "/_onza/files/", key);
  ae_sb_puts(out, "{\"ok\":true,\"id\":", 16);
  ae_sb_json_str(out, key);
  ae_sb_puts(out, ",\"filename\":", 12);
  ae_sb_json_str(out, safe);
  ae_sb_puts(out, ",\"url\":", 7);
  ae_sb_json_str(out, url);
  ae_sb_puts(out, ",\"size\":", 8);
  ae_sb_u64(out, (uint64_t)data_len);
  ae_sb_puts(out, ",\"content_type\":", 16);
  ae_sb_json_str(out, mime);
  ae_sb_putc(out, '}');
  return 200;
}

static int ae_handle_file_download(AeArena *a, const char *raw_key, AeRespMeta *meta, AeStrBuf *out) {
  int err_status = 0;
  const char *dir = ae_upload_dir_for_req(a, meta, &err_status);
  if (!dir) {
    ae_sb_puts(out, "{\"error\":\"Sign in to access files\"}", 35);
    return err_status ? err_status : 401;
  }
  const char *key = ae_url_decode(a, raw_key ? raw_key : "");
  if (!key[0] || strchr(key, '/') || strchr(key, '\\') || strstr(key, "..")) {
    ae_sb_puts(out, "{\"error\":\"Invalid file key\"}", 28);
    return 400;
  }
  const char *full_path = ae_str_cat(a, ae_str_cat(a, dir, "/"), key);
  FILE *fp = fopen(full_path, "rb");
  if (!fp) {
    ae_sb_puts(out, "{\"error\":\"File not found\"}", 26);
    return 404;
  }
  if (fseek(fp, 0, SEEK_END) != 0) { fclose(fp); return 500; }
  long sz = ftell(fp);
  if (sz < 0 || (size_t)sz > ae_max_req_bytes * 2u) { fclose(fp); return 413; }
  rewind(fp);
  if (sz > 0) {
    char *buf = (char*)malloc((size_t)sz);
    if (!buf) { fclose(fp); return 500; }
    size_t got = fread(buf, 1, (size_t)sz, fp);
    ae_sb_puts(out, buf, got);
    free(buf);
  }
  fclose(fp);
  meta->content_type = ae_mime_for_name(key);
  return 200;
}

static inline int ae_dispatch(AeArena *arena, const char *method, char *raw_path, const char *body, AeRespMeta *meta, AeStrBuf *out) {
  if (strcmp(method, "OPTIONS") == 0) return 204;
__C_FAILURE_GUARD__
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
    if (strcmp(path, "/_aether/health") == 0 || strcmp(path, "/_orkalio/health") == 0 || strcmp(path, "/_onza/health") == 0) {
#define AE_SB_LIT(b, s) ae_sb_puts((b), (s), sizeof(s) - 1)
      const char *deep_v = ae_query_param(arena, query, "deep");
      bool deep = deep_v && (strcmp(deep_v, "1") == 0 || strcmp(deep_v, "true") == 0);
      bool healthy = true;
      AE_SB_LIT(out, "{\"ok\":");
      size_t ok_pos = out->len;
      AE_SB_LIT(out, "true,\"runtime\":\"onza-native-c11\"");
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
    if (strcmp(path, "/_aether/openapi.json") == 0 || strcmp(path, "/_orkalio/openapi.json") == 0 || strcmp(path, "/_onza/openapi.json") == 0) {
      ae_serve_gz(&ae_openapi_asset, meta);
      return 200;
    }
    if (strcmp(path, "/_aether/metrics") == 0 || strcmp(path, "/_orkalio/metrics") == 0 || strcmp(path, "/_onza/metrics") == 0) {
      char mbuf[512];
      int mn = snprintf(mbuf, sizeof(mbuf),
        "{\"runtime\":\"onza-native-c11\",\"http_requests_total\":%llu,\"http_errors_total\":%llu,\"cache_hits_total\":%llu,\"cache_misses_total\":%llu,\"rate_limited_total\":%llu,\"db_writes_total\":%llu,\"idle_closed_total\":%llu}",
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
    if (strcmp(method, "GET") == 0 && (strcmp(path, "/_onza/queues") == 0 || strcmp(path, "/_aether/queues") == 0 || strcmp(path, "/_orkalio/queues") == 0)) {
#if AE_HAS_QUEUE
      int64_t q_pend = ae_queue_pending(arena, NULL);
      int64_t q_dead = ae_queue_dead_letters(arena, NULL);
#else
      int64_t q_pend = 0;
      int64_t q_dead = 0;
#endif
      char qbuf[256];
      int qn = snprintf(qbuf, sizeof(qbuf),
        "{\"ok\":true,\"pending\":%lld,\"dead_letters\":%lld,\"completed\":%llu,\"workers\":",
        (long long)q_pend, (long long)q_dead,
        (unsigned long long)__atomic_load_n(&ae_stat_jobs_completed, __ATOMIC_RELAXED));
      ae_sb_puts(out, qbuf, (size_t)qn);
      const char *wt = __C_WORKER_TOPICS__;
      ae_sb_puts(out, wt, strlen(wt));
      ae_sb_putc(out, '}');
      return 200;
    }
    if (strcmp(method, "POST") == 0 && (strcmp(path, "/_onza/upload") == 0 || strcmp(path, "/_aether/upload") == 0 || strcmp(path, "/_orkalio/upload") == 0)) {
      return ae_handle_upload(arena, query, body, meta, out);
    }
#if AE_HAS_WS
    if (strcmp(method, "GET") == 0 && (strcmp(path, "/_onza/ws/stats") == 0 || strcmp(path, "/_aether/ws/stats") == 0 || strcmp(path, "/_orkalio/ws/stats") == 0)) {
      const char *ch_filter = ae_query_param(arena, query, "channel");
      ae_ws_stats_json(out, ch_filter);
      return 200;
    }
    if (strcmp(method, "POST") == 0 && (strcmp(path, "/_onza/ws/publish") == 0 || strcmp(path, "/_aether/ws/publish") == 0 || strcmp(path, "/_orkalio/ws/publish") == 0)) {
      const char *ch = ae_json_field(arena, body, "channel");
      const char *pl = ae_json_field(arena, body, "payload");
      int64_t rec = ae_ws_broadcast(ch ? ch : "default", pl ? pl : "");
      ae_sb_puts(out, "{\"ok\":true,\"recipients\":", 24);
      ae_sb_i64(out, rec);
      ae_sb_putc(out, '}');
      return 200;
    }
#endif
    if (strcmp(method, "GET") == 0) {
      const char *fkey = NULL;
      if (strncmp(path, "/_onza/files/", 13) == 0) fkey = path + 13;
      else if (strncmp(path, "/_onza/uploads/", 15) == 0) fkey = path + 15;
      else if (strncmp(path, "/_aether/files/", 15) == 0) fkey = path + 15;
      else if (strncmp(path, "/_orkalio/files/", 16) == 0) fkey = path + 16;
      if (fkey) return ae_handle_file_download(arena, fkey, meta, out);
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
    ae_sb_puts(resp, "X-Onza-Cache: ", 14);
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
  for (size_t hi = 0; hi < ae_tls_http.res_hdrs_len; ++hi) {
    ae_sb_puts(resp, ae_tls_http.res_hdrs[hi].k, strlen(ae_tls_http.res_hdrs[hi].k));
    ae_sb_puts(resp, ": ", 2);
    ae_sb_puts(resp, ae_tls_http.res_hdrs[hi].v, strlen(ae_tls_http.res_hdrs[hi].v));
    ae_sb_puts(resp, "\r\n", 2);
  }
  for (size_t ci = 0; ci < ae_tls_http.cookies_len; ++ci) {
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
  if (body_len > 0 && !meta->is_head) ae_sb_puts(resp, body_ptr, body_len);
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
  bool closing;
  bool is_sse;
  uint64_t sse_gen;
  bool is_ws;
  char ws_channel[64];
  uint64_t ws_seq;
  char *rbuf;
  size_t rlen;
  size_t rcap;
  char rbuf_inline[1536];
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
  int sse_count;
  int ws_count;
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
  c->closing = false;
  c->is_sse = false;
  c->sse_gen = 0;
  c->is_ws = false;
  c->ws_channel[0] = '\0';
  c->ws_seq = 0;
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
  if (c->is_sse) {
    c->is_sse = false;
    if (w->sse_count > 0) w->sse_count--;
  }
#if AE_HAS_WS
  if (c->is_ws) {
    c->is_ws = false;
    if (w->ws_count > 0) w->ws_count--;
    ae_ws_room_delta(c->ws_channel, -1);
  }
#endif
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

    if (strcmp(req, "GET") == 0
        && (strcmp(tstart, "/_aether/events") == 0 || strncmp(tstart, "/_aether/events?", 16) == 0
            || strcmp(tstart, "/_orkalio/events") == 0 || strncmp(tstart, "/_orkalio/events?", 17) == 0
            || strcmp(tstart, "/_onza/events") == 0 || strncmp(tstart, "/_onza/events?", 14) == 0)) {
      static const char sse_hdr[] =
        "HTTP/1.1 200 OK\r\n"
        "Content-Type: text/event-stream; charset=utf-8\r\n"
        "Cache-Control: no-cache, no-transform\r\n"
        "Connection: keep-alive\r\n"
        "X-Accel-Buffering: no\r\n"
        "Access-Control-Allow-Origin: *\r\n\r\n"
        ": connected\n\n";
      ae_sb_puts(resp_out, sse_hdr, sizeof(sse_hdr) - 1);
      if (!c->is_sse) {
        c->is_sse = true;
        c->sse_gen = __atomic_load_n(&ae_db_write_gen, __ATOMIC_RELAXED);
        pthread_mutex_lock(&w->mu);
        w->sse_count++;
        pthread_mutex_unlock(&w->mu);
      }
      req[total] = saved_ch;
      consumed += total;
      break;
    }
#if AE_HAS_WS
    if (strcmp(req, "GET") == 0 && ph.ws_key_len > 0
        && (strcmp(tstart, "/_aether/ws") == 0 || strncmp(tstart, "/_aether/ws?", 12) == 0
            || strcmp(tstart, "/_orkalio/ws") == 0 || strncmp(tstart, "/_orkalio/ws?", 13) == 0
            || strcmp(tstart, "/_onza/ws") == 0 || strncmp(tstart, "/_onza/ws?", 10) == 0)) {
      char key_cat[192];
      size_t klen = ph.ws_key_len < 120 ? ph.ws_key_len : 120;
      memcpy(key_cat, ph.ws_key, klen);
      memcpy(key_cat + klen, "258EAFA5-E914-47DA-95CA-C5AB0DC85B11", 36);
      uint8_t sha[20];
      ae_sha1((const uint8_t*)key_cat, klen + 36, sha);
      char accept[64];
      size_t alen = ae_b64_std(sha, 20, accept);
      ae_sb_puts(resp_out, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ", 97);
      ae_sb_puts(resp_out, accept, alen);
      ae_sb_puts(resp_out, "\r\n\r\n", 4);
      const char *qmark = strchr(tstart, '?');
      const char *ch_param = qmark ? ae_query_param(arena, qmark + 1, "channel") : NULL;
      snprintf(c->ws_channel, sizeof(c->ws_channel), "%s", (ch_param && *ch_param) ? ch_param : "default");
      c->is_ws = true;
      c->ws_seq = __atomic_load_n(&ae_ws_seq, __ATOMIC_ACQUIRE);
      pthread_mutex_lock(&w->mu);
      w->ws_count++;
      pthread_mutex_unlock(&w->mu);
      ae_ws_room_delta(c->ws_channel, 1);
      req[total] = saved_ch;
      consumed += total;
      break;
    }
#endif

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
    meta.req_body_len = content_len;
    meta.req_ct = ph.content_type;
    meta.req_ct_len = ph.content_type_len;
    meta.req_fname = ph.x_filename;
    meta.req_fname_len = ph.x_filename_len;
    uint64_t rseq = __atomic_fetch_add(&ae_stat_requests, 1, __ATOMIC_RELAXED) + 1;
    if (ph.req_id_len > 0) {
      memcpy(meta.req_id, ph.req_id, ph.req_id_len);
      meta.req_id[ph.req_id_len] = '\0';
      meta.req_id_len = ph.req_id_len;
    } else {
      meta.req_id_len = ae_fmt_req_id(meta.req_id, rseq);
    }
    struct timespec rt0, rt1;
    clock_gettime(CLOCK_MONOTONIC, &rt0);
    const char *dispatch_method = req;
    if (strcmp(req, "HEAD") == 0) {
      meta.is_head = true;
      dispatch_method = "GET";
    }
    int status = ae_dispatch(arena, dispatch_method, tstart, body, &meta, json_out);
    ae_in_request = false;
    clock_gettime(CLOCK_MONOTONIC, &rt1);
    int64_t dsec = (int64_t)(rt1.tv_sec - rt0.tv_sec);
    int64_t dnsec = (int64_t)(rt1.tv_nsec - rt0.tv_nsec);
    int64_t total_ns = dsec * 1000000000LL + dnsec;
    meta.dur_ns = total_ns > 0 ? (uint64_t)total_ns : 0u;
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
    if (cur->is_sse || cur->is_ws) {
      cur = next;
      continue;
    }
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

#define AE_EVENT_BATCH 256

static inline void ae_flush_sse(AeWorker *w, int64_t now_ms) {
  if (w->sse_count <= 0) return;
  uint64_t cur_gen = __atomic_load_n(&ae_db_write_gen, __ATOMIC_RELAXED);
  AeConn *targets[AE_EVENT_BATCH];
  uint8_t kinds[AE_EVENT_BATCH]; /* 1 = change event, 2 = heartbeat ping */
  int n = 0;
  pthread_mutex_lock(&w->mu);
  for (AeConn *c = w->head; c && n < AE_EVENT_BATCH; c = c->next) {
    if (!c->is_sse || c->closing) continue;
    if (c->sse_gen != cur_gen) {
      c->sse_gen = cur_gen;
      c->last_active_ms = now_ms;
      targets[n] = c;
      kinds[n++] = 1;
    } else if ((now_ms - c->last_active_ms) >= 15000) {
      c->last_active_ms = now_ms;
      targets[n] = c;
      kinds[n++] = 2;
    }
  }
  pthread_mutex_unlock(&w->mu);
  if (n == 0) return;
  char evbuf[96];
  int evlen = snprintf(evbuf, sizeof(evbuf), "event: change\ndata: {\"gen\":%llu}\n\n", (unsigned long long)cur_gen);
  static const char ping[] = ": ping\n\n";
  for (int i = 0; i < n; ++i) {
    AeConn *c = targets[i];
    bool ok = kinds[i] == 1
      ? ae_conn_enqueue(w, c, evbuf, (size_t)evlen)
      : ae_conn_enqueue(w, c, ping, sizeof(ping) - 1);
    if (!ok) ae_conn_close(w, c);
  }
}

#if AE_HAS_WS
static inline void ae_flush_ws(AeWorker *w) {
  if (w->ws_count <= 0) return;
  uint64_t cur_seq = __atomic_load_n(&ae_ws_seq, __ATOMIC_ACQUIRE);
  AeConn *targets[AE_EVENT_BATCH];
  int n = 0;
  pthread_mutex_lock(&w->mu);
  for (AeConn *c = w->head; c && n < AE_EVENT_BATCH; c = c->next) {
    if (!c->is_ws || c->closing || c->ws_seq >= cur_seq) continue;
    targets[n++] = c;
  }
  pthread_mutex_unlock(&w->mu);
  if (n == 0) return;
  AeStrBuf frame;
  ae_sb_init(&frame, 256);
  for (int i = 0; i < n; ++i) {
    AeConn *c = targets[i];
    uint64_t start = c->ws_seq + 1;
    if (cur_seq > AE_WS_RING_CAP && start <= cur_seq - AE_WS_RING_CAP) {
      start = cur_seq - AE_WS_RING_CAP + 1;
    }
    bool alive = true;
    for (uint64_t s = start; s <= cur_seq; ++s) {
      frame.len = 0;
      pthread_mutex_lock(&ae_ws_mu);
      AeWsMsg *m = &ae_ws_ring[s % AE_WS_RING_CAP];
      if (m->seq == s && m->frame_json && strcmp(m->channel, c->ws_channel) == 0) {
        ae_ws_encode_frame(&frame, 0x1, m->frame_json, m->frame_len);
      }
      pthread_mutex_unlock(&ae_ws_mu);
      if (frame.len > 0 && !ae_conn_enqueue(w, c, frame.data, frame.len)) {
        alive = false;
        break;
      }
    }
    c->ws_seq = cur_seq;
    if (!alive) ae_conn_close(w, c);
  }
  free(frame.data);
}

static inline bool ae_ws_read(AeWorker *w, AeConn *c, AeArena *arena) {
  for (int batch = 0; batch < 8; ++batch) {
    if (c->rlen + 1 >= c->rcap && !ae_conn_grow_read(c, c->rlen + 256)) return false;
    size_t space = c->rcap - 1 - c->rlen;
    ssize_t n = recv(c->fd, c->rbuf + c->rlen, space, 0);
    if (n < 0) {
      if (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR) break;
      return false;
    }
    if (n == 0) return false;
    c->rlen += (size_t)n;
    if ((size_t)n < space) break;
  }
  size_t off = 0;
  while (c->rlen - off >= 2) {
    const uint8_t *b = (const uint8_t*)(c->rbuf + off);
    uint8_t opcode = b[0] & 0x0Fu;
    bool masked = (b[1] & 0x80u) != 0;
    uint64_t plen = b[1] & 0x7Fu;
    size_t hdr = 2;
    if (plen == 126u) {
      if (c->rlen - off < 4) break;
      plen = ((uint64_t)b[2] << 8) | (uint64_t)b[3];
      hdr = 4;
    } else if (plen == 127u) {
      if (c->rlen - off < 10) break;
      plen = 0;
      for (int k = 0; k < 8; ++k) plen = (plen << 8) | (uint64_t)b[2 + k];
      hdr = 10;
    }
    if (plen > ae_max_req_bytes) return false;
    size_t need = hdr + (masked ? 4u : 0u) + (size_t)plen;
    if (c->rlen - off < need) break;
    uint8_t mask[4] = {0, 0, 0, 0};
    if (masked) memcpy(mask, b + hdr, 4);
    const uint8_t *src = b + hdr + (masked ? 4u : 0u);
    char *msg = (char*)ae_arena_alloc(arena, (size_t)plen + 1);
    for (size_t k = 0; k < (size_t)plen; ++k) {
      msg[k] = (char)(masked ? (src[k] ^ mask[k & 3u]) : src[k]);
    }
    msg[plen] = '\0';
    off += need;
    if (opcode == 0x8u) {
      uint8_t close_f[2] = { 0x88u, 0x00u };
      (void)ae_conn_enqueue(w, c, (const char*)close_f, 2);
      c->close_after_write = true;
      return false;
    } else if (opcode == 0x9u) {
      AeStrBuf pong;
      ae_sb_init(&pong, (size_t)plen + 16);
      ae_ws_encode_frame(&pong, 0xAu, msg, (size_t)plen);
      bool ok = ae_conn_enqueue(w, c, pong.data, pong.len);
      free(pong.data);
      if (!ok) return false;
    } else if (opcode == 0x1u) {
      const char *ch = c->ws_channel;
      const char *pl = msg;
      if (msg[0] == '{') {
        const char *jp = ae_json_field(arena, msg, "payload");
        if (jp) {
          pl = jp;
          const char *jc = ae_json_field(arena, msg, "channel");
          if (jc && *jc) ch = jc;
        }
      }
      ae_ws_broadcast(ch, pl);
      ae_flush_ws(w);
    }
  }
  if (off > 0) {
    if (c->rlen > off) memmove(c->rbuf, c->rbuf + off, c->rlen - off);
    c->rlen -= off;
  }
  return true;
}
#endif

/* Both pollers are level triggered. A short read needs no second syscall
   to discover EAGAIN. Limit a constantly ready pipeline to a fair turn. */
static inline bool ae_conn_read(AeWorker *w, AeConn *c, AeArena *arena, AeStrBuf *json, AeStrBuf *resp) {
#if AE_HAS_WS
  if (c->is_ws) {
    ae_arena_reset(arena);
    return ae_ws_read(w, c, arena);
  }
#endif
  if (c->is_sse) {
    char discard[128];
    ssize_t n = recv(c->fd, discard, sizeof(discard), 0);
    if (n < 0) return errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR;
    return n > 0;
  }
  for (int batch = 0; batch < 8 && !c->close_after_write; ++batch) {
    if (c->rlen + 1 >= c->rcap && !ae_conn_grow_read(c, c->rlen + 2)) return false;
    size_t space = c->rcap - 1 - c->rlen;
    ssize_t n = recv(c->fd, c->rbuf + c->rlen, space, 0);
    if (n < 0) return errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR;
    if (!n) { c->close_after_write = true; break; }
    c->rlen += (size_t)n;
    if (!ae_process_conn(w, c, arena, json, resp)) return false;
    if ((size_t)n < space) break;
  }
  return !c->close_after_write || c->wlen != 0;
}

static void *ae_reactor_worker(void *arg) {
  AeWorker *w = (AeWorker*)arg;
#if AE_HAS_DB
  if (w->id == 0) (void)ae_db_reader();
#endif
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
  struct kevent events[AE_EVENT_BATCH];
  AeConn *closed[AE_EVENT_BATCH];
  struct timespec ts;
  ts.tv_sec = (time_t)(tick_ms / 1000);
  ts.tv_nsec = (long)((tick_ms % 1000) * 1000000L);
  struct timespec sse_ts;
  sse_ts.tv_sec = 0;
  sse_ts.tv_nsec = 20000000L;
  for (;;) {
    int nev = kevent(w->evfd, NULL, 0, events, AE_EVENT_BATCH, (w->sse_count > 0 || w->ws_count > 0) ? &sse_ts : &ts);
    int nclosed = 0;
    int64_t now = ae_now_ms();
    ae_tls_now_ms = now;
    for (int i = 0; i < nev; ++i) {
      AeConn *c = (AeConn*)events[i].udata;
      if (!c || c->closing) continue;
      c->last_active_ms = now;
      bool dead = (events[i].flags & EV_ERROR) != 0;
      if (events[i].filter == EVFILT_WRITE) {
        if (!ae_conn_flush_write(w, c)) dead = true;
        if (c->close_after_write && c->wlen == 0) dead = true;
      } else if (events[i].filter == EVFILT_READ) {
        if (!ae_conn_read(w, c, &arena, &json_out, &resp_out)) dead = true;
      }
      /* Read and write filters can both reference this connection in one batch. */
      if (dead) { c->closing = true; closed[nclosed++] = c; }
    }
    for (int i = 0; i < nclosed; ++i) ae_conn_close(w, closed[i]);
    if (w->sse_count > 0) ae_flush_sse(w, now);
#if AE_HAS_WS
    if (w->ws_count > 0) ae_flush_ws(w);
#endif
    if ((now - last_sweep) >= tick_ms) {
      ae_sweep_idle(w, now);
      last_sweep = now;
    }
  }
#elif defined(AE_USE_EPOLL)
  struct epoll_event events[AE_EVENT_BATCH];
  int one = 1;
  for (;;) {
    int nev = epoll_wait(w->evfd, events, AE_EVENT_BATCH, (w->sse_count > 0 || w->ws_count > 0) ? 20 : (int)tick_ms);
    int64_t now = ae_now_ms();
    ae_tls_now_ms = now;
    for (int i = 0; i < nev; ++i) {
      AeConn *c = (AeConn*)events[i].data.ptr;
      if (!c) {
        /* Per-worker SO_REUSEPORT non-blocking accept loop */
        for (int accepted = 0; accepted < AE_EVENT_BATCH; ++accepted) {
          struct sockaddr_in peer;
          socklen_t plen = sizeof(peer);
          int cfd = accept4(w->listen_fd, (struct sockaddr*)&peer, &plen, SOCK_NONBLOCK | SOCK_CLOEXEC);
          if (cfd < 0) {
            if (errno == EINTR || errno == ECONNABORTED) continue;
            break;
          }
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
      c->last_active_ms = now;
      bool dead = (events[i].events & (EPOLLERR | EPOLLHUP)) != 0;
      if (!dead && (events[i].events & EPOLLOUT)) {
        if (!ae_conn_flush_write(w, c)) dead = true;
        if (c->close_after_write && c->wlen == 0) dead = true;
      }
      if (!dead && (events[i].events & EPOLLIN)) {
        if (!ae_conn_read(w, c, &arena, &json_out, &resp_out)) dead = true;
      }
      if (dead) ae_conn_close(w, c);
    }
    if (w->sse_count > 0) ae_flush_sse(w, now);
#if AE_HAS_WS
    if (w->ws_count > 0) ae_flush_ws(w);
#endif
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
#if AE_HAS_CACHE
  ae_cache_init();
#endif
  const char *idle_s = getenv("ONZA_IDLE_TIMEOUT_MS");
  if (!idle_s || !*idle_s) idle_s = getenv("ORKALIO_IDLE_TIMEOUT_MS");
  if (idle_s && atoll(idle_s) >= 100) ae_idle_timeout_ms = (int64_t)atoll(idle_s);
  const char *maxb_s = getenv("ONZA_MAX_BODY_BYTES");
  if (!maxb_s || !*maxb_s) maxb_s = getenv("ORKALIO_MAX_BODY_BYTES");
  if (maxb_s && atoll(maxb_s) >= 1024) ae_max_req_bytes = (size_t)atoll(maxb_s);
  const char *log_s = getenv("ONZA_LOG");
  if (!log_s || !*log_s) log_s = getenv("ORKALIO_LOG");
  if (!log_s || !*log_s) log_s = getenv("AETHER_LOG");
  if (log_s && strcmp(log_s, "json") == 0) ae_log_json = true;

__C_DB_INIT____C_BG_START__  const char *host = getenv("ONZA_HOST");
  if (!host || !*host) host = getenv("ORKALIO_HOST");
  if (!host || !*host) host = "127.0.0.1";
  const char *port_s = getenv("PORT");
  int port = (port_s && *port_s) ? atoi(port_s) : 3000;

  long ncpu = sysconf(_SC_NPROCESSORS_ONLN);
  int nworkers = (ncpu > 0 && ncpu <= 16) ? (int)ncpu : (ncpu > 16 ? 16 : 4);
  const char *w_env = getenv("ONZA_WORKERS");
  if (!w_env || !*w_env) w_env = getenv("ORKALIO_WORKERS");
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
    printf("[onza-native-c11] Listening at http://%s:%d (%d SO_REUSEPORT epoll workers)\n", host, bound_port, nworkers);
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
    printf("[onza-native-c11] Listening at http://%s:%d (%d epoll workers)\n", host, bound_port, nworkers);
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
  int bound_port = port;
  int srv = ae_bind_listener(host, port, false, false, &bound_port);
  if (srv < 0) { perror("bind/listen"); return 1; }
  for (int i = 0; i < nworkers; ++i) {
    workers[i].id = i;
    pthread_mutex_init(&workers[i].mu, NULL);
    workers[i].evfd = kqueue();
    workers[i].listen_fd = -1;
    pthread_t th;
    pthread_create(&th, NULL, ae_reactor_worker, &workers[i]);
    pthread_detach(th);
  }
  printf("[onza-native-c11] Listening at http://%s:%d (%d kqueue reactor workers)\n", host, bound_port, nworkers);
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
