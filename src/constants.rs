//! Top-level constants: a `let` with a fixed value is visible in every function and file.
//!
//! The parser proposes them one file at a time; `settle` confirms them once every
//! file is known and names are resolved, so a constant may be built from constants
//! of an imported file.
use crate::ast::{ConstDecl, Expr, ExprKind, Item, ModuleInfo, Stmt, TemplatePart};
use crate::checker::{BUILTIN_GLOBALS, JS_HOST_GLOBALS};
use crate::codegen::js_expr::collect_refs_in_expr;
use crate::diagnostic::Diagnostic;
use crate::span::Span;
use std::collections::{HashMap, HashSet};

/// Functions whose result depends only on their arguments.
const FIXED_CALLS: &[&str] = &[
    "some", "Some", "ok", "Ok", "err", "Err", "floor", "ceil", "round", "min", "max", "abs",
];

fn starts_uppercase(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

fn is_none(name: &str) -> bool {
    name == "none" || name == "None"
}

/// A value that is the same every time: literals, lists, maps, models, enum variants and
/// arithmetic. It never runs user code. `locals` are the top-level variables of this file
/// that change or are computed, which a constant cannot read.
pub(crate) fn is_fixed_value(expr: &Expr, locals: &HashSet<String>) -> bool {
    let fixed = |e: &Expr| is_fixed_value(e, locals);
    match &expr.kind {
        ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(_) => true,
        ExprKind::Template(parts) => parts.iter().all(|part| match part {
            TemplatePart::Expr(e) => fixed(e),
            _ => true,
        }),
        // Another constant, possibly from an imported file: `settle` checks it.
        ExprKind::Ident(name) => !locals.contains(name),
        ExprKind::List(items) => items.iter().all(fixed),
        ExprKind::Map(entries) => entries.iter().all(|(k, v)| fixed(k) && fixed(v)),
        ExprKind::Unary { expr, .. } => fixed(expr),
        ExprKind::Binary { left, right, .. } => fixed(left) && fixed(right),
        // `Color.Red`, or a field of a fixed model.
        ExprKind::Field { object, .. } => match &object.kind {
            ExprKind::Ident(name) if starts_uppercase(name) => true,
            _ => fixed(object),
        },
        ExprKind::Index { object, index } => fixed(object) && fixed(index),
        ExprKind::Call { callee, args } => {
            let known = match &callee.kind {
                // `Item(name: "Tea")` and the pure built-in functions.
                ExprKind::Ident(name) => {
                    starts_uppercase(name) || FIXED_CALLS.contains(&name.as_str())
                }
                // `Size.Large(42)` and `math.sqrt(2.0)`.
                ExprKind::Field { object, .. } => matches!(
                    &object.kind,
                    ExprKind::Ident(name) if starts_uppercase(name) || name == "math"
                ),
                _ => false,
            };
            known && args.iter().all(|arg| fixed(&arg.value))
        }
        _ => false,
    }
}

/// Names a fixed value reads. Each must turn out to be a constant.
fn mentioned(expr: &Expr, out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Ident(name) if !is_none(name) => out.push(name.clone()),
        ExprKind::Template(parts) => {
            for part in parts {
                if let TemplatePart::Expr(e) = part {
                    mentioned(e, out);
                }
            }
        }
        ExprKind::List(items) => items.iter().for_each(|e| mentioned(e, out)),
        ExprKind::Map(entries) => {
            for (k, v) in entries {
                mentioned(k, out);
                mentioned(v, out);
            }
        }
        ExprKind::Unary { expr, .. } => mentioned(expr, out),
        ExprKind::Binary { left, right, .. } => {
            mentioned(left, out);
            mentioned(right, out);
        }
        ExprKind::Field { object, .. } => match &object.kind {
            ExprKind::Ident(name) if starts_uppercase(name) => {}
            _ => mentioned(object, out),
        },
        ExprKind::Index { object, index } => {
            mentioned(object, out);
            mentioned(index, out);
        }
        ExprKind::Call { args, .. } => args.iter().for_each(|arg| mentioned(&arg.value, out)),
        _ => {}
    }
}

