use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::json::escape_str;

pub const CORE_RUNTIME_JS: &str = r#"
function ok(value) { return { _tag: "Ok", value }; }
function err(error) { return { _tag: "Err", error }; }
function some(value) { return { _tag: "Some", value }; }
const None = { _tag: "None" };
function none() { return None; }
function Ok(value) { return ok(value); }
function Err(error) { return err(error); }
function Some(value) { return some(value); }

function __ae_is_ok(v) { return Boolean(v && v._tag === "Ok"); }
function __ae_is_err(v) { return Boolean(v && v._tag === "Err"); }
function __ae_is_some(v) { return Boolean(v && v._tag === "Some"); }
function __ae_is_none(v) { return Boolean(v && v._tag === "None"); }
function __ae_unwrap(v) {
  if (v && (v._tag === "Ok" || v._tag === "Some")) return v.value;
  throw new Error("Aether unwrap failed: " + JSON.stringify(v));
}
function __ae_len(v) {
  if (typeof v === "string" || Array.isArray(v)) return v.length;
  if (v && typeof v === "object") return Object.keys(v).length;
  return 0;
}
function len(v) { return __ae_len(v); }
function uid() {
  if (typeof crypto !== "undefined" && crypto.randomUUID) {
    return crypto.randomUUID().slice(0, 8);
  }
  return Math.random().toString(36).slice(2, 10);
}
function now() { return Date.now(); }
function print(...args) { console.log(...args); }
"#;

#[derive(Clone, Default)]
pub struct EmitCtx {
    pub models: HashMap<String, Vec<String>>,
    pub services: HashSet<String>,
    pub state_vars: HashSet<String>,
    pub derived_vars: HashSet<String>,
    pub async_fns: HashSet<String>,
    pub state_prefix: String,
    pub schedule_fn: String,
    pub state_setter_mode: StateMode,
    pub async_service_calls: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StateMode {
    #[default]
    Direct,
    SyncState,
}

impl EmitCtx {
    pub fn from_program(program: &Program) -> Self {
        let mut ctx = Self::default();
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    ctx.models.insert(
                        m.name.clone(),
                        m.fields.iter().map(|f| f.name.clone()).collect(),
                    );
                }
                Item::Service(s) => {
                    ctx.services.insert(s.name.clone());
                }
                _ => {}
            }
        }
        ctx
    }
}

pub fn emit_models_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::new();
    for item in &program.items {
        if let Item::Model(m) = item {
            out.push_str(&format!("function {}(input = {{}}) {{\n", m.name));
            for f in &m.fields {
                if let Some(def) = &f.default {
                    out.push_str(&format!(
                        "  const {} = (input.{} !== undefined && input.{} !== null) ? input.{} : {};\n",
                        f.name,
                        f.name,
                        f.name,
                        f.name,
                        emit_expr(def, ctx)
                    ));
                } else {
                    out.push_str(&format!("  const {} = input.{};\n", f.name, f.name));
                }
                if let Some(constraint) = &f.constraint {
                    out.push_str(&format!(
                        "  if (!({})) {{ throw new Error(\"Model constraint failed on {}.{}\"); }}\n",
                        emit_expr(constraint, ctx),
                        m.name,
                        f.name
                    ));
                }
            }
            let names: Vec<String> = m.fields.iter().map(|f| f.name.clone()).collect();
            out.push_str(&format!("  return {{ {} }};\n", names.join(", ")));
            out.push_str("}\n\n");
        }
    }
    out
}

pub fn emit_shared_fns_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::new();
    for item in &program.items {
        if let Item::Fn(f) = item {
            out.push_str(&emit_fn_js(f, ctx, false));
            out.push('\n');
        }
    }
    out
}

pub fn emit_fn_js(f: &FnDecl, ctx: &EmitCtx, is_async: bool) -> String {
    let mut out = String::new();
    let params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let kw = if is_async { "async function" } else { "function" };
    out.push_str(&format!("{} {}({}) {{\n", kw, f.name, params.join(", ")));

    let returns_result = f
        .return_type
        .as_ref()
        .map_or(false, |t| t.name == "Result");

    for req in &f.requires {
        let cond = emit_expr(req, ctx);
        if returns_result {
            out.push_str(&format!(
                "  if (!({})) return err(\"Validation failed: precondition not satisfied\");\n",
                cond
            ));
        } else {
            out.push_str(&format!(
                "  if (!({})) throw new Error(\"Contract violation in {}\");\n",
                cond, f.name
            ));
        }
    }

    out.push_str(&emit_block_body(&f.body, ctx, true, "  "));
    out.push_str("}\n");
    out
}

