//! Default parameter value call-site lowering (`fn list(limit: Int = 20)`).
//!
//! Runs after `typeck` and `checker` validate the user's source so every backend
//! (JS Web/Node/Edge/Mobile, WASM, Native C11, Native Rust, and Zig) receives full
//! positional argument lists at direct calls (`fn`, `Service.method`, `impl` methods,
//! and `view` methods). Also supports skipping defaulted params with named arguments
//! (e.g. `search("smoke", offset: 10)` -> `search("smoke", 20, 10)`).

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::span::Span;

#[derive(Clone)]
struct SigDefaults {
    /// `(param_name, default_expr)` in declaration order (excluding `self`).
    params: Vec<(String, Option<Expr>)>,
}

pub fn fill_call_sites(program: &mut Program) {
    lower_calls(program, false);
}

/// Native emitters call concrete functions positionally, including specialized
/// functions with named parameters and no parameter defaults.
pub(crate) fn positional_calls(program: &mut Program) {
    lower_calls(program, true);
}

fn lower_calls(program: &mut Program, positional: bool) {
    let mut fn_sigs: HashMap<String, SigDefaults> = HashMap::new();
    let mut svc_sigs: HashMap<(String, String), SigDefaults> = HashMap::new();
    let mut needs_lowering = false;

    for item in &program.items {
        match item {
            Item::Fn(f) => {
                let offset = usize::from(f.has_self);
                let params: Vec<(String, Option<Expr>)> = f.params[offset..]
                    .iter()
                    .map(|p| (p.name.clone(), p.default.clone()))
                    .collect();
                if positional || params.iter().any(|(_, d)| d.is_some()) {
                    needs_lowering = true;
                    fn_sigs.insert(f.name.clone(), SigDefaults { params });
                }
            }
            Item::Service(s) => {
                for m in &s.methods {
                    let params: Vec<(String, Option<Expr>)> = m
                        .params
                        .iter()
                        .map(|p| (p.name.clone(), p.default.clone()))
                        .collect();
                    if positional || params.iter().any(|(_, d)| d.is_some()) {
                        needs_lowering = true;
                        svc_sigs.insert((s.name.clone(), m.name.clone()), SigDefaults { params });
                    }
                }
            }
            Item::View(v)
                if positional
                    || v.methods
                        .iter()
                        .any(|m| m.params.iter().any(|p| p.default.is_some())) =>
            {
                needs_lowering = true;
            }
            _ => {}
        }
    }

    if !needs_lowering {
        return;
    }

    let impl_calls = program.impl_calls.clone();
    let binding_calls = program.binding_calls.clone();

    let mut filler = Filler {
        positional,
        fn_sigs: &fn_sigs,
        svc_sigs: &svc_sigs,
        view_sigs: HashMap::new(),
        impl_calls: &impl_calls,
        binding_calls: &binding_calls,
    };

    for item in &mut program.items {
        filler.item(item);
    }
}

struct Filler<'a> {
    positional: bool,
    fn_sigs: &'a HashMap<String, SigDefaults>,
    svc_sigs: &'a HashMap<(String, String), SigDefaults>,
    view_sigs: HashMap<String, SigDefaults>,
    impl_calls: &'a HashMap<Span, (String, bool)>,
    binding_calls: &'a HashSet<Span>,
}

impl<'a> Filler<'a> {
    fn item(&mut self, item: &mut Item) {
        match item {
            Item::Import(_)
            | Item::Enum(_)
            | Item::TypeAlias(_)
            | Item::Trait(_)
            | Item::TraitImpl(_)
            | Item::Route(_) => {}
            Item::Model(m) => {
                for f in &mut m.fields {
                    if let Some(c) = &mut f.constraint {
                        self.expr(c);
                    }
                    if let Some(d) = &mut f.default {
                        self.expr(d);
                    }
                }
            }
            Item::Service(s) => {
                for m in &mut s.methods {
                    self.func(m);
                }
            }
            Item::View(v) => {
                self.view_sigs.clear();
                for m in &v.methods {
                    let params: Vec<(String, Option<Expr>)> = m
                        .params
                        .iter()
                        .map(|p| (p.name.clone(), p.default.clone()))
                        .collect();
                    if self.positional || params.iter().any(|(_, d)| d.is_some()) {
                        self.view_sigs
                            .insert(m.name.clone(), SigDefaults { params });
                    }
                }
                for st in &mut v.states {
                    self.expr(&mut st.init);
                }
                for d in &mut v.deriveds {
                    self.expr(&mut d.expr);
                }
                if let Some(b) = &mut v.on_mount {
                    self.block(b);
                }
                for h in &mut v.on_live {
                    self.block(&mut h.body);
                }
                for ch in &mut v.on_channel {
                    self.block(&mut ch.body);
                }
                for m in &mut v.methods {
                    self.func(m);
                }
                for n in &mut v.render {
                    self.ui(n);
                }
                self.view_sigs.clear();
            }
            Item::Fn(f) => self.func(f),
            Item::Const(c) => self.expr(&mut c.value),
            Item::Test(t) => self.block(&mut t.body),
        }
    }

