//! Zig native backend (`--target zig`).
//!
//! Emits clean Zig 0.13+ source (`main.zig` + `build.zig`) featuring:
//! - `std.heap.ArenaAllocator` with `.retain_capacity` per HTTP request
//! - Explicit `@Vector(4, f64)` / `@Vector(4, i64)` SIMD reduction helpers
//! - Multi-threaded HTTP/1.1 keep-alive server for `service` programs
//! - Automatic compilation via `zig build-exe -OReleaseFast` when `zig` is installed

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

const ZIG_LIMIT: &str = "Zig backend supports pure console programs and stateless HTTP services with Int, Float, Bool, String, List<Int>/List<Float>, model, loops, and JSON. Use --target server or --target console for full runtime features.";

#[derive(Clone, Debug, PartialEq, Eq)]
enum ZTy {
    Int,
    Float,
    Bool,
    Str,
    Void,
    ListInt,
    ListFloat,
    Model(String),
}

impl ZTy {
    fn zig_type(&self) -> String {
        match self {
            ZTy::Int => "i64".into(),
            ZTy::Float => "f64".into(),
            ZTy::Bool => "bool".into(),
            ZTy::Str => "[]const u8".into(),
            ZTy::Void => "void".into(),
            ZTy::ListInt => "[]const i64".into(),
            ZTy::ListFloat => "[]const f64".into(),
            ZTy::Model(n) => format!("M_{n}"),
        }
    }
}

fn map_zig_ty(t: &TypeExpr, models: &HashMap<&str, &ModelDecl>) -> Result<ZTy, &'static str> {
    match t.name.as_str() {
        "Int" => Ok(ZTy::Int),
        "Float" => Ok(ZTy::Float),
        "Bool" => Ok(ZTy::Bool),
        "String" => Ok(ZTy::Str),
        "Void" => Ok(ZTy::Void),
        "List" => match t.args.first().map(|e| e.name.as_str()) {
            Some("Int") => Ok(ZTy::ListInt),
            Some("Float") => Ok(ZTy::ListFloat),
            _ => Err(ZIG_LIMIT),
        },
        name if models.contains_key(name) => Ok(ZTy::Model(name.to_string())),
        _ => Err(ZIG_LIMIT),
    }
}

