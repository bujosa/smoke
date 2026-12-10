use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ast::*;
use crate::diagnostic::Diagnostic;
use crate::span::{SourceFile, Span};

const BUILTIN_TYPES: &[&str] = &[
    "String", "Int", "Float", "Bool", "Void", "List", "Option", "Result", "Map", "Id",
];

const KNOWN_EFFECTS: &[&str] = &[
    "db",
    "db.read",
    "db.write",
    "fs",
    "fs.read",
    "fs.write",
    "env",
    "secrets",
    "auth.user",
    "auth.admin",
    "net",
    "ui",
    "storage.local",
    "time",
    "rand",
    "log",
    "device.camera",
    "device.gps",
    "device.haptics",
    "device.push",
    "device.biometrics",
];

const BUILTIN_GLOBALS: &[&str] = &[
    "ok", "err", "some", "none", "Ok", "Err", "Some", "None", "len", "uid", "now", "print",
    "db", "ui", "net", "fs", "env", "device", "auth", "time", "rand", "log", "storage",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectRealm {
    ServerOnly,
    ClientOnly,
    MobileOnly,
    Universal,
}

pub fn effect_realm(eff: &str) -> EffectRealm {
    if eff == "db"
        || eff.starts_with("db.")
        || eff == "fs"
        || eff.starts_with("fs.")
        || eff == "env"
        || eff == "secrets"
        || eff.starts_with("auth.")
    {
        EffectRealm::ServerOnly
    } else if eff == "ui" || eff.starts_with("storage.") {
        EffectRealm::ClientOnly
    } else if eff.starts_with("device.") {
        EffectRealm::MobileOnly
    } else {
        EffectRealm::Universal
    }
}

pub fn effect_satisfied(declared: &[String], needed: &str) -> bool {
    for d in declared {
        if d == needed {
            return true;
        }
        if let Some(prefix) = needed.split('.').next() {
            if d == prefix {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub diagnostics: Vec<Diagnostic>,
}

pub fn check(program: &Program, source: &SourceFile) -> CheckResult {
    let mut checker = Checker {
        source,
        models: HashMap::new(),
        services: HashMap::new(),
        views: HashMap::new(),
        functions: HashMap::new(),
        diagnostics: Vec::new(),
    };
    checker.run(program);
    CheckResult {
        diagnostics: checker.diagnostics,
    }
}

struct Checker<'a> {
    source: &'a SourceFile,
    models: HashMap<String, ModelDecl>,
    services: HashMap<String, ServiceDecl>,
    views: HashMap<String, ViewDecl>,
    functions: HashMap<String, FnDecl>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextKind {
    SharedFn,
    ServiceMethod,
    View,
    Test,
}

impl<'a> Checker<'a> {
    fn run(&mut self, program: &Program) {
        // Pass 1: Collect top-level declarations and detect duplicates
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    if self.models.insert(m.name.clone(), m.clone()).is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate model declaration '{}'", m.name),
                            m.name_span,
                        ));
                    }
                }
                Item::Service(s) => {
                    if self.services.insert(s.name.clone(), s.clone()).is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate service declaration '{}'", s.name),
                            s.name_span,
                        ));
                    }
                }
                Item::View(v) => {
                    if self.views.insert(v.name.clone(), v.clone()).is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate view declaration '{}'", v.name),
                            v.name_span,
                        ));
                    }
                }
                Item::Fn(f) => {
                    if self.functions.insert(f.name.clone(), f.clone()).is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate function declaration '{}'", f.name),
                            f.name_span,
                        ));
                    }
                }
                Item::Route(_) | Item::Test(_) => {}
            }
        }

        // Pass 2: Validate every item
        for item in &program.items {
            match item {
                Item::Model(m) => self.check_model(m),
                Item::Service(s) => self.check_service(s),
                Item::View(v) => self.check_view(v),
                Item::Route(r) => self.check_route(r),
                Item::Fn(f) => self.check_fn(f, ContextKind::SharedFn, None, &HashSet::new()),
                Item::Test(t) => self.check_test(t),
            }
        }
    }

    fn all_type_names(&self) -> Vec<String> {
        let mut names: Vec<String> = BUILTIN_TYPES.iter().map(|s| s.to_string()).collect();
        names.extend(self.models.keys().cloned());
        names
    }

    fn check_type(&mut self, ty: &TypeExpr) {
        let valid = BUILTIN_TYPES.contains(&ty.name.as_str()) || self.models.contains_key(&ty.name);
        if !valid {
            let candidates = self.all_type_names();
            let mut diag = Diagnostic::error(
                "E0101",
                "type",
                format!("Unknown type '{}'", ty.name),
                ty.span,
            );
            if let Some(best) = closest_match(&ty.name, &candidates) {
                diag = diag
                    .with_hint(format!("Did you mean '{}'?", best))
                    .with_fix(format!("Replace with '{}'", best), ty.span, best);
            }
            self.diagnostics.push(diag);
        }
        for arg in &ty.args {
            self.check_type(arg);
        }
    }

    fn check_model(&mut self, model: &ModelDecl) {
        let mut seen = HashSet::new();
        for field in &model.fields {
            if !seen.insert(field.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!("Duplicate field '{}' in model '{}'", field.name, model.name),
                    field.name_span,
                ));
            }
            self.check_type(&field.ty);
            if let Some(c) = &field.constraint {
                let mut scope = HashSet::new();
                scope.insert(field.name.clone());
                let mut effects = BTreeMap::new();
                self.check_expr(c, &scope, ContextKind::SharedFn, &HashSet::new(), &mut effects);
            }
            if let Some(d) = &field.default {
                let mut effects = BTreeMap::new();
                self.check_expr(
                    d,
                    &HashSet::new(),
                    ContextKind::SharedFn,
                    &HashSet::new(),
                    &mut effects,
                );
            }
        }
    }

    fn check_route(&mut self, route: &RouteDecl) {
        if !self.views.contains_key(&route.view_name) {
            let candidates: Vec<String> = self.views.keys().cloned().collect();
            let mut diag = Diagnostic::error(
                "E0104",
                "semantic",
                format!("Route '{}' targets unknown view '{}'", route.path, route.view_name),
                route.view_span,
            );
            if let Some(best) = closest_match(&route.view_name, &candidates) {
                diag = diag
                    .with_hint(format!("Did you mean view '{}'?", best))
                    .with_fix(format!("Use view '{}'", best), route.view_span, best);
            }
            self.diagnostics.push(diag);
        }
    }

    fn check_service(&mut self, service: &ServiceDecl) {
        let mut seen = HashSet::new();
        for method in &service.methods {
            if !seen.insert(method.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!(
                        "Duplicate method '{}' in service '{}'",
                        method.name, service.name
                    ),
                    method.name_span,
                ));
            }
            self.check_fn(method, ContextKind::ServiceMethod, Some(&service.name), &HashSet::new());
        }
    }

    fn check_view(&mut self, view: &ViewDecl) {
        // Validate declared effects on view
        let declared_view_effects: Vec<String> = view.uses.iter().map(|e| e.name.clone()).collect();
        for eff in &view.uses {
            self.check_known_effect(eff);
            if effect_realm(&eff.name) == EffectRealm::ServerOnly {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0301",
                        "boundary",
                        format!(
                            "Server-only effect '{}' cannot be declared on client view '{}'",
                            eff.name, view.name
                        ),
                        eff.span,
                    )
                    .with_hint(
                        "Views run on Web/Mobile clients. Move database/server logic into a 'service' and call it over RPC with 'uses [ui, net]'.",
                    ),
                );
            }
        }

        let mut scope = HashSet::new();
        let mut state_names = HashSet::new();

        for p in &view.params {
            self.check_type(&p.ty);
            scope.insert(p.name.clone());
        }
        for s in &view.states {
            if let Some(ty) = &s.ty {
                self.check_type(ty);
            }
            let mut init_effects = BTreeMap::new();
            self.check_expr(&s.init, &scope, ContextKind::View, &state_names, &mut init_effects);
            scope.insert(s.name.clone());
            state_names.insert(s.name.clone());
        }
        for d in &view.deriveds {
            let mut d_effects = BTreeMap::new();
            self.check_expr(&d.expr, &scope, ContextKind::View, &state_names, &mut d_effects);
            scope.insert(d.name.clone());
        }
        for m in &view.methods {
            scope.insert(m.name.clone());
        }

        let mut view_used_effects: BTreeMap<String, Span> = BTreeMap::new();

        if let Some(on_mount) = &view.on_mount {
            self.check_block(
                on_mount,
                &mut scope.clone(),
                ContextKind::View,
                &state_names,
                &mut view_used_effects,
            );
        }

        for m in &view.methods {
            self.check_fn(m, ContextKind::View, Some(&view.name), &scope);
            for eff in &m.uses {
                view_used_effects
                    .entry(eff.name.clone())
                    .or_insert(eff.span);
            }
        }

        for node in &view.render {
            self.check_ui_node(node, &scope, &state_names, &mut view_used_effects);
        }

        self.verify_effect_declarations(
            &format!("view '{}'", view.name),
            ContextKind::View,
            &declared_view_effects,
            view.uses_span,
            view.header_end_span,
            &view_used_effects,
        );
    }

    fn check_ui_node(
        &mut self,
        node: &UiNode,
        scope: &HashSet<String>,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match node {
            UiNode::Element {
                props, children, ..
            } => {
                for prop in props {
                    self.check_expr(&prop.value, scope, ContextKind::View, state_names, effects);
                }
                for child in children {
                    self.check_ui_node(child, scope, state_names, effects);
                }
            }
            UiNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.check_expr(cond, scope, ContextKind::View, state_names, effects);
                for n in then_nodes {
                    self.check_ui_node(n, scope, state_names, effects);
                }
                for n in else_nodes {
                    self.check_ui_node(n, scope, state_names, effects);
                }
            }
            UiNode::For {
                var, iter, body, ..
            } => {
                self.check_expr(iter, scope, ContextKind::View, state_names, effects);
                let mut inner_scope = scope.clone();
                inner_scope.insert(var.clone());
                for n in body {
                    self.check_ui_node(n, &inner_scope, state_names, effects);
                }
            }
        }
    }

    fn check_fn(
        &mut self,
        f: &FnDecl,
        ctx: ContextKind,
        owner: Option<&str>,
        outer_scope: &HashSet<String>,
    ) {
        let declared: Vec<String> = f.uses.iter().map(|e| e.name.clone()).collect();
        for eff in &f.uses {
            self.check_known_effect(eff);
            match (ctx, effect_realm(&eff.name)) {
                (ContextKind::ServiceMethod, EffectRealm::ClientOnly | EffectRealm::MobileOnly) => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0302",
                            "boundary",
                            format!(
                                "Client-only effect '{}' cannot be used inside backend service method '{}.{}'",
                                eff.name,
                                owner.unwrap_or("service"),
                                f.name
                            ),
                            eff.span,
                        )
                        .with_hint("Backend services cannot manipulate UI or device hardware directly."),
                    );
                }
                (ContextKind::View, EffectRealm::ServerOnly) => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0301",
                            "boundary",
                            format!(
                                "Server-only effect '{}' cannot be used inside client view method '{}.{}'",
                                eff.name,
                                owner.unwrap_or("view"),
                                f.name
                            ),
                            eff.span,
                        )
                        .with_hint(
                            "Move server operations into a 'service' and invoke them via RPC with 'uses [net]'.",
                        ),
                    );
                }
                _ => {}
            }
        }

        let mut scope = outer_scope.clone();
        for p in &f.params {
            self.check_type(&p.ty);
            scope.insert(p.name.clone());
        }
        if let Some(ret) = &f.return_type {
            self.check_type(ret);
        }

        let mut used_effects: BTreeMap<String, Span> = BTreeMap::new();
        for req in &f.requires {
            self.check_expr(req, &scope, ctx, &HashSet::new(), &mut used_effects);
        }
        for ens in &f.ensures {
            let mut ens_scope = scope.clone();
            ens_scope.insert("result".to_string());
            self.check_expr(ens, &ens_scope, ctx, &HashSet::new(), &mut used_effects);
        }

        self.check_block(&f.body, &mut scope, ctx, &HashSet::new(), &mut used_effects);

        let label = match owner {
            Some(o) => format!("function '{}.{}'", o, f.name),
            None => format!("function '{}'", f.name),
        };
        self.verify_effect_declarations(
            &label,
            ctx,
            &declared,
            f.uses_span,
            f.header_end_span,
            &used_effects,
        );
    }

    fn check_test(&mut self, t: &TestDecl) {
        let mut scope = HashSet::new();
        let mut effects = BTreeMap::new();
        self.check_block(&t.body, &mut scope, ContextKind::Test, &HashSet::new(), &mut effects);
    }

    fn check_known_effect(&mut self, eff: &EffectRef) {
        if !KNOWN_EFFECTS.contains(&eff.name.as_str()) {
            let candidates: Vec<String> = KNOWN_EFFECTS.iter().map(|s| s.to_string()).collect();
            let mut diag = Diagnostic::error(
                "E0303",
                "effect",
                format!("Unknown capability/effect '{}'", eff.name),
                eff.span,
            );
            if let Some(best) = closest_match(&eff.name, &candidates) {
                diag = diag
                    .with_hint(format!("Did you mean '{}'?", best))
                    .with_fix(format!("Replace with '{}'", best), eff.span, best);
            }
            self.diagnostics.push(diag);
        }
    }

    fn verify_effect_declarations(
        &mut self,
        label: &str,
        ctx: ContextKind,
        declared: &[String],
        uses_span: Option<Span>,
        header_end_span: Span,
        used_effects: &BTreeMap<String, Span>,
    ) {
        if ctx == ContextKind::Test {
            return;
        }
        let mut missing_allowed: Vec<(String, Span)> = Vec::new();
        for (eff, span) in used_effects {
            // Check boundary first
            if ctx == ContextKind::View && effect_realm(eff) == EffectRealm::ServerOnly {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0301",
                        "boundary",
                        format!(
                            "Server-only effect '{}' used directly inside client {}",
                            eff, label
                        ),
                        *span,
                    )
                    .with_hint(
                        "Client views cannot access server capabilities like 'db' directly. Create a 'service' method and call it over RPC.",
                    ),
                );
                continue;
            }
            if ctx == ContextKind::ServiceMethod
                && matches!(
                    effect_realm(eff),
                    EffectRealm::ClientOnly | EffectRealm::MobileOnly
                )
            {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0302",
                        "boundary",
                        format!(
                            "Client-only effect '{}' used directly inside backend {}",
                            eff, label
                        ),
                        *span,
                    )
                    .with_hint("Move UI or device interactions into a 'view'."),
                );
                continue;
            }

            if !effect_satisfied(declared, eff) {
                missing_allowed.push((eff.clone(), *span));
            }
        }

        if !missing_allowed.is_empty() {
            let all_effects: BTreeSet<String> = declared
                .iter()
                .cloned()
                .chain(missing_allowed.iter().map(|(e, _)| e.clone()))
                .collect();
            let merged_uses = format!(
                "uses [{}]",
                all_effects.into_iter().collect::<Vec<_>>().join(", ")
            );

            for (eff, span) in missing_allowed {
                let mut diag = Diagnostic::error(
                    "E0201",
                    "effect",
                    format!(
                        "{} uses effect '{}' which is not declared in its 'uses [...]' clause",
                        capitalize(label),
                        eff
                    ),
                    span,
                )
                .with_hint(format!(
                    "Declare '{}' explicitly in the signature so agents and callers can reason locally about side effects.",
                    eff
                ));

                if let Some(uspan) = uses_span {
                    diag = diag.with_fix(
                        format!("Add '{}' to uses clause", eff),
                        uspan,
                        merged_uses.clone(),
                    );
                } else {
                    diag = diag.with_fix(
                        format!("Add '{}' clause", merged_uses),
                        header_end_span,
                        format!("{} ", merged_uses),
                    );
                }
                self.diagnostics.push(diag);
            }
        }
    }

    fn check_block(
        &mut self,
        block: &Block,
        scope: &mut HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        let mut local = scope.clone();
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    if let Some(t) = ty {
                        self.check_type(t);
                    }
                    self.check_expr(value, &local, ctx, state_names, effects);
                    local.insert(name.clone());
                }
                Stmt::Assign { target, value, .. } => {
                    self.check_expr(target, &local, ctx, state_names, effects);
                    self.check_expr(value, &local, ctx, state_names, effects);
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.check_expr(v, &local, ctx, state_names, effects);
                    }
                }
                Stmt::Assert { cond, message, .. } => {
                    self.check_expr(cond, &local, ctx, state_names, effects);
                    if let Some(m) = message {
                        self.check_expr(m, &local, ctx, state_names, effects);
                    }
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    self.check_expr(iter, &local, ctx, state_names, effects);
                    let mut loop_scope = local.clone();
                    loop_scope.insert(var.clone());
                    self.check_block(body, &mut loop_scope, ctx, state_names, effects);
                }
                Stmt::Expr(e) => {
                    self.check_expr(e, &local, ctx, state_names, effects);
                }
            }
        }
    }

    fn check_expr(
        &mut self,
        expr: &Expr,
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match &expr.kind {
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(_) => {}
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        self.check_expr(e, scope, ctx, state_names, effects);
                    }
                }
            }
            ExprKind::Ident(name) => {
                let known = scope.contains(name)
                    || BUILTIN_GLOBALS.contains(&name.as_str())
                    || self.models.contains_key(name)
                    || self.services.contains_key(name)
                    || self.views.contains_key(name)
                    || self.functions.contains_key(name);
                if !known {
                    let mut candidates: Vec<String> = scope.iter().cloned().collect();
                    candidates.extend(self.models.keys().cloned());
                    candidates.extend(self.services.keys().cloned());
                    candidates.extend(self.functions.keys().cloned());
                    candidates.extend(BUILTIN_GLOBALS.iter().map(|s| s.to_string()));
                    let mut diag = Diagnostic::error(
                        "E0105",
                        "semantic",
                        format!("Undefined identifier '{}'", name),
                        expr.span,
                    );
                    if let Some(best) = closest_match(name, &candidates) {
                        diag = diag
                            .with_hint(format!("Did you mean '{}'?", best))
                            .with_fix(format!("Replace with '{}'", best), expr.span, best);
                    }
                    self.diagnostics.push(diag);
                }
            }
            ExprKind::Bind(name) => {
                if !state_names.contains(name) {
                    let candidates: Vec<String> = state_names.iter().cloned().collect();
                    let mut diag = Diagnostic::error(
                        "E0108",
                        "semantic",
                        format!("'bind {}' must reference a declared 'state' variable in this view", name),
                        expr.span,
                    );
                    if let Some(best) = closest_match(name, &candidates) {
                        diag = diag
                            .with_hint(format!("Did you mean 'bind {}'?", best))
                            .with_fix(
                                format!("Replace with 'bind {}'", best),
                                expr.span,
                                format!("bind {}", best),
                            );
                    }
                    self.diagnostics.push(diag);
                }
            }
            ExprKind::List(items) => {
                for item in items {
                    self.check_expr(item, scope, ctx, state_names, effects);
                }
            }
            ExprKind::Unary { expr: inner, .. } => {
                self.check_expr(inner, scope, ctx, state_names, effects);
            }
            ExprKind::Binary { left, right, .. } => {
                self.check_expr(left, scope, ctx, state_names, effects);
                self.check_expr(right, scope, ctx, state_names, effects);
            }
            ExprKind::Field { object, field } => {
                self.check_expr(object, scope, ctx, state_names, effects);
                // Check capability access like auth.user or device.camera
                if let ExprKind::Ident(root) = &object.kind {
                    if root == "auth" && (field == "user" || field == "admin") {
                        effects
                            .entry(format!("auth.{}", field))
                            .or_insert(expr.span);
                    } else if root == "env" {
                        effects.entry("env".to_string()).or_insert(expr.span);
                    }
                }
            }
            ExprKind::Index { object, index } => {
                self.check_expr(object, scope, ctx, state_names, effects);
                self.check_expr(index, scope, ctx, state_names, effects);
            }
            ExprKind::Try(inner) => {
                self.check_expr(inner, scope, ctx, state_names, effects);
            }
            ExprKind::Lambda { params, body } => {
                let mut inner_scope = scope.clone();
                for p in params {
                    inner_scope.insert(p.clone());
                }
                self.check_expr(body, &inner_scope, ctx, state_names, effects);
            }
            ExprKind::Block(blk) => {
                let mut inner = scope.clone();
                self.check_block(blk, &mut inner, ctx, state_names, effects);
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.check_expr(cond, scope, ctx, state_names, effects);
                let mut s1 = scope.clone();
                self.check_block(then_block, &mut s1, ctx, state_names, effects);
                if let Some(eb) = else_block {
                    let mut s2 = scope.clone();
                    self.check_block(eb, &mut s2, ctx, state_names, effects);
                }
            }
            ExprKind::Match { subject, arms } => {
                self.check_expr(subject, scope, ctx, state_names, effects);
                let mut has_ok = false;
                let mut has_err = false;
                let mut has_some = false;
                let mut has_none = false;
                let mut has_wildcard = false;
                for arm in arms {
                    let mut arm_scope = scope.clone();
                    match &arm.pattern {
                        Pattern::Wildcard(_) => has_wildcard = true,
                        Pattern::None(_) => has_none = true,
                        Pattern::Variant {
                            tag,
                            binding,
                            ..
                        } => {
                            if tag == "Ok" { has_ok = true; }
                            if tag == "Err" { has_err = true; }
                            if tag == "Some" { has_some = true; }
                            if let Some(b) = binding {
                                arm_scope.insert(b.clone());
                            }
                        }
                        Pattern::Ident(b, _) => {
                            has_wildcard = true;
                            arm_scope.insert(b.clone());
                        }
                        _ => {}
                    }
                    self.check_expr(&arm.body, &arm_scope, ctx, state_names, effects);
                }
                if !has_wildcard && has_ok && !has_err {
                    self.diagnostics.push(
                        Diagnostic::warning(
                            "W0101",
                            "exhaustiveness",
                            "Match handles 'Ok(...)' but does not handle 'Err(...)'",
                            expr.span,
                        )
                        .with_hint("Add an 'Err(e) => ...' arm so errors are never silently ignored."),
                    );
                }
                if !has_wildcard && has_some && !has_none {
                    self.diagnostics.push(
                        Diagnostic::warning(
                            "W0101",
                            "exhaustiveness",
                            "Match handles 'Some(...)' but does not handle 'None'",
                            expr.span,
                        )
                        .with_hint("Add a 'None => ...' arm to handle empty Option values safely."),
                    );
                }
            }
            ExprKind::Call { callee, args } => {
                for arg in args {
                    self.check_expr(&arg.value, scope, ctx, state_names, effects);
                }
                self.check_call(callee, args, expr.span, scope, ctx, state_names, effects);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_call(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match &callee.kind {
            ExprKind::Ident(name) => {
                // Model constructor check
                if let Some(model) = self.models.get(name).cloned() {
                    self.check_model_constructor(&model, args, call_span);
                    return;
                }
                // Top-level function call
                if let Some(func) = self.functions.get(name).cloned() {
                    if args.len() != func.params.len() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0102",
                            "type",
                            format!(
                                "Function '{}' expects {} argument(s), got {}",
                                name,
                                func.params.len(),
                                args.len()
                            ),
                            call_span,
                        ));
                    }
                    for eff in &func.uses {
                        effects.entry(eff.name.clone()).or_insert(call_span);
                    }
                    return;
                }
                // Otherwise validate identifier exists (e.g. view method, builtin, lambda)
                self.check_expr(callee, scope, ctx, state_names, effects);
            }
            ExprKind::Field { object, field } => {
                if let ExprKind::Ident(root) = &object.kind {
                    // Capability calls: db.*, ui.*, net.*, fs.*, device.*, etc.
                    if root == "db" {
                        let eff = match field.as_str() {
                            "all" | "find" | "get" | "query" | "count" => "db.read",
                            _ => "db.write",
                        };
                        effects.entry(eff.to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "ui" {
                        effects.entry("ui".to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "net" {
                        effects.entry("net".to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "fs" {
                        let eff = if field.starts_with("read") {
                            "fs.read"
                        } else {
                            "fs.write"
                        };
                        effects.entry(eff.to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "device" {
                        effects
                            .entry(format!("device.{}", field))
                            .or_insert(call_span);
                        return;
                    }
                    if root == "log" {
                        effects.entry("log".to_string()).or_insert(call_span);
                        return;
                    }

                    // Service RPC call: Tasks.create(...)
                    if let Some(service) = self.services.get(root).cloned() {
                        if let Some(method) = service.methods.iter().find(|m| m.name == *field) {
                            if args.len() != method.params.len() {
                                self.diagnostics.push(Diagnostic::error(
                                    "E0102",
                                    "type",
                                    format!(
                                        "Service method '{}.{}' expects {} argument(s), got {}",
                                        service.name,
                                        method.name,
                                        method.params.len(),
                                        args.len()
                                    ),
                                    call_span,
                                ));
                            }
                            // Calling a backend service from a view crosses the network boundary => requires 'net'
                            if ctx == ContextKind::View {
                                effects.entry("net".to_string()).or_insert(call_span);
                            } else if ctx == ContextKind::ServiceMethod {
                                // Direct server-to-server call propagates callee effects
                                for eff in &method.uses {
                                    effects.entry(eff.name.clone()).or_insert(call_span);
                                }
                            }
                        } else {
                            let method_names: Vec<String> =
                                service.methods.iter().map(|m| m.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0103",
                                "semantic",
                                format!(
                                    "Service '{}' has no method '{}'",
                                    service.name, field
                                ),
                                callee.span,
                            );
                            if let Some(best) = closest_match(field, &method_names) {
                                let replacement = format!("{}.{}", service.name, best);
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", replacement))
                                    .with_fix(
                                        format!("Replace with '{}'", replacement),
                                        callee.span,
                                        replacement,
                                    );
                            }
                            self.diagnostics.push(diag);
                        }
                        return;
                    }
                }
                // Check nested device.camera.capture()
                if let ExprKind::Field {
                    object: inner_obj,
                    field: cap,
                } = &object.kind
                {
                    if let ExprKind::Ident(root) = &inner_obj.kind {
                        if root == "device" {
                            effects
                                .entry(format!("device.{}", cap))
                                .or_insert(call_span);
                            return;
                        }
                    }
                }
                self.check_expr(object, scope, ctx, state_names, effects);
            }
            _ => {
                self.check_expr(callee, scope, ctx, state_names, effects);
            }
        }
        let _ = self.source;
    }

    fn check_model_constructor(&mut self, model: &ModelDecl, args: &[CallArg], call_span: Span) {
        let mut provided = HashSet::new();
        let field_names: Vec<String> = model.fields.iter().map(|f| f.name.clone()).collect();

        for arg in args {
            if let Some(name) = &arg.name {
                if !model.fields.iter().any(|f| f.name == *name) {
                    let mut diag = Diagnostic::error(
                        "E0107",
                        "type",
                        format!("Model '{}' has no field '{}'", model.name, name),
                        arg.span,
                    );
                    if let Some(best) = closest_match(name, &field_names) {
                        diag = diag.with_hint(format!("Did you mean field '{}'?", best));
                    }
                    self.diagnostics.push(diag);
                } else {
                    provided.insert(name.clone());
                }
            }
        }

        // Only verify required fields if named args were used
        let all_named = !args.is_empty() && args.iter().all(|a| a.name.is_some());
        if all_named || args.is_empty() {
            for field in &model.fields {
                if field.default.is_none() && !provided.contains(&field.name) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0106",
                            "type",
                            format!(
                                "Missing required field '{}' when constructing model '{}'",
                                field.name, model.name
                            ),
                            call_span,
                        )
                        .with_hint(format!(
                            "Pass '{}: <{}>' to {}().",
                            field.name,
                            field.ty.display(),
                            model.name
                        )),
                    );
                }
            }
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

fn closest_match(target: &str, candidates: &[String]) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for cand in candidates {
        let dist = levenshtein(target, cand);
        let threshold = (target.len().max(cand.len()) / 2).max(2);
        if dist <= threshold {
            match &best {
                Some((d, _)) if dist >= *d => {}
                _ => best = Some((dist, cand.clone())),
            }
        }
    }
    best.map(|(_, s)| s)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=bv.len()).collect();
    let mut curr = vec![0; bv.len() + 1];
    for (i, ca) in av.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in bv.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bv.len()]
}
