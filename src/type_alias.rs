//! Type alias expansion (`type UserId = String`, `type ApiResult<T> = Result<T, String>`).
//!
//! Runs immediately after module name resolution (`resolve::resolve`) so cross-module
//! aliases (`import "./types"` / `types.UserId`) are already canonicalized. Every
//! downstream pass (`typeck`, `traits`, `checker`, `schema`, `openapi`, and all codegen
//! targets including JS, WASM, C11, Rust, and Zig) sees fully expanded `TypeExpr`s.

use std::collections::HashMap;

use crate::ast::*;
use crate::diagnostic::Diagnostic;
use crate::span::Span;

const MAX_ALIAS_DEPTH: usize = 32;

pub fn expand(program: &mut Program) -> Vec<Diagnostic> {
    let mut aliases: HashMap<String, TypeAliasDecl> = HashMap::new();
    let mut diagnostics = Vec::new();

    for item in &program.items {
        if let Item::TypeAlias(ta) = item {
            if let Some(prev) = aliases.get(&ta.name) {
                diagnostics.push(
                    Diagnostic::error(
                        "E0156",
                        "type",
                        format!("Duplicate type alias '{}'", ta.name),
                        ta.name_span,
                    )
                    .with_hint(format!(
                        "Remove the duplicate declaration or rename one of the '{}' aliases.",
                        prev.name
                    )),
                );
            } else {
                aliases.insert(ta.name.clone(), ta.clone());
            }
        }
    }

    if aliases.is_empty() {
        return diagnostics;
    }

    let mut expander = Expander {
        aliases: &aliases,
        diagnostics: &mut diagnostics,
    };

    // Validate alias targets themselves (catches unused cyclic aliases too).
    for ta in aliases.values() {
        let mut target = ta.target.clone();
        let mut stack = vec![ta.name.clone()];
        expander.expand_type(&mut target, &mut stack, ta.name_span);
    }

    for item in &mut program.items {
        expander.expand_item(item);
    }

    diagnostics
}