    fn func(&mut self, f: &mut FnDecl) {
        for p in &mut f.params {
            if let Some(d) = &mut p.default {
                self.expr(d);
            }
        }
        for e in &mut f.requires {
            self.expr(e);
        }
        for e in &mut f.ensures {
            self.expr(e);
        }
        self.block(&mut f.body);
    }

    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, stmt: &mut Stmt) {
        match stmt {
            Stmt::Let { value, .. } => self.expr(value),
            Stmt::Assign { target, value, .. } => {
                self.expr(target);
                self.expr(value);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Stmt::Assert { cond, message, .. } => {
                self.expr(cond);
                if let Some(m) = message {
                    self.expr(m);
                }
            }
            Stmt::For { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.block(body);
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => self.expr(e),
        }
    }

    fn expr(&mut self, expr: &mut Expr) {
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
                        self.expr(e);
                    }
                }
            }
            ExprKind::List(items) => {
                for it in items {
                    self.expr(it);
                }
            }
            ExprKind::Map(entries) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::Unary { expr: inner, .. } | ExprKind::Try(inner) => self.expr(inner),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Field { object, .. } => self.expr(object),
            ExprKind::Index { object, index } => {
                self.expr(object);
                self.expr(index);
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                for a in args.iter_mut() {
                    self.expr(&mut a.value);
                }
                if let Some(sig) = self.lookup_defaults(callee) {
                    let has_named = args.iter().any(|a| a.name.is_some());
                    if !has_named {
                        if args.len() < sig.params.len() {
                            let missing = &sig.params[args.len()..];
                            if missing.iter().all(|(_, d)| d.is_some()) {
                                for (_, d) in missing {
                                    if let Some(mut val) = d.clone() {
                                        self.expr(&mut val);
                                        args.push(CallArg {
                                            name: None,
                                            name_span: None,
                                            span: val.span,
                                            value: val,
                                        });
                                    }
                                }
                            }
                        }
                    } else if args.len() <= sig.params.len() {
                        // Reorder named/positional args and fill omitted defaults cleanly.
                        let mut slots: Vec<Option<CallArg>> = vec![None; sig.params.len()];
                        let mut ok = true;
                        for (idx, arg) in args.iter().enumerate() {
                            let target = match &arg.name {
                                Some(n) => sig.params.iter().position(|(pn, _)| pn == n),
                                None => Some(idx).filter(|&i| i < sig.params.len()),
                            };
                            if let Some(pos) = target {
                                if slots[pos].is_some() {
                                    ok = false;
                                    break;
                                }
                                let mut a = arg.clone();
                                a.name = None;
                                a.name_span = None;
                                slots[pos] = Some(a);
                            } else {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            for (pos, slot) in slots.iter_mut().enumerate() {
                                if slot.is_none() {
                                    if let Some(mut val) = sig.params[pos].1.clone() {
                                        self.expr(&mut val);
                                        *slot = Some(CallArg {
                                            name: None,
                                            name_span: None,
                                            span: val.span,
                                            value: val,
                                        });
                                    } else {
                                        ok = false;
                                        break;
                                    }
                                }
                            }
                            if ok {
                                *args = slots.into_iter().flatten().collect();
                            }
                        }
                    }
                }
            }
            ExprKind::Lambda { body, .. } => self.expr(body),
            ExprKind::Block(b) | ExprKind::Optimistic(b) => self.block(b),
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.expr(cond);
                self.block(then_block);
                if let Some(eb) = else_block {
                    self.block(eb);
                }
            }
            ExprKind::Match { subject, arms } => {
                self.expr(subject);
                for arm in arms {
                    self.expr(&mut arm.body);
                }
            }
        }
    }

    fn lookup_defaults(&self, callee: &Expr) -> Option<SigDefaults> {
        if let Some((mangled, _)) = self.impl_calls.get(&callee.span) {
            return self.fn_sigs.get(mangled).cloned();
        }
        match &callee.kind {
            ExprKind::Ident(name) if !self.binding_calls.contains(&callee.span) => {
                if let Some(s) = self.view_sigs.get(name) {
                    return Some(s.clone());
                }
                self.fn_sigs.get(name).cloned()
            }
            ExprKind::Field { object, field } => {
                if let ExprKind::Ident(svc) = &object.kind {
                    if !self.binding_calls.contains(&object.span) {
                        if let Some(s) = self.svc_sigs.get(&(svc.clone(), field.clone())) {
                            return Some(s.clone());
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn ui(&mut self, node: &mut UiNode) {
        match node {
            UiNode::Element {
                props, children, ..
            } => {
                for p in props {
                    self.expr(&mut p.value);
                }
                for c in children {
                    self.ui(c);
                }
            }
            UiNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.expr(cond);
                for n in then_nodes {
                    self.ui(n);
                }
                for n in else_nodes {
                    self.ui(n);
                }
            }
            UiNode::IfLet {
                expr,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.expr(expr);
                for n in then_nodes {
                    self.ui(n);
                }
                for n in else_nodes {
                    self.ui(n);
                }
            }
            UiNode::Match { subject, arms, .. } => {
                self.expr(subject);
                for arm in arms {
                    for n in &mut arm.body {
                        self.ui(n);
                    }
                }
            }
            UiNode::For { iter, body, .. } => {
                self.expr(iter);
                for n in body {
                    self.ui(n);
                }
            }
        }
    }
}
