//! Lightweight AST/IR optimization pass shared by all codegen targets.
//!
//! Performs safe, semantics-preserving transformations in a single fast pass:
//! - Top-level scalar `const` propagation (respecting local shadowing)
//! - Constant folding (`Int`, `Float`, `Bool`, `String`, and constant `Template`s)
//! - Algebraic simplifications (`!!x`, `--x`, `x * 1`, `x - 0`, `x / 1`, `true && x`, `false || x`)
//! - Dead-branch and unreachable-statement elimination
//! - Optional inlining of small pure single-expression helper functions (enabled for
//!   minified / native / C / Zig / WASM builds so hot loops avoid call overhead)

use std::collections::{HashMap, HashSet};

use crate::ast::*;

#[derive(Clone)]
struct InlineFn {
    params: Vec<String>,
    /// Constants the body reads. A caller may have another meaning for these names.
    outside: Vec<String>,
    float: bool,
    body: Expr,
}

pub fn optimize_program(program: &Program, inline_small_fns: bool) -> Program {
    let mut out = program.clone();

    // 1. Fold top-level const declarations and (in aggressive/minified/native builds) collect scalar literals for propagation.
    let mut consts: HashMap<String, ExprKind> = HashMap::new();
    for item in &mut out.items {
        if let Item::Const(c) = item {
            let empty_shadow = HashSet::new();
            fold_expr(&mut c.value, &consts, &empty_shadow, &HashMap::new(), 0);
            if inline_small_fns && is_numeric_or_bool_lit(&c.value.kind) {
                consts.insert(c.name.clone(), c.value.kind.clone());
            }
        }
    }

    // 2. Collect small pure single-expression helper functions eligible for safe inlining.
    let mut inlinable: HashMap<String, InlineFn> = HashMap::new();
    if inline_small_fns {
        for item in &out.items {
            let Item::Fn(f) = item else { continue };
            if f.name == "main"
                || f.extern_from.is_some()
                || !f.uses.is_empty()
                || !f.requires.is_empty()
                || !f.ensures.is_empty()
                || !f.type_params.is_empty()
                || f.body.stmts.len() != 1
            {
                continue;
            }
            let body_expr = match &f.body.stmts[0] {
                Stmt::Return { value: Some(e), .. } | Stmt::Expr(e) => e,
                _ => continue,
            };
            // An Int given to a Float parameter becomes a Float, which only a call does.
            let float = |ty: &TypeExpr| ty.name == "Float";
            let floats = f.params.iter().filter(|p| float(&p.ty)).count();
            let same_number = match f.return_type.as_ref().is_some_and(float) {
                true => floats == f.params.len(),
                false => floats == 0,
            };
            if expr_node_count(body_expr) <= 14
                && same_number
                && !expr_calls_ident(body_expr, &f.name)
                && expr_is_inline_safe(body_expr)
            {
                let params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
                let mut outside = Vec::new();
                names_outside(body_expr, &params, &mut outside);
                inlinable.insert(
                    f.name.clone(),
                    InlineFn {
                        params,
                        outside,
                        float: floats > 0,
                        body: body_expr.clone(),
                    },
                );
            }
        }
    }

    // 3. Optimize every function, service method, view, model default, and test body.
    for item in &mut out.items {
        match item {
            Item::Fn(f) => {
                let mut shadow: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
                fold_block(&mut f.body, &consts, &mut shadow, &inlinable, 0);
            }
            Item::Service(s) => {
                for m in &mut s.methods {
                    let mut shadow: HashSet<String> =
                        m.params.iter().map(|p| p.name.clone()).collect();
                    fold_block(&mut m.body, &consts, &mut shadow, &inlinable, 0);
                }
            }
            Item::View(v) => {
                let mut base_shadow: HashSet<String> =
                    v.params.iter().map(|p| p.name.clone()).collect();
                for st in &mut v.states {
                    fold_expr(&mut st.init, &consts, &base_shadow, &inlinable, 0);
                    base_shadow.insert(st.name.clone());
                }
                for d in &mut v.deriveds {
                    fold_expr(&mut d.expr, &consts, &base_shadow, &inlinable, 0);
                    base_shadow.insert(d.name.clone());
                }
                if let Some(b) = &mut v.on_mount {
                    let mut sh = base_shadow.clone();
                    fold_block(b, &consts, &mut sh, &inlinable, 0);
                }
                for hook in &mut v.on_live {
                    let mut sh = base_shadow.clone();
                    fold_block(&mut hook.body, &consts, &mut sh, &inlinable, 0);
                }
                for ch in &mut v.on_channel {
                    let mut sh = base_shadow.clone();
                    sh.insert(ch.param.clone());
                    fold_block(&mut ch.body, &consts, &mut sh, &inlinable, 0);
                }
                for m in &mut v.methods {
                    let mut sh = base_shadow.clone();
                    for p in &m.params {
                        sh.insert(p.name.clone());
                    }
                    fold_block(&mut m.body, &consts, &mut sh, &inlinable, 0);
                }
                fold_ui_nodes(&mut v.render, &consts, &base_shadow, &inlinable);
            }
            Item::Model(m) => {
                let empty = HashSet::new();
                for f in &mut m.fields {
                    if let Some(def) = &mut f.default {
                        fold_expr(def, &consts, &empty, &inlinable, 0);
                    }
                }
            }
            Item::Test(t) => {
                let mut sh = HashSet::new();
                fold_block(&mut t.body, &consts, &mut sh, &inlinable, 0);
            }
            Item::Const(_)
            | Item::Enum(_)
            | Item::TypeAlias(_)
            | Item::Trait(_)
            | Item::TraitImpl(_)
            | Item::Route(_)
            | Item::Import(_) => {}
        }
    }

    out
}