fn zig_escape(s: &str) -> String {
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

pub fn emit_zig(program: &Program) -> Result<String, &'static str> {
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
                    return Err(ZIG_LIMIT);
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
                    && (f.type_params.is_empty()
                        || f.type_params.iter().any(|tp| !tp.bounds.is_empty())) => {}
            Item::Test(_)
            | Item::Import(_)
            | Item::Const(_)
            | Item::TypeAlias(_)
            | Item::Trait(_)
            | Item::TraitImpl(_) => {}
            _ => return Err(ZIG_LIMIT),
        }
    }

    let is_console_mode = console::entry(program).is_some() && !has_http;
    if !is_console_mode && !has_http {
        return Err(ZIG_LIMIT);
    }

    let mut functions: HashMap<String, (String, ZTy)> = HashMap::new();
    let mut fn_list: Vec<(String, &FnDecl)> = Vec::new();
    let mut counter = 0usize;

    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.type_params.iter().any(|tp| !tp.bounds.is_empty()) {
                continue;
            }
            let ret = match &f.return_type {
                Some(t) => map_zig_ty(t, &models)?,
                None => ZTy::Void,
            };
            let zname = format!("ae_f{counter}");
            counter += 1;
            functions.insert(f.name.clone(), (zname.clone(), ret));
            fn_list.push((zname, f));
        }
    }

    let mut svc_methods: Vec<(&ServiceDecl, &FnDecl, String, ZTy)> = Vec::new();
    for s in &services {
        for m in &s.methods {
            let ret = match &m.return_type {
                Some(t) => map_zig_ty(t, &models)?,
                None => ZTy::Void,
            };
            let zname = format!("ae_s{counter}");
            counter += 1;
            functions.insert(
                format!("{}.{}", s.name, m.name),
                (zname.clone(), ret.clone()),
            );
            svc_methods.push((s, m, zname, ret));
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
    out.push_str(ZIG_PRELUDE);

    for m in &model_order {
        out.push_str(&format!("const M_{} = struct {{\n", m.name));
        for f in &m.fields {
            let ft = map_zig_ty(&f.ty, &models)?;
            out.push_str(&format!("    f_{}: {},\n", f.name, ft.zig_type()));
        }
        out.push_str("    pub fn writeJson(self: @This(), writer: anytype) !void {\n");
        out.push_str("        try writer.writeByte('{');\n");
        for (i, f) in m.fields.iter().enumerate() {
            if i > 0 {
                out.push_str("        try writer.writeByte(',');\n");
            }
            out.push_str(&format!(
                "        try writer.writeAll({});\n",
                zig_escape(&format!("\"{}\":", f.name))
            ));
            let ft = map_zig_ty(&f.ty, &models)?;
            out.push_str(&emit_zig_json_write(
                "writer",
                &format!("self.f_{}", f.name),
                &ft,
            ));
        }
        out.push_str("        try writer.writeByte('}');\n    }\n};\n\n");
    }

    for (zname, f) in &fn_list {
        let mut sc = ZScope {
            functions: &functions,
            models: &models,
            impl_calls: &program.impl_calls,
            locals: HashMap::new(),
            next_id: 0,
        };
        out.push_str(&sc.emit_fn(f, zname, &consts)?);
    }
    for (_, m, zname, _) in &svc_methods {
        let mut sc = ZScope {
            functions: &functions,
            models: &models,
            impl_calls: &program.impl_calls,
            locals: HashMap::new(),
            next_id: 0,
        };
        out.push_str(&sc.emit_fn(m, zname, &consts)?);
    }

    if is_console_mode {
        let main = console::entry(program).ok_or(ZIG_LIMIT)?;
        if !main.params.is_empty() || main.return_type.is_some() {
            return Err(ZIG_LIMIT);
        }
        out.push_str(&format!(
            "pub fn main() !void {{\n    var arena = std.heap.ArenaAllocator.init(std.heap.page_allocator);\n    defer arena.deinit();\n    {}(arena.allocator());\n}}\n",
            functions["main"].0
        ));
    } else {
        out.push_str(&emit_zig_http_server(&svc_methods, &models)?);
    }

    Ok(out)
}

fn emit_zig_json_write(writer: &str, val: &str, ty: &ZTy) -> String {
    match ty {
        ZTy::Int => format!("        try {writer}.print(\"{{d}}\", .{{{val}}});\n"),
        ZTy::Float => format!("        try {writer}.print(\"{{d}}\", .{{{val}}});\n"),
        ZTy::Bool => {
            format!("        try {writer}.writeAll(if ({val}) \"true\" else \"false\");\n")
        }
        ZTy::Str => format!("        try aeWriteJsonStr({writer}, {val});\n"),
        ZTy::ListInt => format!("        try aeWriteJsonSliceI64({writer}, {val});\n"),
        ZTy::ListFloat => format!("        try aeWriteJsonSliceF64({writer}, {val});\n"),
        ZTy::Model(_) => format!("        try ({val}).writeJson({writer});\n"),
        ZTy::Void => format!("        try {writer}.writeAll(\"null\");\n"),
    }
}

fn emit_zig_http_server(
    svc_methods: &[(&ServiceDecl, &FnDecl, String, ZTy)],
    models: &HashMap<&str, &ModelDecl>,
) -> Result<String, &'static str> {
    let mut dispatch = String::new();
    for (_, m, zname, ret_ty) in svc_methods {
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
                "    if (std.mem.eql(u8, method, {}) and std.mem.eql(u8, path, {})) {{\n",
                zig_escape(&route.method),
                zig_escape(&route.path)
            ));
        } else {
            dispatch.push_str(&format!(
                "    if (std.mem.eql(u8, method, {}) and segs.len == {}",
                zig_escape(&route.method),
                route_segs.len()
            ));
            for (i, seg) in route_segs.iter().enumerate() {
                if !seg.starts_with(':') {
                    dispatch.push_str(&format!(
                        " and std.mem.eql(u8, segs[{i}], {})",
                        zig_escape(seg)
                    ));
                }
            }
            dispatch.push_str(") {\n");
        }

        let mut args = vec!["alloc".to_string()];
        for (idx, p) in m.params.iter().enumerate() {
            let pty = map_zig_ty(&p.ty, models)?;
            let var = format!("arg_{idx}");
            if path_set.contains(p.name.as_str()) {
                let seg_idx = route_segs
                    .iter()
                    .position(|s| s.strip_prefix(':') == Some(p.name.as_str()))
                    .ok_or(ZIG_LIMIT)?;
                dispatch.push_str(&emit_zig_parse(&var, &format!("segs[{seg_idx}]"), &pty)?);
            } else {
                dispatch.push_str(&emit_zig_parse(
                    &var,
                    &format!(
                        "aeQueryParam(query, {}) orelse return .{{ .status = 400 }}",
                        zig_escape(&p.name)
                    ),
                    &pty,
                )?);
            }
            args.push(var);
        }

        if *ret_ty == ZTy::Void {
            dispatch.push_str(&format!(
                "        {zname}({});\n        try out.writeAll(\"null\");\n        return .{{ .status = 200 }};\n    }}\n",
                args.join(", ")
            ));
        } else {
            dispatch.push_str(&format!(
                "        const res = {zname}({});\n{}        return .{{ .status = 200 }};\n    }}\n",
                args.join(", "),
                emit_zig_json_write("out", "res", ret_ty)
            ));
        }
    }

    Ok(ZIG_HTTP_SERVER.replace("__ZIG_DISPATCH__", &dispatch))
}