pub fn emit_block_body(block: &Block, ctx: &EmitCtx, return_last: bool, indent: &str) -> String {
    let mut out = String::new();
    let count = block.stmts.len();
    for (idx, stmt) in block.stmts.iter().enumerate() {
        let is_last = idx + 1 == count;
        if is_last && return_last {
            if let Stmt::Expr(e) = stmt {
                match &e.kind {
                    ExprKind::If { .. } => {
                        out.push_str(&emit_if_stmt(e, ctx, true, indent));
                    }
                    ExprKind::Match { .. } => {
                        out.push_str(&emit_match_stmt(e, ctx, true, indent));
                    }
                    _ => {
                        out.push_str(&format!("{}return {};\n", indent, emit_expr(e, ctx)));
                    }
                }
                continue;
            }
        }
        out.push_str(&emit_stmt(stmt, ctx, indent));
    }
    out
}

fn emit_if_stmt(expr: &Expr, ctx: &EmitCtx, return_last: bool, indent: &str) -> String {
    let ExprKind::If {
        cond,
        then_block,
        else_block,
    } = &expr.kind
    else {
        unreachable!()
    };
    let next_indent = format!("{}  ", indent);
    let mut out = format!("{}if ({}) {{\n", indent, emit_expr(cond, ctx));
    out.push_str(&emit_block_body(then_block, ctx, return_last, &next_indent));
    out.push_str(&format!("{}}}", indent));
    if let Some(eb) = else_block {
        if eb.stmts.len() == 1 {
            if let Stmt::Expr(nested) = &eb.stmts[0] {
                if matches!(nested.kind, ExprKind::If { .. }) {
                    out.push_str(" else ");
                    let nested_str = emit_if_stmt(nested, ctx, return_last, indent);
                    out.push_str(nested_str.trim_start());
                    return out;
                }
            }
        }
        out.push_str(" else {\n");
        out.push_str(&emit_block_body(eb, ctx, return_last, &next_indent));
        out.push_str(&format!("{}}}\n", indent));
    } else {
        out.push('\n');
    }
    out
}

fn emit_match_stmt(expr: &Expr, ctx: &EmitCtx, return_last: bool, indent: &str) -> String {
    let ExprKind::Match { subject, arms } = &expr.kind else {
        unreachable!()
    };
    let mvar = format!("__m_{}", expr.span.start);
    let inner = format!("{}  ", indent);
    let arm_indent = format!("{}    ", indent);
    let mut out = format!("{}{{\n{}const {} = {};\n", indent, inner, mvar, emit_expr(subject, ctx));
    for (idx, arm) in arms.iter().enumerate() {
        let kw = if idx == 0 { "if" } else { "else if" };
        let (cond, binding_stmt, bound_var) = pattern_match_parts(&arm.pattern, &mvar);
        let mut arm_ctx = ctx.clone();
        if let Some(bv) = bound_var {
            arm_ctx.state_vars.remove(&bv);
            arm_ctx.derived_vars.remove(&bv);
        }
        out.push_str(&format!("{}{} ({}) {{\n", inner, kw, cond));
        if !binding_stmt.is_empty() {
            out.push_str(&format!("{}{}\n", arm_indent, binding_stmt));
        }
        match &arm.body.kind {
            ExprKind::Block(blk) => {
                out.push_str(&emit_block_body(blk, &arm_ctx, return_last, &arm_indent));
            }
            _ if return_last => {
                out.push_str(&format!(
                    "{}return {};\n",
                    arm_indent,
                    emit_expr(&arm.body, &arm_ctx)
                ));
            }
            _ => {
                out.push_str(&format!(
                    "{}{};\n",
                    arm_indent,
                    emit_expr(&arm.body, &arm_ctx)
                ));
            }
        }
        out.push_str(&format!("{}}}\n", inner));
    }
    out.push_str(&format!("{}}}\n", indent));
    out
}