fn is_numeric_or_bool_lit(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_)
    )
}

fn is_pure_atomic(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Ident(_)
    )
}

fn expr_node_count(expr: &Expr) -> usize {
    1 + match &expr.kind {
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => expr_node_count(expr),
        ExprKind::Binary { left, right, .. } => expr_node_count(left) + expr_node_count(right),
        ExprKind::Call { callee, args } => {
            expr_node_count(callee)
                + args
                    .iter()
                    .map(|a| expr_node_count(&a.value))
                    .sum::<usize>()
        }
        ExprKind::Field { object, .. } => expr_node_count(object),
        ExprKind::Index { object, index } => expr_node_count(object) + expr_node_count(index),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_node_count(cond)
                + block_node_count(then_block)
                + else_block.as_ref().map_or(0, block_node_count)
        }
        ExprKind::Block(b) | ExprKind::Optimistic(b) => block_node_count(b),
        _ => 0,
    }
}

fn block_node_count(b: &Block) -> usize {
    b.stmts
        .iter()
        .map(|s| match s {
            Stmt::Expr(e) | Stmt::Let { value: e, .. } => expr_node_count(e),
            Stmt::Return { value: Some(e), .. } => expr_node_count(e),
            _ => 8,
        })
        .sum()
}

fn expr_calls_ident(expr: &Expr, name: &str) -> bool {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            matches!(&callee.kind, ExprKind::Ident(c) if c == name)
                || expr_calls_ident(callee, name)
                || args.iter().any(|a| expr_calls_ident(&a.value, name))
        }
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => expr_calls_ident(expr, name),
        ExprKind::Binary { left, right, .. } => {
            expr_calls_ident(left, name) || expr_calls_ident(right, name)
        }
        ExprKind::Field { object, .. } => expr_calls_ident(object, name),
        ExprKind::Index { object, index } => {
            expr_calls_ident(object, name) || expr_calls_ident(index, name)
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_calls_ident(cond, name)
                || then_block.stmts.iter().any(|s| stmt_calls_ident(s, name))
                || else_block
                    .as_ref()
                    .is_some_and(|b| b.stmts.iter().any(|s| stmt_calls_ident(s, name)))
        }
        _ => false,
    }
}

fn stmt_calls_ident(stmt: &Stmt, name: &str) -> bool {
    match stmt {
        Stmt::Expr(e) | Stmt::Let { value: e, .. } => expr_calls_ident(e, name),
        Stmt::Return { value: Some(e), .. } => expr_calls_ident(e, name),
        _ => false,
    }
}