fn emit_zig_parse(var: &str, raw: &str, ty: &ZTy) -> Result<String, &'static str> {
    match ty {
        ZTy::Str => Ok(format!("        const {var}: []const u8 = {raw};\n")),
        ZTy::Int => Ok(format!(
            "        const {var}: i64 = std.fmt.parseInt(i64, {raw}, 10) catch return .{{ .status = 400 }};\n"
        )),
        ZTy::Float => Ok(format!(
            "        const {var}: f64 = std.fmt.parseFloat(f64, {raw}) catch return .{{ .status = 400 }};\n"
        )),
        ZTy::Bool => Ok(format!(
            "        const {var}: bool = std.mem.eql(u8, {raw}, \"true\") or std.mem.eql(u8, {raw}, \"1\");\n"
        )),
        _ => Err(ZIG_LIMIT),
    }
}

struct ZScope<'a> {
    functions: &'a HashMap<String, (String, ZTy)>,
    models: &'a HashMap<&'a str, &'a ModelDecl>,
    impl_calls: &'a HashMap<crate::span::Span, (String, bool)>,
    locals: HashMap<String, (String, ZTy)>,
    next_id: usize,
}

impl<'a> ZScope<'a> {
    fn alloc(&mut self, name: &str, ty: ZTy) -> String {
        let zname = format!("v{}", self.next_id);
        self.next_id += 1;
        self.locals.insert(name.to_string(), (zname.clone(), ty));
        zname
    }

    fn emit_fn(
        &mut self,
        f: &'a FnDecl,
        zname: &str,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        let ret = match &f.return_type {
            Some(t) => map_zig_ty(t, self.models)?,
            None => ZTy::Void,
        };
        let mut params = vec!["alloc: std.mem.Allocator".to_string()];
        for (i, p) in f.params.iter().enumerate() {
            let pt = map_zig_ty(&p.ty, self.models)?;
            params.push(format!("p{i}: {}", pt.zig_type()));
            self.locals.insert(p.name.clone(), (format!("p{i}"), pt));
        }
        let mut out = format!(
            "fn {zname}({}) {} {{\n    _ = alloc;\n",
            params.join(", "),
            ret.zig_type()
        );
        for c in consts {
            let (val, ty) = self.expr(&c.value)?;
            let v = self.alloc(&c.name, ty.clone());
            out.push_str(&format!(
                "    const {v}: {} = {val};\n    _ = &{v};\n",
                ty.zig_type()
            ));
        }
        let has_ret = ret != ZTy::Void;
        out.push_str(&self.block(&f.body, has_ret)?);
        out.push_str("}\n\n");
        Ok(out)
    }