fn pattern_match_parts(pattern: &Pattern, mvar: &str) -> (String, String, Option<String>) {
    match pattern {
        Pattern::Wildcard(_) => ("true".to_string(), String::new(), None),
        Pattern::None(_) => (
            format!("{} && {}._tag === \"None\"", mvar, mvar),
            String::new(),
            None,
        ),
        Pattern::Variant { tag, binding, .. } => {
            let cond = format!("{} && {}._tag === {}", mvar, mvar, escape_str(tag));
            let field = if tag == "Err" { "error" } else { "value" };
            let stmt = match binding {
                Some(b) => format!("const {} = {}.{};", b, mvar, field),
                None => String::new(),
            };
            (cond, stmt, binding.clone())
        }
        Pattern::Ident(b, _) => (
            "true".to_string(),
            format!("const {} = {};", b, mvar),
            Some(b.clone()),
        ),
        Pattern::Int(n, _) => (format!("{} === {}", mvar, n), String::new(), None),
        Pattern::Bool(b, _) => (
            format!("{} === {}", mvar, if *b { "true" } else { "false" }),
            String::new(),
            None,
        ),
        Pattern::Str(s, _) => (format!("{} === {}", mvar, escape_str(s)), String::new(), None),
    }
}

pub fn emit_stmt(stmt: &Stmt, ctx: &EmitCtx, indent: &str) -> String {
    match stmt {
        Stmt::Let {
            mutable,
            name,
            value,
            ..
        } => {
            let kw = if *mutable { "let" } else { "const" };
            format!("{}{} {} = {};\n", indent, kw, name, emit_expr(value, ctx))
        }
        Stmt::Assign { target, value, .. } => {
            let rhs = emit_expr(value, ctx);
            if let ExprKind::Ident(var) = &target.kind {
                if ctx.state_vars.contains(var) && ctx.state_setter_mode == StateMode::SyncState {
                    let sched = if ctx.schedule_fn.is_empty() {
                        "__ae_schedule"
                    } else {
                        ctx.schedule_fn.as_str()
                    };
                    return format!(
                        "{}{}.{} = {}; {}();\n",
                        indent, ctx.state_prefix, var, rhs, sched
                    );
                }
            }
            format!("{}{} = {};\n", indent, emit_expr(target, ctx), rhs)
        }
        Stmt::Return { value, .. } => match value {
            Some(v) => format!("{}return {};\n", indent, emit_expr(v, ctx)),
            None => format!("{}return;\n", indent),
        },
        Stmt::Assert { cond, message, .. } => {
            let c = emit_expr(cond, ctx);
            let msg = match message {
                Some(m) => emit_expr(m, ctx),
                None => escape_str(&format!("Assertion failed: {}", c)),
            };
            format!("{}if (!({})) throw new Error({});\n", indent, c, msg)
        }
        Stmt::For {
            var, iter, body, ..
        } => {
            let mut s = format!("{}for (const {} of {}) {{\n", indent, var, emit_expr(iter, ctx));
            let next_indent = format!("{}  ", indent);
            s.push_str(&emit_block_body(body, ctx, false, &next_indent));
            s.push_str(&format!("{}}}\n", indent));
            s
        }
        Stmt::Expr(e) => {
            // Emit statement-level `if` and `match` as native JS statements so early `return` works!
            if matches!(e.kind, ExprKind::If { .. }) {
                return emit_if_stmt(e, ctx, false, indent);
            }
            if matches!(e.kind, ExprKind::Match { .. }) {
                return emit_match_stmt(e, ctx, false, indent);
            }
            // Handle state.push(...) mutation cleanly for SyncState
            if let ExprKind::Call { callee, args } = &e.kind {
                if let ExprKind::Field { object, field } = &callee.kind {
                    if let ExprKind::Ident(var) = &object.kind {
                        if ctx.state_vars.contains(var)
                            && field == "push"
                            && args.len() == 1
                            && ctx.state_setter_mode == StateMode::SyncState
                        {
                            let arg_js = emit_expr(&args[0].value, ctx);
                            let sched = if ctx.schedule_fn.is_empty() {
                                "__ae_schedule"
                            } else {
                                ctx.schedule_fn.as_str()
                            };
                            return format!(
                                "{}{}.{} = [...{}.{}, {}]; {}();\n",
                                indent,
                                ctx.state_prefix,
                                var,
                                ctx.state_prefix,
                                var,
                                arg_js,
                                sched
                            );
                        }
                    }
                }
            }
            format!("{}{};\n", indent, emit_expr(e, ctx))
        }
    }
}

