//! Module alias & selective import resolution (v0.5).
//!
//! Runs after loading/parsing and before `checker::check`. Aether keeps one flat, canonical
//! symbol namespace across all imported files, so this pass:
//!
//! 1. validates that names referenced through `import "./m.ae" as m` (`m.Product`) and
//!    `import { Product, Cart as C } from "./m.ae"` are really declared by that module
//!    (`E0042`, with a did-you-mean fix),
//! 2. rejects alias collisions (`E0045`): duplicate aliases, aliases that collide with a
//!    declared symbol / builtin, or local bindings that would shadow an alias,
//! 3. rewrites qualified `m.Product` and local aliases `C` to their canonical symbol names so
//!    the checker, type checker, and code generators never see aliases.
//!
//! Bare `import "./m.ae"` is untouched and stays 100% backward compatible.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::checker::{closest_match, BUILTIN_GLOBALS, BUILTIN_TYPES};
use crate::diagnostic::Diagnostic;
use crate::span::Span;

pub fn resolve(program: &mut Program) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    if program.modules.is_empty() {
        return diagnostics;
    }
    let needs_work = program.modules.iter().any(|m| {
        m.imports
            .iter()
            .any(|i| i.decl.alias.is_some() || i.decl.names.is_some())
    });
    if !needs_work {
        return diagnostics;
    }

    let module_of = |span: Span, modules: &[ModuleInfo]| -> Option<usize> {
        modules
            .iter()
            .position(|m| span.start >= m.span.start && span.start < m.span.end)
    };

    // Exported (declared) names per module + the global canonical namespace.
    let mut exports: Vec<Vec<String>> = vec![Vec::new(); program.modules.len()];
    let mut globals: HashSet<String> = HashSet::new();
    for item in &program.items {
        let Some(name) = item_name(item) else {
            continue;
        };
        globals.insert(name.to_string());
        if let Some(idx) = module_of(item_span(item), &program.modules) {
            exports[idx].push(name.to_string());
        }
    }
    // Propagate bare re-exports (`import "./sub.ae"`) transitively so package entry barrels
    // (`src/lib.ae`) expose symbols declared in their internal submodules cleanly.
    let mut changed = true;
    while changed {
        changed = false;
        for (midx, module) in program.modules.iter().enumerate() {
            for imp in &module.imports {
                if imp.decl.alias.is_none() && imp.decl.names.is_none() {
                    if let Some(target) = imp.target {
                        let sub_exports = exports[target].clone();
                        for sym in sub_exports {
                            if !exports[midx].contains(&sym) {
                                exports[midx].push(sym);
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }

    let modules = program.modules.clone();
    for (midx, module) in modules.iter().enumerate() {
        let mut scope = AliasScope::default();
        for imp in &module.imports {
            let target_exports: Option<&Vec<String>> = imp.target.map(|t| &exports[t]);
            if let Some(alias) = &imp.decl.alias {
                if check_alias_collision(
                    &alias.name,
                    alias.span,
                    &scope,
                    &globals,
                    &mut diagnostics,
                ) {
                    scope.modules.insert(
                        alias.name.clone(),
                        ModuleAlias {
                            path: imp.decl.path.clone(),
                            exports: target_exports.cloned(),
                        },
                    );
                    scope.alias_spans.insert(alias.name.clone(), alias.span);
                }
            }
            if let Some(names) = &imp.decl.names {
                for n in names {
                    let mut valid = true;
                    if let Some(exp) = target_exports {
                        if !exp.contains(&n.name) {
                            valid = false;
                            diagnostics.push(unknown_export(
                                &imp.decl.path,
                                &n.name,
                                n.name_span,
                                exp,
                            ));
                        }
                    }
                    if let Some(alias) = &n.alias {
                        if alias.name == n.name {
                            continue;
                        }
                        if check_alias_collision(
                            &alias.name,
                            alias.span,
                            &scope,
                            &globals,
                            &mut diagnostics,
                        ) && valid
                        {
                            scope.names.insert(alias.name.clone(), n.name.clone());
                            scope.alias_spans.insert(alias.name.clone(), alias.span);
                        }
                    }
                }
            }
        }
        if scope.modules.is_empty() && scope.names.is_empty() {
            continue;
        }

        let mut rw = Rewriter {
            scope: &scope,
            diagnostics: &mut diagnostics,
            reported_shadow: HashSet::new(),
        };
        for item in program.items.iter_mut() {
            if module_of(item_span(item), &modules) != Some(midx) {
                continue;
            }
            rw.item(item);
        }
    }

    diagnostics
}

#[derive(Default)]
struct AliasScope {
    /// module alias -> imported module
    modules: HashMap<String, ModuleAlias>,
    /// local alias -> canonical symbol name
    names: HashMap<String, String>,
    alias_spans: HashMap<String, Span>,
}

struct ModuleAlias {
    path: String,
    /// None when the imported file could not be resolved (already reported as E0041/E0040).
    exports: Option<Vec<String>>,
}

impl AliasScope {
    fn is_alias(&self, name: &str) -> bool {
        self.modules.contains_key(name) || self.names.contains_key(name)
    }
}

fn check_alias_collision(
    alias: &str,
    span: Span,
    scope: &AliasScope,
    globals: &HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    let reason = if scope.is_alias(alias) {
        Some("another import alias in this file".to_string())
    } else if globals.contains(alias) {
        Some(format!("the declared symbol '{}'", alias))
    } else if BUILTIN_GLOBALS.contains(&alias) || BUILTIN_TYPES.contains(&alias) {
        Some(format!("the built-in name '{}'", alias))
    } else {
        None
    };
    match reason {
        Some(r) => {
            diagnostics.push(
                Diagnostic::error(
                    "E0045",
                    "module",
                    format!("Import alias '{}' collides with {}", alias, r),
                    span,
                )
                .with_hint(format!(
                    "Choose a unique alias (for example '{}_mod') that does not match any declared symbol, built-in, or other alias.",
                    alias.to_lowercase()
                )),
            );
            false
        }
        None => true,
    }
}

fn unknown_export(path: &str, name: &str, span: Span, exports: &[String]) -> Diagnostic {
    let mut diag = Diagnostic::error(
        "E0042",
        "module",
        format!("Module '{}' does not declare '{}'", path, name),
        span,
    );
    if let Some(best) = closest_match(name, exports) {
        diag = diag
            .with_hint(format!("Did you mean '{}'?", best))
            .with_fix(format!("Replace with '{}'", best), span, best);
    } else if exports.is_empty() {
        diag = diag.with_hint(format!("'{}' declares no importable symbols.", path));
    } else {
        let mut sorted = exports.to_vec();
        sorted.sort();
        diag = diag.with_hint(format!(
            "Symbols declared by '{}': {}.",
            path,
            sorted.join(", ")
        ));
    }
    diag
}

fn item_name(item: &Item) -> Option<&str> {
    match item {
        Item::Model(m) => Some(&m.name),
        Item::Enum(e) => Some(&e.name),
        Item::TypeAlias(ta) => Some(&ta.name),
        Item::Trait(t) => Some(&t.name),
        Item::TraitImpl(_) => None,
        Item::Service(s) => Some(&s.name),
        Item::View(v) => Some(&v.name),
        Item::Fn(f) if f.impl_target.is_none() => Some(&f.name),
        Item::Fn(_) => None,
        Item::Const(c) => Some(&c.name),
        Item::Import(_) | Item::Route(_) | Item::Test(_) => None,
    }
}

pub(crate) fn item_span(item: &Item) -> Span {
    match item {
        Item::Import(i) => i.span,
        Item::Model(m) => m.span,
        Item::Enum(e) => e.span,
        Item::TypeAlias(ta) => ta.span,
        Item::Trait(t) => t.span,
        Item::TraitImpl(ti) => ti.span,
        Item::Service(s) => s.span,
        Item::View(v) => v.span,
        Item::Route(r) => r.span,
        Item::Fn(f) => f.span,
        Item::Const(c) => c.span,
        Item::Test(t) => t.span,
    }
}

struct Rewriter<'a> {
    scope: &'a AliasScope,
    diagnostics: &'a mut Vec<Diagnostic>,
    reported_shadow: HashSet<(String, usize)>,
}

impl<'a> Rewriter<'a> {
    /// A local binding (param, let, loop var, lambda param, pattern binding, state...) must not
    /// reuse an import alias: rewriting is purely name-based, so shadowing would be ambiguous.
    fn binding(&mut self, name: &str, span: Span) {
        if self.scope.is_alias(name) && self.reported_shadow.insert((name.to_string(), span.start))
        {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0045",
                    "module",
                    format!(
                        "Local binding '{}' collides with import alias '{}'",
                        name, name
                    ),
                    span,
                )
                .with_hint(format!(
                    "Rename the binding or the import alias '{}' so they do not overlap.",
                    name
                )),
            );
        }
    }

    /// Rewrites a possibly qualified / aliased symbol name to its canonical form.
    fn symbol(&mut self, name: &mut String, span: Span) {
        if let Some((head, tail)) = name.split_once('.') {
            if let Some(ma) = self.scope.modules.get(head) {
                let first = tail.split('.').next().unwrap_or(tail).to_string();
                // Point at (and fix) only the symbol after `alias.`, not the whole qualified name.
                let sym_start = span.start + head.len() + 1;
                let sym_span = if span.end.saturating_sub(span.start) >= name.len() {
                    Span::new(sym_start, sym_start + first.len())
                } else {
                    span
                };
                self.check_export(ma, &first, sym_span);
                *name = tail.to_string();
            }
            return;
        }
        if let Some(canonical) = self.scope.names.get(name.as_str()) {
            *name = canonical.clone();
        }
    }

    fn check_export(&mut self, ma: &ModuleAlias, symbol: &str, span: Span) {
        if let Some(exports) = &ma.exports {
            if !exports.iter().any(|e| e == symbol) {
                self.diagnostics
                    .push(unknown_export(&ma.path, symbol, span, exports));
            }
        }
    }

    fn item(&mut self, item: &mut Item) {
        match item {
            Item::Import(_) => {}
            Item::Model(m) => {
                for p in &m.type_params {
                    self.binding(&p.name, p.span);
                }
                for f in &mut m.fields {
                    self.ty(&mut f.ty);
                    if let Some(fk) = &mut f.foreign_key {
                        self.symbol(&mut fk.target_model, fk.target_span);
                    }
                    if let Some(c) = &mut f.constraint {
                        self.expr(c);
                    }
                    if let Some(d) = &mut f.default {
                        self.expr(d);
                    }
                }
            }
            Item::Enum(e) => {
                for p in &e.type_params {
                    self.binding(&p.name, p.span);
                }
                for v in &mut e.variants {
                    if let Some(p) = &mut v.payload {
                        self.ty(p);
                    }
                }
            }
            Item::TypeAlias(ta) => {
                for p in &ta.type_params {
                    self.binding(&p.name, p.span);
                }
                self.ty(&mut ta.target);
            }
            Item::Trait(tr) => {
                for m in &mut tr.methods {
                    for p in &mut m.params {
                        self.binding(&p.name, p.name_span);
                        if p.ty.name != "Self" {
                            self.ty(&mut p.ty);
                        }
                    }
                    if let Some(r) = &mut m.return_type {
                        if r.name != "Self" {
                            self.ty(r);
                        }
                    }
                    if let Some(body) = &mut m.default_body {
                        self.block(body);
                    }
                }
            }
            Item::TraitImpl(ti) => {
                self.symbol(&mut ti.trait_name, ti.trait_span);
                self.symbol(&mut ti.target_name, ti.target_span);
            }
            Item::Service(s) => {
                for (mw_name, mw_span) in &mut s.middlewares {
                    self.symbol(mw_name, *mw_span);
                }
                for m in &mut s.methods {
                    for (mw_name, mw_span) in &mut m.middlewares {
                        self.symbol(mw_name, *mw_span);
                    }
                    self.func(m);
                }
            }
            Item::View(v) => {
                for p in &mut v.params {
                    self.binding(&p.name, p.name_span);
                    self.ty(&mut p.ty);
                }
                for s in &mut v.states {
                    self.binding(&s.name, s.name_span);
                    if let Some(t) = &mut s.ty {
                        self.ty(t);
                    }
                    self.expr(&mut s.init);
                }
                for d in &mut v.deriveds {
                    self.binding(&d.name, d.name_span);
                    self.expr(&mut d.expr);
                }
                if let Some(b) = &mut v.on_mount {
                    self.block(b);
                }
                for hook in &mut v.on_live {
                    for (mname, mspan) in &mut hook.models {
                        self.symbol(mname, *mspan);
                    }
                    self.block(&mut hook.body);
                }
                for ch in &mut v.on_channel {
                    self.block(&mut ch.body);
                }
                for m in &mut v.methods {
                    self.binding(&m.name, m.name_span);
                    self.func(m);
                }
                for n in &mut v.render {
                    self.ui(n);
                }
            }
            Item::Route(r) => {
                self.symbol(&mut r.view_name, r.view_span);
            }
            Item::Fn(f) => self.func(f),
            Item::Const(c) => {
                if let Some(t) = &mut c.ty {
                    self.ty(t);
                }
                self.expr(&mut c.value);
            }
            Item::Test(t) => self.block(&mut t.body),
        }
    }

    fn func(&mut self, f: &mut FnDecl) {
        if let Some((trait_name, tr_span)) = &mut f.impl_trait {
            self.symbol(trait_name, *tr_span);
        }
        if let Some((target, tspan)) = &mut f.impl_target {
            self.symbol(target, *tspan);
            if let Some(method) = &f.impl_method {
                f.name = format!("__impl_{target}__{method}");
            }
        }
        for p in &mut f.type_params {
            self.binding(&p.name, p.span);
            for (bname, bspan) in &mut p.bounds {
                self.symbol(bname, *bspan);
            }
        }
        for p in &mut f.params {
            self.binding(&p.name, p.name_span);
            self.ty(&mut p.ty);
            if let Some(d) = &mut p.default {
                self.expr(d);
            }
        }
        if let Some(r) = &mut f.return_type {
            self.ty(r);
        }
        for e in &mut f.requires {
            self.expr(e);
        }
        for e in &mut f.ensures {
            self.expr(e);
        }
        self.block(&mut f.body);
    }

    fn ty(&mut self, t: &mut TypeExpr) {
        let span = t.span;
        self.symbol(&mut t.name, span);
        for a in &mut t.args {
            self.ty(a);
        }
    }

    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            match s {
                Stmt::Let {
                    name,
                    name_span,
                    ty,
                    value,
                    ..
                } => {
                    self.binding(name, *name_span);
                    if let Some(t) = ty {
                        self.ty(t);
                    }
                    self.expr(value);
                }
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
                Stmt::For {
                    var,
                    iter,
                    body,
                    span,
                } => {
                    self.binding(var, *span);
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
    }

    fn pattern(&mut self, p: &mut Pattern) {
        match p {
            Pattern::EnumVariant {
                enum_name,
                binding,
                span,
                ..
            } => {
                let sp = *span;
                self.symbol(enum_name, sp);
                if let Some(b) = binding {
                    self.binding(b, sp);
                }
            }
            Pattern::Variant { binding, span, .. } => {
                if let Some(b) = binding {
                    self.binding(b, *span);
                }
            }
            Pattern::Ident(name, span) => {
                // A bare alias used as a pattern is a binding, never a symbol reference.
                self.binding(name, *span);
            }
            Pattern::Wildcard(_)
            | Pattern::None(_)
            | Pattern::Int(_, _)
            | Pattern::Bool(_, _)
            | Pattern::Str(_, _) => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        let span = e.span;
        // Qualified access through a module alias: `m.Symbol` -> `Symbol`.
        let mut qualified: Option<String> = None;
        if let ExprKind::Field { object, field } = &e.kind {
            if let ExprKind::Ident(root) = &object.kind {
                if let Some(ma) = self.scope.modules.get(root.as_str()) {
                    let fspan = Span::new(
                        span.end.saturating_sub(field.len()).max(span.start),
                        span.end,
                    );
                    if let Some(exports) = &ma.exports {
                        if !exports.iter().any(|x| x == field) {
                            self.diagnostics
                                .push(unknown_export(&ma.path, field, fspan, exports));
                        }
                    }
                    qualified = Some(field.clone());
                }
            }
        }
        if let Some(name) = qualified {
            e.kind = ExprKind::Ident(name);
            return;
        }

        match &mut e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Bind(_) => {}
            ExprKind::Ident(name) => {
                if let Some(canonical) = self.scope.names.get(name.as_str()) {
                    *name = canonical.clone();
                } else if self.scope.modules.contains_key(name.as_str()) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0042",
                            "module",
                            format!(
                                "Module alias '{}' cannot be used as a value; access a symbol with '{}.Name'",
                                name, name
                            ),
                            span,
                        )
                        .with_hint(format!(
                            "Write '{}.SymbolName' to reference a model, enum, service, view, or fn declared by the module.",
                            name
                        )),
                    );
                }
            }
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(inner) = p {
                        self.expr(inner);
                    }
                }
            }
            ExprKind::List(items) => {
                for i in items {
                    self.expr(i);
                }
            }
            ExprKind::Map(entries) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => self.expr(expr),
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
                for a in args {
                    self.expr(&mut a.value);
                }
            }
            ExprKind::Lambda { params, body } => {
                for p in params.iter() {
                    self.binding(p, span);
                }
                self.expr(body);
            }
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
                    self.pattern(&mut arm.pattern);
                    self.expr(&mut arm.body);
                }
            }
        }
    }

    fn ui(&mut self, n: &mut UiNode) {
        match n {
            UiNode::Element {
                tag,
                tag_span,
                props,
                children,
                ..
            } => {
                let sp = *tag_span;
                self.symbol(tag, sp);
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
                for c in then_nodes {
                    self.ui(c);
                }
                for c in else_nodes {
                    self.ui(c);
                }
            }
            UiNode::IfLet {
                pattern,
                expr,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.pattern(pattern);
                self.expr(expr);
                for c in then_nodes {
                    self.ui(c);
                }
                for c in else_nodes {
                    self.ui(c);
                }
            }
            UiNode::Match { subject, arms, .. } => {
                self.expr(subject);
                for arm in arms {
                    self.pattern(&mut arm.pattern);
                    for c in &mut arm.body {
                        self.ui(c);
                    }
                }
            }
            UiNode::For {
                var,
                iter,
                body,
                span,
            } => {
                self.binding(var, *span);
                self.expr(iter);
                for c in body {
                    self.ui(c);
                }
            }
        }
    }
}
