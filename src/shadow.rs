//! Names that mean something else further down the same block.
//!
//! `let total = total(order)` calls the function and then hides it. In JavaScript the new
//! name exists from the start of the block, so the call would fail. Here the variable gets
//! a name of its own, `total$1`, which no program can write.

use crate::ast::{Block, Expr, ExprKind, Item, Pattern, Program, Stmt, TemplatePart, UiNode};

/// Runs after the checks, so messages only show names as they were written.
pub fn settle(program: &mut Program) {
    let mut names = Names { given: 0 };
    for item in &mut program.items {
        match item {
            Item::Fn(f) => names.block(&mut f.body),
            Item::Service(s) => s.methods.iter_mut().for_each(|m| names.block(&mut m.body)),
            Item::Test(t) => names.block(&mut t.body),
            Item::View(v) => {
                v.states.iter_mut().for_each(|s| names.expr(&mut s.init));
                v.deriveds.iter_mut().for_each(|d| names.expr(&mut d.expr));
                v.on_mount.iter_mut().for_each(|b| names.block(b));
                v.on_live.iter_mut().for_each(|h| names.block(&mut h.body));
                v.on_channel
                    .iter_mut()
                    .for_each(|h| names.block(&mut h.body));
                v.methods.iter_mut().for_each(|m| names.block(&mut m.body));
                v.render.iter_mut().for_each(|node| names.node(node));
            }
            _ => {}
        }
    }
}

struct Names {
    given: usize,
}

impl Names {
    fn new_name(&mut self, name: &str) -> String {
        self.given += 1;
        format!("{name}${}", self.given)
    }