fn expr_is_inline_safe(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Ident(_) => true,
        ExprKind::Unary { expr, .. } => expr_is_inline_safe(expr),
        ExprKind::Binary { left, right, .. } => {
            expr_is_inline_safe(left) && expr_is_inline_safe(right)
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            let block_ok = |b: &Block| {
                b.stmts.len() == 1 && matches!(&b.stmts[0], Stmt::Expr(e) if expr_is_inline_safe(e))
            };
            expr_is_inline_safe(cond)
                && block_ok(then_block)
                && else_block.as_ref().is_some_and(block_ok)
        }
        _ => false,
    }
}

/// The names a function reads that are not its parameters.
fn names_outside(expr: &Expr, params: &[String], out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Ident(name) if !params.contains(name) => out.push(name.clone()),
        ExprKind::Unary { expr, .. } => names_outside(expr, params, out),
        ExprKind::Binary { left, right, .. } => {
            names_outside(left, params, out);
            names_outside(right, params, out);
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            names_outside(cond, params, out);
            for stmt in [Some(then_block), else_block.as_ref()]
                .into_iter()
                .flatten()
                .flat_map(|block| &block.stmts)
            {
                if let Stmt::Expr(e) = stmt {
                    names_outside(e, params, out);
                }
            }
        }
        _ => {}
    }
}

fn substitute_params(expr: &Expr, bindings: &HashMap<&str, &Expr>) -> Expr {
    let kind = match &expr.kind {
        ExprKind::Ident(n) => {
            if let Some(arg) = bindings.get(n.as_str()) {
                return (*arg).clone();
            }
            ExprKind::Ident(n.clone())
        }
        ExprKind::Unary { op, expr: inner } => ExprKind::Unary {
            op: *op,
            expr: Box::new(substitute_params(inner, bindings)),
        },
        ExprKind::Binary { left, op, right } => ExprKind::Binary {
            left: Box::new(substitute_params(left, bindings)),
            op: *op,
            right: Box::new(substitute_params(right, bindings)),
        },
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            let sub_block = |b: &Block| Block {
                stmts: b
                    .stmts
                    .iter()
                    .map(|s| match s {
                        Stmt::Expr(e) => Stmt::Expr(substitute_params(e, bindings)),
                        other => other.clone(),
                    })
                    .collect(),
                span: b.span,
            };
            ExprKind::If {
                cond: Box::new(substitute_params(cond, bindings)),
                then_block: sub_block(then_block),
                else_block: else_block.as_ref().map(sub_block),
            }
        }
        other => other.clone(),
    };
    Expr {
        kind,
        span: expr.span,
    }
}

fn fold_ui_nodes(
    nodes: &mut [UiNode],
    consts: &HashMap<String, ExprKind>,
    shadow: &HashSet<String>,
    inlinable: &HashMap<String, InlineFn>,
) {
    for node in nodes {
        match node {
            UiNode::Element {
                props, children, ..
            } => {
                for p in props {
                    fold_expr(&mut p.value, consts, shadow, inlinable, 0);
                }
                fold_ui_nodes(children, consts, shadow, inlinable);
            }
            UiNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                fold_expr(cond, consts, shadow, inlinable, 0);
                fold_ui_nodes(then_nodes, consts, shadow, inlinable);
                fold_ui_nodes(else_nodes, consts, shadow, inlinable);
            }
            UiNode::IfLet {
                expr,
                then_nodes,
                else_nodes,
                ..
            } => {
                fold_expr(expr, consts, shadow, inlinable, 0);
                fold_ui_nodes(then_nodes, consts, shadow, inlinable);
                fold_ui_nodes(else_nodes, consts, shadow, inlinable);
            }
            UiNode::For {
                var, iter, body, ..
            } => {
                fold_expr(iter, consts, shadow, inlinable, 0);
                let mut inner = shadow.clone();
                inner.insert(var.clone());
                fold_ui_nodes(body, consts, &inner, inlinable);
            }
            UiNode::Match { subject, arms, .. } => {
                fold_expr(subject, consts, shadow, inlinable, 0);
                for arm in arms {
                    let mut inner = shadow.clone();
                    collect_pattern_binds(&arm.pattern, &mut inner);
                    fold_ui_nodes(&mut arm.body, consts, &inner, inlinable);
                }
            }
        }
    }
}

