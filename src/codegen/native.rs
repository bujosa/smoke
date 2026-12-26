//! Memory-safe Rust/LLVM AOT native compiler (`--target native`).
//!
//! Compiles BOTH:
//! 1. Pure console/compute programs (`fn main()`) with `Int`, `Float`, `Bool`, `String`,
//!    `List<T>`, `Option<T>`, `Result<T, String>`, `model`, loops, conditionals, and arithmetic.
//! 2. Pure/stateless HTTP API services (`service` with `@get`/`@post`/`@put`/`@patch`/`@delete`)
//!    into standalone `#![forbid(unsafe_code)]` multi-threaded HTTP/1.1 keep-alive executables
//!    with compiled JSON serialization (~2 MB RAM, <2 ms startup, LLVM `-O` codegen).

use super::aliases::Owners;
use super::console;
use super::refused;
use crate::ast::{
    BinaryOp, Block, CallArg, ConstDecl, Expr, ExprKind, FnDecl, Item, ModelDecl, Param, Program,
    ServiceDecl, Stmt, TemplatePart, TypeExpr, UnaryOp,
};
use crate::checker::route_param_names;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const LIMIT: &str = "Native supports pure console programs and stateless HTTP services with Int, Float, Bool, String, List, Option, Result, model, loops, and JSON. Use --target console or --target server for full runtime features.";

pub fn compile(program: &Program, out: &Path) -> Result<PathBuf, String> {
    let source = emit(program)?;
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = out.join("native");
    let file = format!("main{}", std::env::consts::EXE_SUFFIX);
    let destination = dir.join(&file);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(
        ".build-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        fs::write(tmp.join("main.rs"), source).map_err(|e| e.to_string())?;
        let output = Command::new("rustc")
            .current_dir(&tmp)
            .args([
                "--edition=2021",
                "-O",
                "-C",
                "strip=symbols",
                "main.rs",
                "-o",
                &file,
            ])
            .output()
            .map_err(|e| format!("Native builds require rustc and a host linker: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "{LIMIT}\n{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        fs::rename(tmp.join(file), &destination).map_err(|e| e.to_string())?;
        Ok(destination)
    })();
    let _ = fs::remove_dir_all(tmp);
    result
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ty {
    Int,
    Float,
    Bool,
    Str,
    Unit,
    List(Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>),
    Model(String),
}

impl Ty {
    fn is_copy(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit)
    }

    fn rust_type(&self) -> String {
        match self {
            Ty::Int => "i64".into(),
            Ty::Float => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "String".into(),
            Ty::Unit => "()".into(),
            Ty::List(inner) => format!("Vec<{}>", inner.rust_type()),
            Ty::Option(inner) => format!("Option<{}>", inner.rust_type()),
            Ty::Result(inner) => format!("Result<{}, String>", inner.rust_type()),
            Ty::Model(name) => format!("M_{name}"),
        }
    }
}

fn map_ty(t: &TypeExpr, models: &HashMap<&str, &ModelDecl>) -> Result<Ty, &'static str> {
    refused::watch(t.span, known_ty(t, models))
}

fn known_ty(t: &TypeExpr, models: &HashMap<&str, &ModelDecl>) -> Result<Ty, &'static str> {
    match t.name.as_str() {
        "Int" => Ok(Ty::Int),
        "Float" => Ok(Ty::Float),
        "Bool" => Ok(Ty::Bool),
        "String" => Ok(Ty::Str),
        "Void" => Ok(Ty::Unit),
        "List" => {
            let elem = t.args.first().ok_or(LIMIT)?;
            Ok(Ty::List(Box::new(map_ty(elem, models)?)))
        }
        "Option" => {
            let inner = t.args.first().ok_or(LIMIT)?;
            Ok(Ty::Option(Box::new(map_ty(inner, models)?)))
        }
        "Result" => {
            let ok_t = t.args.first().ok_or(LIMIT)?;
            Ok(Ty::Result(Box::new(map_ty(ok_t, models)?)))
        }
        name if models.contains_key(name) => Ok(Ty::Model(name.to_string())),
        _ => Err(LIMIT),
    }
}

/// What a function needs besides its body.
fn plain(f: &FnDecl) -> Result<(), &'static str> {
    let why = if let Some(u) = f.uses.first() {
        format!("this target does not have '{}'", u.name)
    } else if f.extern_from.is_some() {
        "this target cannot call a function from another language".to_string()
    } else if !f.requires.is_empty() || !f.ensures.is_empty() {
        "this target does not have 'requires' and 'ensures'".to_string()
    } else if !f.type_params.is_empty() && f.type_params.iter().all(|p| p.bounds.is_empty()) {
        "this target cannot compile this generic function yet".to_string()
    } else if f.schedule.is_some() || f.worker_topic.is_some() {
        "this target does not run work on its own".to_string()
    } else {
        return Ok(());
    };
    refused::because(f.name_span, why);
    Err(LIMIT)
}