struct Expander<'a> {
    aliases: &'a HashMap<String, TypeAliasDecl>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl<'a> Expander<'a> {
    fn expand_type(&mut self, te: &mut TypeExpr, stack: &mut Vec<String>, use_span: Span) {
        for arg in &mut te.args {
            let aspan = arg.span;
            self.expand_type(arg, stack, aspan);
        }

        let Some(alias) = self.aliases.get(&te.name) else {
            return;
        };

        if stack.iter().any(|s| s == &alias.name) || stack.len() >= MAX_ALIAS_DEPTH {
            let mut chain = stack.clone();
            chain.push(alias.name.clone());
            self.diagnostics.push(
                Diagnostic::error(
                    "E0156",
                    "type",
                    format!("Cyclic type alias '{}': {}", alias.name, chain.join(" -> ")),
                    use_span,
                )
                .with_hint("Break the cycle or wrap recursive data in a 'model' or 'enum'."),
            );
            return;
        }

        if te.args.len() != alias.type_params.len() {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0157",
                    "type",
                    format!(
                        "Type alias '{}' expects {} type argument(s), got {}",
                        alias.name,
                        alias.type_params.len(),
                        te.args.len()
                    ),
                    te.span,
                )
                .with_hint(if alias.type_params.is_empty() {
                    format!("Write '{}' without type arguments.", alias.name)
                } else {
                    let params: Vec<&str> =
                        alias.type_params.iter().map(|p| p.name.as_str()).collect();
                    format!("Write '{}<{}>'.", alias.name, params.join(", "))
                }),
            );
            return;
        }

        let subst: HashMap<&str, &TypeExpr> = alias
            .type_params
            .iter()
            .zip(te.args.iter())
            .map(|(tp, arg)| (tp.name.as_str(), arg))
            .collect();

        let orig_span = te.span;
        let mut expanded = substitute_type(&alias.target, &subst, orig_span);
        stack.push(alias.name.clone());
        self.expand_type(&mut expanded, stack, orig_span);
        stack.pop();
        expanded.span = orig_span;
        *te = expanded;
    }

    fn expand_item(&mut self, item: &mut Item) {
        match item {
            Item::Import(_) | Item::Route(_) | Item::TraitImpl(_) => {}
            Item::TypeAlias(ta) => {
                let mut stack = vec![ta.name.clone()];
                let tspan = ta.target.span;
                self.expand_type(&mut ta.target, &mut stack, tspan);
            }
            Item::Model(m) => {
                for f in &mut m.fields {
                    let fspan = f.ty.span;
                    self.expand_type(&mut f.ty, &mut Vec::new(), fspan);
                    if let Some(c) = &mut f.constraint {
                        self.expand_expr(c);
                    }
                    if let Some(d) = &mut f.default {
                        self.expand_expr(d);
                    }
                }
            }
            Item::Enum(e) => {
                for v in &mut e.variants {
                    if let Some(p) = &mut v.payload {
                        let pspan = p.span;
                        self.expand_type(p, &mut Vec::new(), pspan);
                    }
                }
            }
            Item::Trait(tr) => {
                for m in &mut tr.methods {
                    for p in &mut m.params {
                        let pspan = p.ty.span;
                        self.expand_type(&mut p.ty, &mut Vec::new(), pspan);
                        if let Some(d) = &mut p.default {
                            self.expand_expr(d);
                        }
                    }
                    if let Some(r) = &mut m.return_type {
                        let rspan = r.span;
                        self.expand_type(r, &mut Vec::new(), rspan);
                    }
                    if let Some(body) = &mut m.default_body {
                        self.expand_block(body);
                    }
                }
            }
            Item::Service(s) => {
                for m in &mut s.methods {
                    self.expand_fn(m);
                }
            }
            Item::View(v) => {
                for p in &mut v.params {
                    let pspan = p.ty.span;
                    self.expand_type(&mut p.ty, &mut Vec::new(), pspan);
                    if let Some(d) = &mut p.default {
                        self.expand_expr(d);
                    }
                }
                for st in &mut v.states {
                    if let Some(t) = &mut st.ty {
                        let tspan = t.span;
                        self.expand_type(t, &mut Vec::new(), tspan);
                    }
                    self.expand_expr(&mut st.init);
                }
                for d in &mut v.deriveds {
                    self.expand_expr(&mut d.expr);
                }
                if let Some(b) = &mut v.on_mount {
                    self.expand_block(b);
                }
                for hook in &mut v.on_live {
                    self.expand_block(&mut hook.body);
                }
                for ch in &mut v.on_channel {
                    self.expand_block(&mut ch.body);
                }
                for m in &mut v.methods {
                    self.expand_fn(m);
                }
                for n in &mut v.render {
                    self.expand_ui(n);
                }
            }
            Item::Fn(f) => self.expand_fn(f),
            Item::Const(c) => {
                if let Some(t) = &mut c.ty {
                    let tspan = t.span;
                    self.expand_type(t, &mut Vec::new(), tspan);
                }
                self.expand_expr(&mut c.value);
            }
            Item::Test(t) => self.expand_block(&mut t.body),
        }
    }

    fn expand_fn(&mut self, f: &mut FnDecl) {
        for p in &mut f.params {
            let pspan = p.ty.span;
            self.expand_type(&mut p.ty, &mut Vec::new(), pspan);
            if let Some(d) = &mut p.default {
                self.expand_expr(d);
            }
        }
        if let Some(r) = &mut f.return_type {
            let rspan = r.span;
            self.expand_type(r, &mut Vec::new(), rspan);
        }
        for e in &mut f.requires {
            self.expand_expr(e);
        }
        for e in &mut f.ensures {
            self.expand_expr(e);
        }
        self.expand_block(&mut f.body);
    }

    fn expand_block(&mut self, b: &mut Block) {
        for stmt in &mut b.stmts {
            self.expand_stmt(stmt);
        }
    }

    fn expand_stmt(&mut self, stmt: &mut Stmt) {
        match stmt {
            Stmt::Let { ty, value, .. } => {
                if let Some(t) = ty {
                    let tspan = t.span;
                    self.expand_type(t, &mut Vec::new(), tspan);
                }
                self.expand_expr(value);
            }
            Stmt::Assign { target, value, .. } => {
                self.expand_expr(target);
                self.expand_expr(value);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expand_expr(v);
                }
            }
            Stmt::Assert { cond, message, .. } => {
                self.expand_expr(cond);
                if let Some(m) = message {
                    self.expand_expr(m);
                }
            }
            Stmt::For { iter, body, .. } => {
                self.expand_expr(iter);
                self.expand_block(body);
            }
            Stmt::While { cond, body, .. } => {
                self.expand_expr(cond);
                self.expand_block(body);
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => self.expand_expr(e),
        }
    }

    fn expand_expr(&mut self, expr: &mut Expr) {
        match &mut expr.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Ident(_)
            | ExprKind::Bind(_) => {}
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        self.expand_expr(e);
                    }
                }
            }
            ExprKind::List(items) => {
                for it in items {
                    self.expand_expr(it);
                }
            }
            ExprKind::Map(entries) => {
                for (k, v) in entries {
                    self.expand_expr(k);
                    self.expand_expr(v);
                }
            }
            ExprKind::Unary { expr: inner, .. } | ExprKind::Try(inner) => self.expand_expr(inner),
            ExprKind::Binary { left, right, .. } => {
                self.expand_expr(left);
                self.expand_expr(right);
            }
            ExprKind::Field { object, .. } => self.expand_expr(object),
            ExprKind::Index { object, index } => {
                self.expand_expr(object);
                self.expand_expr(index);
            }
            ExprKind::Call { callee, args } => {
                self.expand_expr(callee);
                for a in args {
                    self.expand_expr(&mut a.value);
                }
            }
            ExprKind::Lambda { body, .. } => self.expand_expr(body),
            ExprKind::Block(b) | ExprKind::Optimistic(b) => self.expand_block(b),
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.expand_expr(cond);
                self.expand_block(then_block);
                if let Some(eb) = else_block {
                    self.expand_block(eb);
                }
            }
            ExprKind::Match { subject, arms } => {
                self.expand_expr(subject);
                for arm in arms {
                    self.expand_expr(&mut arm.body);
                }
            }
        }
    }

    fn expand_ui(&mut self, node: &mut UiNode) {
        match node {
            UiNode::Element {
                props, children, ..
            } => {
                for p in props {
                    self.expand_expr(&mut p.value);
                }
                for c in children {
                    self.expand_ui(c);
                }
            }
            UiNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.expand_expr(cond);
                for n in then_nodes {
                    self.expand_ui(n);
                }
                for n in else_nodes {
                    self.expand_ui(n);
                }
            }
            UiNode::IfLet {
                expr,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.expand_expr(expr);
                for n in then_nodes {
                    self.expand_ui(n);
                }
                for n in else_nodes {
                    self.expand_ui(n);
                }
            }
            UiNode::Match { subject, arms, .. } => {
                self.expand_expr(subject);
                for arm in arms {
                    for n in &mut arm.body {
                        self.expand_ui(n);
                    }
                }
            }
            UiNode::For { iter, body, .. } => {
                self.expand_expr(iter);
                for n in body {
                    self.expand_ui(n);
                }
            }
        }
    }
}

fn substitute_type(te: &TypeExpr, subst: &HashMap<&str, &TypeExpr>, span: Span) -> TypeExpr {
    if te.args.is_empty() {
        if let Some(rep) = subst.get(te.name.as_str()) {
            let mut cloned = (*rep).clone();
            cloned.span = span;
            return cloned;
        }
    }
    TypeExpr {
        name: te.name.clone(),
        args: te
            .args
            .iter()
            .map(|a| substitute_type(a, subst, span))
            .collect(),
        span,
    }
}