    fn block(&mut self, block: &Block, ret_tail: bool) -> Result<String, &'static str> {
        let saved = self.locals.clone();
        let mut out = String::new();
        for (pos, stmt) in block.stmts.iter().enumerate() {
            let is_tail = ret_tail && pos + 1 == block.stmts.len();
            match stmt {
                Stmt::Let {
                    mutable,
                    name,
                    ty: ann,
                    value,
                    ..
                } => {
                    let (val, mut ty) = self.expr(value)?;
                    if let Some(t) = ann {
                        ty = map_zig_ty(t, self.models)?;
                    }
                    let var = self.alloc(name, ty.clone());
                    let kw = if *mutable { "var" } else { "const" };
                    out.push_str(&format!(
                        "    {kw} {var}: {} = {val};\n    _ = &{var};\n",
                        ty.zig_type()
                    ));
                }
                Stmt::Assign { target, value, .. } => {
                    let ExprKind::Ident(name) = &target.kind else {
                        return Err(ZIG_LIMIT);
                    };
                    let (var, _) = self.locals.get(name.as_str()).ok_or(ZIG_LIMIT)?.clone();
                    let (val, _) = self.expr(value)?;
                    out.push_str(&format!("    {var} = {val};\n"));
                }
                Stmt::While { cond, body, .. } => {
                    let (c, _) = self.expr(cond)?;
                    let b = self.block(body, false)?;
                    out.push_str(&format!("    while ({c}) {{\n{b}    }}\n"));
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    let ExprKind::Binary { left, op, right } = &iter.kind else {
                        return Err(ZIG_LIMIT);
                    };
                    let cmp = match op {
                        BinaryOp::Range => "<",
                        BinaryOp::RangeInclusive => "<=",
                        _ => return Err(ZIG_LIMIT),
                    };
                    let (l, _) = self.expr(left)?;
                    let (r, _) = self.expr(right)?;
                    let saved_for = self.locals.clone();
                    let v = self.alloc(var, ZTy::Int);
                    let end_v = format!("end_{}", self.next_id);
                    self.next_id += 1;
                    let b = self.block(body, false)?;
                    self.locals = saved_for;
                    out.push_str(&format!(
                        "    {{\n        var {v}: i64 = {l};\n        const {end_v}: i64 = {r};\n        while ({v} {cmp} {end_v}) : ({v} += 1) {{\n{b}        }}\n    }}\n"
                    ));
                }
                Stmt::Break(_) => out.push_str("    break;\n"),
                Stmt::Continue(_) => out.push_str("    continue;\n"),
                Stmt::Return { value: Some(v), .. } => {
                    let (val, _) = self.expr(v)?;
                    out.push_str(&format!("    return {val};\n"));
                }
                Stmt::Return { value: None, .. } => out.push_str("    return;\n"),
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
                            out.push_str(&format!(
                                "    if ({c}) {{\n{tb}    }} else {{\n{ebs}    }}\n"
                            ));
                        } else {
                            out.push_str(&format!("    if ({c}) {{\n{tb}    }}\n"));
                        }
                    } else {
                        let (val, ty) = self.expr(e)?;
                        if is_tail && ty != ZTy::Void {
                            out.push_str(&format!("    return {val};\n"));
                        } else if ty == ZTy::Void {
                            out.push_str(&format!("    {val};\n"));
                        } else {
                            out.push_str(&format!("    _ = {val};\n"));
                        }
                    }
                }
                _ => return Err(ZIG_LIMIT),
            }
        }
        self.locals = saved;
        Ok(out)
    }

    fn expr(&mut self, expr: &Expr) -> Result<(String, ZTy), &'static str> {
        match &expr.kind {
            ExprKind::Int(n) => Ok((format!("@as(i64, {n})"), ZTy::Int)),
            ExprKind::Float(f) => {
                let s = format!("{f:?}");
                let lit = if s.contains('.') || s.contains('e') || s.contains('E') {
                    s
                } else {
                    format!("{s}.0")
                };
                Ok((format!("@as(f64, {lit})"), ZTy::Float))
            }
            ExprKind::Bool(b) => Ok((if *b { "true" } else { "false" }.into(), ZTy::Bool)),
            ExprKind::Str(s) => Ok((zig_escape(s), ZTy::Str)),
            ExprKind::Ident(n) => self.locals.get(n.as_str()).cloned().ok_or(ZIG_LIMIT),
            ExprKind::List(items) => {
                let mut vals = Vec::with_capacity(items.len());
                let mut is_float = false;
                for item in items {
                    let (v, t) = self.expr(item)?;
                    if t == ZTy::Float {
                        is_float = true;
                    }
                    vals.push(v);
                }
                if is_float {
                    Ok((format!("&[_]f64{{ {} }}", vals.join(", ")), ZTy::ListFloat))
                } else {
                    Ok((format!("&[_]i64{{ {} }}", vals.join(", ")), ZTy::ListInt))
                }
            }
            ExprKind::Field { object, field } => {
                let (obj, ty) = self.expr(object)?;
                match ty {
                    ZTy::Model(mname) => {
                        let m = self.models.get(mname.as_str()).ok_or(ZIG_LIMIT)?;
                        let f = m
                            .fields
                            .iter()
                            .find(|f| f.name == *field)
                            .ok_or(ZIG_LIMIT)?;
                        let fty = map_zig_ty(&f.ty, self.models)?;
                        Ok((format!("({obj}).f_{field}"), fty))
                    }
                    _ => Err(ZIG_LIMIT),
                }
            }
            ExprKind::Unary { op, expr } => {
                let (v, ty) = self.expr(expr)?;
                match op {
                    UnaryOp::Neg => Ok((format!("(-({v}))"), ty)),
                    UnaryOp::Not => Ok((format!("(!({v}))"), ZTy::Bool)),
                }
            }
            ExprKind::Binary { left, op, right } => {
                let (l, lt) = self.expr(left)?;
                let (r, rt) = self.expr(right)?;
                let num_ty = if lt == ZTy::Float || rt == ZTy::Float {
                    ZTy::Float
                } else {
                    ZTy::Int
                };
                match op {
                    BinaryOp::Add if lt == ZTy::Str || rt == ZTy::Str => {
                        Ok((format!("aeStrCat(alloc, {l}, {r})"), ZTy::Str))
                    }
                    BinaryOp::Add => Ok((format!("(({l}) + ({r}))"), num_ty)),
                    BinaryOp::Sub => Ok((format!("(({l}) - ({r}))"), num_ty)),
                    BinaryOp::Mul => Ok((format!("(({l}) * ({r}))"), num_ty)),
                    // Dividing always gives a Float: 7 / 2 is 3.5.
                    BinaryOp::Div => {
                        let float = |side: &str, ty: &ZTy| match ty {
                            ZTy::Int => {
                                format!("@as(f64, @floatFromInt(@as(i64, {side})))")
                            }
                            _ => format!("({side})"),
                        };
                        Ok((
                            format!("({} / {})", float(&l, &lt), float(&r, &rt)),
                            ZTy::Float,
                        ))
                    }
                    BinaryOp::Mod => Ok((format!("@rem({l}, {r})"), ZTy::Int)),
                    BinaryOp::Eq if lt == ZTy::Str && rt == ZTy::Str => {
                        Ok((format!("std.mem.eql(u8, {l}, {r})"), ZTy::Bool))
                    }
                    BinaryOp::Neq if lt == ZTy::Str && rt == ZTy::Str => {
                        Ok((format!("(!std.mem.eql(u8, {l}, {r}))"), ZTy::Bool))
                    }
                    BinaryOp::Eq => Ok((format!("(({l}) == ({r}))"), ZTy::Bool)),
                    BinaryOp::Neq => Ok((format!("(({l}) != ({r}))"), ZTy::Bool)),
                    BinaryOp::Lt => Ok((format!("(({l}) < ({r}))"), ZTy::Bool)),
                    BinaryOp::LtEq => Ok((format!("(({l}) <= ({r}))"), ZTy::Bool)),
                    BinaryOp::Gt => Ok((format!("(({l}) > ({r}))"), ZTy::Bool)),
                    BinaryOp::GtEq => Ok((format!("(({l}) >= ({r}))"), ZTy::Bool)),
                    BinaryOp::And => Ok((format!("(({l}) and ({r}))"), ZTy::Bool)),
                    BinaryOp::Or => Ok((format!("(({l}) or ({r}))"), ZTy::Bool)),
                    BinaryOp::Range | BinaryOp::RangeInclusive => Err(ZIG_LIMIT),
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let (c, _) = self.expr(cond)?;
                let Some(eb) = else_block else {
                    return Err(ZIG_LIMIT);
                };
                if then_block.stmts.len() == 1 && eb.stmts.len() == 1 {
                    if let (Stmt::Expr(te), Stmt::Expr(ee)) = (&then_block.stmts[0], &eb.stmts[0]) {
                        let (tv, tt) = self.expr(te)?;
                        let (ev, _) = self.expr(ee)?;
                        return Ok((format!("(if ({c}) ({tv}) else ({ev}))"), tt));
                    }
                }
                Err(ZIG_LIMIT)
            }
            ExprKind::Template(parts) => {
                let mut fmt = String::new();
                let mut args = Vec::new();
                for part in parts {
                    match part {
                        TemplatePart::Literal(s) => {
                            for ch in s.chars() {
                                if ch == '{' {
                                    fmt.push_str("{{");
                                } else if ch == '}' {
                                    fmt.push_str("}}");
                                } else {
                                    fmt.push(ch);
                                }
                            }
                        }
                        TemplatePart::Expr(e) => {
                            let (v, ty) = self.expr(e)?;
                            match ty {
                                ZTy::Str => fmt.push_str("{s}"),
                                ZTy::Int | ZTy::Float => fmt.push_str("{d}"),
                                ZTy::Bool => fmt.push_str("{}"),
                                _ => return Err(ZIG_LIMIT),
                            }
                            args.push(v);
                        }
                    }
                }
                Ok((
                    format!(
                        "(std.fmt.allocPrint(alloc, {}, .{{ {} }}) catch \"\")",
                        zig_escape(&fmt),
                        args.join(", ")
                    ),
                    ZTy::Str,
                ))
            }
            ExprKind::Call { callee, args } => {
                if let Some((mangled, has_self)) = self.impl_calls.get(&callee.span).cloned() {
                    if let Some((zname, ret)) = self.functions.get(&mangled).cloned() {
                        let mut vals = vec!["alloc".to_string()];
                        if has_self {
                            if let ExprKind::Field { object, .. } = &callee.kind {
                                vals.push(self.expr(object)?.0);
                            }
                        }
                        for a in args {
                            vals.push(self.expr(&a.value)?.0);
                        }
                        return Ok((format!("{zname}({})", vals.join(", ")), ret));
                    }
                    return Err(ZIG_LIMIT);
                }
                if let ExprKind::Field { object, field } = &callee.kind {
                    let (obj, ty) = self.expr(object)?;
                    return match (ty, field.as_str()) {
                        (ZTy::ListInt, "sum") if args.is_empty() => {
                            Ok((format!("aeSumI64Simd({obj})"), ZTy::Int))
                        }
                        (ZTy::ListFloat, "sum") if args.is_empty() => {
                            Ok((format!("aeSumF64Simd({obj})"), ZTy::Float))
                        }
                        (ZTy::ListInt | ZTy::ListFloat | ZTy::Str, "len") if args.is_empty() => {
                            Ok((format!("@as(i64, @intCast(({obj}).len))"), ZTy::Int))
                        }
                        _ => Err(ZIG_LIMIT),
                    };
                }
                let ExprKind::Ident(n) = &callee.kind else {
                    return Err(ZIG_LIMIT);
                };
                if let Some(m) = self.models.get(n.as_str()) {
                    let mut by_name: HashMap<String, String> = HashMap::new();
                    for (pos, a) in args.iter().enumerate() {
                        let fname = a
                            .name
                            .clone()
                            .or_else(|| m.fields.get(pos).map(|f| f.name.clone()))
                            .ok_or(ZIG_LIMIT)?;
                        let (v, _) = self.expr(&a.value)?;
                        by_name.insert(fname, v);
                    }
                    let mut fields = Vec::with_capacity(m.fields.len());
                    for f in &m.fields {
                        let v = if let Some(given) = by_name.remove(&f.name) {
                            given
                        } else if let Some(def) = &f.default {
                            self.expr(def)?.0
                        } else {
                            return Err(ZIG_LIMIT);
                        };
                        fields.push(format!(".f_{} = {v}", f.name));
                    }
                    return Ok((
                        format!("M_{}{{ {} }}", m.name, fields.join(", ")),
                        ZTy::Model(m.name.clone()),
                    ));
                }

                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.expr(&a.value)?);
                }
                if n == "print" && vals.len() == 1 {
                    let (v, ty) = &vals[0];
                    let spec = match ty {
                        ZTy::Str => "{s}\\n",
                        ZTy::Int | ZTy::Float => "{d}\\n",
                        ZTy::Bool => "{}\\n",
                        _ => return Err(ZIG_LIMIT),
                    };
                    return Ok((
                        format!(
                            "std.io.getStdOut().writer().print(\"{spec}\", .{{{v}}}) catch {{}}"
                        ),
                        ZTy::Void,
                    ));
                }
                let (zname, ret) = self.functions.get(n.as_str()).ok_or(ZIG_LIMIT)?;
                let mut zargs = vec!["alloc".to_string()];
                zargs.extend(vals.into_iter().map(|(v, _)| v));
                Ok((format!("{zname}({})", zargs.join(", ")), ret.clone()))
            }
            _ => Err(ZIG_LIMIT),
        }
    }
}