fn collect_pattern_binds(pat: &Pattern, out: &mut HashSet<String>) {
    match pat {
        Pattern::Ident(n, _) => {
            out.insert(n.clone());
        }
        Pattern::Variant {
            binding: Some(b), ..
        } => {
            out.insert(b.clone());
        }
        _ => {}
    }
}

fn fold_block(
    block: &mut Block,
    consts: &HashMap<String, ExprKind>,
    shadow: &mut HashSet<String>,
    inlinable: &HashMap<String, InlineFn>,
    depth: usize,
) {
    let mut kept = Vec::with_capacity(block.stmts.len());
    for mut stmt in std::mem::take(&mut block.stmts) {
        let terminates = matches!(
            stmt,
            Stmt::Return { .. } | Stmt::Break(_) | Stmt::Continue(_)
        );
        match &mut stmt {
            Stmt::Let { name, value, .. } => {
                fold_expr(value, consts, shadow, inlinable, depth);
                shadow.insert(name.clone());
            }
            Stmt::Assign { target, value, .. } => {
                // Only fold index expressions inside target; never replace target ident with const
                if let ExprKind::Index { index, .. } = &mut target.kind {
                    fold_expr(index, consts, shadow, inlinable, depth);
                }
                fold_expr(value, consts, shadow, inlinable, depth);
            }
            Stmt::Expr(e) => {
                fold_expr(e, consts, shadow, inlinable, depth);
                if let ExprKind::If {
                    cond,
                    then_block,
                    else_block,
                } = &mut e.kind
                {
                    if let ExprKind::Bool(b) = cond.kind {
                        let chosen = if b {
                            Some(std::mem::take(&mut then_block.stmts))
                        } else {
                            else_block.as_mut().map(|eb| std::mem::take(&mut eb.stmts))
                        };
                        if let Some(stmts) = chosen {
                            // Its names stay inside: outside they may name something else.
                            if stmts.iter().any(|s| matches!(s, Stmt::Let { .. })) {
                                cond.kind = ExprKind::Bool(true);
                                then_block.stmts = stmts;
                                *else_block = None;
                                kept.push(stmt);
                                continue;
                            }
                            let mut ended = false;
                            for s in stmts {
                                let t = matches!(
                                    s,
                                    Stmt::Return { .. } | Stmt::Break(_) | Stmt::Continue(_)
                                );
                                kept.push(s);
                                if t {
                                    ended = true;
                                    break;
                                }
                            }
                            if ended {
                                break;
                            }
                            continue;
                        }
                        continue;
                    }
                }
            }
            Stmt::Return { value: Some(e), .. } => {
                fold_expr(e, consts, shadow, inlinable, depth);
            }
            Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Assert { cond, message, .. } => {
                fold_expr(cond, consts, shadow, inlinable, depth);
                if let Some(m) = message {
                    fold_expr(m, consts, shadow, inlinable, depth);
                }
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                fold_expr(iter, consts, shadow, inlinable, depth);
                let mut inner = shadow.clone();
                inner.insert(var.clone());
                fold_block(body, consts, &mut inner, inlinable, depth);
            }
            Stmt::While { cond, body, .. } => {
                fold_expr(cond, consts, shadow, inlinable, depth);
                if matches!(cond.kind, ExprKind::Bool(false)) {
                    continue; // Dead loop eliminated
                }
                let mut inner = shadow.clone();
                fold_block(body, consts, &mut inner, inlinable, depth);
            }
        }
        kept.push(stmt);
        if terminates {
            break; // Eliminate unreachable statements after return/break/continue
        }
    }
    block.stmts = kept;
}

