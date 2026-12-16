//! A `Result` written as a statement is lost: when it fails, nobody finds out.
use super::Diagnostic;
use crate::ast::*;
use crate::span::Span;
use std::collections::HashSet;

/// Reports every expression of type `Result` whose value goes nowhere.
/// `results` holds the positions the type checker inferred as `Result`.
pub(super) fn report(program: &Program, results: &HashSet<Span>) -> Vec<Diagnostic> {
    let mut walk = Walk {
        results,
        in_test: false,
        found: Vec::new(),
    };
    for item in &program.items {
        match item {
            Item::Fn(f) => walk.function(f),
            Item::Service(s) => s.methods.iter().for_each(|m| walk.function(m)),
            Item::Test(t) => {
                walk.in_test = true;
                walk.block(&t.body, false);
                walk.in_test = false;
            }
            Item::View(v) if v.span == v.name_span => {}
            Item::View(v) => {
                for s in &v.states {
                    walk.expr(&s.init, true);
                }
                for d in &v.deriveds {
                    walk.expr(&d.expr, true);
                }
                for body in v
                    .on_mount
                    .iter()
                    .chain(v.on_live.iter().map(|h| &h.body))
                    .chain(v.on_channel.iter().map(|h| &h.body))
                {
                    walk.block(body, false);
                }
                v.methods.iter().for_each(|m| walk.function(m));
                v.render.iter().for_each(|n| walk.ui(n));
            }
            Item::Model(_)
            | Item::Enum(_)
            | Item::TypeAlias(_)
            | Item::Trait(_)
            | Item::TraitImpl(_)
            | Item::Route(_)
            | Item::Import(_)
            | Item::Const(_) => {}
        }
    }
    walk.found.sort_by_key(|(span, _)| span.start);
    walk.found.dedup();
    walk.found
        .into_iter()
        .map(|(span, in_test)| {
            let diag = Diagnostic::error(
                "E0123",
                "semantic",
                "This Result is ignored, so a failure would go unnoticed",
                span,
            );
            if in_test {
                // A failed step should fail the test where it happens.
                diag.with_hint("Add '.unwrap()' so the test fails here if this step fails.")
                    .with_fix("Add '.unwrap()'", Span::new(span.end, span.end), ".unwrap()")
            } else {
                diag.with_hint("Handle it with 'match', add '?' to pass the error on, or write 'let _ = ...' to ignore it on purpose.")
            }
        })
        .collect()
}

struct Walk<'a> {
    results: &'a HashSet<Span>,
    in_test: bool,
    found: Vec<(Span, bool)>,
}

impl Walk<'_> {
    fn function(&mut self, f: &FnDecl) {
        // Code expanded from 'api' and 'page' shares one position, so its
        // expressions cannot be told apart. It is written to handle its results.
        if f.span == f.name_span {
            return;
        }
        // Without '-> Type' a function returns nothing, so its last value is dropped too.
        self.block(&f.body, f.return_type.is_some());
    }

    /// `used` tells whether the value of the last statement goes somewhere.
    fn block(&mut self, block: &Block, used: bool) {
        let count = block.stmts.len();
        for (idx, stmt) in block.stmts.iter().enumerate() {
            match stmt {
                Stmt::Expr(e) => self.expr(e, used && idx + 1 == count),
                Stmt::Let { value, .. } => self.expr(value, true),
                Stmt::Assign { target, value, .. } => {
                    self.expr(target, true);
                    self.expr(value, true);
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.expr(v, true);
                    }
                }
                Stmt::Assert { cond, message, .. } => {
                    self.expr(cond, true);
                    if let Some(m) = message {
                        self.expr(m, true);
                    }
                }
                Stmt::For { iter, body, .. } => {
                    self.expr(iter, true);
                    self.block(body, false);
                }
                Stmt::While { cond, body, .. } => {
                    self.expr(cond, true);
                    self.block(body, false);
                }
                Stmt::Break(_) | Stmt::Continue(_) => {}
            }
        }
    }

    fn expr(&mut self, expr: &Expr, used: bool) {
        match &expr.kind {
            // The value of a branch is the value of the whole expression.
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.expr(cond, true);
                self.block(then_block, used);
                if let Some(eb) = else_block {
                    self.block(eb, used);
                }
            }
            ExprKind::Match { subject, arms } => {
                self.expr(subject, true);
                for arm in arms {
                    self.expr(&arm.body, used);
                }
            }
            ExprKind::Block(block) => self.block(block, used),
            // The result of an optimistic block decides whether its changes are kept.
            ExprKind::Optimistic(block) => self.block(block, true),
            _ => {
                if !used && self.results.contains(&expr.span) {
                    self.found.push((expr.span, self.in_test));
                }
                self.parts(expr);
            }
        }
    }

    /// The pieces of an expression always feed the expression itself.
    fn parts(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Template(parts) => {
                for part in parts {
                    if let TemplatePart::Expr(e) = part {
                        self.expr(e, true);
                    }
                }
            }
            ExprKind::List(items) => items.iter().for_each(|e| self.expr(e, true)),
            ExprKind::Map(entries) => {
                for (k, v) in entries {
                    self.expr(k, true);
                    self.expr(v, true);
                }
            }
            ExprKind::Unary { expr: e, .. } | ExprKind::Try(e) => self.expr(e, true),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left, true);
                self.expr(right, true);
            }
            ExprKind::Field { object, .. } => self.expr(object, true),
            ExprKind::Index { object, index } => {
                self.expr(object, true);
                self.expr(index, true);
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee, true);
                args.iter().for_each(|a| self.expr(&a.value, true));
            }
            // Whoever calls the lambda receives its value.
            ExprKind::Lambda { body, .. } => self.expr(body, true),
            ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Optimistic(_) => self.expr(expr, true),
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Ident(_)
            | ExprKind::Bind(_) => {}
        }
    }

    fn ui(&mut self, node: &UiNode) {
        match node {
            UiNode::Element {
                props, children, ..
            } => {
                props.iter().for_each(|p| self.expr(&p.value, true));
                children.iter().for_each(|c| self.ui(c));
            }
            UiNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.expr(cond, true);
                then_nodes.iter().chain(else_nodes).for_each(|n| self.ui(n));
            }
            UiNode::IfLet {
                expr,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.expr(expr, true);
                then_nodes.iter().chain(else_nodes).for_each(|n| self.ui(n));
            }
            UiNode::Match { subject, arms, .. } => {
                self.expr(subject, true);
                for arm in arms {
                    arm.body.iter().for_each(|n| self.ui(n));
                }
            }
            UiNode::For { iter, body, .. } => {
                self.expr(iter, true);
                body.iter().for_each(|n| self.ui(n));
            }
        }
    }
}