pub fn emit(program: &Program) -> Result<String, &'static str> {
    refused::take();
    let specialized = crate::traits::native_console(program)?;
    let program = specialized.as_ref();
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
                s.methods.iter().try_for_each(plain)?;
                if s.methods.iter().any(|m| m.http_route.is_some()) {
                    has_http = true;
                }
                services.push(s);
            }
            Item::Fn(f) => plain(f)?,
            Item::Test(_)
            | Item::Import(_)
            | Item::Const(_)
            | Item::TypeAlias(_)
            | Item::Trait(_)
            | Item::TraitImpl(_) => {}
            _ => return Err(refused::item(item, LIMIT)),
        }
    }

    let is_console_mode = console::entry(program).is_some() && !has_http;
    if !is_console_mode && !has_http {
        return Err(console::NO_MAIN);
    }

    let mut functions: HashMap<String, (String, Ty)> = HashMap::new();
    let mut params: HashMap<String, Vec<Ty>> = HashMap::new();
    let param_types = |f: &FnDecl| {
        f.params
            .iter()
            .map(|p| map_ty(&p.ty, &models))
            .collect::<Result<Vec<_>, _>>()
    };
    let mut fn_list: Vec<(String, &FnDecl)> = Vec::new();
    let mut fn_counter = 0usize;

    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.type_params.iter().any(|tp| !tp.bounds.is_empty()) {
                continue;
            }
            let ret = match &f.return_type {
                Some(t) => map_ty(t, &models)?,
                None => Ty::Unit,
            };
            let rs_name = format!("f{fn_counter}");
            fn_counter += 1;
            functions.insert(f.name.clone(), (rs_name.clone(), ret));
            params.insert(f.name.clone(), param_types(f)?);
            fn_list.push((rs_name, f));
        }
    }

    let mut svc_methods: Vec<(&ServiceDecl, &FnDecl, String, Ty)> = Vec::new();
    for s in &services {
        for m in &s.methods {
            let ret = match &m.return_type {
                Some(t) => map_ty(t, &models)?,
                None => Ty::Unit,
            };
            let rs_name = format!("s{fn_counter}");
            fn_counter += 1;
            let key = format!("{}.{}", s.name, m.name);
            params.insert(key.clone(), param_types(m)?);
            functions.insert(key, (rs_name.clone(), ret.clone()));
            svc_methods.push((s, m, rs_name, ret));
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

    let mut code = String::from(
        "#![forbid(unsafe_code)]\n#![allow(unused_variables, unused_mut, unused_parens, dead_code, non_camel_case_types)]\n",
    );
    code.push_str(NATIVE_JSON_TRAIT_RS);

    code.push_str(NATIVE_VALUES_RS);

    // Emit model structs + compiled AeJson serializers
    for m in &model_order {
        code.push_str(&format!(
            "#[derive(Clone, Debug, PartialEq)]\nstruct M_{} {{\n",
            m.name
        ));
        for f in &m.fields {
            let ft = map_ty(&f.ty, &models)?;
            code.push_str(&format!("  r#{}: {},\n", f.name, ft.rust_type()));
        }
        code.push_str("}\n");
        code.push_str(&format!(
            "impl AeJson for M_{} {{\n  fn ae_json(&self, out: &mut String) {{\n    out.push('{{');\n",
            m.name
        ));
        for (i, f) in m.fields.iter().enumerate() {
            if i > 0 {
                code.push_str("    out.push(',');\n");
            }
            code.push_str(&format!(
                "    out.push_str({:?});\n    self.r#{}.ae_json(out);\n",
                format!("\"{}\":", f.name),
                f.name
            ));
        }
        code.push_str("    out.push('}');\n  }\n}\n");
        code.push_str(&format!(
            "impl AeShow for M_{} {{\n  fn ae_show(&self, out: &mut String, _inside: bool) {{\n    out.push('{{');\n",
            m.name
        ));
        for (i, f) in m.fields.iter().enumerate() {
            let comma = if i > 0 { ", " } else { "" };
            code.push_str(&format!(
                "    out.push_str({:?});\n    self.r#{}.ae_show(out, true);\n",
                format!("{comma}{}: ", f.name),
                f.name
            ));
        }
        code.push_str("    out.push('}');\n  }\n}\n");
    }

    let owners = Owners::new(program);

    // Emit top-level functions
    for (rs_name, f) in &fn_list {
        let mut scope = Scope {
            functions: &functions,
            params: &params,
            ret: Ty::Unit,
            tail: Ty::Unit,
            models: &models,
            impl_calls: &program.impl_calls,
            locals: HashMap::new(),
            next_id: 0,
            owners: &owners,
        };
        code.push_str(&scope.function(f, rs_name, &consts)?);
    }

    // Emit service methods
    for (_, m, rs_name, _) in &svc_methods {
        let mut scope = Scope {
            functions: &functions,
            params: &params,
            ret: Ty::Unit,
            tail: Ty::Unit,
            models: &models,
            impl_calls: &program.impl_calls,
            locals: HashMap::new(),
            next_id: 0,
            owners: &owners,
        };
        code.push_str(&scope.function(m, rs_name, &consts)?);
    }

    if is_console_mode {
        let main = console::entry(program).ok_or(console::NO_MAIN)?;
        if !main.params.is_empty() || main.return_type.is_some() {
            return Err(LIMIT);
        }
        code.push_str(&format!("fn main() {{ {}(); }}\n", functions["main"].0));
    } else {
        code.push_str(&emit_http_server_rs(&svc_methods, &models)?);
    }

    Ok(code)
}

fn emit_http_server_rs(
    svc_methods: &[(&ServiceDecl, &FnDecl, String, Ty)],
    models: &HashMap<&str, &ModelDecl>,
) -> Result<String, &'static str> {
    let mut dispatch = String::new();
    for (_, m, rs_name, ret_ty) in svc_methods {
        let Some(route) = &m.http_route else { continue };
        let path_params = route_param_names(&route.path);
        let path_set: HashSet<&str> = path_params.iter().map(|s| s.as_str()).collect();
        let route_segs: Vec<&str> = route
            .path
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();

        // Build match condition for method & path
        if path_params.is_empty() {
            dispatch.push_str(&format!(
                "  if method == {:?} && path == {:?} {{\n",
                route.method, route.path
            ));
        } else {
            dispatch.push_str(&format!(
                "  if method == {:?} && segs.len() == {}",
                route.method,
                route_segs.len()
            ));
            for (i, seg) in route_segs.iter().enumerate() {
                if !seg.starts_with(':') {
                    dispatch.push_str(&format!(" && segs[{i}] == {:?}", seg));
                }
            }
            dispatch.push_str(" {\n");
        }

        // Extract parameters
        let mut arg_names = Vec::new();
        let has_body = matches!(route.method.as_str(), "POST" | "PUT" | "PATCH");
        for (idx, p) in m.params.iter().enumerate() {
            let pty = map_ty(&p.ty, models)?;
            let var = format!("arg_{idx}");
            if path_set.contains(p.name.as_str()) {
                let seg_idx = route_segs
                    .iter()
                    .position(|s| s.strip_prefix(':') == Some(p.name.as_str()))
                    .ok_or(LIMIT)?;
                dispatch.push_str(&emit_parse_scalar_rs(
                    &var,
                    &format!("Some(ae_url_decode(segs[{seg_idx}]))"),
                    &pty,
                    &p.name,
                )?);
            } else if has_body {
                dispatch.push_str(&emit_parse_body_param_rs(&var, p, &pty, models)?);
            } else {
                dispatch.push_str(&emit_parse_scalar_rs(
                    &var,
                    &format!("ae_query_param(query, {:?})", p.name),
                    &pty,
                    &p.name,
                )?);
            }
            arg_names.push(var);
        }

        // Invoke handler and serialize response
        dispatch.push_str(&format!(
            "    let res_val = {rs_name}({});\n",
            arg_names.join(", ")
        ));
        match ret_ty {
            Ty::Result(_) => {
                dispatch.push_str(
                    r#"    match res_val {
      Ok(v) => { let mut j = String::with_capacity(64); v.ae_json(&mut j); return (200, j); }
      Err(e) => {
        let low = e.to_ascii_lowercase();
        let code = if low.contains("not found") || low.contains("no encontrad") { 404 }
          else if low.contains("unauthorized") || low.contains("no autorizado") { 401 }
          else if low.contains("forbidden") || low.contains("denegado") { 403 } else { 400 };
        let mut j = String::from("{\"error\":");
        e.ae_json(&mut j);
        j.push('}');
        return (code, j);
      }
    }
"#,
                );
            }
            Ty::Option(_) => {
                dispatch.push_str(
                    r#"    match res_val {
      Some(v) => { let mut j = String::with_capacity(64); v.ae_json(&mut j); return (200, j); }
      None => return (404, "{\"error\":\"Not found\"}".to_string()),
    }
"#,
                );
            }
            Ty::Unit => {
                dispatch.push_str("    return (200, \"null\".to_string());\n");
            }
            _ => {
                dispatch.push_str(
                    "    let mut j = String::with_capacity(64); res_val.ae_json(&mut j); return (200, j);\n",
                );
            }
        }
        dispatch.push_str("  }\n");
    }

    Ok(NATIVE_HTTP_RUNTIME_RS.replace("__DISPATCH__", &dispatch))
}