/// Confirms the proposed constants of a whole program and orders them so that each one
/// comes after the constants it reads. A `let` that reads a function, an unknown name or
/// itself goes back to being a top-level statement of its file.
pub(crate) fn settle(items: &mut Vec<Item>, modules: &[ModuleInfo]) -> Vec<Diagnostic> {
    if !items.iter().any(|item| matches!(item, Item::Const(_))) {
        return Vec::new();
    }
    // Building a model runs its defaults and constraints, which may read constants too.
    let mut models: HashMap<&str, HashSet<String>> = HashMap::new();
    for item in items.iter() {
        if let Item::Model(m) = item {
            let names = models.entry(m.name.as_str()).or_default();
            for field in &m.fields {
                for e in field.default.iter().chain(&field.constraint) {
                    collect_refs_in_expr(e, names);
                }
            }
        }
    }
    let mut reads: HashMap<String, Vec<String>> = HashMap::new();
    for item in items.iter() {
        let Item::Const(c) = item else { continue };
        let mut names = Vec::new();
        mentioned(&c.value, &mut names);
        let mut pending = HashSet::new();
        collect_refs_in_expr(&c.value, &mut pending);
        let mut seen = HashSet::new();
        let mut pending: Vec<String> = pending.into_iter().collect();
        while let Some(name) = pending.pop() {
            if let Some(inside) = models.get(name.as_str()) {
                if seen.insert(name) {
                    pending.extend(inside.iter().cloned());
                }
            } else if seen.insert(name.clone()) {
                names.push(name);
            }
        }
        reads.entry(c.name.clone()).or_insert(names);
    }
    // Names that are not constants only matter when the value itself reads them.
    let declared: HashSet<String> = reads.keys().cloned().collect();
    for item in items.iter() {
        let Item::Const(c) = item else { continue };
        let mut direct = Vec::new();
        mentioned(&c.value, &mut direct);
        if let Some(names) = reads.get_mut(&c.name) {
            names.retain(|n| declared.contains(n) || direct.contains(n));
        }
    }
    let module_of = |span: Span| {
        modules
            .iter()
            .position(|m| span.start >= m.span.start && span.start < m.span.end)
            .unwrap_or(0)
    };
    // 'let email = "ana@example.com"' is a common line in a script, and 'email' is also a
    // built-in. In the entry file such a value stays with the top-level statements, where it
    // hides the built-in as any local does. An imported file has to choose another name.
    let hides_builtin = |c: &ConstDecl| {
        (BUILTIN_GLOBALS.contains(&c.name.as_str()) || JS_HOST_GLOBALS.contains(&c.name.as_str()))
            && module_of(c.span) == 0
    };
    // A constant is settled once everything it reads is settled. Taking the first one that
    // is ready keeps the order in which they were written whenever that order works.
    let mut rank: HashMap<String, usize> = HashMap::new();
    while let Some(name) = items.iter().find_map(|item| match item {
        Item::Const(c)
            if !rank.contains_key(&c.name)
                && !hides_builtin(c)
                && reads[&c.name].iter().all(|n| rank.contains_key(n)) =>
        {
            Some(c.name.clone())
        }
        _ => None,
    }) {
        rank.insert(name, rank.len());
    }

    let mut kept: Vec<ConstDecl> = Vec::new();
    let mut returned: Vec<ConstDecl> = Vec::new();
    let mut slots = Vec::new();
    let mut rest: Vec<Option<Item>> = Vec::with_capacity(items.len());
    for item in items.drain(..) {
        match item {
            Item::Const(c) => {
                slots.push(rest.len());
                rest.push(None);
                if rank.contains_key(&c.name) {
                    kept.push(c);
                } else {
                    returned.push(c);
                }
            }
            other => rest.push(Some(other)),
        }
    }
    kept.sort_by_key(|c| rank[&c.name]);
    for (slot, c) in slots.into_iter().zip(kept) {
        rest[slot] = Some(Item::Const(c));
    }
    items.extend(rest.into_iter().flatten());

    let mut diagnostics = Vec::new();
    if returned.is_empty() {
        return diagnostics;
    }
    returned.sort_by_key(|c| c.span.start);
    let mut reported = HashSet::new();
    let mut statements = Vec::new();
    for c in returned {
        let module = module_of(c.span);
        if module == 0 {
            statements.push(Stmt::Let {
                mutable: false,
                name: c.name,
                name_span: c.name_span,
                ty: c.ty,
                value: c.value,
                span: c.span,
            });
        } else if reported.insert(module) {
            // Only the file being run has a starting point.
            diagnostics.push(
                Diagnostic::error(
                    "E0048",
                    "module",
                    format!(
                        "'{}' is imported, so its statements outside functions never run",
                        modules[module].name
                    ),
                    c.span,
                )
                .with_hint(
                    "Move these statements into a function and call it from the file you run.",
                ),
            );
        }
    }
    let Some(first) = statements.first().map(stmt_span) else {
        return diagnostics;
    };
    let script = items.iter_mut().find_map(|item| match item {
        Item::Fn(f) if f.is_script() && module_of(f.span) == 0 => Some(f),
        _ => None,
    });
    if let Some(main) = script {
        main.body.stmts.extend(statements);
        main.body.stmts.sort_by_key(|s| stmt_span(s).start);
        let start = stmt_span(&main.body.stmts[0]).start.min(main.name_span.start);
        if start < main.name_span.start {
            // The implicit entry point is named after its first statement.
            main.name_span = Span::new(start, start + 3);
            main.header_end_span = main.name_span;
            main.span = Span::new(start, main.span.end);
            main.body.span = Span::new(start, main.body.span.end);
        }
    } else if items.iter().any(|item| {
        matches!(item, Item::Fn(f) if f.name == "main" && f.extern_from.is_none() && module_of(f.span) == 0)
    }) {
        diagnostics.push(crate::parser::main_with_statements(first));
    } else {
        let end = statements.last().map(stmt_span).unwrap_or(first);
        let start = Span::new(first.start, first.start + 3);
        items.push(Item::Fn(Box::new(crate::parser::script_main(
            statements,
            start,
            start.merge(end),
        ))));
    }
    diagnostics
}

pub(crate) fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::For { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Break(span)
        | Stmt::Continue(span) => *span,
        Stmt::Expr(e) => e.span,
    }
}