pub fn build_zig(program: &Program, out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let source = emit_zig(program)?;
    let dir = out_dir.join("zig");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zig_path = dir.join("main.zig");
    let build_zig_path = dir.join("build.zig");
    fs::write(&zig_path, &source).map_err(|e| e.to_string())?;
    fs::write(&build_zig_path, ZIG_BUILD_FILE).map_err(|e| e.to_string())?;
    let mut artifacts = vec![zig_path.clone(), build_zig_path];

    if Command::new("zig").arg("version").output().is_ok() {
        let bin_name = format!("main{}", std::env::consts::EXE_SUFFIX);
        let bin_path = dir.join(&bin_name);
        let out = Command::new("zig")
            .current_dir(&dir)
            .args(["build-exe", "-OReleaseFast", "main.zig", "-femit-bin=main"])
            .output()
            .map_err(|e| format!("Failed invoking zig: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "Zig compilation failed:\n{}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        if bin_path.exists() {
            artifacts.push(bin_path);
        }
    }
    Ok(artifacts)
}

const ZIG_BUILD_FILE: &str = r#"const std = @import("std");

pub fn build(b: *std.Build) void {
    const target = b.standardTargetOptions(.{});
    const optimize = b.standardOptimizeOption(.{ .preferred_optimize_mode = .ReleaseFast });
    const exe = b.addExecutable(.{
        .name = "smoke-app",
        .root_source_file = b.path("main.zig"),
        .target = target,
        .optimize = optimize,
    });
    b.installArtifact(exe);
}
"#;

const ZIG_PRELUDE: &str = r#"// Generated by Smoke Zig backend (ArenaAllocator + @Vector SIMD + Multi-Core HTTP)
const std = @import("std");

fn aeSumF64Simd(slice: []const f64) f64 {
    const Vec = @Vector(4, f64);
    var acc: Vec = @splat(0.0);
    var i: usize = 0;
    while (i + 4 <= slice.len) : (i += 4) {
        const v: Vec = slice[i..][0..4].*;
        acc += v;
    }
    var total: f64 = @reduce(.Add, acc);
    while (i < slice.len) : (i += 1) total += slice[i];
    return total;
}

fn aeSumI64Simd(slice: []const i64) i64 {
    const Vec = @Vector(4, i64);
    var acc: Vec = @splat(0);
    var i: usize = 0;
    while (i + 4 <= slice.len) : (i += 4) {
        const v: Vec = slice[i..][0..4].*;
        acc += v;
    }
    var total: i64 = @reduce(.Add, acc);
    while (i < slice.len) : (i += 1) total += slice[i];
    return total;
}

fn aeStrCat(alloc: std.mem.Allocator, a: []const u8, b: []const u8) []const u8 {
    return std.fmt.allocPrint(alloc, "{s}{s}", .{ a, b }) catch "";
}

fn aeWriteJsonStr(writer: anytype, s: []const u8) !void {
    try writer.writeByte('"');
    for (s) |c| switch (c) {
        '"' => try writer.writeAll("\\\""),
        '\\' => try writer.writeAll("\\\\"),
        '\n' => try writer.writeAll("\\n"),
        '\r' => try writer.writeAll("\\r"),
        '\t' => try writer.writeAll("\\t"),
        else => try writer.writeByte(c),
    };
    try writer.writeByte('"');
}

fn aeWriteJsonSliceI64(writer: anytype, xs: []const i64) !void {
    try writer.writeByte('[');
    for (xs, 0..) |x, i| {
        if (i > 0) try writer.writeByte(',');
        try writer.print("{d}", .{x});
    }
    try writer.writeByte(']');
}

fn aeWriteJsonSliceF64(writer: anytype, xs: []const f64) !void {
    try writer.writeByte('[');
    for (xs, 0..) |x, i| {
        if (i > 0) try writer.writeByte(',');
        try writer.print("{d}", .{x});
    }
    try writer.writeByte(']');
}

"#;

const ZIG_HTTP_SERVER: &str = r#"
const DispatchResult = struct { status: u16 };

fn aeQueryParam(query: []const u8, key: []const u8) ?[]const u8 {
    var it = std.mem.splitScalar(u8, query, '&');
    while (it.next()) |pair| {
        if (std.mem.indexOfScalar(u8, pair, '=')) |eq| {
            if (std.mem.eql(u8, pair[0..eq], key)) return pair[eq + 1 ..];
        }
    }
    return null;
}

fn aeDispatch(alloc: std.mem.Allocator, method: []const u8, target: []const u8, out: anytype) !DispatchResult {
    const q_idx = std.mem.indexOfScalar(u8, target, '?');
    var path = if (q_idx) |i| target[0..i] else target;
    const query = if (q_idx) |i| target[i + 1 ..] else "";
    while (path.len > 1 and path[path.len - 1] == '/') path = path[0 .. path.len - 1];
    if (std.mem.eql(u8, path, "/_aether/health") or std.mem.eql(u8, path, "/_orkalio/health") or std.mem.eql(u8, path, "/_onza/health") or std.mem.eql(u8, path, "/_smoke/health")) {
        try out.writeAll("{\"ok\":true,\"runtime\":\"smoke-zig\"}");
        return .{ .status = 200 };
    }
    var seg_buf: [32][]const u8 = undefined;
    var seg_count: usize = 0;
    var seg_it = std.mem.tokenizeScalar(u8, path, '/');
    while (seg_it.next()) |s| {
        if (seg_count < seg_buf.len) {
            seg_buf[seg_count] = s;
            seg_count += 1;
        }
    }
    const segs = seg_buf[0..seg_count];
    _ = segs;
    _ = query;
__ZIG_DISPATCH__
    try out.writeAll("{\"error\":\"Not found\"}");
    return .{ .status = 404 };
}

fn handleConn(conn: std.net.Server.Connection) void {
    defer conn.stream.close();
    var arena = std.heap.ArenaAllocator.init(std.heap.page_allocator);
    defer arena.deinit();
    var buf: [8192]u8 = undefined;
    var json_buf = std.ArrayList(u8).init(std.heap.page_allocator);
    defer json_buf.deinit();
    var resp_buf = std.ArrayList(u8).init(std.heap.page_allocator);
    defer resp_buf.deinit();

    while (true) {
        const n = conn.stream.read(&buf) catch break;
        if (n == 0) break;
        const req = buf[0..n];
        const line_end = std.mem.indexOf(u8, req, "\r\n") orelse break;
        var parts = std.mem.tokenizeScalar(u8, req[0..line_end], ' ');
        const method = parts.next() orelse "GET";
        const target = parts.next() orelse "/";

        _ = arena.reset(.retain_capacity);
        json_buf.clearRetainingCapacity();
        resp_buf.clearRetainingCapacity();
        const res = aeDispatch(arena.allocator(), method, target, json_buf.writer()) catch DispatchResult{ .status = 500 };
        const reason = if (res.status == 200) "OK" else if (res.status == 400) "Bad Request" else "Not Found";
        resp_buf.writer().print(
            "HTTP/1.1 {d} {s}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {d}\r\nAccess-Control-Allow-Origin: *\r\nConnection: keep-alive\r\n\r\n",
            .{ res.status, reason, json_buf.items.len },
        ) catch break;
        resp_buf.appendSlice(json_buf.items) catch break;
        conn.stream.writeAll(resp_buf.items) catch break;
    }
}

pub fn main() !void {
    const port_str = std.process.getEnvVarOwned(std.heap.page_allocator, "PORT") catch "3000";
    const port = std.fmt.parseInt(u16, port_str, 10) catch 3000;
    const addr = try std.net.Address.parseIp("127.0.0.1", port);
    var srv = try addr.listen(.{ .reuse_address = true });
    defer srv.deinit();
    std.io.getStdOut().writer().print("[smoke-zig] Listening at http://127.0.0.1:{d}\n", .{port}) catch {};
    while (true) {
        const conn = srv.accept() catch continue;
        const th = std.Thread.spawn(.{}, handleConn, .{conn}) catch {
            conn.stream.close();
            continue;
        };
        th.detach();
    }
}
"#;
