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
function __ae_try(v) {
  if (v && (v._tag === "Ok" || v._tag === "Some")) return v.value;
  throw { __aeBail: true, v };
}
function __ae_ok_or(v, e) {
  return (v && v._tag === "Some") ? ok(v.value) : err(e);
}
function __ae_eq(a, b) {
  if (a === b) return true;
  if (a == null || b == null || typeof a !== "object" || typeof b !== "object") return false;
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (!__ae_eq(a[i], b[i])) return false;
    }
    return true;
  }
  const ka = Object.keys(a);
  const kb = Object.keys(b);
  if (ka.length !== kb.length) return false;
  for (const k of ka) {
    if (!Object.prototype.hasOwnProperty.call(b, k) || !__ae_eq(a[k], b[k])) return false;
  }
  return true;
}
function __ae_includes(col, item) {
  if (typeof col === "string") return col.includes(item);
  if (Array.isArray(col)) return col.some((x) => __ae_eq(x, item));
  return false;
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
function floor(n) { return Math.floor(Number(n)); }
function ceil(n) { return Math.ceil(Number(n)); }
function round(n) { return Math.round(Number(n)); }
function min(...a) { return Math.min(...a); }
function max(...a) { return Math.max(...a); }
function abs(n) { return Math.abs(Number(n)); }
const time = {
  wait(ms) { return new Promise((resolve) => setTimeout(resolve, Math.max(0, Number(ms) || 0))); }
};
"#;

#[derive(Clone, Default)]
pub struct EmitCtx {
    pub models: HashMap<String, Vec<String>>,
    pub enums: HashMap<String, HashMap<String, bool>>,
    pub services: HashSet<String>,
    pub views: HashSet<String>,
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
                Item::Enum(e) => {
                    let variants = e
                        .variants
                        .iter()
                        .map(|v| (v.name.clone(), v.payload.is_some()))
                        .collect();
                    ctx.enums.insert(e.name.clone(), variants);
                }
                Item::Service(s) => {
                    ctx.services.insert(s.name.clone());
                }
                Item::View(v) => {
                    ctx.views.insert(v.name.clone());
                }
                _ => {}
            }
        }
        ctx
    }
}