fn fold_expr(
    expr: &mut Expr,
    consts: &HashMap<String, ExprKind>,
    shadow: &HashSet<String>,
    inlinable: &HashMap<String, InlineFn>,
    depth: usize,
) {
    match &mut expr.kind {
        ExprKind::Ident(name) => {
            if !shadow.contains(name) {
                if let Some(val) = consts.get(name) {
                    expr.kind = val.clone();
                }
            }
        }
        ExprKind::Unary { op, expr: inner } => {
            fold_expr(inner, consts, shadow, inlinable, depth);
            match (*op, &inner.kind) {
                (UnaryOp::Neg, ExprKind::Int(n)) => {
                    if let Some(v) = n.checked_neg() {
                        expr.kind = ExprKind::Int(v);
                    }
                }
                (UnaryOp::Neg, ExprKind::Float(f)) => {
                    expr.kind = ExprKind::Float(-f);
                }
                (UnaryOp::Not, ExprKind::Bool(b)) => {
                    expr.kind = ExprKind::Bool(!b);
                }
                (
                    UnaryOp::Not,
                    ExprKind::Unary {
                        op: UnaryOp::Not,
                        expr: nested,
                    },
                ) => {
                    expr.kind = nested.kind.clone();
                }
                (
                    UnaryOp::Neg,
                    ExprKind::Unary {
                        op: UnaryOp::Neg,
                        expr: nested,
                    },
                ) => {
                    expr.kind = nested.kind.clone();
                }
                _ => {}
            }
        }
        ExprKind::Binary { left, op, right } => {
            fold_expr(left, consts, shadow, inlinable, depth);
            fold_expr(right, consts, shadow, inlinable, depth);
            if let Some(folded) = fold_binary(&left.kind, *op, &right.kind) {
                expr.kind = folded;
            }
        }
        ExprKind::Template(parts) => {
            for p in parts.iter_mut() {
                if let TemplatePart::Expr(e) = p {
                    fold_expr(e, consts, shadow, inlinable, depth);
                }
            }
            let mut merged: Vec<TemplatePart> = Vec::with_capacity(parts.len());
            for p in std::mem::take(parts) {
                let lit_text = match &p {
                    TemplatePart::Literal(s) => Some(s.clone()),
                    TemplatePart::Expr(e) => match &e.kind {
                        ExprKind::Str(s) => Some(s.clone()),
                        ExprKind::Int(n) => Some(n.to_string()),
                        ExprKind::Bool(b) => Some(b.to_string()),
                        _ => None,
                    },
                };
                if let Some(txt) = lit_text {
                    if let Some(TemplatePart::Literal(prev)) = merged.last_mut() {
                        prev.push_str(&txt);
                    } else {
                        merged.push(TemplatePart::Literal(txt));
                    }
                } else {
                    merged.push(p);
                }
            }
            if merged.len() == 1 {
                if let TemplatePart::Literal(s) = &merged[0] {
                    expr.kind = ExprKind::Str(s.clone());
                    return;
                }
            }
            *parts = merged;
        }
        ExprKind::List(items) => {
            for e in items {
                fold_expr(e, consts, shadow, inlinable, depth);
            }
        }
        ExprKind::Map(entries) => {
            for (k, v) in entries {
                fold_expr(k, consts, shadow, inlinable, depth);
                fold_expr(v, consts, shadow, inlinable, depth);
            }
        }
        ExprKind::Field { object, .. } => {
            fold_expr(object, consts, shadow, inlinable, depth);
        }
        ExprKind::Index { object, index } => {
            fold_expr(object, consts, shadow, inlinable, depth);
            fold_expr(index, consts, shadow, inlinable, depth);
        }
        ExprKind::Try(inner) => {
            fold_expr(inner, consts, shadow, inlinable, depth);
        }
        ExprKind::Lambda { params, body } => {
            let mut inner = shadow.clone();
            for p in params.iter() {
                inner.insert(p.clone());
            }
            fold_expr(body, consts, &inner, inlinable, depth);
        }
        ExprKind::Block(b) | ExprKind::Optimistic(b) => {
            let mut inner = shadow.clone();
            fold_block(b, consts, &mut inner, inlinable, depth);
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            fold_expr(cond, consts, shadow, inlinable, depth);
            let mut t_sh = shadow.clone();
            fold_block(then_block, consts, &mut t_sh, inlinable, depth);
            if let Some(eb) = else_block {
                let mut e_sh = shadow.clone();
                fold_block(eb, consts, &mut e_sh, inlinable, depth);
            }
            if let ExprKind::Bool(b) = cond.kind {
                if b {
                    if then_block.stmts.len() == 1 {
                        if let Stmt::Expr(e) = &then_block.stmts[0] {
                            expr.kind = e.kind.clone();
                        }
                    }
                } else if let Some(eb) = else_block {
                    if eb.stmts.len() == 1 {
                        if let Stmt::Expr(e) = &eb.stmts[0] {
                            expr.kind = e.kind.clone();
                        }
                    }
                }
            }
        }
        ExprKind::Match { subject, arms } => {
            fold_expr(subject, consts, shadow, inlinable, depth);
            for arm in arms {
                let mut inner = shadow.clone();
                collect_pattern_binds(&arm.pattern, &mut inner);
                fold_expr(&mut arm.body, consts, &inner, inlinable, depth);
            }
        }
        ExprKind::Call { callee, args } => {
            for a in args.iter_mut() {
                fold_expr(&mut a.value, consts, shadow, inlinable, depth);
            }
            if depth < 3 {
                if let ExprKind::Ident(fn_name) = &callee.kind {
                    if !shadow.contains(fn_name) && args.iter().all(|a| a.name.is_none()) {
                        if let Some(target) = inlinable.get(fn_name) {
                            if target.params.len() == args.len()
                                && args.iter().all(|a| match a.value.kind {
                                    ExprKind::Float(_) => true,
                                    _ => !target.float && is_pure_atomic(&a.value.kind),
                                })
                                && !target.outside.iter().any(|name| shadow.contains(name))
                            {
                                let bindings: HashMap<&str, &Expr> = target
                                    .params
                                    .iter()
                                    .zip(args.iter())
                                    .map(|(p, a)| (p.as_str(), &a.value))
                                    .collect();
                                let mut inlined = substitute_params(&target.body, &bindings);
                                fold_expr(&mut inlined, consts, shadow, inlinable, depth + 1);
                                expr.kind = inlined.kind;
                                return;
                            }
                        }
                    }
                }
            }
            fold_expr(callee, consts, shadow, inlinable, depth);
        }
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Bind(_) => {}
    }
}