    fn block(&mut self, body: &mut Block) {
        for i in 0..body.stmts.len() {
            let (before, rest) = body.stmts.split_at_mut(i);
            let (stmt, after) = rest.split_first_mut().expect("a statement");
            match stmt {
                Stmt::Let { name, value, .. } => {
                    if name != "_"
                        && (mentions(value, name) || before.iter().any(|s| stmt_mentions(s, name)))
                    {
                        let new = self.new_name(name);
                        rename_stmts(after, name, &new);
                        *name = new;
                    }
                    self.expr(value);
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    if mentions(iter, var) {
                        let new = self.new_name(var);
                        rename_stmts(&mut body.stmts, var, &new);
                        *var = new;
                    }
                    self.expr(iter);
                    self.block(body);
                }
                Stmt::While { cond, body, .. } => {
                    self.expr(cond);
                    self.block(body);
                }
                Stmt::Assign { target, value, .. } => {
                    self.expr(target);
                    self.expr(value);
                }
                Stmt::Return { value, .. } => value.iter_mut().for_each(|v| self.expr(v)),
                Stmt::Assert { cond, message, .. } => {
                    self.expr(cond);
                    message.iter_mut().for_each(|m| self.expr(m));
                }
                Stmt::Expr(e) => self.expr(e),
                Stmt::Break(_) | Stmt::Continue(_) => {}
            }
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        each_block(e, &mut |body| self.block(body));
    }

    fn node(&mut self, node: &mut UiNode) {
        match node {
            UiNode::Element {
                props, children, ..
            } => {
                props.iter_mut().for_each(|p| self.expr(&mut p.value));
                children.iter_mut().for_each(|child| self.node(child));
            }
            UiNode::If {
                cond: e,
                then_nodes,
                else_nodes,
                ..
            }
            | UiNode::IfLet {
                expr: e,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.expr(e);
                then_nodes.iter_mut().for_each(|n| self.node(n));
                else_nodes.iter_mut().for_each(|n| self.node(n));
            }
            UiNode::Match { subject, arms, .. } => {
                self.expr(subject);
                for arm in arms {
                    arm.body.iter_mut().for_each(|n| self.node(n));
                }
            }
            UiNode::For { iter, body, .. } => {
                self.expr(iter);
                body.iter_mut().for_each(|n| self.node(n));
            }
        }
    }
}

/// The expressions right inside this one, without the ones inside its blocks.
fn parts(e: &mut Expr) -> Vec<&mut Expr> {
    match &mut e.kind {
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => vec![expr],
        ExprKind::Lambda { body, .. } => vec![body],
        ExprKind::Field { object, .. } => vec![object],
        ExprKind::Binary { left, right, .. } => vec![left, right],
        ExprKind::Index { object, index } => vec![object, index],
        ExprKind::List(items) => items.iter_mut().collect(),
        ExprKind::Map(entries) => entries.iter_mut().flat_map(|(k, v)| [k, v]).collect(),
        ExprKind::Template(parts) => parts
            .iter_mut()
            .filter_map(|part| match part {
                TemplatePart::Expr(e) => Some(e),
                TemplatePart::Literal(_) => None,
            })
            .collect(),
        ExprKind::Call { callee, args } => std::iter::once(&mut **callee)
            .chain(args.iter_mut().map(|a| &mut a.value))
            .collect(),
        ExprKind::If { cond, .. } => vec![cond],
        ExprKind::Match { subject, arms } => std::iter::once(&mut **subject)
            .chain(arms.iter_mut().map(|arm| &mut arm.body))
            .collect(),
        ExprKind::Block(_)
        | ExprKind::Optimistic(_)
        | ExprKind::Ident(_)
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Bind(_) => Vec::new(),
    }
}

fn blocks(e: &mut Expr) -> Vec<&mut Block> {
    match &mut e.kind {
        ExprKind::Block(body) | ExprKind::Optimistic(body) => vec![body],
        ExprKind::If {
            then_block,
            else_block,
            ..
        } => std::iter::once(then_block).chain(else_block).collect(),
        _ => Vec::new(),
    }
}

fn each_block(e: &mut Expr, f: &mut dyn FnMut(&mut Block)) {
    blocks(e).into_iter().for_each(&mut *f);
    for part in parts(e) {
        each_block(part, f);
    }
}

/// Gives the outer `name` a new one, and leaves alone what an inner scope calls the same.
fn rename(e: &mut Expr, name: &str, new: &str) {
    match &mut e.kind {
        ExprKind::Ident(it) => {
            if it == name {
                *it = new.to_string();
            }
            return;
        }
        ExprKind::Lambda { params, .. } if params.iter().any(|p| p == name) => return,
        ExprKind::Match { subject, arms } => {
            rename(subject, name, new);
            for arm in arms {
                if bound(&arm.pattern) != Some(name) {
                    rename(&mut arm.body, name, new);
                }
            }
            return;
        }
        _ => {}
    }
    for body in blocks(e) {
        rename_stmts(&mut body.stmts, name, new);
    }
    for part in parts(e) {
        rename(part, name, new);
    }
}

fn rename_stmts(stmts: &mut [Stmt], name: &str, new: &str) {
    for stmt in stmts {
        match stmt {
            Stmt::Let {
                name: inner, value, ..
            } => {
                rename(value, name, new);
                if inner == name {
                    return;
                }
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                rename(iter, name, new);
                if var != name {
                    rename_stmts(&mut body.stmts, name, new);
                }
            }
            Stmt::While { cond, body, .. } => {
                rename(cond, name, new);
                rename_stmts(&mut body.stmts, name, new);
            }
            Stmt::Assign { target, value, .. } => {
                rename(target, name, new);
                rename(value, name, new);
            }
            Stmt::Return { value, .. } => value.iter_mut().for_each(|v| rename(v, name, new)),
            Stmt::Assert { cond, message, .. } => {
                rename(cond, name, new);
                message.iter_mut().for_each(|m| rename(m, name, new));
            }
            Stmt::Expr(e) => rename(e, name, new),
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

/// Also when an inner scope has the same name: a new name does no harm there.
fn mentions(e: &Expr, name: &str) -> bool {
    crate::codegen::js_expr::expr_uses_ident(e, name)
}

fn stmt_mentions(stmt: &Stmt, name: &str) -> bool {
    crate::codegen::js_expr::stmt_uses_ident(stmt, name)
}

fn bound(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Ident(name, _) => Some(name),
        Pattern::Variant { binding, .. } | Pattern::EnumVariant { binding, .. } => {
            binding.as_deref()
        }
        _ => None,
    }
}