pub fn emit_enums_js(program: &Program) -> String {
    let mut out = String::new();
    for item in &program.items {
        if let Item::Enum(e) = item {
            let mut entries = Vec::new();
            let mut unit_vals = Vec::new();
            for v in &e.variants {
                if v.payload.is_some() {
                    entries.push(format!(
                        "  {}: (value) => ({{ _tag: {}, value }})",
                        v.name,
                        escape_str(&v.name)
                    ));
                } else {
                    entries.push(format!("  {}: {}", v.name, escape_str(&v.name)));
                    unit_vals.push(escape_str(&v.name));
                }
            }
            entries.push(format!("  values: () => [{}]", unit_vals.join(", ")));
            out.push_str(&format!(
                "const {} = Object.freeze({{\n{}\n}});\n\n",
                e.name,
                entries.join(",\n")
            ));
        }
    }
    out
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

pub fn emit_client_fns_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::new();
    for item in &program.items {
        if let Item::Fn(f) = item {
            let is_server_only = f.uses.iter().any(|e| {
                crate::checker::effect_realm(&e.name) == crate::checker::EffectRealm::ServerOnly
            });
            if !is_server_only {
                out.push_str(&emit_fn_js(f, ctx, false));
                out.push('\n');
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
pub enum Dest {
    Return,
    Discard,
    Assign(String),
    SyncStateAssign {
        prefix: String,
        var: String,
        sched: String,
    },
}

pub fn emit_fn_body(f: &FnDecl, ctx: &EmitCtx, indent: &str, owner: Option<&str>) -> String {
    let mut out = String::new();
    let returns_result = f
        .return_type
        .as_ref()
        .map_or(false, |t| t.name == "Result");

    for req in &f.requires {
        let cond = emit_expr(req, ctx);
        if returns_result {
            out.push_str(&format!(
                "{}if (!({})) return err(\"Validation failed: precondition not satisfied\");\n",
                indent, cond
            ));
        } else {
            let fn_label = match owner {
                Some(o) => format!("{}.{}", o, f.name),
                None => f.name.clone(),
            };
            out.push_str(&format!(
                "{}if (!({})) throw new Error(\"Contract violation in {}\");\n",
                indent, cond, fn_label
            ));
        }
    }

    if block_contains_try(&f.body) {
        let inner_indent = format!("{}  ", indent);
        out.push_str(&format!("{}try {{\n", indent));
        out.push_str(&emit_block_body_dest(
            &f.body,
            ctx,
            &Dest::Return,
            &inner_indent,
        ));
        out.push_str(&format!("{}}} catch (__e) {{\n", indent));
        out.push_str(&format!(
            "{}  if (__e && __e.__aeBail === true) return __e.v;\n",
            indent
        ));
        out.push_str(&format!("{}  throw __e;\n", indent));
        out.push_str(&format!("{}}}\n", indent));
    } else {
        out.push_str(&emit_block_body_dest(&f.body, ctx, &Dest::Return, indent));
    }
    out
}

pub fn emit_fn_js(f: &FnDecl, ctx: &EmitCtx, is_async: bool) -> String {
    let mut out = String::new();
    let params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let kw = if is_async { "async function" } else { "function" };
    out.push_str(&format!("{} {}({}) {{\n", kw, f.name, params.join(", ")));
    out.push_str(&emit_fn_body(f, ctx, "  ", None));
    out.push_str("}\n");
    out
}

pub fn emit_block_body(block: &Block, ctx: &EmitCtx, return_last: bool, indent: &str) -> String {
    let dest = if return_last {
        Dest::Return
    } else {
        Dest::Discard
    };
    emit_block_body_dest(block, ctx, &dest, indent)
}

pub fn emit_block_body_dest(block: &Block, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
    let mut out = String::new();
    let count = block.stmts.len();
    for (idx, stmt) in block.stmts.iter().enumerate() {
        let is_last = idx + 1 == count;
        if is_last && !matches!(dest, Dest::Discard) {
            if let Stmt::Expr(e) = stmt {
                out.push_str(&emit_dest_expr(e, ctx, dest, indent));
                continue;
            }
        }
        out.push_str(&emit_stmt(stmt, ctx, indent));
    }
    out
}

fn emit_dest_expr(expr: &Expr, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
    match &expr.kind {
        ExprKind::If { .. } => emit_if_stmt(expr, ctx, dest, indent),
        ExprKind::Match { .. } => emit_match_stmt(expr, ctx, dest, indent),
        ExprKind::Block(blk) => {
            let next_indent = format!("{}  ", indent);
            format!(
                "{}{{\n{}{}}}\n",
                indent,
                emit_block_body_dest(blk, ctx, dest, &next_indent),
                indent
            )
        }
        _ => match dest {
            Dest::Return => format!("{}return {};\n", indent, emit_expr(expr, ctx)),
            Dest::Discard => format!("{}{};\n", indent, emit_expr(expr, ctx)),
            Dest::Assign(lhs) => format!("{}{} = {};\n", indent, lhs, emit_expr(expr, ctx)),
            Dest::SyncStateAssign { prefix, var, sched } => format!(
                "{}{}.{} = {}; {}();\n",
                indent,
                prefix,
                var,
                emit_expr(expr, ctx),
                sched
            ),
        },
    }
}

fn emit_if_stmt(expr: &Expr, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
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
    out.push_str(&emit_block_body_dest(then_block, ctx, dest, &next_indent));
    out.push_str(&format!("{}}}", indent));
    if let Some(eb) = else_block {
        if eb.stmts.len() == 1 {
            if let Stmt::Expr(nested) = &eb.stmts[0] {
                if matches!(nested.kind, ExprKind::If { .. }) {
                    out.push_str(" else ");
                    let nested_str = emit_if_stmt(nested, ctx, dest, indent);
                    out.push_str(nested_str.trim_start());
                    return out;
                }
            }
        }
        out.push_str(" else {\n");
        out.push_str(&emit_block_body_dest(eb, ctx, dest, &next_indent));
        out.push_str(&format!("{}}}\n", indent));
    } else {
        out.push('\n');
    }
    out
}

fn emit_match_stmt(expr: &Expr, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
    let ExprKind::Match { subject, arms } = &expr.kind else {
        unreachable!()
    };
    let mvar = format!("__m_{}", expr.span.start);
    let inner = format!("{}  ", indent);
    let arm_indent = format!("{}    ", indent);
    let mut out = format!("{}{{\n{}const {} = {};\n", indent, inner, mvar, emit_expr(subject, ctx));
    for (idx, arm) in arms.iter().enumerate() {
        let kw = if idx == 0 { "if" } else { "else if" };
        let (cond, binding_stmt, bound_var) = pattern_match_parts(&arm.pattern, &mvar, ctx);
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
                out.push_str(&emit_block_body_dest(blk, &arm_ctx, dest, &arm_indent));
            }
            _ => {
                out.push_str(&emit_dest_expr(&arm.body, &arm_ctx, dest, &arm_indent));
            }
        }
        out.push_str(&format!("{}}}\n", inner));
    }
    if !arms.is_empty() {
        out.push_str(&format!(
            "{}else {{ throw new Error(\"Non-exhaustive match\"); }}\n",
            inner
        ));
    }
    out.push_str(&format!("{}}}\n", indent));
    out
}

pub(crate) fn pattern_match_parts(
    pattern: &Pattern,
    mvar: &str,
    ctx: &EmitCtx,
) -> (String, String, Option<String>) {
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
        Pattern::EnumVariant {
            enum_name,
            variant,
            binding,
            has_parens,
            ..
        } => {
            let has_payload = ctx
                .enums
                .get(enum_name)
                .and_then(|vs| vs.get(variant))
                .copied()
                .unwrap_or(*has_parens);
            if has_payload {
                let cond = format!(
                    "{} && typeof {} === \"object\" && {}._tag === {}",
                    mvar,
                    mvar,
                    mvar,
                    escape_str(variant)
                );
                let stmt = match binding {
                    Some(b) => format!("const {} = {}.value;", b, mvar),
                    None => String::new(),
                };
                (cond, stmt, binding.clone())
            } else {
                (
                    format!("{} === {}", mvar, escape_str(variant)),
                    String::new(),
                    None,
                )
            }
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
            span,
            ..
        } => {
            let kw = if *mutable { "let" } else { "const" };
            if matches!(
                value.kind,
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
            ) {
                let tmp = format!("__d_{}", span.start);
                let mut out = format!("{}let {};\n", indent, tmp);
                out.push_str(&emit_dest_expr(
                    value,
                    ctx,
                    &Dest::Assign(tmp.clone()),
                    indent,
                ));
                out.push_str(&format!("{}{} {} = {};\n", indent, kw, name, tmp));
                return out;
            }
            format!("{}{} {} = {};\n", indent, kw, name, emit_expr(value, ctx))
        }
        Stmt::Assign { target, value, .. } => {
            let sync_dest = if let ExprKind::Ident(var) = &target.kind {
                if ctx.state_vars.contains(var) && ctx.state_setter_mode == StateMode::SyncState {
                    let sched = if ctx.schedule_fn.is_empty() {
                        "__ae_schedule".to_string()
                    } else {
                        ctx.schedule_fn.clone()
                    };
                    Some(Dest::SyncStateAssign {
                        prefix: ctx.state_prefix.clone(),
                        var: var.clone(),
                        sched,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            if matches!(
                value.kind,
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
            ) {
                let dest = sync_dest.unwrap_or_else(|| Dest::Assign(emit_expr(target, ctx)));
                return emit_dest_expr(value, ctx, &dest, indent);
            }
            let rhs = emit_expr(value, ctx);
            if let Some(Dest::SyncStateAssign { prefix, var, sched }) = sync_dest {
                return format!("{}{}.{} = {}; {}();\n", indent, prefix, var, rhs, sched);
            }
            format!("{}{} = {};\n", indent, emit_expr(target, ctx), rhs)
        }
        Stmt::Return { value, .. } => match value {
            Some(v)
                if matches!(
                    v.kind,
                    ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
                ) =>
            {
                emit_dest_expr(v, ctx, &Dest::Return, indent)
            }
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
            // Emit statement-level `if`, `match`, and blocks as native JS statements so early `return` works!
            if matches!(
                e.kind,
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
            ) {
                return emit_dest_expr(e, ctx, &Dest::Discard, indent);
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
                BinaryOp::Eq => return format!("__ae_eq({}, {})", l, r),
                BinaryOp::Neq => return format!("(!__ae_eq({}, {}))", l, r),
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
            format!("__ae_try({})", emit_expr(inner, ctx))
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
                let (cond, binding_stmt, bound_var) = pattern_match_parts(&arm.pattern, "__m", ctx);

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
            if !arms.is_empty() {
                out.push_str("  else { throw new Error(\"Non-exhaustive match\"); }\n");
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
                    "ok_or" if args.len() == 1 => {
                        return format!(
                            "__ae_ok_or({}, {})",
                            obj_js,
                            emit_expr(&args[0].value, ctx)
                        );
                    }
                    "len" if args.is_empty() => return format!("__ae_len({})", obj_js),
                    "includes" if args.len() == 1 => {
                        return format!(
                            "__ae_includes({}, {})",
                            obj_js,
                            emit_expr(&args[0].value, ctx)
                        );
                    }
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

                // Service RPC call or async time.wait(...)
                if let ExprKind::Ident(root) = &object.kind {
                    if root == "time" && field == "wait" {
                        let rendered_args: Vec<String> =
                            args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
                        let call = format!("time.wait({})", rendered_args.join(", "));
                        return if ctx.async_service_calls {
                            format!("(await {})", call)
                        } else {
                            call
                        };
                    }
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
            if let ExprKind::Field { object, field } = &callee.kind {
                if let ExprKind::Ident(root) = &object.kind {
                    if ctx.services.contains(root) || (root == "time" && field == "wait") {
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

pub fn block_contains_try(block: &Block) -> bool {
    block.stmts.iter().any(|s| match s {
        Stmt::Let { value, .. } => expr_contains_try(value),
        Stmt::Assign { target, value, .. } => {
            expr_contains_try(target) || expr_contains_try(value)
        }
        Stmt::Return { value, .. } => value.as_ref().map_or(false, expr_contains_try),
        Stmt::Assert { cond, message, .. } => {
            expr_contains_try(cond) || message.as_ref().map_or(false, expr_contains_try)
        }
        Stmt::For { iter, body, .. } => expr_contains_try(iter) || block_contains_try(body),
        Stmt::Expr(e) => expr_contains_try(e),
    })
}

pub fn expr_contains_try(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Try(_) => true,
        ExprKind::Call { callee, args } => {
            expr_contains_try(callee) || args.iter().any(|a| expr_contains_try(&a.value))
        }
        ExprKind::Unary { expr, .. } => expr_contains_try(expr),
        ExprKind::Binary { left, right, .. } => expr_contains_try(left) || expr_contains_try(right),
        ExprKind::Field { object, .. } => expr_contains_try(object),
        ExprKind::Index { object, index } => expr_contains_try(object) || expr_contains_try(index),
        ExprKind::List(items) => items.iter().any(expr_contains_try),
        ExprKind::Block(blk) => block_contains_try(blk),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_contains_try(cond)
                || block_contains_try(then_block)
                || else_block.as_ref().map_or(false, block_contains_try)
        }
        ExprKind::Match { subject, arms } => {
            expr_contains_try(subject) || arms.iter().any(|a| expr_contains_try(&a.body))
        }
        ExprKind::Template(parts) => parts.iter().any(|p| match p {
            TemplatePart::Expr(e) => expr_contains_try(e),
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