fn emit_parse_scalar_rs(
    var: &str,
    raw_opt_expr: &str,
    ty: &Ty,
    name: &str,
) -> Result<String, &'static str> {
    let err_missing = format!("{{\"error\":\"missing parameter '{name}'\"}}");
    let err_int = format!("{{\"error\":\"invalid Int parameter '{name}'\"}}");
    let err_float = format!("{{\"error\":\"invalid Float parameter '{name}'\"}}");
    let err_bool = format!("{{\"error\":\"invalid Bool parameter '{name}'\"}}");
    match ty {
        Ty::Str => Ok(format!(
            "    let {var}: String = match {raw_opt_expr} {{ Some(v) => v, None => return (400, String::from({err_missing:?})) }};\n"
        )),
        Ty::Int => Ok(format!(
            "    let {var}: i64 = match {raw_opt_expr}.and_then(|v| v.trim().parse::<i64>().ok()) {{ Some(v) => v, None => return (400, String::from({err_int:?})) }};\n"
        )),
        Ty::Float => Ok(format!(
            "    let {var}: f64 = match {raw_opt_expr}.and_then(|v| v.trim().parse::<f64>().ok()) {{ Some(v) if v.is_finite() => v, _ => return (400, String::from({err_float:?})) }};\n"
        )),
        Ty::Bool => Ok(format!(
            "    let {var}: bool = match {raw_opt_expr}.as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref() {{ Some(\"true\" | \"1\") => true, Some(\"false\" | \"0\") => false, _ => return (400, String::from({err_bool:?})) }};\n"
        )),
        Ty::Option(inner) => match inner.as_ref() {
            Ty::Str => Ok(format!("    let {var}: Option<String> = {raw_opt_expr};\n")),
            Ty::Int => Ok(format!(
                "    let {var}: Option<i64> = {raw_opt_expr}.and_then(|v| v.trim().parse::<i64>().ok());\n"
            )),
            Ty::Float => Ok(format!(
                "    let {var}: Option<f64> = {raw_opt_expr}.and_then(|v| v.trim().parse::<f64>().ok()).filter(|x| x.is_finite());\n"
            )),
            Ty::Bool => Ok(format!(
                "    let {var}: Option<bool> = {raw_opt_expr}.and_then(|s| match s.trim().to_ascii_lowercase().as_str() {{ \"true\" | \"1\" => Some(true), \"false\" | \"0\" => Some(false), _ => None }});\n"
            )),
            _ => Err(LIMIT),
        },
        _ => Err(LIMIT),
    }
}

fn emit_parse_body_param_rs(
    var: &str,
    p: &Param,
    ty: &Ty,
    models: &HashMap<&str, &ModelDecl>,
) -> Result<String, &'static str> {
    let field_expr = format!("ae_json_field(body, {:?})", p.name);
    match ty {
        Ty::Str => Ok(format!(
            "    let {var}: String = match {field_expr}.and_then(|v| ae_json_unquote(&v)) {{ Some(v) => v, None => return (400, \"{{\\\"error\\\":\\\"missing or invalid String field\\\"}}\".to_string()) }};\n"
        )),
        Ty::Int => Ok(format!(
            "    let {var}: i64 = match {field_expr}.and_then(|v| v.trim().parse::<i64>().ok()) {{ Some(v) => v, None => return (400, \"{{\\\"error\\\":\\\"missing or invalid Int field\\\"}}\".to_string()) }};\n"
        )),
        Ty::Float => Ok(format!(
            "    let {var}: f64 = match {field_expr}.and_then(|v| v.trim().parse::<f64>().ok()) {{ Some(v) if v.is_finite() => v, _ => return (400, \"{{\\\"error\\\":\\\"missing or invalid Float field\\\"}}\".to_string()) }};\n"
        )),
        Ty::Bool => Ok(format!(
            "    let {var}: bool = match {field_expr}.as_deref().map(str::trim) {{ Some(\"true\") => true, Some(\"false\") => false, _ => return (400, \"{{\\\"error\\\":\\\"missing or invalid Bool field\\\"}}\".to_string()) }};\n"
        )),
        Ty::Model(mname) => {
            let m = models.get(mname.as_str()).ok_or(LIMIT)?;
            let mut s = format!("    let {var} = M_{mname} {{\n");
            for f in &m.fields {
                let fty = map_ty(&f.ty, models)?;
                let f_raw = format!("ae_json_field(body, {:?})", f.name);
                let val = match fty {
                    Ty::Str => format!("match {f_raw}.and_then(|v| ae_json_unquote(&v)) {{ Some(v) => v, None => return (400, \"{{\\\"error\\\":\\\"invalid field\\\"}}\".to_string()) }}"),
                    Ty::Int => format!("match {f_raw}.and_then(|v| v.trim().parse::<i64>().ok()) {{ Some(v) => v, None => return (400, \"{{\\\"error\\\":\\\"invalid field\\\"}}\".to_string()) }}"),
                    Ty::Float => format!("match {f_raw}.and_then(|v| v.trim().parse::<f64>().ok()) {{ Some(v) if v.is_finite() => v, _ => return (400, \"{{\\\"error\\\":\\\"invalid field\\\"}}\".to_string()) }}"),
                    Ty::Bool => format!("match {f_raw}.as_deref().map(str::trim) {{ Some(\"true\") => true, Some(\"false\") => false, _ => return (400, \"{{\\\"error\\\":\\\"invalid field\\\"}}\".to_string()) }}"),
                    _ => return Err(LIMIT),
                };
                s.push_str(&format!("      r#{}: {val},\n", f.name));
            }
            s.push_str("    };\n");
            Ok(s)
        }
        _ => Err(LIMIT),
    }
}

struct Scope<'a> {
    functions: &'a HashMap<String, (String, Ty)>,
    params: &'a HashMap<String, Vec<Ty>>,
    /// What the function returns.
    ret: Ty,
    /// The type of the value the last block left.
    tail: Ty,
    models: &'a HashMap<&'a str, &'a ModelDecl>,
    impl_calls: &'a HashMap<crate::span::Span, (String, bool)>,
    locals: HashMap<String, (usize, Ty)>,
    next_id: usize,
    owners: &'a Owners<'a>,
}