pub fn emit_expr(expr: &Expr, ctx: &EmitCtx) -> String {
    match &expr.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Float(f) => f.to_string(),
        ExprKind::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        ExprKind::Str(s) => escape_str(s),
        ExprKind::Template(parts) => {
            let mut out = String::from("`");
            for p in parts {
                match p {
                    TemplatePart::Literal(l) => {
                        for ch in l.chars() {
                            match ch {
                                '`' => out.push_str("\\`"),
                                '\\' => out.push_str("\\\\"),
                                '$' => out.push_str("\\$"),
                                c => out.push(c),
                            }
                        }
                    }
                    TemplatePart::Expr(e) => {
                        out.push_str("${");
                        out.push_str(&emit_expr(e, ctx));
                        out.push('}');
                    }
                }
            }
            out.push('`');
            out
        }
        ExprKind::Ident(name) => {
            if ctx.state_vars.contains(name) && ctx.state_setter_mode == StateMode::SyncState {
                format!("{}.{}", ctx.state_prefix, name)
            } else if ctx.derived_vars.contains(name)
                && ctx.state_setter_mode == StateMode::SyncState
            {
                format!("derived_{}()", name)
            } else {
                name.clone()
            }
        }
        ExprKind::Bind(name) => name.clone(),
        ExprKind::List(items) => {
            let inner: Vec<String> = items.iter().map(|i| emit_expr(i, ctx)).collect();
            format!("[{}]", inner.join(", "))
        }
        ExprKind::Unary { op, expr } => {
            let op_str = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
            };
            format!("({}{})", op_str, emit_expr(expr, ctx))
        }
        ExprKind::Binary { left, op, right } => {
            let l = emit_expr(left, ctx);
            let r = emit_expr(right, ctx);
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "===",
                BinaryOp::Neq => "!==",
                BinaryOp::Lt => "<",
                BinaryOp::LtEq => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::GtEq => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::Range => {
                    return format!(
                        "Array.from({{ length: ({}) - ({}) }}, (_, i) => i + ({}))",
                        r, l, l
                    );
                }
            };
            format!("({} {} {})", l, op_str, r)
        }
        ExprKind::Field { object, field } => {
            format!("{}.{}", emit_expr(object, ctx), field)
        }
        ExprKind::Index { object, index } => {
            format!("{}[{}]", emit_expr(object, ctx), emit_expr(index, ctx))
        }
        ExprKind::Try(inner) => {
            format!("__ae_unwrap({})", emit_expr(inner, ctx))
        }
        ExprKind::Lambda { params, body } => {
            let mut inner_ctx = ctx.clone();
            for p in params {
                inner_ctx.state_vars.remove(p);
                inner_ctx.derived_vars.remove(p);
            }
            let is_async = expr_contains_service_call(body, ctx);
            let prefix = if is_async && ctx.async_service_calls {
                "async "
            } else {
                ""
            };
            match &body.kind {
                ExprKind::Block(blk) => {
                    format!(
                        "{}({}) => {{\n{}}}",
                        prefix,
                        params.join(", "),
                        emit_block_body(blk, &inner_ctx, true, "  ")
                    )
                }
                _ => {
                    format!(
                        "{}({}) => ({})",
                        prefix,
                        params.join(", "),
                        emit_expr(body, &inner_ctx)
                    )
                }
            }
        }
        ExprKind::Block(blk) => {
            let is_async = block_contains_service_call(blk, ctx) && ctx.async_service_calls;
            let aw = if is_async { "await (async () => {\n" } else { "(() => {\n" };
            format!("{}{}}})()", aw, emit_block_body(blk, ctx, true, "  "))
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            let is_async = (block_contains_service_call(then_block, ctx)
                || else_block
                    .as_ref()
                    .map_or(false, |b| block_contains_service_call(b, ctx)))
                && ctx.async_service_calls;
            let head = if is_async {
                "await (async () => { if ("
            } else {
                "(() => { if ("
            };
            let mut out = format!(
                "{}{}) {{\n{}}}",
                head,
                emit_expr(cond, ctx),
                emit_block_body(then_block, ctx, true, "  ")
            );
            if let Some(eb) = else_block {
                out.push_str(&format!(
                    " else {{\n{}}}",
                    emit_block_body(eb, ctx, true, "  ")
                ));
            }
            out.push_str(" })()");
            out
        }
        ExprKind::Match { subject, arms } => {
            let is_async = (expr_contains_service_call(subject, ctx)
                || arms
                    .iter()
                    .any(|a| expr_contains_service_call(&a.body, ctx)))
                && ctx.async_service_calls;
            let head = if is_async {
                "await (async () => {\n"
            } else {
                "(() => {\n"
            };
            let mut out = String::from(head);
            out.push_str(&format!("  const __m = {};\n", emit_expr(subject, ctx)));
            for (idx, arm) in arms.iter().enumerate() {
                let kw = if idx == 0 { "if" } else { "else if" };
                let (cond, binding_stmt, bound_var) = match &arm.pattern {
                    Pattern::Wildcard(_) => ("true".to_string(), String::new(), None),
                    Pattern::None(_) => {
                        ("__m && __m._tag === \"None\"".to_string(), String::new(), None)
                    }
                    Pattern::Variant { tag, binding, .. } => {
                        let cond = format!("__m && __m._tag === {}", escape_str(tag));
                        let field = if tag == "Err" { "error" } else { "value" };
                        let stmt = match binding {
                            Some(b) => format!("const {} = __m.{}; ", b, field),
                            None => String::new(),
                        };
                        (cond, stmt, binding.clone())
                    }
                    Pattern::Ident(b, _) => (
                        "true".to_string(),
                        format!("const {} = __m; ", b),
                        Some(b.clone()),
                    ),
                    Pattern::Int(n, _) => (format!("__m === {}", n), String::new(), None),
                    Pattern::Bool(b, _) => (
                        format!("__m === {}", if *b { "true" } else { "false" }),
                        String::new(),
                        None,
                    ),
                    Pattern::Str(s, _) => (
                        format!("__m === {}", escape_str(s)),
                        String::new(),
                        None,
                    ),
                };

                let mut arm_ctx = ctx.clone();
                if let Some(bv) = bound_var {
                    arm_ctx.state_vars.remove(&bv);
                    arm_ctx.derived_vars.remove(&bv);
                }

                let body_js = match &arm.body.kind {
                    ExprKind::Block(blk) => emit_block_body(blk, &arm_ctx, true, "    "),
                    _ => format!("    return {};\n", emit_expr(&arm.body, &arm_ctx)),
                };
                out.push_str(&format!(
                    "  {} ({}) {{\n    {}\n{}  }}\n",
                    kw, cond, binding_stmt, body_js
                ));
            }
            out.push_str("})()");
            out
        }
        ExprKind::Call { callee, args } => {
            // Helper methods on Result/Option/List/String
            if let ExprKind::Field { object, field } = &callee.kind {
                let obj_js = emit_expr(object, ctx);
                match field.as_str() {
                    "is_ok" if args.is_empty() => return format!("__ae_is_ok({})", obj_js),
                    "is_err" if args.is_empty() => return format!("__ae_is_err({})", obj_js),
                    "is_some" if args.is_empty() => return format!("__ae_is_some({})", obj_js),
                    "is_none" if args.is_empty() => return format!("__ae_is_none({})", obj_js),
                    "unwrap" if args.is_empty() => return format!("__ae_unwrap({})", obj_js),
                    "len" if args.is_empty() => return format!("__ae_len({})", obj_js),
                    "sorted" if args.len() == 1 => {
                        return format!(
                            "[...({})].sort({})",
                            obj_js,
                            emit_expr(&args[0].value, ctx)
                        );
                    }
                    "with" => {
                        let mut pairs = Vec::new();
                        for arg in args {
                            if let Some(name) = &arg.name {
                                pairs.push(format!("{}: {}", name, emit_expr(&arg.value, ctx)));
                            }
                        }
                        return format!("({{ ...({}), {} }})", obj_js, pairs.join(", "));
                    }
                    _ => {}
                }

                // Service RPC call: Tasks.create(...)
                if let ExprKind::Ident(root) = &object.kind {
                    if ctx.services.contains(root) {
                        let rendered_args: Vec<String> =
                            args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
                        let call = format!("{}.{}({})", root, field, rendered_args.join(", "));
                        return if ctx.async_service_calls {
                            format!("(await {})", call)
                        } else {
                            call
                        };
                    }
                }
            }

            // Model constructor with named or positional args
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(fields) = ctx.models.get(name) {
                    let mut pairs = Vec::new();
                    for (idx, arg) in args.iter().enumerate() {
                        let key = match &arg.name {
                            Some(n) => n.clone(),
                            None => fields.get(idx).cloned().unwrap_or_else(|| format!("_{}", idx)),
                        };
                        pairs.push(format!("{}: {}", key, emit_expr(&arg.value, ctx)));
                    }
                    return format!("{}({{ {} }})", name, pairs.join(", "));
                }
                // Async view method call
                if ctx.async_fns.contains(name) && ctx.async_service_calls {
                    let rendered_args: Vec<String> =
                        args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
                    return format!("(await {}({}))", name, rendered_args.join(", "));
                }
            }

            let rendered_args: Vec<String> =
                args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
            format!("{}({})", emit_expr(callee, ctx), rendered_args.join(", "))
        }
    }
}

