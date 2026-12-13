//! Ultralight C11 + LLVM (`clang -O3`) native backend (`--target c`).
//!
//! Features:
//! - Linear per-request bump arena allocator (`AeArena`): 1-cycle reset, zero GC pauses.
//! - Auto-vectorizable SIMD loops (`restrict`, `-O3`, NEON/AVX2 on host CPU).
//! - Multi-threaded POSIX HTTP/1.1 keep-alive server (`pthreads`, `TCP_NODELAY`, `SO_REUSEPORT`)
//!   with compiled JSON writers for `service` programs (`@get`/`@post`/`@put`/`@patch`/`@delete`).
//! - Standalone ~35 KB CLI binaries for pure `fn main()` console/compute programs.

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

const C_LIMIT: &str = "C backend supports pure console programs and stateless HTTP services with Int, Float, Bool, String, List<Int>/List<Float>, model, loops, and JSON. Use --target server or --target console for full runtime features.";

#[derive(Clone, Debug, PartialEq, Eq)]
enum CTy {
    Int,
    Float,
    Bool,
    Str,
    Void,
    ListInt,
    ListFloat,
    Model(String),
}

impl CTy {
    fn c_type(&self) -> String {
        match self {
            CTy::Int => "int64_t".into(),
            CTy::Float => "double".into(),
            CTy::Bool => "bool".into(),
            CTy::Str => "const char*".into(),
            CTy::Void => "void".into(),
            CTy::ListInt => "AeListI64".into(),
            CTy::ListFloat => "AeListF64".into(),
            CTy::Model(n) => format!("M_{n}"),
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
            _ => Err(C_LIMIT),
        },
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

    for item in &program.items {
        match item {
            Item::Model(m) => {
                models.insert(m.name.as_str(), m);
                model_order.push(m);
            }
            Item::Service(s) => {
                if s.methods.iter().any(|m| {
                    !m.uses.is_empty()
                        || !m.requires.is_empty()
                        || !m.ensures.is_empty()
                        || !m.type_params.is_empty()
                        || m.schedule.is_some()
                        || m.worker_topic.is_some()
                }) {
                    return Err(C_LIMIT);
                }
                if s.methods.iter().any(|m| m.http_route.is_some()) {
                    has_http = true;
                }
                services.push(s);
            }
            Item::Fn(f)
                if f.extern_from.is_none()
                    && f.uses.is_empty()
                    && f.requires.is_empty()
                    && f.ensures.is_empty()
                    && f.type_params.is_empty() => {}
            Item::Test(_) | Item::Import(_) | Item::Const(_) => {}
            _ => return Err(C_LIMIT),
        }
    }

    let is_console_mode = console::entry(program).is_some() && !has_http;
    if !is_console_mode && !has_http {
        return Err(C_LIMIT);
    }

    let mut functions: HashMap<String, (String, CTy)> = HashMap::new();
    let mut fn_list: Vec<(String, &FnDecl)> = Vec::new();
    let mut fn_counter = 0usize;

    for item in &program.items {
        if let Item::Fn(f) = item {
            let ret = match &f.return_type {
                Some(t) => map_c_ty(t, &models)?,
                None => CTy::Void,
            };
            let cname = format!("ae_f{fn_counter}");
            fn_counter += 1;
            functions.insert(f.name.clone(), (cname.clone(), ret));
            fn_list.push((cname, f));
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

    // Emit model structs & compiled arena JSON writers
    for m in &model_order {
        out.push_str("typedef struct {\n");
        for f in &m.fields {
            let ft = map_c_ty(&f.ty, &models)?;
            out.push_str(&format!("  {} f_{};\n", ft.c_type(), f.name));
        }
        out.push_str(&format!("}} M_{};\n", m.name));

        out.push_str(&format!(
            "static void ae_json_M_{}(AeStrBuf *b, M_{} v) {{\n  ae_sb_putc(b, '{{');\n",
            m.name, m.name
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
    }

    // Forward declarations so functions can call each other in any order
    for (cname, f) in &fn_list {
        out.push_str(&emit_c_sig(f, cname, &models)?);
        out.push_str(";\n");
    }
    for (_, m, cname, _) in &svc_methods {
        out.push_str(&emit_c_sig(m, cname, &models)?);
        out.push_str(";\n");
    }

    // Emit function bodies
    for (cname, f) in &fn_list {
        let mut sc = CScope {
            functions: &functions,
            models: &models,
            locals: HashMap::new(),
            next_id: 0,
        };
        out.push_str(&sc.emit_fn(f, cname, &consts)?);
    }
    for (_, m, cname, _) in &svc_methods {
        let mut sc = CScope {
            functions: &functions,
            models: &models,
            locals: HashMap::new(),
            next_id: 0,
        };
        out.push_str(&sc.emit_fn(m, cname, &consts)?);
    }

    if is_console_mode {
        let main = console::entry(program).ok_or(C_LIMIT)?;
        if !main.params.is_empty() || main.return_type.is_some() {
            return Err(C_LIMIT);
        }
        out.push_str(&format!(
            "\nint main(void) {{\n  AeArena arena; ae_arena_init(&arena, 65536);\n  {}(&arena);\n  ae_arena_free(&arena);\n  return 0;\n}}\n",
            functions["main"].0
        ));
    } else {
        out.push_str(&emit_c_http_server(&svc_methods, &models)?);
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
        CTy::Model(m) => format!("  ae_json_M_{m}({buf}, {val});\n"),
        CTy::Void => format!("  ae_sb_puts({buf}, \"null\", 4);\n"),
    }
}

fn emit_c_http_server(
    svc_methods: &[(&ServiceDecl, &FnDecl, String, CTy)],
    models: &HashMap<&str, &ModelDecl>,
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

        if *ret_ty == CTy::Void {
            dispatch.push_str(&format!(
                "    {cname}({});\n    ae_sb_puts(out, \"null\", 4);\n    return 200;\n  }}\n",
                call_args.join(", ")
            ));
        } else {
            dispatch.push_str(&format!(
                "    {} __r = {cname}({});\n{}    return 200;\n  }}\n",
                ret_ty.c_type(),
                call_args.join(", "),
                emit_c_json_write("out", "__r", ret_ty)
            ));
        }
    }
    Ok(C_HTTP_SERVER.replace("__C_DISPATCH__", &dispatch))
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
            ExprKind::Ident(n) => self.locals.get(n.as_str()).cloned().ok_or(C_LIMIT),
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
                        (CTy::ListInt, "len") if args.is_empty() => {
                            Ok((format!("((int64_t)({obj}).len)"), CTy::Int))
                        }
                        (CTy::ListFloat, "len") if args.is_empty() => {
                            Ok((format!("((int64_t)({obj}).len)"), CTy::Int))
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
                        CTy::ListInt | CTy::ListFloat => {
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
            cmd.arg("-pthread");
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
static inline const char *ae_i64_to_str(AeArena *a, int64_t v) {
  char *out = (char*)ae_arena_alloc(a, 32);
  snprintf(out, 32, "%lld", (long long)v);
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
static inline void ae_sb_i64(AeStrBuf *b, int64_t v) {
  char tmp[32];
  int n = snprintf(tmp, sizeof(tmp), "%lld", (long long)v);
  ae_sb_puts(b, tmp, (size_t)n);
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
  for (const unsigned char *p = (const unsigned char*)s; *p; ++p) {
    switch (*p) {
      case '"':  ae_sb_puts(b, "\\\"", 2); break;
      case '\\': ae_sb_puts(b, "\\\\", 2); break;
      case '\n': ae_sb_puts(b, "\\n", 2); break;
      case '\r': ae_sb_puts(b, "\\r", 2); break;
      case '\t': ae_sb_puts(b, "\\t", 2); break;
      default:   ae_sb_putc(b, (char)*p); break;
    }
  }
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
"#;

const C_HTTP_SERVER: &str = r#"
#include <unistd.h>
#include <signal.h>
#include <pthread.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/socket.h>
#include <ctype.h>

static int ae_hex_val(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

static const char *ae_url_decode(AeArena *a, const char *s) {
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

static int ae_dispatch(AeArena *arena, const char *method, char *raw_path, const char *body, AeStrBuf *out) {
  char *q = strchr(raw_path, '?');
  const char *query = "";
  if (q) { *q = '\0'; query = q + 1; }
  size_t plen = strlen(raw_path);
  while (plen > 1 && raw_path[plen - 1] == '/') raw_path[--plen] = '\0';
  const char *path = raw_path;
  if (strcmp(path, "/_aether/health") == 0 || strcmp(path, "/_orkalio/health") == 0) {
    const char *h = "{\"ok\":true,\"runtime\":\"orkalio-native-c11\"}";
    ae_sb_puts(out, h, strlen(h));
    return 200;
  }
  char seg_buf[512];
  strncpy(seg_buf, path, sizeof(seg_buf) - 1);
  seg_buf[sizeof(seg_buf) - 1] = '\0';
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

static void *ae_conn_worker(void *arg) {
  int fd = (int)(intptr_t)arg;
  int one = 1;
  setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
  AeArena arena;
  ae_arena_init(&arena, 65536);
  AeStrBuf json_out, resp_out;
  ae_sb_init(&json_out, 512);
  ae_sb_init(&resp_out, 1024);

  char buf[16384];
  size_t filled = 0;
  for (;;) {
    ssize_t n = recv(fd, buf + filled, sizeof(buf) - 1 - filled, 0);
    if (n <= 0) break;
    filled += (size_t)n;
    buf[filled] = '\0';
    for (;;) {
      char *hdr_end = strstr(buf, "\r\n\r\n");
      if (!hdr_end) break;
      size_t hdr_len = (size_t)(hdr_end - buf);
      char method[16] = {0}, target[1024] = {0};
      sscanf(buf, "%15s %1023s", method, target);
      size_t content_len = 0;
      const char *cl = strstr(buf, "Content-Length:");
      if (!cl) cl = strstr(buf, "content-length:");
      if (cl && cl < hdr_end) content_len = (size_t)strtoull(cl + 15, NULL, 10);
      size_t total = hdr_len + 4 + content_len;
      if (filled < total) break;
      char saved_ch = buf[total];
      buf[total] = '\0';
      const char *body = buf + hdr_len + 4;

      ae_arena_reset(&arena);
      json_out.len = 0;
      resp_out.len = 0;
      int status = ae_dispatch(&arena, method, target, body, &json_out);
      const char *reason = status == 200 ? "OK" : status == 400 ? "Bad Request" : status == 404 ? "Not Found" : "Error";
      char head[256];
      int hlen = snprintf(head, sizeof(head),
        "HTTP/1.1 %d %s\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: %zu\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\n\r\n",
        status, reason, json_out.len);
      ae_sb_puts(&resp_out, head, (size_t)hlen);
      ae_sb_puts(&resp_out, json_out.data, json_out.len);
      size_t sent = 0;
      while (sent < resp_out.len) {
        ssize_t w = send(fd, resp_out.data + sent, resp_out.len - sent, 0);
        if (w <= 0) goto done;
        sent += (size_t)w;
      }
      buf[total] = saved_ch;
      if (filled > total) memmove(buf, buf + total, filled - total);
      filled -= total;
      buf[filled] = '\0';
    }
  }
done:
  free(json_out.data);
  free(resp_out.data);
  ae_arena_free(&arena);
  close(fd);
  return NULL;
}

int main(void) {
  signal(SIGPIPE, SIG_IGN);
  const char *host = getenv("ORKALIO_HOST");
  if (!host || !*host) host = "127.0.0.1";
  const char *port_s = getenv("PORT");
  int port = (port_s && *port_s) ? atoi(port_s) : 3000;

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
  if (listen(srv, 1024) != 0) { perror("listen"); return 1; }
  socklen_t alen = sizeof(addr);
  getsockname(srv, (struct sockaddr*)&addr, &alen);
  printf("[orkalio-native-c11] Listening at http://%s:%d\n", host, ntohs(addr.sin_port));
  fflush(stdout);

  for (;;) {
    int cfd = accept(srv, NULL, NULL);
    if (cfd < 0) continue;
    pthread_t th;
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
    pthread_create(&th, &attr, ae_conn_worker, (void*)(intptr_t)cfd);
    pthread_attr_destroy(&attr);
  }
  return 0;
}
"#;