fn exact(value: Option<i64>) -> Option<ExprKind> {
    use crate::lexer::LARGEST_INT;
    value
        .filter(|n| (-LARGEST_INT..=LARGEST_INT).contains(n))
        .map(ExprKind::Int)
}

fn fold_binary(left: &ExprKind, op: BinaryOp, right: &ExprKind) -> Option<ExprKind> {
    match (left, op, right) {
        // Integer constant folding. A result that JavaScript could not hold exactly is
        // left for the program, so that folding never changes it.
        (ExprKind::Int(a), BinaryOp::Add, ExprKind::Int(b)) => exact(a.checked_add(*b)),
        (ExprKind::Int(a), BinaryOp::Sub, ExprKind::Int(b)) => exact(a.checked_sub(*b)),
        (ExprKind::Int(a), BinaryOp::Mul, ExprKind::Int(b)) => exact(a.checked_mul(*b)),
        // Dividing two whole numbers gives a Float: 7 / 2 is 3.5.
        (ExprKind::Int(a), BinaryOp::Div, ExprKind::Int(b)) if *b != 0 => {
            Some(ExprKind::Float(*a as f64 / *b as f64))
        }
        (ExprKind::Int(a), BinaryOp::Mod, ExprKind::Int(b)) if *b != 0 => {
            a.checked_rem(*b).map(ExprKind::Int)
        }
        (ExprKind::Int(a), BinaryOp::Eq, ExprKind::Int(b)) => Some(ExprKind::Bool(a == b)),
        (ExprKind::Int(a), BinaryOp::Neq, ExprKind::Int(b)) => Some(ExprKind::Bool(a != b)),
        (ExprKind::Int(a), BinaryOp::Lt, ExprKind::Int(b)) => Some(ExprKind::Bool(a < b)),
        (ExprKind::Int(a), BinaryOp::LtEq, ExprKind::Int(b)) => Some(ExprKind::Bool(a <= b)),
        (ExprKind::Int(a), BinaryOp::Gt, ExprKind::Int(b)) => Some(ExprKind::Bool(a > b)),
        (ExprKind::Int(a), BinaryOp::GtEq, ExprKind::Int(b)) => Some(ExprKind::Bool(a >= b)),

        // Float constant folding
        (ExprKind::Float(a), BinaryOp::Add, ExprKind::Float(b)) if (a + b).is_finite() => {
            Some(ExprKind::Float(a + b))
        }
        (ExprKind::Float(a), BinaryOp::Sub, ExprKind::Float(b)) if (a - b).is_finite() => {
            Some(ExprKind::Float(a - b))
        }
        (ExprKind::Float(a), BinaryOp::Mul, ExprKind::Float(b)) if (a * b).is_finite() => {
            Some(ExprKind::Float(a * b))
        }
        (ExprKind::Float(a), BinaryOp::Div, ExprKind::Float(b))
            if *b != 0.0 && (a / b).is_finite() =>
        {
            Some(ExprKind::Float(a / b))
        }

        // Bool constant folding
        (ExprKind::Bool(a), BinaryOp::And, ExprKind::Bool(b)) => Some(ExprKind::Bool(*a && *b)),
        (ExprKind::Bool(a), BinaryOp::Or, ExprKind::Bool(b)) => Some(ExprKind::Bool(*a || *b)),
        (ExprKind::Bool(a), BinaryOp::Eq, ExprKind::Bool(b)) => Some(ExprKind::Bool(a == b)),
        (ExprKind::Bool(a), BinaryOp::Neq, ExprKind::Bool(b)) => Some(ExprKind::Bool(a != b)),

        // String literal concatenation
        (ExprKind::Str(a), BinaryOp::Add, ExprKind::Str(b)) => {
            Some(ExprKind::Str(format!("{a}{b}")))
        }

        // Safe algebraic simplifications
        (ExprKind::Bool(true), BinaryOp::And, r) => Some(r.clone()),
        (ExprKind::Bool(false), BinaryOp::Or, r) => Some(r.clone()),
        (l, BinaryOp::Mul, ExprKind::Int(1)) => Some(l.clone()),
        (ExprKind::Int(1), BinaryOp::Mul, r) => Some(r.clone()),
        (l, BinaryOp::Sub, ExprKind::Int(0)) => Some(l.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_constants_inlines_helpers_and_removes_dead_code() {
        let src = r#"
let FACTOR: Int = 2 + 3
fn triple(x: Int) -> Int { x * 3 }
fn calc(n: Int) -> Int {
  let k = FACTOR * 4
  let v = triple(n)
  if true { return v + k } else { return 0 }
  let dead = 999
  dead
}
"#;
        let res = crate::analyze("opt.oki", src);
        assert!(!res.has_errors(), "{:?}", res.diagnostics);
        let opt = optimize_program(&res.program, true);
        let calc = opt
            .items
            .iter()
            .find_map(|i| match i {
                Item::Fn(f) if f.name == "calc" => Some(f),
                _ => None,
            })
            .unwrap();
        // k should fold to 20, triple(n) should inline to n * 3, dead code after return eliminated
        assert_eq!(calc.body.stmts.len(), 3);
        match &calc.body.stmts[0] {
            Stmt::Let { value, .. } => assert!(matches!(value.kind, ExprKind::Int(20))),
            other => panic!("expected folded let k = 20, got {other:?}"),
        }
        match &calc.body.stmts[1] {
            Stmt::Let { value, .. } => assert!(matches!(
                value.kind,
                ExprKind::Binary {
                    op: BinaryOp::Mul,
                    ..
                }
            )),
            other => panic!("expected inlined triple(n), got {other:?}"),
        }
    }
}