pub fn block_contains_service_call(block: &Block, ctx: &EmitCtx) -> bool {
    block.stmts.iter().any(|s| match s {
        Stmt::Let { value, .. } => expr_contains_service_call(value, ctx),
        Stmt::Assign { target, value, .. } => {
            expr_contains_service_call(target, ctx) || expr_contains_service_call(value, ctx)
        }
        Stmt::Return { value, .. } => value
            .as_ref()
            .map_or(false, |v| expr_contains_service_call(v, ctx)),
        Stmt::Assert { cond, .. } => expr_contains_service_call(cond, ctx),
        Stmt::For { iter, body, .. } => {
            expr_contains_service_call(iter, ctx) || block_contains_service_call(body, ctx)
        }
        Stmt::Expr(e) => expr_contains_service_call(e, ctx),
    })
}

pub fn expr_contains_service_call(expr: &Expr, ctx: &EmitCtx) -> bool {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { object, .. } = &callee.kind {
                if let ExprKind::Ident(root) = &object.kind {
                    if ctx.services.contains(root) {
                        return true;
                    }
                }
            }
            if let ExprKind::Ident(name) = &callee.kind {
                if ctx.async_fns.contains(name) {
                    return true;
                }
            }
            expr_contains_service_call(callee, ctx)
                || args.iter().any(|a| expr_contains_service_call(&a.value, ctx))
        }
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => {
            expr_contains_service_call(expr, ctx)
        }
        ExprKind::Binary { left, right, .. } => {
            expr_contains_service_call(left, ctx) || expr_contains_service_call(right, ctx)
        }
        ExprKind::Field { object, .. } => expr_contains_service_call(object, ctx),
        ExprKind::Index { object, index } => {
            expr_contains_service_call(object, ctx) || expr_contains_service_call(index, ctx)
        }
        ExprKind::List(items) => items.iter().any(|i| expr_contains_service_call(i, ctx)),
        ExprKind::Block(blk) => block_contains_service_call(blk, ctx),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_contains_service_call(cond, ctx)
                || block_contains_service_call(then_block, ctx)
                || else_block
                    .as_ref()
                    .map_or(false, |b| block_contains_service_call(b, ctx))
        }
        ExprKind::Match { subject, arms } => {
            expr_contains_service_call(subject, ctx)
                || arms.iter().any(|a| expr_contains_service_call(&a.body, ctx))
        }
        ExprKind::Template(parts) => parts.iter().any(|p| match p {
            TemplatePart::Expr(e) => expr_contains_service_call(e, ctx),
            TemplatePart::Literal(_) => false,
        }),
        ExprKind::Lambda { .. }
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Ident(_)
        | ExprKind::Bind(_) => false,
    }
}