impl<'a> Scope<'a> {
    /// The value of `e` where the program asks for a `to`: an Int also serves as a Float.
    fn give(&mut self, e: &Expr, to: &Ty) -> Result<String, &'static str> {
        let (value, ty) = self.expr(e)?;
        Ok(if ty == Ty::Int && *to == Ty::Float {
            format!("(({value}) as f64)")
        } else {
            value
        })
    }

    /// The arguments of a call to one of the program's functions.
    fn arguments(&mut self, name: &str, args: &[CallArg]) -> Result<Vec<String>, &'static str> {
        let params = self.params;
        let params = params.get(name).ok_or(LIMIT)?;
        if args.iter().any(|a| a.name.is_some()) {
            return Err(LIMIT);
        }
        // The first parameter of a method is the value before the dot.
        let skip = params.len().checked_sub(args.len()).ok_or(LIMIT)?;
        args.iter()
            .zip(&params[skip..])
            .map(|(a, to)| self.give(&a.value, to))
            .collect()
    }

    fn alloc_local(&mut self, name: &str, ty: Ty) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.locals.insert(name.to_string(), (id, ty));
        id
    }

    fn function(
        &mut self,
        f: &'a FnDecl,
        rs_name: &str,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        let mut shared = String::new();
        for c in consts {
            let (val, ty) = self.expr(&c.value)?;
            let n = self.alloc_local(&c.name, ty);
            shared.push_str(&format!("let v{n} = {val};\n"));
        }
        let mut code = format!("fn {rs_name}(");
        for p in &f.params {
            let pty = map_ty(&p.ty, self.models)?;
            let rs_ty = pty.rust_type();
            let n = self.alloc_local(&p.name, pty);
            code.push_str(&format!("v{n}: {rs_ty},"));
        }
        code.push(')');
        if let Some(ty) = &f.return_type {
            let rty = map_ty(ty, self.models)?;
            if rty != Ty::Unit {
                code.push_str(&format!(" -> {}", rty.rust_type()));
            }
            self.ret = rty;
        }
        self.owners.one_name_each(f).map_err(|()| LIMIT)?;
        code.push_str("{\n");
        code.push_str(&shared);
        let tail = f.return_type.as_ref().is_some_and(|t| t.name != "Void");
        let body = self.block(&f.body, tail)?;
        if tail && self.tail == Ty::Int && self.ret == Ty::Float {
            code.push_str(&format!("({{\n{body}}}) as f64\n"));
        } else {
            code.push_str(&body);
        }
        code.push_str("}\n");
        Ok(code)
    }

    fn block(&mut self, block: &Block, tail_expr: bool) -> Result<String, &'static str> {
        let saved = self.locals.clone();
        let mut out = String::new();
        let mut left = Ty::Unit;
        for (pos, stmt) in block.stmts.iter().enumerate() {
            let is_tail = tail_expr && pos + 1 == block.stmts.len();
            let done = self.statement(stmt, is_tail, &mut out, &mut left);
            refused::watch(crate::constants::stmt_span(stmt), done)?;
        }
        self.locals = saved;
        self.tail = left;
        Ok(out)
    }

    /// `left` is the type of the last value of the block.
    fn statement(
        &mut self,
        stmt: &Stmt,
        is_tail: bool,
        out: &mut String,
        left: &mut Ty,
    ) -> Result<(), &'static str> {
        match stmt {
            Stmt::Let {
                mutable,
                name,
                ty: ann,
                value,
                ..
            } => {
                let (mut val, mut ty) = self.expr(value)?;
                if let Some(t) = ann {
                    let wanted = map_ty(t, self.models)?;
                    if ty == Ty::Int && wanted == Ty::Float {
                        val = format!("(({val}) as f64)");
                    }
                    ty = wanted;
                }
                let n = self.alloc_local(name, ty.clone());
                let kw = if *mutable { "let mut" } else { "let" };
                if matches!(value.kind, ExprKind::List(ref xs) if xs.is_empty()) {
                    out.push_str(&format!("{kw} v{n}: {} = Vec::new();\n", ty.rust_type()));
                } else {
                    out.push_str(&format!("{kw} v{n} = {val};\n"));
                }
            }
            Stmt::Assign { target, value, .. } => {
                out.push_str(&self.assign(target, value)?);
            }
            Stmt::While { cond, body, .. } => {
                let (c, _) = self.expr(cond)?;
                let b = self.block(body, false)?;
                out.push_str(&format!("while ({c}) {{\n{b}}}\n"));
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                let saved_for = self.locals.clone();
                if let ExprKind::Binary { left, op, right } = &iter.kind {
                    let sep = match op {
                        BinaryOp::Range => "..",
                        BinaryOp::RangeInclusive => "..=",
                        _ => return Err(LIMIT),
                    };
                    let (l, _) = self.expr(left)?;
                    let (r, _) = self.expr(right)?;
                    let v = self.alloc_local(var, Ty::Int);
                    let b = self.block(body, false)?;
                    self.locals = saved_for;
                    out.push_str(&format!("for v{v} in ({l}){sep}({r}) {{\n{b}}}\n"));
                } else {
                    let (it_code, it_ty) = self.expr(iter)?;
                    let elem_ty = match it_ty {
                        Ty::List(inner) => *inner,
                        _ => return Err(LIMIT),
                    };
                    let v = self.alloc_local(var, elem_ty);
                    let b = self.block(body, false)?;
                    self.locals = saved_for;
                    out.push_str(&format!("for v{v} in ({it_code}).into_iter() {{\n{b}}}\n"));
                }
            }
            Stmt::Break(_) => out.push_str("break;\n"),
            Stmt::Continue(_) => out.push_str("continue;\n"),
            Stmt::Expr(expr) => {
                let (val, ty) = self.expr(expr)?;
                out.push_str(&val);
                if is_tail {
                    *left = ty;
                } else {
                    out.push(';');
                }
                out.push('\n');
            }
            Stmt::Return { value: Some(v), .. } => {
                let ret = self.ret.clone();
                let val = self.give(v, &ret)?;
                out.push_str(&format!("return {val};\n"));
            }
            Stmt::Return { value: None, .. } => out.push_str("return;\n"),
            _ => return Err(LIMIT),
        }
        Ok(())
    }

    fn assign(&mut self, target: &Expr, value: &Expr) -> Result<String, &'static str> {
        let mut out = String::new();
        let ExprKind::Index { object, index } = &target.kind else {
            let (place, ty) = self.place(target, &mut out)?;
            let value = self.give(value, &ty)?;
            return Ok(format!(
                "{{ {out}let value = {value}; {place} = value; }}\n"
            ));
        };
        let (list, ty) = self.place(object, &mut out)?;
        let Ty::List(item) = ty else {
            return Err(LIMIT);
        };
        let (index, _) = self.expr(index)?;
        let value = self.give(value, &item)?;
        // The value comes first, also when there is no such item.
        Ok(format!(
            "{{ {out}let at = {index}; let value = {value}; let at = ae_at(at, {list}.len()); {list}[at] = value; }}\n"
        ))
    }

    /// A place that a statement can write: `order.items[0]`. What it takes to find each
    /// item goes to `before`, because Rust lends a list to one reader at a time.
    fn place(&mut self, e: &Expr, before: &mut String) -> Result<(String, Ty), &'static str> {
        match &e.kind {
            ExprKind::Ident(name) => {
                let (id, ty) = self.locals.get(name.as_str()).ok_or(LIMIT)?;
                Ok((format!("v{id}"), ty.clone()))
            }
            ExprKind::Field { object, field } => {
                let (object, ty) = self.place(object, before)?;
                Ok((format!("{object}.r#{field}"), self.field_type(&ty, field)?))
            }
            ExprKind::Index { object, index } => {
                let (list, ty) = self.place(object, before)?;
                let Ty::List(item) = ty else {
                    return Err(LIMIT);
                };
                let (index, _) = self.expr(index)?;
                self.next_id += 1;
                let at = format!("at{}", self.next_id);
                before.push_str(&format!("let {at} = ae_at({index}, {list}.len()); "));
                Ok((format!("{list}[{at}]"), *item))
            }
            _ => Err(LIMIT),
        }
    }

    /// A value that is only read, without a copy of the list that holds it.
    fn lent(&mut self, e: &Expr) -> Result<(String, Ty), &'static str> {
        match &e.kind {
            ExprKind::Ident(name) if self.locals.contains_key(name.as_str()) => {
                let (id, ty) = &self.locals[name.as_str()];
                Ok((format!("v{id}"), ty.clone()))
            }
            ExprKind::Field { object, field } => {
                let (object, ty) = self.lent(object)?;
                Ok((
                    format!("({object}).r#{field}"),
                    self.field_type(&ty, field)?,
                ))
            }
            ExprKind::Index { object, index } => {
                let (list, ty) = self.lent(object)?;
                let Ty::List(item) = ty else {
                    return Err(LIMIT);
                };
                let (index, _) = self.expr(index)?;
                Ok((format!("(*ae_item(&{list}, {index}))"), *item))
            }
            _ => self.expr(e),
        }
    }

    fn field_type(&self, ty: &Ty, field: &str) -> Result<Ty, &'static str> {
        let Ty::Model(name) = ty else {
            return Err(LIMIT);
        };
        let model = self.models.get(name.as_str()).ok_or(LIMIT)?;
        let field = model.fields.iter().find(|f| f.name == field);
        map_ty(&field.ok_or(LIMIT)?.ty, self.models)
    }

    fn expr(&mut self, expr: &Expr) -> Result<(String, Ty), &'static str> {
        let result = self.lower_expr(expr);
        refused::watch(expr.span, result)
    }

    fn lower_expr(&mut self, expr: &Expr) -> Result<(String, Ty), &'static str> {
        match &expr.kind {
            ExprKind::Str(s) => Ok((format!("String::from({s:?})"), Ty::Str)),
            ExprKind::Bool(b) => Ok((b.to_string(), Ty::Bool)),
            ExprKind::Int(n) => Ok((format!("{n}i64"), Ty::Int)),
            ExprKind::Float(f) => {
                let s = format!("{f:?}");
                let lit = if s.contains('.') || s.contains('e') || s.contains('E') {
                    format!("{s}_f64")
                } else {
                    format!("{s}.0_f64")
                };
                Ok((lit, Ty::Float))
            }
            ExprKind::Ident(n) if n == "None" => {
                Ok(("None".into(), Ty::Option(Box::new(Ty::Unit))))
            }
            ExprKind::Ident(n) => {
                let (id, ty) = self.locals.get(n.as_str()).ok_or(LIMIT)?.clone();
                if ty.is_copy() {
                    Ok((format!("v{id}"), ty))
                } else {
                    Ok((format!("v{id}.clone()"), ty))
                }
            }
            ExprKind::List(items) => {
                if items.is_empty() {
                    return Ok(("Vec::new()".into(), Ty::List(Box::new(Ty::Int))));
                }
                let mut parts = Vec::with_capacity(items.len());
                let mut elem_ty = Ty::Int;
                for (i, item) in items.iter().enumerate() {
                    let (v, t) = self.expr(item)?;
                    if i == 0 {
                        elem_ty = t;
                    }
                    parts.push(v);
                }
                Ok((
                    format!("vec![{}]", parts.join(", ")),
                    Ty::List(Box::new(elem_ty)),
                ))
            }
            ExprKind::Field { .. } | ExprKind::Index { .. } => {
                let (place, ty) = self.lent(expr)?;
                let copy = if ty.is_copy() { "" } else { ".clone()" };
                Ok((format!("{place}{copy}"), ty))
            }
            ExprKind::Unary { op, expr } => {
                let (v, ty) = self.expr(expr)?;
                match op {
                    UnaryOp::Neg if ty == Ty::Int || ty == Ty::Float => {
                        Ok((format!("(-({v}))"), ty))
                    }
                    UnaryOp::Not if ty == Ty::Bool => Ok((format!("(!({v}))"), Ty::Bool)),
                    _ => Err(LIMIT),
                }
            }
            // `Vec::new()` takes its type from the other side, which goes first in Rust.
            ExprKind::Binary {
                left,
                op: op @ (BinaryOp::Eq | BinaryOp::Neq),
                right,
            } if matches!(&left.kind, ExprKind::List(xs) if xs.is_empty())
                && !matches!(&right.kind, ExprKind::List(xs) if xs.is_empty()) =>
            {
                self.expr(&Expr {
                    kind: ExprKind::Binary {
                        left: right.clone(),
                        op: *op,
                        right: left.clone(),
                    },
                    span: expr.span,
                })
            }
            ExprKind::Binary { left, op, right } => {
                let (l, lt) = self.expr(left)?;
                let (r, rt) = self.expr(right)?;
                let (l_coerced, r_coerced, num_ty) = if lt == Ty::Float && rt == Ty::Int {
                    (l, format!("(({r}) as f64)"), Ty::Float)
                } else if lt == Ty::Int && rt == Ty::Float {
                    (format!("(({l}) as f64)"), r, Ty::Float)
                } else {
                    (l, r, lt.clone())
                };
                match op {
                    BinaryOp::Add if lt == Ty::Str || rt == Ty::Str => Ok((
                        format!("(ae_text(&{l_coerced}) + &ae_text(&{r_coerced}))"),
                        Ty::Str,
                    )),
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul
                        if num_ty == Ty::Int && super::whole::may_overflow(left, *op, right) =>
                    {
                        let call = match op {
                            BinaryOp::Add => "add",
                            BinaryOp::Sub => "sub",
                            _ => "mul",
                        };
                        Ok((
                            format!("ae_fits(({l_coerced}).checked_{call}({r_coerced}))"),
                            Ty::Int,
                        ))
                    }
                    BinaryOp::Add => Ok((format!("(({l_coerced}) + ({r_coerced}))"), num_ty)),
                    BinaryOp::Sub => Ok((format!("(({l_coerced}) - ({r_coerced}))"), num_ty)),
                    BinaryOp::Mul => Ok((format!("(({l_coerced}) * ({r_coerced}))"), num_ty)),
                    BinaryOp::Div => Ok((
                        // `+ 0.0` turns -0 into 0, see `js_expr`.
                        format!("((({l_coerced}) as f64) / (({r_coerced}) as f64 + 0.0))"),
                        Ty::Float,
                    )),
                    BinaryOp::Mod if num_ty == Ty::Float => {
                        Ok((format!("ae_mod_f64({l_coerced}, {r_coerced})"), num_ty))
                    }
                    BinaryOp::Mod => Ok((format!("ae_mod_i64({l_coerced}, {r_coerced})"), num_ty)),
                    BinaryOp::Eq => Ok((format!("(({l_coerced}) == ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::Neq => Ok((format!("(({l_coerced}) != ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq
                        if lt == Ty::Str && rt == Ty::Str =>
                    {
                        let order = format!("ae_text_order(&{l_coerced}, &{r_coerced})");
                        let test = match op {
                            BinaryOp::Lt => "is_lt",
                            BinaryOp::LtEq => "is_le",
                            BinaryOp::Gt => "is_gt",
                            _ => "is_ge",
                        };
                        Ok((format!("{order}.{test}()"), Ty::Bool))
                    }
                    BinaryOp::Lt => Ok((format!("(({l_coerced}) < ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::LtEq => Ok((format!("(({l_coerced}) <= ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::Gt => Ok((format!("(({l_coerced}) > ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::GtEq => Ok((format!("(({l_coerced}) >= ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::And => Ok((format!("(({l_coerced}) && ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::Or => Ok((format!("(({l_coerced}) || ({r_coerced}))"), Ty::Bool)),
                    BinaryOp::Range | BinaryOp::RangeInclusive => Err(LIMIT),
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let (c, _) = self.expr(cond)?;
                let has_else = else_block.is_some();
                let t = self.block(then_block, has_else)?;
                if let Some(eb) = else_block {
                    let ty = self.tail.clone();
                    let e = self.block(eb, true)?;
                    if matches!(
                        (&ty, &self.tail),
                        (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int)
                    ) {
                        return Err(LIMIT);
                    }
                    Ok((format!("if ({c}) {{\n{t}}} else {{\n{e}}}"), ty))
                } else {
                    Ok((format!("if ({c}) {{\n{t}}}"), Ty::Unit))
                }
            }
            ExprKind::Template(parts) => {
                let mut args = String::new();
                for part in parts {
                    let value = match part {
                        TemplatePart::Literal(s) => format!("{s:?}"),
                        TemplatePart::Expr(e) => format!("ae_text(&{})", self.expr(e)?.0),
                    };
                    args.push_str(&format!(",{value}"));
                }
                Ok((
                    format!("format!({:?}{args})", "{}".repeat(parts.len())),
                    Ty::Str,
                ))
            }
            ExprKind::Call { callee, args } => {
                if let Some((mangled, has_self)) = self.impl_calls.get(&callee.span).cloned() {
                    if let Some((rs_name, ret)) = self.functions.get(&mangled).cloned() {
                        let mut vals = Vec::new();
                        if has_self {
                            if let ExprKind::Field { object, .. } = &callee.kind {
                                vals.push(self.expr(object)?.0);
                            }
                        }
                        vals.extend(self.arguments(&mangled, args)?);
                        return Ok((format!("{rs_name}({})", vals.join(", ")), ret));
                    }
                    return Err(LIMIT);
                }
                // Method calls & module calls (`obj.push(x)`, `obj.len()`, `math.sqrt(x)`, `Service.method(...)`)
                if let ExprKind::Field { object, field } = &callee.kind {
                    let module = match &object.kind {
                        ExprKind::Ident(name) if !self.locals.contains_key(name) => Some(name),
                        _ => None,
                    };
                    if let Some(mod_name) = module {
                        if mod_name == "math" {
                            let mut vals = Vec::new();
                            for a in args {
                                vals.push(self.expr(&a.value)?);
                            }
                            return match field.as_str() {
                                "sqrt" if vals.len() == 1 => {
                                    Ok((format!("(({}) as f64).sqrt()", vals[0].0), Ty::Float))
                                }
                                "abs" if vals.len() == 1 => {
                                    Ok((format!("({}).abs()", vals[0].0), vals[0].1.clone()))
                                }
                                "round" if vals.len() == 1 => {
                                    Ok((format!("ae_round(({}) as f64)", vals[0].0), Ty::Float))
                                }
                                "sin" | "cos" | "floor" | "ceil" if vals.len() == 1 => {
                                    Ok((format!("(({}) as f64).{field}()", vals[0].0), Ty::Float))
                                }
                                _ => Err(LIMIT),
                            };
                        }
                        let svc_key = format!("{mod_name}.{field}");
                        if let Some((rs_name, ret)) = self.functions.get(&svc_key) {
                            let vals = self.arguments(&svc_key, args)?;
                            return Ok((format!("{rs_name}({})", vals.join(", ")), ret.clone()));
                        }
                    }

                    // Receiver method calls on locals
                    if field == "push" && args.len() == 1 {
                        let mut before = String::new();
                        let (list, ty) = self.place(object, &mut before)?;
                        let Ty::List(item) = ty else {
                            return Err(LIMIT);
                        };
                        let value = self.give(&args[0].value, &item)?;
                        let push = format!("{{ {before}let item = {value}; {list}.push(item); }}");
                        return Ok((push, Ty::Unit));
                    }
                    let (obj, obj_ty) = match self.lent(object)? {
                        (obj, ty @ (Ty::List(_) | Ty::Str)) => (obj, ty),
                        _ => self.expr(object)?,
                    };
                    return match (obj_ty, field.as_str()) {
                        (Ty::List(inner), "first" | "last") if args.is_empty() => {
                            Ok((format!("({obj}).{field}().cloned()"), Ty::Option(inner)))
                        }
                        (Ty::Option(inner), "unwrap_or") if args.len() == 1 => {
                            let (fallback, ty) = self.expr(&args[0].value)?;
                            if ty != *inner {
                                return Err(LIMIT);
                            }
                            Ok((format!("({obj}).unwrap_or({fallback})"), *inner))
                        }
                        (Ty::List(_), "len") if args.is_empty() => {
                            Ok((format!("(({obj}).len() as i64)"), Ty::Int))
                        }
                        (Ty::List(_), "is_empty") if args.is_empty() => {
                            Ok((format!("({obj}).is_empty()"), Ty::Bool))
                        }
                        (Ty::List(inner), "sum") if args.is_empty() => match inner.as_ref() {
                            Ty::Int => {
                                Ok((format!("({obj}).iter().copied().sum::<i64>()"), Ty::Int))
                            }
                            Ty::Float => {
                                Ok((format!("({obj}).iter().copied().sum::<f64>()"), Ty::Float))
                            }
                            _ => Err(LIMIT),
                        },
                        (Ty::Str, "len") if args.is_empty() => {
                            Ok((format!("(({obj}).encode_utf16().count() as i64)"), Ty::Int))
                        }
                        (Ty::Str, "trim") if args.is_empty() => {
                            Ok((format!("ae_trim(&{obj})"), Ty::Str))
                        }
                        (Ty::Str, "to_uppercase" | "to_upper" | "toUpperCase")
                            if args.is_empty() =>
                        {
                            Ok((format!("({obj}).to_uppercase()"), Ty::Str))
                        }
                        (Ty::Str, "to_lowercase" | "to_lower" | "toLowerCase")
                            if args.is_empty() =>
                        {
                            Ok((format!("({obj}).to_lowercase()"), Ty::Str))
                        }
                        (Ty::Str, "replace" | "replace_all" | "replaceAll") if args.len() == 2 => {
                            let (from, _) = self.expr(&args[0].value)?;
                            let (to, _) = self.expr(&args[1].value)?;
                            Ok((format!("({obj}).replace(&({from}), &({to}))"), Ty::Str))
                        }
                        (Ty::Str, "contains" | "includes") if args.len() == 1 => {
                            let (needle, _) = self.expr(&args[0].value)?;
                            Ok((format!("({obj}).contains(&({needle}))"), Ty::Bool))
                        }
                        (Ty::Str, "starts_with" | "startsWith") if args.len() == 1 => {
                            let (pfx, _) = self.expr(&args[0].value)?;
                            Ok((format!("({obj}).starts_with(&({pfx}))"), Ty::Bool))
                        }
                        (Ty::Str, "ends_with" | "endsWith") if args.len() == 1 => {
                            let (sfx, _) = self.expr(&args[0].value)?;
                            Ok((format!("({obj}).ends_with(&({sfx}))"), Ty::Bool))
                        }
                        (Ty::Int | Ty::Float, "to_fixed" | "toFixed") if args.len() <= 1 => {
                            let digits = if let Some(a) = args.first() {
                                self.expr(&a.value)?.0
                            } else {
                                "0".to_string()
                            };
                            Ok((format!("ae_to_fixed(({obj}) as f64, {digits})"), Ty::Str))
                        }
                        (Ty::List(elem), "appended") if args.len() == 1 => {
                            let (v, _) = self.expr(&args[0].value)?;
                            Ok((
                                format!("{{ let mut __v = ({obj}).clone(); __v.push({v}); __v }}"),
                                Ty::List(elem),
                            ))
                        }
                        (_, "to_string" | "toString") if args.is_empty() => {
                            Ok((format!("ae_text(&{obj})"), Ty::Str))
                        }
                        _ => Err(LIMIT),
                    };
                }

                let ExprKind::Ident(n) = &callee.kind else {
                    return Err(LIMIT);
                };

                // Model constructor: ModelName(field: expr, ...)
                if let Some(m) = self.models.get(n.as_str()) {
                    // Rust makes the values in the order they are written, as they are here.
                    let mut fields_rs = Vec::with_capacity(m.fields.len());
                    let mut given = HashSet::new();
                    for (pos, a) in args.iter().enumerate() {
                        let fname = a
                            .name
                            .clone()
                            .or_else(|| m.fields.get(pos).map(|f| f.name.clone()))
                            .ok_or(LIMIT)?;
                        let field = m.fields.iter().find(|f| f.name == fname).ok_or(LIMIT)?;
                        let v = self.give(&a.value, &map_ty(&field.ty, self.models)?)?;
                        fields_rs.push(format!("r#{fname}: {v}"));
                        given.insert(fname);
                    }
                    for f in m.fields.iter().filter(|f| !given.contains(&f.name)) {
                        let default = f.default.as_ref().ok_or(LIMIT)?;
                        let v = self.give(default, &map_ty(&f.ty, self.models)?)?;
                        fields_rs.push(format!("r#{}: {v}", f.name));
                    }
                    return Ok((
                        format!("M_{} {{ {} }}", m.name, fields_rs.join(", ")),
                        Ty::Model(m.name.clone()),
                    ));
                }

                if self.locals.contains_key(n.as_str()) || args.iter().any(|a| a.name.is_some()) {
                    return Err(LIMIT);
                }
                if let Some((rs_name, ret)) = self.functions.get(n.as_str()) {
                    let vals = self.arguments(n, args)?;
                    return Ok((format!("{rs_name}({})", vals.join(", ")), ret.clone()));
                }

                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.expr(&a.value)?);
                }

                match n.as_str() {
                    "print" if vals.len() == 1 => {
                        let shown = match &args[0].value.kind {
                            ExprKind::List(items) if items.is_empty() => "\"[]\"".to_string(),
                            _ => format!("ae_text(&{})", vals[0].0),
                        };
                        return Ok((format!("println!(\"{{}}\", {shown})"), Ty::Unit));
                    }
                    "len" if vals.len() == 1 => {
                        let units = if vals[0].1 == Ty::Str {
                            "encode_utf16().count()"
                        } else {
                            "len()"
                        };
                        return Ok((format!("(({}).{units} as i64)", vals[0].0), Ty::Int));
                    }
                    "ok" | "Ok" if vals.len() == 1 => {
                        return Ok((
                            format!("Ok({})", vals[0].0),
                            Ty::Result(Box::new(vals[0].1.clone())),
                        ));
                    }
                    "err" | "Err" if vals.len() == 1 => {
                        return Ok((
                            format!("Err(String::from({}))", vals[0].0),
                            Ty::Result(Box::new(Ty::Unit)),
                        ));
                    }
                    "some" | "Some" if vals.len() == 1 => {
                        return Ok((
                            format!("Some({})", vals[0].0),
                            Ty::Option(Box::new(vals[0].1.clone())),
                        ));
                    }
                    "abs" if vals.len() == 1 => {
                        return Ok((format!("({}).abs()", vals[0].0), vals[0].1.clone()));
                    }
                    "floor" | "ceil" | "round" if vals.len() == 1 => {
                        let v = format!("(({}) as f64)", vals[0].0);
                        let whole = match n.as_str() {
                            "round" => format!("ae_round({v})"),
                            _ => format!("{v}.{n}()"),
                        };
                        return Ok((format!("ae_whole({whole})"), Ty::Int));
                    }
                    "min" | "max" if !vals.is_empty() => {
                        let float = vals.iter().any(|(_, ty)| *ty == Ty::Float);
                        let mut all = vals.into_iter().map(|(v, ty)| {
                            if float && ty == Ty::Int {
                                format!("(({v}) as f64)")
                            } else {
                                format!("({v})")
                            }
                        });
                        let first = all.next().ok_or(LIMIT)?;
                        let call = if float {
                            format!("ae_{n}")
                        } else {
                            format!("Ord::{n}")
                        };
                        let best = all.fold(first, |a, b| format!("{call}({a}, {b})"));
                        return Ok((best, if float { Ty::Float } else { Ty::Int }));
                    }
                    _ => {}
                }
                Err(LIMIT)
            }
            _ => Err(LIMIT),
        }
    }
}

const NATIVE_JSON_TRAIT_RS: &str = r#"
trait AeJson {
  fn ae_json(&self, out: &mut String);
}
impl AeJson for i64 {
  fn ae_json(&self, out: &mut String) {
    use std::fmt::Write;
    let _ = write!(out, "{}", self);
  }
}
impl AeJson for f64 {
  fn ae_json(&self, out: &mut String) {
    use std::fmt::Write;
    if self.is_finite() { out.push_str(&ae_num(*self)); } else { out.push_str("null"); }
  }
}
impl AeJson for bool {
  fn ae_json(&self, out: &mut String) {
    out.push_str(if *self { "true" } else { "false" });
  }
}
impl AeJson for String {
  fn ae_json(&self, out: &mut String) {
    out.push('"');
    for ch in self.chars() {
      match ch {
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c if (c as u32) < 0x20 => {
          use std::fmt::Write;
          let _ = write!(out, "\\u{:04x}", c as u32);
        }
        c => out.push(c),
      }
    }
    out.push('"');
  }
}
impl<T: AeJson> AeJson for Vec<T> {
  fn ae_json(&self, out: &mut String) {
    out.push('[');
    for (i, item) in self.iter().enumerate() {
      if i > 0 { out.push(','); }
      item.ae_json(out);
    }
    out.push(']');
  }
}
impl<T: AeJson> AeJson for Option<T> {
  fn ae_json(&self, out: &mut String) {
    match self {
      Some(v) => v.ae_json(out),
      None => out.push_str("null"),
    }
  }
}
"#;

const NATIVE_HTTP_RUNTIME_RS: &str = r#"
fn ae_url_decode(s: &str) -> String {
  let bytes = s.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == b'%' && i + 2 < bytes.len() {
      if let Ok(hex) = std::str::from_utf8(&bytes[i+1..i+3]) {
        if let Ok(v) = u8::from_str_radix(hex, 16) {
          out.push(v);
          i += 3;
          continue;
        }
      }
    } else if bytes[i] == b'+' {
      out.push(b' ');
      i += 1;
      continue;
    }
    out.push(bytes[i]);
    i += 1;
  }
  String::from_utf8_lossy(&out).into_owned()
}

fn ae_query_param(query: &str, key: &str) -> Option<String> {
  for pair in query.split('&') {
    if let Some((k, v)) = pair.split_once('=') {
      if k == key { return Some(ae_url_decode(v)); }
    }
  }
  None
}

fn ae_json_unquote(raw: &str) -> Option<String> {
  let s = raw.trim();
  if s.len() < 2 || !s.starts_with('"') || !s.ends_with('"') { return None; }
  let inner = &s[1..s.len()-1];
  let mut out = String::with_capacity(inner.len());
  let mut chars = inner.chars();
  while let Some(c) = chars.next() {
    if c == '\\' {
      match chars.next()? {
        '"' => out.push('"'),
        '\\' => out.push('\\'),
        '/' => out.push('/'),
        'n' => out.push('\n'),
        'r' => out.push('\r'),
        't' => out.push('\t'),
        other => out.push(other),
      }
    } else {
      out.push(c);
    }
  }
  Some(out)
}

fn ae_json_field(body: &str, key: &str) -> Option<String> {
  let needle = format!("\"{}\"", key);
  let bytes = body.as_bytes();
  let mut i = 0;
  while let Some(pos) = body[i..].find(&needle) {
    let after = i + pos + needle.len();
    let rest = body[after..].trim_start();
    if let Some(val_rest) = rest.strip_prefix(':') {
      let v = val_rest.trim_start();
      if v.starts_with('"') {
        let mut end = 1;
        let vb = v.as_bytes();
        while end < vb.len() {
          if vb[end] == b'\\' { end += 2; continue; }
          if vb[end] == b'"' { return Some(v[..=end].to_string()); }
          end += 1;
        }
        return None;
      } else {
        let mut end = 0;
        for ch in v.chars() {
          if ch == ',' || ch == '}' || ch == ']' || ch.is_whitespace() { break; }
          end += ch.len_utf8();
        }
        return Some(v[..end].to_string());
      }
    }
    i = after;
    if i >= bytes.len() { break; }
  }
  None
}

fn ae_dispatch(method: &str, raw_path: &str, body: &str) -> (u16, String) {
  let (path, query) = match raw_path.split_once('?') {
    Some((p, q)) => (p, q),
    None => (raw_path, ""),
  };
  let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
  if matches!(path, "/_smoke/health" | "/_onza/health" | "/_orkalio/health" | "/_aether/health") {
    return (200, "{\"ok\":true,\"runtime\":\"smoke-native-rust\"}".to_string());
  }
  let segs: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
__DISPATCH__
  (404, "{\"error\":\"Not found\"}".to_string())
}

fn main() {
  use std::io::{Read, Write};
  use std::net::TcpListener;
  use std::thread;

  let host = std::env::var("SMOKE_HOST")
    .or_else(|_| std::env::var("ONZA_HOST"))
    .or_else(|_| std::env::var("ORKALIO_HOST"))
    .unwrap_or_else(|_| "127.0.0.1".to_string());
  let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_string());
  let addr = format!("{}:{}", host, port);
  let listener = TcpListener::bind(&addr).expect("bind failed");
  let local = listener.local_addr().unwrap();
  println!("[smoke-native-rust] Listening at http://{}:{}", host, local.port());

  for stream in listener.incoming().flatten() {
    let _ = stream.set_nodelay(true);
    thread::spawn(move || {
      let mut s = stream;
      let mut buf = vec![0u8; 8192];
      let mut filled = 0usize;
      let mut resp = String::with_capacity(512);
      loop {
        let n = match s.read(&mut buf[filled..]) {
          Ok(0) | Err(_) => break,
          Ok(n) => n,
        };
        filled += n;
        loop {
          let Some(hdr_end) = buf[..filled].windows(4).position(|w| w == b"\r\n\r\n") else {
            if filled == buf.len() { buf.resize(buf.len() * 2, 0); }
            break;
          };
          let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]);
          let mut lines = hdr_str.lines();
          let first = lines.next().unwrap_or("");
          let mut parts = first.split_whitespace();
          let method = parts.next().unwrap_or("GET").to_string();
          let target = parts.next().unwrap_or("/").to_string();
          let mut content_len = 0usize;
          for line in lines {
            if let Some((k, v)) = line.split_once(':') {
              if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
              }
            }
          }
          let total = hdr_end + 4 + content_len;
          if filled < total {
            if total > buf.len() { buf.resize(total, 0); }
            break;
          }
          let body = std::str::from_utf8(&buf[hdr_end + 4..total]).unwrap_or("");
          let (status, json) = ae_dispatch(&method, &target, body);
          let reason = match status { 200 => "OK", 201 => "Created", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", _ => "Error" };
          resp.clear();
          use std::fmt::Write as _;
          let _ = write!(
            resp,
            "HTTP/1.1 {} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\n\r\n{}",
            status, reason, json.len(), json
          );
          if s.write_all(resp.as_bytes()).is_err() { return; }
          if filled > total {
            buf.copy_within(total..filled, 0);
          }
          filled -= total;
        }
      }
    });
  }
}
"#;

/// Values as text, and the numbers and places every target treats alike.
const NATIVE_VALUES_RS: &str = r#"
trait AeShow {
  fn ae_show(&self, out: &mut String, inside: bool);
}
fn ae_text<T: AeShow>(value: &T) -> String {
  let mut out = String::new();
  value.ae_show(&mut out, false);
  out
}
fn ae_stop(why: String) -> ! {
  eprintln!("error: {why}");
  std::process::exit(1)
}
fn ae_num(v: f64) -> String {
  if v.is_nan() { return "NaN".into(); }
  if v.is_infinite() { return if v < 0.0 { "-Infinity".into() } else { "Infinity".into() }; }
  if v == 0.0 { return "0".into(); }
  // The fewest digits, and between two equally close numbers the even one.
  let mut text = format!("{v:e}");
  let places = text.trim_start_matches('-').find('e').unwrap_or(1).saturating_sub(2);
  let even = format!("{v:.places$e}");
  if even.parse() == Ok(v) { text = even; }
  let Some((digits, exp)) = text.split_once('e') else { return text };
  let exp: i32 = exp.parse().unwrap_or(0);
  if exp > 20 { return format!("{digits}e+{exp}"); }
  if exp < -6 { return text; }
  let sign = if v < 0.0 { "-" } else { "" };
  let digits: String = digits.chars().filter(|c| c.is_ascii_digit()).collect();
  if exp < 0 { return format!("{sign}0.{}{digits}", "0".repeat(-exp as usize - 1)); }
  let whole = exp as usize + 1;
  if digits.len() <= whole { return format!("{sign}{digits}{}", "0".repeat(whole - digits.len())); }
  format!("{sign}{}.{}", &digits[..whole], &digits[whole..])
}
fn ae_round(v: f64) -> f64 {
  let down = v.floor();
  if v - down >= 0.5 { down + 1.0 } else { down }
}
#[cold]
fn ae_too_large() -> ! { ae_stop("this number does not fit in an Int".into()) }
fn ae_fits(v: Option<i64>) -> i64 {
  match v { Some(v) => v, None => ae_too_large() }
}
fn ae_whole(v: f64) -> i64 {
  if !(v > -9.3e18 && v < 9.2e18) { ae_too_large() }
  v as i64
}
fn ae_min(a: f64, b: f64) -> f64 { if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) } }
fn ae_max(a: f64, b: f64) -> f64 { if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) } }
fn ae_to_fixed(v: f64, digits: i64) -> String {
  let digits = digits.clamp(0, 100) as usize;
  if !v.is_finite() || v.abs() >= 1e21 { return ae_num(v); }
  let scaled = v * 2f64.powi(digits as i32 + 1);
  let tie = scaled == scaled.floor() && format!("{:.*}", digits + 1, v).ends_with('5');
  // A tie goes away from zero: 2.5 is "3".
  let v = if tie { f64::from_bits(v.to_bits() + 1) } else { v };
  format!("{v:.digits$}")
}
/// White space as JavaScript has it.
fn ae_trim(s: &str) -> String {
  s.trim_matches(|c: char| c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())).to_string()
}
/// The order of JavaScript: by UTF-16 units, where an emoji comes before U+E000.
fn ae_text_order(a: &str, b: &str) -> std::cmp::Ordering { a.encode_utf16().cmp(b.encode_utf16()) }
fn ae_mod_i64(a: i64, b: i64) -> i64 {
  if b == 0 { ae_stop("the remainder of a division by 0 has no value".into()) }
  a.wrapping_rem(b)
}
fn ae_mod_f64(a: f64, b: f64) -> f64 {
  if b == 0.0 { ae_stop("the remainder of a division by 0 has no value".into()) }
  a % b
}
fn ae_at(index: i64, len: usize) -> usize {
  match usize::try_from(index) {
    Ok(i) if i < len => i,
    _ => ae_stop(format!("there is no item {index} in a list of {len}")),
  }
}
fn ae_item<T>(items: &[T], index: i64) -> &T {
  &items[ae_at(index, items.len())]
}
impl AeShow for i64 {
  fn ae_show(&self, out: &mut String, _inside: bool) { out.push_str(&self.to_string()); }
}
impl AeShow for f64 {
  fn ae_show(&self, out: &mut String, _inside: bool) { out.push_str(&ae_num(*self)); }
}
impl AeShow for bool {
  fn ae_show(&self, out: &mut String, _inside: bool) { out.push_str(if *self { "true" } else { "false" }); }
}
impl AeShow for String {
  fn ae_show(&self, out: &mut String, inside: bool) {
    if inside { self.ae_json(out) } else { out.push_str(self) }
  }
}
impl<T: AeShow> AeShow for Vec<T> {
  fn ae_show(&self, out: &mut String, _inside: bool) {
    out.push('[');
    for (i, item) in self.iter().enumerate() {
      if i > 0 { out.push_str(", "); }
      item.ae_show(out, true);
    }
    out.push(']');
  }
}
impl<T: AeShow> AeShow for Option<T> {
  fn ae_show(&self, out: &mut String, _inside: bool) {
    match self {
      Some(v) => { out.push_str("some("); v.ae_show(out, true); out.push(')'); }
      None => out.push_str("none"),
    }
  }
}
impl<T: AeShow> AeShow for Result<T, String> {
  fn ae_show(&self, out: &mut String, _inside: bool) {
    match self {
      Ok(v) => { out.push_str("ok("); v.ae_show(out, true); }
      Err(e) => { out.push_str("err("); e.ae_show(out, true); }
    }
    out.push(')');
  }
}
"#;
