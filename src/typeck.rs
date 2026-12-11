//! Gradual Type Checker for Aether v0.3.
//!
//! Runs as an independent pass after `checker::check`.
//! Golden rule: `Ty::Unknown` is compatible with every type, and `Int`/`Float`
//! are mutually numeric-compatible, preventing false positives while catching
//! concrete field, method, table, mutability, condition, and type mismatches.

use std::collections::HashMap;

use crate::ast::*;
use crate::checker::closest_match;
use crate::diagnostic::Diagnostic;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    Int,
    Float,
    Str,
    Bool,
    Void,
    List(Box<Ty>),
    Map(Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Model(String),
    Enum(String),
    Action(Option<usize>),
    Unknown,
}

impl Ty {
    pub fn display(&self) -> String {
        match self {
            Ty::Int => "Int".to_string(),
            Ty::Float => "Float".to_string(),
            Ty::Str => "String".to_string(),
            Ty::Bool => "Bool".to_string(),
            Ty::Void => "Void".to_string(),
            Ty::List(t) => format!("List<{}>", t.display()),
            Ty::Map(t) => format!("Map<{}>", t.display()),
            Ty::Option(t) => format!("Option<{}>", t.display()),
            Ty::Result(ok, err) => format!("Result<{}, {}>", ok.display(), err.display()),
            Ty::Model(n) | Ty::Enum(n) => n.clone(),
            Ty::Action(None) => "Action".to_string(),
            Ty::Action(Some(0)) => "Action".to_string(),
            Ty::Action(Some(n)) => format!("Action<{}>", vec!["_"; *n].join(", ")),
            Ty::Unknown => "Unknown".to_string(),
        }
    }

    fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float)
    }
}

fn is_compatible(expected: &Ty, actual: &Ty) -> bool {
    if matches!(expected, Ty::Unknown) || matches!(actual, Ty::Unknown) {
        return true;
    }
    match (expected, actual) {
        (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int) => true,
        (Ty::List(a), Ty::List(b)) => is_compatible(a, b),
        (Ty::Map(a), Ty::Map(b)) => is_compatible(a, b),
        (Ty::Option(a), Ty::Option(b)) => is_compatible(a, b),
        (Ty::Result(ok1, err1), Ty::Result(ok2, err2)) => {
            is_compatible(ok1, ok2) && is_compatible(err1, err2)
        }
        (Ty::Action(a), Ty::Action(b)) => match (a, b) {
            (None, _) | (_, None) => true,
            (Some(exp), Some(act)) => act <= exp,
        },
        _ => expected == actual,
    }
}

#[derive(Debug, Clone)]
struct Binding {
    ty: Ty,
    mutable: bool,
    let_insert_span: Option<Span>,
}

impl Binding {
    fn immutable(ty: Ty) -> Self {
        Self {
            ty,
            mutable: false,
            let_insert_span: None,
        }
    }

    fn mutable(ty: Ty) -> Self {
        Self {
            ty,
            mutable: true,
            let_insert_span: None,
        }
    }
}

#[derive(Debug, Clone)]
struct FnSig {
    params: Vec<(String, Ty)>,
    ret: Ty,
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let mut tc = TypeChecker {
        models: HashMap::new(),
        enums: HashMap::new(),
        services: HashMap::new(),
        views: HashMap::new(),
        functions: HashMap::new(),
        current_view_methods: HashMap::new(),
        current_fn_ret: None,
        diagnostics: Vec::new(),
    };
    tc.run(program);
    tc.diagnostics
}

struct TypeChecker {
    models: HashMap<String, ModelDecl>,
    enums: HashMap<String, EnumDecl>,
    services: HashMap<String, HashMap<String, FnSig>>,
    views: HashMap<String, ViewDecl>,
    functions: HashMap<String, FnSig>,
    current_view_methods: HashMap<String, FnSig>,
    current_fn_ret: Option<Ty>,
    diagnostics: Vec<Diagnostic>,
}

const STR_METHODS: &[&str] = &[
    "len",
    "is_empty",
    "trim",
    "to_lower",
    "to_upper",
    "toLowerCase",
    "toUpperCase",
    "to_string",
    "contains",
    "includes",
    "starts_with",
    "ends_with",
    "startsWith",
    "endsWith",
    "slice",
    "split",
    "replace",
    "replaceAll",
    "padStart",
    "padEnd",
    "indexOf",
    "charAt",
    "chars",
    "repeat",
    "parse_int",
    "parse_float",
];

const LIST_METHODS: &[&str] = &[
    "len",
    "is_empty",
    "first",
    "last",
    "push",
    "filter",
    "map",
    "find",
    "findIndex",
    "any",
    "all",
    "some",
    "every",
    "sorted",
    "contains",
    "includes",
    "join",
    "slice",
    "take",
    "skip",
    "concat",
    "reverse",
    "indexOf",
    "forEach",
    "reduce",
    "flat",
    "flatMap",
    "flat_map",
    "sum",
    "unique",
];

const MAP_METHODS: &[&str] = &["len", "is_empty", "get", "has", "set", "remove", "keys", "values"];
const NUM_METHODS: &[&str] = &["toFixed", "toString", "to_string"];
const BOOL_METHODS: &[&str] = &["toString", "to_string"];
const RESULT_METHODS: &[&str] = &["is_ok", "is_err", "unwrap", "unwrap_or"];
const OPTION_METHODS: &[&str] = &["is_some", "is_none", "unwrap", "unwrap_or", "ok_or"];

impl TypeChecker {
    fn run(&mut self, program: &Program) {
        // Pass 1: Collect models, enums, views
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    self.models.insert(m.name.clone(), m.clone());
                }
                Item::Enum(e) => {
                    self.enums.insert(e.name.clone(), e.clone());
                }
                Item::View(v) => {
                    self.views.insert(v.name.clone(), v.clone());
                }
                _ => {}
            }
        }

        // Pass 2: Collect top-level function and service method signatures
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    let sig = self.fn_sig(f);
                    self.functions.insert(f.name.clone(), sig);
                }
                Item::Service(s) => {
                    let mut methods = HashMap::new();
                    for m in &s.methods {
                        methods.insert(m.name.clone(), self.fn_sig(m));
                    }
                    self.services.insert(s.name.clone(), methods);
                }
                _ => {}
            }
        }

        // Pass 3: Type-check all items
        for item in &program.items {
            match item {
                Item::Model(m) => self.check_model(m),
                Item::Service(s) => {
                    for m in &s.methods {
                        self.check_fn(m, &HashMap::new());
                    }
                }
                Item::View(v) => self.check_view(v),
                Item::Fn(f) => self.check_fn(f, &HashMap::new()),
                Item::Test(t) => {
                    let mut env = HashMap::new();
                    self.current_fn_ret = None;
                    self.check_block(&t.body, &mut env);
                }
                Item::Import(_) | Item::Enum(_) | Item::Route(_) => {}
            }
        }
    }

    fn resolve_type(&self, te: &TypeExpr) -> Ty {
        match te.name.as_str() {
            "Int" => Ty::Int,
            "Float" => Ty::Float,
            "String" | "Id" => Ty::Str,
            "Bool" => Ty::Bool,
            "Void" => Ty::Void,
            "List" => {
                let elem = te
                    .args
                    .first()
                    .map(|a| self.resolve_type(a))
                    .unwrap_or(Ty::Unknown);
                Ty::List(Box::new(elem))
            }
            "Map" => {
                let val = te
                    .args
                    .last()
                    .map(|a| self.resolve_type(a))
                    .unwrap_or(Ty::Unknown);
                Ty::Map(Box::new(val))
            }
            "Option" => {
                let inner = te
                    .args
                    .first()
                    .map(|a| self.resolve_type(a))
                    .unwrap_or(Ty::Unknown);
                Ty::Option(Box::new(inner))
            }
            "Result" => {
                let ok = te
                    .args
                    .first()
                    .map(|a| self.resolve_type(a))
                    .unwrap_or(Ty::Unknown);
                let err = te
                    .args
                    .get(1)
                    .map(|a| self.resolve_type(a))
                    .unwrap_or(Ty::Unknown);
                Ty::Result(Box::new(ok), Box::new(err))
            }
            "Action" => Ty::Action(Some(te.args.len())),
            name => {
                if self.models.contains_key(name) {
                    Ty::Model(name.to_string())
                } else if self.enums.contains_key(name) {
                    Ty::Enum(name.to_string())
                } else {
                    Ty::Unknown
                }
            }
        }
    }

    fn fn_sig(&self, f: &FnDecl) -> FnSig {
        let params = f
            .params
            .iter()
            .map(|p| (p.name.clone(), self.resolve_type(&p.ty)))
            .collect();
        let ret = f
            .return_type
            .as_ref()
            .map(|t| self.resolve_type(t))
            .unwrap_or(Ty::Void);
        FnSig { params, ret }
    }

    fn check_model(&mut self, model: &ModelDecl) {
        for field in &model.fields {
            let expected = self.resolve_type(&field.ty);
            if let Some(c) = &field.constraint {
                let mut env = HashMap::new();
                env.insert(field.name.clone(), Binding::immutable(expected.clone()));
                let cty = self.infer_expr(c, &env);
                self.check_bool_cond(&cty, c.span);
            }
            if let Some(d) = &field.default {
                let env = HashMap::new();
                let dty = self.infer_expr(d, &env);
                self.expect_type(
                    &expected,
                    &dty,
                    d.span,
                    &format!("default value for field '{}.{}'", model.name, field.name),
                );
            }
        }
    }

    fn check_view(&mut self, view: &ViewDecl) {
        let mut env: HashMap<String, Binding> = HashMap::new();
        let mut methods_map = HashMap::new();
        for m in &view.methods {
            methods_map.insert(m.name.clone(), self.fn_sig(m));
        }
        let prev_methods = std::mem::replace(&mut self.current_view_methods, methods_map);

        for p in &view.params {
            let pty = self.resolve_type(&p.ty);
            env.insert(p.name.clone(), Binding::immutable(pty));
        }
        for s in &view.states {
            let init_ty = self.infer_expr(&s.init, &env);
            let final_ty = if let Some(ty_expr) = &s.ty {
                let declared = self.resolve_type(ty_expr);
                self.expect_type(
                    &declared,
                    &init_ty,
                    s.init.span,
                    &format!("state '{}'", s.name),
                );
                declared
            } else {
                init_ty
            };
            env.insert(s.name.clone(), Binding::mutable(final_ty));
        }
        for d in &view.deriveds {
            let dty = self.infer_expr(&d.expr, &env);
            env.insert(d.name.clone(), Binding::immutable(dty));
        }

        if let Some(on_mount) = &view.on_mount {
            let prev_ret = self.current_fn_ret.take();
            let mut m_env = env.clone();
            self.check_block(on_mount, &mut m_env);
            self.current_fn_ret = prev_ret;
        }

        for hook in &view.on_live {
            let prev_ret = self.current_fn_ret.take();
            let mut l_env = env.clone();
            self.check_block(&hook.body, &mut l_env);
            self.current_fn_ret = prev_ret;
        }

        for ch in &view.on_channel {
            let prev_ret = self.current_fn_ret.take();
            let mut c_env = env.clone();
            c_env.insert(ch.param.clone(), Binding::immutable(Ty::Str));
            self.check_block(&ch.body, &mut c_env);
            self.current_fn_ret = prev_ret;
        }

        for m in &view.methods {
            self.check_fn(m, &env);
        }

        for node in &view.render {
            self.check_ui_node(node, &env);
        }

        self.current_view_methods = prev_methods;
    }

    fn check_ui_node(&mut self, node: &UiNode, env: &HashMap<String, Binding>) {
        match node {
            UiNode::Element {
                tag,
                props,
                children,
                ..
            } => {
                if let Some(comp) = self.views.get(tag).cloned() {
                    for prop in props {
                        let actual = self.infer_expr(&prop.value, env);
                        if let Some(pname) = &prop.name {
                            if pname == "key" {
                                continue;
                            }
                            if let Some(param) = comp.params.iter().find(|p| p.name == *pname) {
                                let expected = self.resolve_type(&param.ty);
                                self.expect_type(
                                    &expected,
                                    &actual,
                                    prop.value.span,
                                    &format!("prop '{}' of component '{}'", pname, tag),
                                );
                            }
                        }
                    }
                } else {
                    for prop in props {
                        let actual = self.infer_expr(&prop.value, env);
                        self.check_builtin_ui_prop(tag, prop, &actual);
                    }
                }
                for child in children {
                    self.check_ui_node(child, env);
                }
            }
            UiNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                let cty = self.infer_expr(cond, env);
                self.check_bool_cond(&cty, cond.span);
                for n in then_nodes {
                    self.check_ui_node(n, env);
                }
                for n in else_nodes {
                    self.check_ui_node(n, env);
                }
            }
            UiNode::IfLet {
                pattern,
                expr,
                then_nodes,
                else_nodes,
                ..
            } => {
                let expr_ty = self.infer_expr(expr, env);
                let mut then_env = env.clone();
                self.check_and_bind_pattern(pattern, &expr_ty, &mut then_env);
                for n in then_nodes {
                    self.check_ui_node(n, &then_env);
                }
                for n in else_nodes {
                    self.check_ui_node(n, env);
                }
            }
            UiNode::Match { subject, arms, .. } => {
                let subj_ty = self.infer_expr(subject, env);
                for arm in arms {
                    let mut arm_env = env.clone();
                    self.check_and_bind_pattern(&arm.pattern, &subj_ty, &mut arm_env);
                    for n in &arm.body {
                        self.check_ui_node(n, &arm_env);
                    }
                }
            }
            UiNode::For {
                var, iter, body, ..
            } => {
                let ity = self.infer_expr(iter, env);
                let elem_ty = match ity {
                    Ty::List(e) => *e,
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.expect_type(
                            &Ty::List(Box::new(Ty::Unknown)),
                            &other,
                            iter.span,
                            "'for' loop iterable",
                        );
                        Ty::Unknown
                    }
                };
                let mut inner = env.clone();
                inner.insert(var.clone(), Binding::immutable(elem_ty));
                for n in body {
                    self.check_ui_node(n, &inner);
                }
            }
        }
    }

    fn check_fn(&mut self, f: &FnDecl, outer_env: &HashMap<String, Binding>) {
        if f.extern_from.is_some() {
            // `extern fn` has no Aether body: its signature is trusted and decoded at runtime.
            return;
        }
        let mut env = outer_env.clone();
        for p in &f.params {
            let pty = self.resolve_type(&p.ty);
            env.insert(p.name.clone(), Binding::immutable(pty));
        }

        let ret_ty = f.return_type.as_ref().map(|t| self.resolve_type(t));
        for req in &f.requires {
            let rty = self.infer_expr(req, &env);
            self.check_bool_cond(&rty, req.span);
        }
        for ens in &f.ensures {
            let mut ens_env = env.clone();
            ens_env.insert(
                "result".to_string(),
                Binding::immutable(ret_ty.clone().unwrap_or(Ty::Unknown)),
            );
            let ety = self.infer_expr(ens, &ens_env);
            self.check_bool_cond(&ety, ens.span);
        }

        let prev_ret = self.current_fn_ret.take();
        self.current_fn_ret = ret_ty.clone();

        let tail_ty = self.check_block(&f.body, &mut env);
        if let Some(expected) = &ret_ty {
            if *expected != Ty::Void && *expected != Ty::Unknown {
                if !block_always_returns(&f.body) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0111",
                            "type",
                            format!(
                                "Function '{}' declares return type '{}' but not all paths return a value",
                                f.name,
                                expected.display()
                            ),
                            f.name_span,
                        )
                        .with_hint(format!(
                            "Return a value of type '{}' at the end of '{}'.",
                            expected.display(),
                            f.name
                        )),
                    );
                } else if let Some(Stmt::Expr(last_expr)) = f.body.stmts.last() {
                    self.expect_type(
                        expected,
                        &tail_ty,
                        last_expr.span,
                        &format!("return value of function '{}'", f.name),
                    );
                }
            }
        }

        self.current_fn_ret = prev_ret;
    }

    fn check_builtin_ui_prop(&mut self, tag: &str, prop: &UiProp, actual: &Ty) {
        if *actual == Ty::Unknown {
            return;
        }
        let Some(pname) = prop.name.as_deref() else {
            // Positional arg on Heading/Subheading/Text/Badge/Banner/EmptyState/Button is always String
            if matches!(
                tag,
                "Heading" | "Subheading" | "Text" | "Badge" | "Banner" | "EmptyState" | "Button" | "Link" | "Spinner" | "CodeBlock"
            ) {
                self.expect_type(
                    &Ty::Str,
                    actual,
                    prop.value.span,
                    &format!("text of '{}'", tag),
                );
            }
            return;
        };
        let ctx_label = format!("prop '{}' of '{}'", pname, tag);
        match (tag, pname) {
            ("Input" | "Textarea", "value") => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
            }
            ("Select", "value") => {
                if !matches!(actual, Ty::Str | Ty::Enum(_)) {
                    self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
                }
            }
            ("Select", "options") => {
                self.expect_type(
                    &Ty::List(Box::new(Ty::Unknown)),
                    actual,
                    prop.value.span,
                    &ctx_label,
                );
            }
            ("Button", "on_click")
            | ("Image", "on_click")
            | ("Modal", "on_close")
            | ("Input" | "Textarea", "on_submit" | "on_cancel")
            | ("Select", "on_cancel")
            | ("Button", "on_cancel") => {
                self.expect_type(&Ty::Action(Some(0)), actual, prop.value.span, &ctx_label);
            }
            ("Checkbox", "on_change") | ("Tabs", "on_change") | ("FileUpload", "on_upload") => {
                self.expect_type(&Ty::Action(Some(1)), actual, prop.value.span, &ctx_label);
            }
            ("Tabs", "items") | ("Table", "columns") | ("Chart", "labels") => {
                self.expect_type(
                    &Ty::List(Box::new(Ty::Str)),
                    actual,
                    prop.value.span,
                    &ctx_label,
                );
            }
            ("Chart", "values") => {
                self.expect_type(
                    &Ty::List(Box::new(Ty::Unknown)),
                    actual,
                    prop.value.span,
                    &ctx_label,
                );
            }
            ("Table", "rows") => {
                self.expect_type(
                    &Ty::List(Box::new(Ty::List(Box::new(Ty::Str)))),
                    actual,
                    prop.value.span,
                    &ctx_label,
                );
            }
            ("Tabs", "active") => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
            }
            (_, "gap" | "padding" | "columns" | "height" | "cents" | "rows" | "max_length")
            | ("ProgressBar", "value" | "max") => {
                self.expect_type(&Ty::Int, actual, prop.value.span, &ctx_label);
            }
            (_, "disabled" | "active" | "strike" | "muted" | "checked" | "grow" | "visible" | "open" | "copyable") => {
                self.expect_type(&Ty::Bool, actual, prop.value.span, &ctx_label);
            }
            (
                _,
                "title" | "theme" | "text" | "subtitle" | "placeholder" | "label" | "variant"
                | "size" | "tone" | "align" | "justify" | "compact" | "src" | "alt"
                | "control_id" | "badge" | "to" | "width" | "radius" | "hide_on" | "kind"
                | "name" | "empty_text" | "code" | "lang",
            ) => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
                if let ExprKind::Str(lit) = &prop.value.kind {
                    let allowed: Option<&[&str]> = match (tag, pname) {
                        (_, "width") => Some(&["auto", "full", "sm", "md", "lg"]),
                        (_, "radius") => Some(&["none", "sm", "md", "lg", "full"]),
                        (_, "hide_on") => Some(&["mobile", "desktop"]),
                        ("Column" | "Row" | "Card", "tone") => {
                            Some(&["default", "muted", "accent", "success", "warning", "danger"])
                        }
                        ("Avatar", "tone") => {
                            Some(&["neutral", "accent", "success", "warning", "danger"])
                        }
                        ("Link", "variant") => Some(&["default", "muted", "button"]),
                        ("Spinner" | "Avatar", "size") => Some(&["sm", "md", "lg"]),
                        ("Input", "kind") => Some(&[
                            "text", "password", "email", "number", "search", "tel", "url", "date",
                        ]),
                        _ => None,
                    };
                    if let Some(opts) = allowed {
                        if !opts.contains(&lit.as_str()) {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0137",
                                    "ui",
                                    format!(
                                        "Invalid token '{}' for prop '{}' on '{}'",
                                        lit, pname, tag
                                    ),
                                    prop.value.span,
                                )
                                .with_hint(format!(
                                    "Allowed values for '{}.{}': {}.",
                                    tag,
                                    pname,
                                    opts.join(", ")
                                )),
                            );
                        }
                    }
                    if tag == "Link" && pname == "to" {
                        let lower = lit.trim().to_lowercase();
                        if lower.starts_with("javascript:") || lower.starts_with("data:") {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0137",
                                    "ui",
                                    format!("Unsafe URL scheme in Link.to: '{}'", lit),
                                    prop.value.span,
                                )
                                .with_hint("Use an internal route ('/path') or an 'https://' URL."),
                            );
                        }
                    }
                }
            }
            ("SpecRow", "value") => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
            }
            _ => {}
        }
    }

    fn check_block(&mut self, block: &Block, env: &mut HashMap<String, Binding>) -> Ty {
        let mut local = env.clone();
        let mut last_ty = Ty::Void;
        let count = block.stmts.len();
        for (idx, stmt) in block.stmts.iter().enumerate() {
            let is_last = idx + 1 == count;
            match stmt {
                Stmt::Let {
                    mutable,
                    name,
                    name_span,
                    ty,
                    value,
                    ..
                } => {
                    let val_ty = self.infer_expr(value, &local);
                    let bound_ty = if let Some(ann) = ty {
                        let expected = self.resolve_type(ann);
                        self.expect_type(
                            &expected,
                            &val_ty,
                            value.span,
                            &format!("variable '{}'", name),
                        );
                        expected
                    } else {
                        val_ty
                    };
                    let insert_span = if !*mutable {
                        Some(Span::new(name_span.start, name_span.start))
                    } else {
                        None
                    };
                    local.insert(
                        name.clone(),
                        Binding {
                            ty: bound_ty,
                            mutable: *mutable,
                            let_insert_span: insert_span,
                        },
                    );
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::Assign { target, value, .. } => {
                    let target_ty = self.infer_expr(target, &local);
                    let val_ty = self.infer_expr(value, &local);
                    if let Some((root_name, is_direct)) = root_ident_of_target(target) {
                        if let Some(b) = local.get(root_name) {
                            if !b.mutable {
                                let msg = if is_direct {
                                    format!("Cannot assign to immutable binding '{}'", root_name)
                                } else {
                                    format!(
                                        "Cannot mutate field or element of immutable binding '{}'",
                                        root_name
                                    )
                                };
                                let mut diag = Diagnostic::error(
                                    "E0112",
                                    "mutability",
                                    msg,
                                    target.span,
                                );
                                if is_direct {
                                    if let Some(ins) = b.let_insert_span {
                                        diag = diag
                                            .with_hint(format!(
                                                "Declare '{}' with 'let mut' if you need to reassign it.",
                                                root_name
                                            ))
                                            .with_fix(
                                                format!("Make '{}' mutable ('let mut')", root_name),
                                                ins,
                                                "mut ",
                                            );
                                    } else {
                                        diag = diag.with_hint(format!(
                                            "'{}' is immutable; bind a local 'let mut' copy if you need to modify it.",
                                            root_name
                                        ));
                                    }
                                } else {
                                    diag = diag.with_hint(
                                        "Use '.with(field: value)' for immutable record updates or create a new list with '.map(...)'.",
                                    );
                                }
                                self.diagnostics.push(diag);
                            }
                        }
                    }
                    self.expect_type(&target_ty, &val_ty, value.span, "assignment");
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::Return { value, span } => {
                    if let Some(v) = value {
                        let vty = self.infer_expr(v, &local);
                        if let Some(expected) = self.current_fn_ret.clone() {
                            if expected == Ty::Void {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0111",
                                        "type",
                                        format!(
                                            "Cannot return value of type '{}' from a Void function",
                                            vty.display()
                                        ),
                                        *span,
                                    )
                                    .with_hint(
                                        "Add a return type annotation '-> Type' to the function or use bare 'return'.",
                                    ),
                                );
                            } else {
                                self.expect_type(&expected, &vty, v.span, "return statement");
                            }
                        }
                    } else if let Some(expected) = &self.current_fn_ret {
                        if *expected != Ty::Void && *expected != Ty::Unknown {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0111",
                                    "type",
                                    format!(
                                        "Empty 'return' in function expecting '{}'",
                                        expected.display()
                                    ),
                                    *span,
                                )
                                .with_hint(format!(
                                    "Return a value of type '{}'.",
                                    expected.display()
                                )),
                            );
                        }
                    }
                    if is_last {
                        // A block ending in explicit `return` diverges from expression tail typing
                        last_ty = Ty::Unknown;
                    }
                }
                Stmt::Assert { cond, message, .. } => {
                    let cty = self.infer_expr(cond, &local);
                    self.check_bool_cond(&cty, cond.span);
                    if let Some(m) = message {
                        self.infer_expr(m, &local);
                    }
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    let ity = self.infer_expr(iter, &local);
                    let elem_ty = match ity {
                        Ty::List(e) => *e,
                        Ty::Unknown => Ty::Unknown,
                        other => {
                            self.expect_type(
                                &Ty::List(Box::new(Ty::Unknown)),
                                &other,
                                iter.span,
                                "'for' loop iterable",
                            );
                            Ty::Unknown
                        }
                    };
                    let mut loop_env = local.clone();
                    loop_env.insert(var.clone(), Binding::immutable(elem_ty));
                    self.check_block(body, &mut loop_env);
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::While { cond, body, .. } => {
                    let cty = self.infer_expr(cond, &local);
                    self.check_bool_cond(&cty, cond.span);
                    let mut loop_env = local.clone();
                    self.check_block(body, &mut loop_env);
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::Break(_) | Stmt::Continue(_) => {
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::Expr(e) => {
                    let ety = self.infer_expr(e, &local);
                    if is_last {
                        last_ty = ety;
                    }
                }
            }
        }
        last_ty
    }

    fn infer_expr(&mut self, expr: &Expr, env: &HashMap<String, Binding>) -> Ty {
        match &expr.kind {
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Float(_) => Ty::Float,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Str(_) => Ty::Str,
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        let diag_start = self.diagnostics.len();
                        self.infer_expr(e, env);
                        if e.span == expr.span {
                            for d in &mut self.diagnostics[diag_start..] {
                                d.suggested_fixes.clear();
                            }
                        }
                    }
                }
                Ty::Str
            }
            ExprKind::Ident(name) => {
                if name == "None" {
                    return Ty::Option(Box::new(Ty::Unknown));
                }
                if let Some(b) = env.get(name) {
                    return b.ty.clone();
                }
                if name == "none" {
                    return Ty::Option(Box::new(Ty::Unknown));
                }
                if let Some(sig) = self.current_view_methods.get(name) {
                    return Ty::Action(Some(sig.params.len()));
                }
                if let Some(sig) = self.functions.get(name) {
                    return Ty::Action(Some(sig.params.len()));
                }
                Ty::Unknown
            }
            ExprKind::Bind(name) => env
                .get(name)
                .map(|b| b.ty.clone())
                .unwrap_or(Ty::Unknown),
            ExprKind::List(items) => {
                let mut elem = Ty::Unknown;
                for item in items {
                    let it = self.infer_expr(item, env);
                    if elem == Ty::Unknown && it != Ty::Unknown {
                        elem = it;
                    }
                }
                Ty::List(Box::new(elem))
            }
            ExprKind::Map(entries) => {
                let mut val_ty = Ty::Unknown;
                for (k, v) in entries {
                    let kt = self.infer_expr(k, env);
                    self.expect_type(&Ty::Str, &kt, k.span, "map literal key");
                    let vt = self.infer_expr(v, env);
                    if val_ty == Ty::Unknown && vt != Ty::Unknown {
                        val_ty = vt;
                    }
                }
                Ty::Map(Box::new(val_ty))
            }
            ExprKind::Unary { op, expr: inner } => {
                let it = self.infer_expr(inner, env);
                match op {
                    UnaryOp::Not => {
                        self.check_bool_cond(&it, inner.span);
                        Ty::Bool
                    }
                    UnaryOp::Neg => {
                        if it != Ty::Unknown && !it.is_numeric() {
                            self.expect_type(&Ty::Int, &it, inner.span, "unary negation '-'");
                        }
                        if it == Ty::Float {
                            Ty::Float
                        } else {
                            Ty::Int
                        }
                    }
                }
            }
            ExprKind::Binary { left, op, right } => {
                let lt = self.infer_expr(left, env);
                let rt = self.infer_expr(right, env);
                match op {
                    BinaryOp::Eq | BinaryOp::Neq => {
                        if !is_compatible(&lt, &rt) {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0111",
                                    "type",
                                    format!(
                                        "Cannot compare incompatible types '{}' and '{}'",
                                        lt.display(),
                                        rt.display()
                                    ),
                                    expr.span,
                                )
                                .with_hint("Both sides of '==' / '!=' must have compatible types."),
                            );
                        }
                        Ty::Bool
                    }
                    BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => Ty::Bool,
                    BinaryOp::And | BinaryOp::Or => {
                        self.check_bool_cond(&lt, left.span);
                        self.check_bool_cond(&rt, right.span);
                        Ty::Bool
                    }
                    BinaryOp::Range | BinaryOp::RangeInclusive => Ty::List(Box::new(Ty::Int)),
                    BinaryOp::Add => {
                        if lt == Ty::Str || rt == Ty::Str {
                            Ty::Str
                        } else if lt == Ty::Float || rt == Ty::Float {
                            Ty::Float
                        } else if lt == Ty::Int && rt == Ty::Int {
                            Ty::Int
                        } else {
                            Ty::Unknown
                        }
                    }
                    BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                        if lt == Ty::Float || rt == Ty::Float {
                            Ty::Float
                        } else if lt.is_numeric() || rt.is_numeric() {
                            Ty::Int
                        } else {
                            Ty::Unknown
                        }
                    }
                }
            }
            ExprKind::Field { object, field } => {
                // Enum unit variant: Enum.Variant
                if let ExprKind::Ident(root) = &object.kind {
                    if let Some(ed) = self.enums.get(root) {
                        if ed.variants.iter().any(|v| v.name == *field) {
                            return Ty::Enum(ed.name.clone());
                        }
                        return Ty::Unknown;
                    }
                    if root == "auth" && field == "admin" {
                        return Ty::Bool;
                    }
                }
                let obj_ty = self.infer_expr(object, env);
                match obj_ty {
                    Ty::Model(mname) => {
                        if let Some(model) = self.models.get(&mname).cloned() {
                            if let Some(f) = model.fields.iter().find(|f| f.name == *field) {
                                return self.resolve_type(&f.ty);
                            }
                            let fspan = field_tail_span(expr.span, field);
                            let candidates: Vec<String> =
                                model.fields.iter().map(|f| f.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0110",
                                "type",
                                format!("Model '{}' has no field '{}'", mname, field),
                                fspan,
                            );
                            if let Some(best) = closest_match(field, &candidates) {
                                diag = diag
                                    .with_hint(format!("Did you mean field '{}'?", best))
                                    .with_fix(format!("Replace with '{}'", best), fspan, best);
                            } else {
                                diag = diag.with_hint(format!(
                                    "Fields on '{}': {}.",
                                    mname,
                                    candidates.join(", ")
                                ));
                            }
                            self.diagnostics.push(diag);
                        }
                        Ty::Unknown
                    }
                    Ty::Str | Ty::List(_) => {
                        if matches!(field.as_str(), "length" | "size" | "count") {
                            let fspan = field_tail_span(expr.span, field);
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0114",
                                    "type",
                                    format!(
                                        "Type '{}' has no property '.{}' — use method '.len()'",
                                        obj_ty.display(),
                                        field
                                    ),
                                    fspan,
                                )
                                .with_hint("Use '.len()' to get the length of a String or List.")
                                .with_fix("Replace with 'len()'", fspan, "len()"),
                            );
                            return Ty::Int;
                        }
                        Ty::Unknown
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Index { object, index } => {
                let obj_ty = self.infer_expr(object, env);
                let idx_ty = self.infer_expr(index, env);
                match obj_ty {
                    Ty::Map(val) => {
                        if idx_ty != Ty::Unknown && idx_ty != Ty::Str {
                            self.expect_type(&Ty::Str, &idx_ty, index.span, "map index key");
                        }
                        *val
                    }
                    Ty::List(elem) => {
                        if idx_ty != Ty::Unknown && idx_ty != Ty::Int {
                            self.expect_type(&Ty::Int, &idx_ty, index.span, "index expression");
                        }
                        *elem
                    }
                    Ty::Str => {
                        if idx_ty != Ty::Unknown && idx_ty != Ty::Int {
                            self.expect_type(&Ty::Int, &idx_ty, index.span, "index expression");
                        }
                        Ty::Str
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Try(inner) => {
                let inner_ty = self.infer_expr(inner, env);
                match inner_ty {
                    Ty::Option(val_ty) => {
                        if matches!(self.current_fn_ret, Some(Ty::Result(_, _))) {
                            let insert_pos = Span::new(inner.span.end, inner.span.end);
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0403",
                                    "type",
                                    format!(
                                        "Cannot use '?' on '{}' inside a function returning Result",
                                        Ty::Option(val_ty.clone()).display()
                                    ),
                                    expr.span,
                                )
                                .with_hint(
                                    "Convert Option to Result with '.ok_or(\"error message\")' before '?'.",
                                )
                                .with_fix(
                                    "Insert '.ok_or(\"Not found\")' before '?'",
                                    insert_pos,
                                    ".ok_or(\"Not found\")",
                                ),
                            );
                        }
                        *val_ty
                    }
                    Ty::Result(ok_ty, _) => {
                        if matches!(self.current_fn_ret, Some(Ty::Option(_))) {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0111",
                                    "type",
                                    "Cannot use '?' on Result inside a function returning Option",
                                    expr.span,
                                )
                                .with_hint(
                                    "Handle the Result with 'match' or change the function return type to Result.",
                                ),
                            );
                        }
                        *ok_ty
                    }
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0111",
                                "type",
                                format!(
                                    "Cannot apply '?' to value of type '{}' (expected Result or Option)",
                                    other.display()
                                ),
                                expr.span,
                            )
                            .with_hint("The '?' operator only works on Result<T, E> and Option<T>."),
                        );
                        Ty::Unknown
                    }
                }
            }
            ExprKind::Lambda { params, body } => {
                let mut inner_env = env.clone();
                for p in params {
                    inner_env.insert(p.clone(), Binding::immutable(Ty::Unknown));
                }
                let prev_ret = self.current_fn_ret.take();
                self.infer_expr(body, &inner_env);
                self.current_fn_ret = prev_ret;
                Ty::Action(Some(params.len()))
            }
            ExprKind::Block(blk) | ExprKind::Optimistic(blk) => {
                let mut inner = env.clone();
                self.check_block(blk, &mut inner)
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let cty = self.infer_expr(cond, env);
                self.check_bool_cond(&cty, cond.span);
                let mut e1 = env.clone();
                let t1 = self.check_block(then_block, &mut e1);
                if let Some(eb) = else_block {
                    let mut e2 = env.clone();
                    let t2 = self.check_block(eb, &mut e2);
                    join_types(&t1, &t2)
                } else {
                    Ty::Void
                }
            }
            ExprKind::Match { subject, arms } => {
                let subj_ty = self.infer_expr(subject, env);
                let mut result_ty: Option<Ty> = None;
                for arm in arms {
                    let mut arm_env = env.clone();
                    self.check_and_bind_pattern(&arm.pattern, &subj_ty, &mut arm_env);
                    let arm_ty = self.infer_expr(&arm.body, &arm_env);
                    if arm_ty != Ty::Unknown {
                        result_ty = Some(match result_ty {
                            None => arm_ty,
                            Some(prev) => join_types(&prev, &arm_ty),
                        });
                    }
                }
                result_ty.unwrap_or(Ty::Unknown)
            }
            ExprKind::Call { callee, args } => self.infer_call(callee, args, expr.span, env),
        }
    }

    fn infer_call(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        env: &HashMap<String, Binding>,
    ) -> Ty {
        match &callee.kind {
            ExprKind::Ident(name) => {
                // Builtins
                match name.as_str() {
                    "ok" | "Ok" => {
                        let vty = args
                            .first()
                            .map(|a| self.infer_expr(&a.value, env))
                            .unwrap_or(Ty::Unknown);
                        return Ty::Result(Box::new(vty), Box::new(Ty::Unknown));
                    }
                    "err" | "Err" => {
                        let ety = args
                            .first()
                            .map(|a| self.infer_expr(&a.value, env))
                            .unwrap_or(Ty::Unknown);
                        return Ty::Result(Box::new(Ty::Unknown), Box::new(ety));
                    }
                    "some" | "Some" => {
                        let vty = args
                            .first()
                            .map(|a| self.infer_expr(&a.value, env))
                            .unwrap_or(Ty::Unknown);
                        return Ty::Option(Box::new(vty));
                    }
                    "none" => return Ty::Option(Box::new(Ty::Unknown)),
                    "len" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return Ty::Int;
                    }
                    "uid" => return Ty::Str,
                    "now" => return Ty::Int,
                    "floor" | "ceil" | "round" => {
                        for a in args {
                            let t = self.infer_expr(&a.value, env);
                            if t != Ty::Unknown && !t.is_numeric() {
                                self.expect_type(&Ty::Float, &t, a.value.span, &format!("argument of '{}'", name));
                            }
                        }
                        return Ty::Int;
                    }
                    "abs" | "min" | "max" => {
                        let mut is_float = false;
                        for a in args {
                            let t = self.infer_expr(&a.value, env);
                            if t == Ty::Float {
                                is_float = true;
                            } else if t != Ty::Unknown && !t.is_numeric() {
                                self.expect_type(&Ty::Int, &t, a.value.span, &format!("argument of '{}'", name));
                            }
                        }
                        return if is_float { Ty::Float } else { Ty::Int };
                    }
                    "print" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return Ty::Void;
                    }
                    _ => {}
                }

                // Model constructor
                if let Some(model) = self.models.get(name).cloned() {
                    for (idx, arg) in args.iter().enumerate() {
                        let actual = self.infer_expr(&arg.value, env);
                        let field_opt = match &arg.name {
                            Some(fname) => model.fields.iter().find(|f| f.name == *fname),
                            None => model.fields.get(idx),
                        };
                        if let Some(field) = field_opt {
                            let expected = self.resolve_type(&field.ty);
                            self.expect_type(
                                &expected,
                                &actual,
                                arg.value.span,
                                &format!("field '{}.{}'", model.name, field.name),
                            );
                        }
                    }
                    return Ty::Model(model.name);
                }

                // View method or top-level function call
                let sig = self
                    .current_view_methods
                    .get(name)
                    .or_else(|| self.functions.get(name))
                    .cloned();
                if let Some(sig) = sig {
                    self.check_call_args(name, &sig, args, env);
                    return sig.ret;
                }

                for a in args {
                    self.infer_expr(&a.value, env);
                }
                Ty::Unknown
            }
            ExprKind::Field { object, field } => {
                if let ExprKind::Ident(root) = &object.kind {
                    // Database capabilities
                    if root == "db" {
                        return self.infer_db_call(field, args, env);
                    }
                    // Other capability namespaces (ui, net, fs, device, log, storage, time)
                    if root == "time" {
                        if field == "wait" {
                            if let Some(arg0) = args.first() {
                                let aty = self.infer_expr(&arg0.value, env);
                                self.expect_type(&Ty::Int, &aty, arg0.value.span, "argument of 'time.wait'");
                            }
                            return Ty::Void;
                        }
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return Ty::Unknown;
                    }
                    if root == "ui" {
                        match field.as_str() {
                            "navigate" | "set_token" | "copy" => {
                                if let Some(arg0) = args.first() {
                                    let aty = self.infer_expr(&arg0.value, env);
                                    self.expect_type(
                                        &Ty::Str,
                                        &aty,
                                        arg0.value.span,
                                        &format!("argument of 'ui.{}'", field),
                                    );
                                }
                                return Ty::Void;
                            }
                            "back" | "clear_token" | "celebrate" => {
                                for a in args {
                                    self.infer_expr(&a.value, env);
                                }
                                return Ty::Void;
                            }
                            "get_token" => return Ty::Str,
                            _ => {
                                for a in args {
                                    self.infer_expr(&a.value, env);
                                }
                                return Ty::Void;
                            }
                        }
                    }
                    if root == "storage" {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return match field.as_str() {
                            "get" => Ty::Str,
                            "set" | "remove" => Ty::Void,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "auth" {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return match field.as_str() {
                            "issue_token" | "hash_password" | "hmac_sha256" => Ty::Str,
                            "verify_password" | "timing_safe_eq" => Ty::Bool,
                            "act_as" | "clear" => Ty::Void,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "http" {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return match field.as_str() {
                            "header" | "cookie" => Ty::Option(Box::new(Ty::Str)),
                            "method" | "path" | "ip" => Ty::Str,
                            "set_header" | "clear" => Ty::Void,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "rand" {
                        let arg_tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(&a.value, env)).collect();
                        return match field.as_str() {
                            "int" => Ty::Int,
                            "float" => Ty::Float,
                            "bool" => Ty::Bool,
                            "uuid" => Ty::Str,
                            "pick" => match arg_tys.first() {
                                Some(Ty::List(elem)) => Ty::Option(elem.clone()),
                                _ => Ty::Option(Box::new(Ty::Unknown)),
                            },
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "realtime" {
                        for a in args {
                            let aty = self.infer_expr(&a.value, env);
                            self.expect_type(&Ty::Str, &aty, a.value.span, &format!("argument of 'realtime.{}'", field));
                        }
                        return match field.as_str() {
                            "publish" => Ty::Bool,
                            "presence" => Ty::Int,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "time" {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return match field.as_str() {
                            "now" => Ty::Int,
                            "iso" => Ty::Str,
                            "wait" => Ty::Void,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "net" {
                        return self.infer_net_call(field, args, env);
                    }
                    if root == "ai" {
                        return self.infer_ai_call(field, args, env);
                    }
                    if root == "queue" {
                        for a in args {
                            let aty = self.infer_expr(&a.value, env);
                            self.expect_type(&Ty::Str, &aty, a.value.span, &format!("argument of 'queue.{}'", field));
                        }
                        return match field.as_str() {
                            "enqueue" => Ty::Str,
                            "pending" | "dead_letters" | "drain" => Ty::Int,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "email" {
                        for a in args {
                            let aty = self.infer_expr(&a.value, env);
                            self.expect_type(&Ty::Str, &aty, a.value.span, &format!("argument of 'email.{}'", field));
                        }
                        return match field.as_str() {
                            "send" => Ty::Result(Box::new(Ty::Str), Box::new(Ty::Str)),
                            "sent" => Ty::Int,
                            "last_to" | "last_subject" => Ty::Option(Box::new(Ty::Str)),
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "crypto" {
                        for a in args {
                            let aty = self.infer_expr(&a.value, env);
                            self.expect_type(&Ty::Str, &aty, a.value.span, &format!("argument of 'crypto.{}'", field));
                        }
                        return match field.as_str() {
                            "sha256" | "base64_encode" | "uuid" => Ty::Str,
                            "base64_decode" | "encrypt" | "decrypt" => {
                                Ty::Result(Box::new(Ty::Str), Box::new(Ty::Str))
                            }
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "env" {
                        let tys: Vec<Ty> =
                            args.iter().map(|a| self.infer_expr(&a.value, env)).collect();
                        for (arg, ty) in args.iter().zip(tys.iter()) {
                            self.expect_type(
                                &Ty::Str,
                                ty,
                                arg.value.span,
                                &format!("argument of 'env.{}'", field),
                            );
                        }
                        return match field.as_str() {
                            "get" => Ty::Option(Box::new(Ty::Str)),
                            "require" => Ty::Result(Box::new(Ty::Str), Box::new(Ty::Str)),
                            "set" => Ty::Void,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "json" {
                        return self.infer_json_call(field, args, env);
                    }
                    if root == "fs" {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return match field.as_str() {
                            "read_text" => Ty::Result(Box::new(Ty::Str), Box::new(Ty::Str)),
                            "write_text" | "delete" => {
                                Ty::Result(Box::new(Ty::Bool), Box::new(Ty::Str))
                            }
                            "exists" => Ty::Bool,
                            _ => Ty::Unknown,
                        };
                    }
                    if matches!(root.as_str(), "device" | "log" | "storage") {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return Ty::Unknown;
                    }
                    // Service RPC calls
                    if let Some(svc_methods) = self.services.get(root).cloned() {
                        if let Some(sig) = svc_methods.get(field).cloned() {
                            self.check_call_args(&format!("{}.{}", root, field), &sig, args, env);
                            return sig.ret;
                        }
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return Ty::Unknown;
                    }
                    // Enum constructor or Enum.values()
                    if let Some(ed) = self.enums.get(root).cloned() {
                        if field == "values" {
                            return Ty::List(Box::new(Ty::Enum(ed.name)));
                        }
                        if let Some(ev) = ed.variants.iter().find(|v| v.name == *field) {
                            if let (Some(payload_te), Some(arg0)) = (&ev.payload, args.first()) {
                                let expected = self.resolve_type(payload_te);
                                let actual = self.infer_expr(&arg0.value, env);
                                self.expect_type(
                                    &expected,
                                    &actual,
                                    arg0.value.span,
                                    &format!("payload of '{}.{}'", ed.name, ev.name),
                                );
                            }
                            return Ty::Enum(ed.name);
                        }
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        return Ty::Unknown;
                    }
                }

                // Nested device.<cap>.<method>()
                if let ExprKind::Field {
                    object: inner_obj,
                    field: cap,
                } = &object.kind
                {
                    if let ExprKind::Ident(root) = &inner_obj.kind {
                        if root == "device" {
                            for a in args {
                                let aty = self.infer_expr(&a.value, env);
                                if cap == "haptics" && field == "impact" {
                                    self.expect_type(
                                        &Ty::Str,
                                        &aty,
                                        a.value.span,
                                        "argument of 'device.haptics.impact'",
                                    );
                                } else if cap == "biometrics" && field == "authenticate" {
                                    self.expect_type(
                                        &Ty::Str,
                                        &aty,
                                        a.value.span,
                                        "argument of 'device.biometrics.authenticate'",
                                    );
                                }
                            }
                            return match (cap.as_str(), field.as_str()) {
                                ("haptics", "impact") => Ty::Void,
                                ("camera", "capture")
                                | ("gps", "current")
                                | ("push", "request_permission") => {
                                    Ty::Result(Box::new(Ty::Str), Box::new(Ty::Str))
                                }
                                ("biometrics", "authenticate") => {
                                    Ty::Result(Box::new(Ty::Bool), Box::new(Ty::Str))
                                }
                                _ => Ty::Unknown,
                            };
                        }
                    }
                }

                // Method call on a typed receiver
                let obj_ty = self.infer_expr(object, env);
                let mspan = field_tail_span(callee.span, field);
                self.infer_method_call(object, &obj_ty, field, args, mspan, call_span, env)
            }
            _ => {
                self.infer_expr(callee, env);
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                Ty::Unknown
            }
        }
    }

    fn check_call_args(
        &mut self,
        fn_label: &str,
        sig: &FnSig,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) {
        for (idx, arg) in args.iter().enumerate() {
            let actual = self.infer_expr(&arg.value, env);
            let param_opt = match &arg.name {
                Some(n) => sig.params.iter().find(|(pn, _)| pn == n),
                None => sig.params.get(idx),
            };
            if let Some((pname, expected)) = param_opt {
                self.expect_type(
                    expected,
                    &actual,
                    arg.value.span,
                    &format!("argument '{}' of '{}'", pname, fn_label),
                );
            }
        }
    }

    fn infer_db_call(
        &mut self,
        method: &str,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        let mut table_model: Option<String> = None;
        if let Some(arg0) = args.first() {
            if let ExprKind::Str(table_name) = &arg0.value.kind {
                if self.models.contains_key(table_name) {
                    table_model = Some(table_name.clone());
                } else if method != "reset" && method != "transaction" {
                    let candidates: Vec<String> = self.models.keys().cloned().collect();
                    let mut diag = Diagnostic::error(
                        "E0115",
                        "type",
                        format!("Unknown database model/table '{}'", table_name),
                        arg0.value.span,
                    );
                    if let Some(best) = closest_match(table_name, &candidates) {
                        let repl = format!("\"{}\"", best);
                        diag = diag
                            .with_hint(format!("Did you mean model '{}'?", best))
                            .with_fix(format!("Replace with {}", repl), arg0.value.span, repl);
                    } else {
                        diag = diag.with_hint(
                            "Table names passed to 'db.*' must match a declared 'model'.",
                        );
                    }
                    self.diagnostics.push(diag);
                }
            }
        }

        if method == "transaction" {
            return self.infer_transaction(args, env);
        }

        // Infer all arguments and validate record type on insert/update
        let arg_tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(&a.value, env)).collect();
        match method {
            "all" => match table_model {
                Some(m) => Ty::List(Box::new(Ty::Model(m))),
                None => Ty::List(Box::new(Ty::Unknown)),
            },
            "find" => {
                if let (Some(arg), Some(ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(&Ty::Str, ty, arg.value.span, "id passed to 'db.find'");
                }
                match table_model {
                    Some(m) => Ty::Option(Box::new(Ty::Model(m))),
                    None => Ty::Option(Box::new(Ty::Unknown)),
                }
            }
            "exists" => {
                if let (Some(arg), Some(ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(&Ty::Str, ty, arg.value.span, "id passed to 'db.exists'");
                }
                Ty::Bool
            }
            "parent" => {
                if let (Some(arg), Some(ty)) = (args.get(1), arg_tys.get(1)) {
                    if !matches!(ty, Ty::Option(_)) {
                        self.expect_type(&Ty::Str, ty, arg.value.span, "foreign key passed to 'db.parent'");
                    }
                }
                match table_model {
                    Some(m) => Ty::Option(Box::new(Ty::Model(m))),
                    None => Ty::Option(Box::new(Ty::Unknown)),
                }
            }
            "search" => {
                if let (Some(q_arg), Some(q_ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(&Ty::Str, q_ty, q_arg.value.span, "query passed to 'db.search'");
                }
                for (arg, actual) in args.iter().zip(arg_tys.iter()).skip(2) {
                    if let Some(n) = &arg.name {
                        if matches!(n.as_str(), "limit" | "offset") {
                            self.expect_type(&Ty::Int, actual, arg.value.span, &format!("'{}' option of 'db.search'", n));
                        }
                    }
                }
                match table_model {
                    Some(m) => Ty::List(Box::new(Ty::Model(m))),
                    None => Ty::List(Box::new(Ty::Unknown)),
                }
            }
            "children" => {
                if let (Some(fk_arg), Some(fk_ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(&Ty::Str, fk_ty, fk_arg.value.span, "foreign key field name passed to 'db.children'");
                    if let ExprKind::Str(fk_name) = &fk_arg.value.kind {
                        if let Some(model) = table_model.as_ref().and_then(|m| self.models.get(m)).cloned() {
                            if !model.fields.iter().any(|f| f.name == *fk_name) {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0112",
                                        "type",
                                        format!("Model '{}' has no field '{}' for 'db.children'", model.name, fk_name),
                                        fk_arg.value.span,
                                    )
                                    .with_hint(format!(
                                        "Available fields on '{}': {}",
                                        model.name,
                                        model.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")
                                    )),
                                );
                            }
                        }
                    }
                }
                if let (Some(id_arg), Some(id_ty)) = (args.get(2), arg_tys.get(2)) {
                    self.expect_type(&Ty::Str, id_ty, id_arg.value.span, "parent id passed to 'db.children'");
                }
                match table_model {
                    Some(m) => Ty::List(Box::new(Ty::Model(m))),
                    None => Ty::List(Box::new(Ty::Unknown)),
                }
            }
            "patch" => {
                if let (Some(arg), Some(ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(&Ty::Str, ty, arg.value.span, "id passed to 'db.patch'");
                }
                if let Some(model) = table_model.as_ref().and_then(|m| self.models.get(m)).cloned() {
                    for (arg, actual) in args.iter().zip(arg_tys.iter()).skip(2) {
                        let Some(fname) = &arg.name else { continue };
                        if let Some(field) = model.fields.iter().find(|f| f.name == *fname) {
                            let expected = self.resolve_type(&field.ty);
                            self.expect_type(
                                &expected,
                                actual,
                                arg.value.span,
                                &format!("patch field '{}.{}' of 'db.patch'", model.name, fname),
                            );
                        }
                    }
                }
                match table_model {
                    Some(m) => Ty::Option(Box::new(Ty::Model(m))),
                    None => Ty::Option(Box::new(Ty::Unknown)),
                }
            }
            "where" | "first" | "count" | "delete_where" => {
                if let Some(model) = table_model.as_ref().and_then(|m| self.models.get(m)).cloned() {
                    for (arg, actual) in args.iter().zip(arg_tys.iter()).skip(1) {
                        let Some(fname) = &arg.name else { continue };
                        if matches!(fname.as_str(), "order_by" | "limit" | "offset")
                            && !model.fields.iter().any(|f| f.name == *fname)
                        {
                            if fname == "order_by" {
                                self.expect_type(
                                    &Ty::Str,
                                    actual,
                                    arg.value.span,
                                    &format!("'order_by' option of 'db.{}'", method),
                                );
                            } else {
                                self.expect_type(
                                    &Ty::Int,
                                    actual,
                                    arg.value.span,
                                    &format!("'{}' option of 'db.{}'", fname, method),
                                );
                            }
                            continue;
                        }
                        let (base_name, op) =
                            crate::checker::parse_db_filter_key(fname, &model.fields);
                        let Some(field) = model.fields.iter().find(|f| f.name == base_name) else {
                            continue;
                        };
                        let expected = self.resolve_type(&field.ty);
                        match op {
                            crate::checker::DbFilterOp::Contains => {
                                self.expect_type(
                                    &Ty::Str,
                                    actual,
                                    arg.value.span,
                                    &format!("filter '{}.{}' of 'db.{}'", model.name, fname, method),
                                );
                            }
                            crate::checker::DbFilterOp::In => {
                                let elem_ty = match &expected {
                                    Ty::Option(inner) => (**inner).clone(),
                                    other => other.clone(),
                                };
                                self.expect_type(
                                    &Ty::List(Box::new(elem_ty)),
                                    actual,
                                    arg.value.span,
                                    &format!("filter '{}.{}' of 'db.{}'", model.name, fname, method),
                                );
                            }
                            _ => {
                                // An `Option<T>` column can be filtered by a plain `T` or by `none`.
                                let accepts_inner = matches!(&expected, Ty::Option(inner) if is_compatible(inner, actual));
                                if !accepts_inner {
                                    self.expect_type(
                                        &expected,
                                        actual,
                                        arg.value.span,
                                        &format!("filter '{}.{}' of 'db.{}'", model.name, fname, method),
                                    );
                                }
                            }
                        }
                    }
                }
                match method {
                    "where" => Ty::List(Box::new(
                        table_model.map(Ty::Model).unwrap_or(Ty::Unknown),
                    )),
                    "first" => Ty::Option(Box::new(
                        table_model.map(Ty::Model).unwrap_or(Ty::Unknown),
                    )),
                    _ => Ty::Int,
                }
            }
            "insert" | "upsert" => {
                if let (Some(m), Some(rec_arg), Some(rec_ty)) =
                    (&table_model, args.get(1), arg_tys.get(1))
                {
                    self.expect_type(
                        &Ty::Model(m.clone()),
                        rec_ty,
                        rec_arg.value.span,
                        &format!(
                            "record {} table '{}'",
                            if method == "insert" { "inserted into" } else { "upserted into" },
                            m
                        ),
                    );
                    return Ty::Model(m.clone());
                }
                Ty::Unknown
            }
            "update" => {
                if let (Some(m), Some(rec_arg), Some(rec_ty)) =
                    (&table_model, args.get(2), arg_tys.get(2))
                {
                    self.expect_type(
                        &Ty::Model(m.clone()),
                        rec_ty,
                        rec_arg.value.span,
                        &format!("record updated in table '{}'", m),
                    );
                    return Ty::Model(m.clone());
                }
                Ty::Unknown
            }
            "delete" => Ty::Bool,
            "reset" => Ty::Void,
            _ => Ty::Unknown,
        }
    }

    /// `db.transaction(() => { ... })` evaluates to the callback's `Result`. Inside the callback
    /// `?` and `return` behave as in a function returning `Result`.
    fn infer_transaction(&mut self, args: &[CallArg], env: &HashMap<String, Binding>) -> Ty {
        let open = || Ty::Result(Box::new(Ty::Unknown), Box::new(Ty::Unknown));
        let Some(arg0) = args.first() else {
            return open();
        };
        let ExprKind::Lambda { params, body } = &arg0.value.kind else {
            for a in args {
                self.infer_expr(&a.value, env);
            }
            return open();
        };
        let mut inner_env = env.clone();
        for p in params {
            inner_env.insert(p.clone(), Binding::immutable(Ty::Unknown));
        }
        let prev_ret = self.current_fn_ret.replace(open());
        let ret = self.infer_expr(body, &inner_env);
        self.current_fn_ret = prev_ret;
        match ret {
            Ty::Result(_, _) => ret,
            Ty::Unknown => open(),
            other => {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0405",
                        "control-flow",
                        format!(
                            "'db.transaction' callback must return Result, found '{}'",
                            other.display()
                        ),
                        body.span,
                    )
                    .with_hint("End the callback with 'ok(value)' to commit or 'err(reason)' to roll back."),
                );
                open()
            }
        }
    }

    fn infer_net_call(
        &mut self,
        method: &str,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        let tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(&a.value, env)).collect();
        let mut positional = 0usize;
        for (arg, ty) in args.iter().zip(tys.iter()) {
            let (expected, label) = match (&arg.name, method) {
                (Some(n), "get" | "post") => match n.as_str() {
                    "timeout_ms" => (Ty::Int, format!("option 'timeout_ms' of 'net.{}'", method)),
                    "auth" | "content_type" => {
                        (Ty::Str, format!("option '{}' of 'net.{}'", n, method))
                    }
                    _ => continue,
                },
                (Some(_), _) => continue,
                (None, _) => {
                    positional += 1;
                    match (method, positional) {
                        ("get" | "post", 1) => (Ty::Str, format!("url of 'net.{}'", method)),
                        ("mock", 1) => (Ty::Str, "url pattern of 'net.mock'".to_string()),
                        ("mock", 2) => (Ty::Int, "status of 'net.mock'".to_string()),
                        ("mock", 3) => (Ty::Str, "body of 'net.mock'".to_string()),
                        _ => continue,
                    }
                }
            };
            self.expect_type(&expected, ty, arg.value.span, &label);
        }
        match method {
            "get" | "post" => Ty::Result(Box::new(Ty::Str), Box::new(Ty::Str)),
            "mock" => Ty::Void,
            _ => Ty::Unknown,
        }
    }

    fn infer_ai_call(
        &mut self,
        method: &str,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        let tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(&a.value, env)).collect();
        let mut positional = 0usize;
        let mut first_pos_arg: Option<&CallArg> = None;
        for (arg, ty) in args.iter().zip(tys.iter()) {
            let (expected, label) = match (&arg.name, method) {
                (Some(n), "complete" | "stream" | "extract" | "embed") => match n.as_str() {
                    "system" | "model" | "channel" => (Ty::Str, format!("option '{}' of 'ai.{}'", n, method)),
                    "temperature" => (Ty::Float, format!("option 'temperature' of 'ai.{}'", method)),
                    "max_tokens" | "timeout_ms" => (Ty::Int, format!("option '{}' of 'ai.{}'", n, method)),
                    _ => continue,
                },
                (Some(_), _) => continue,
                (None, _) => {
                    positional += 1;
                    if positional == 1 {
                        first_pos_arg = Some(arg);
                    }
                    match (method, positional) {
                        ("complete" | "stream", 1) => (Ty::Str, format!("prompt of 'ai.{}'", method)),
                        ("extract", 1) => (Ty::Str, "model name of 'ai.extract'".to_string()),
                        ("extract", 2) => (Ty::Str, "prompt of 'ai.extract'".to_string()),
                        ("embed", 1) => (Ty::Str, "text of 'ai.embed'".to_string()),
                        ("cosine", 1) | ("cosine", 2) => (
                            Ty::List(Box::new(Ty::Float)),
                            format!("vector {} of 'ai.cosine'", positional),
                        ),
                        ("mock", 1) => (Ty::Str, "pattern of 'ai.mock'".to_string()),
                        ("mock", 2) => (Ty::Str, "response of 'ai.mock'".to_string()),
                        _ => continue,
                    }
                }
            };
            self.expect_type(&expected, ty, arg.value.span, &label);
        }
        match method {
            "complete" | "stream" => Ty::Result(Box::new(Ty::Str), Box::new(Ty::Str)),
            "embed" => Ty::Result(Box::new(Ty::List(Box::new(Ty::Float))), Box::new(Ty::Str)),
            "cosine" => Ty::Float,
            "mock" => Ty::Void,
            "extract" => {
                let target = match first_pos_arg.map(|a| &a.value.kind) {
                    Some(ExprKind::Str(name)) => {
                        if self.models.contains_key(name) {
                            Ty::Model(name.clone())
                        } else {
                            let candidates: Vec<String> = self.models.keys().cloned().collect();
                            let span = first_pos_arg.unwrap().value.span;
                            let mut diag = Diagnostic::error(
                                "E0115",
                                "type",
                                format!("Unknown model '{}' in 'ai.extract'", name),
                                span,
                            );
                            if let Some(best) = closest_match(name, &candidates) {
                                let repl = format!("\"{}\"", best);
                                diag = diag
                                    .with_hint(format!("Did you mean model '{}'?", best))
                                    .with_fix(format!("Replace with {}", repl), span, repl);
                            } else if !candidates.is_empty() {
                                diag = diag.with_hint(format!(
                                    "Declared models: {}.",
                                    candidates.join(", ")
                                ));
                            }
                            self.diagnostics.push(diag);
                            Ty::Unknown
                        }
                    }
                    _ => Ty::Unknown,
                };
                Ty::Result(Box::new(target), Box::new(Ty::Str))
            }
            _ => Ty::Unknown,
        }
    }

    fn infer_json_call(
        &mut self,
        method: &str,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        let tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(&a.value, env)).collect();
        match method {
            "encode" => Ty::Str,
            "decode" => {
                if let (Some(arg), Some(ty)) = (args.get(1), tys.get(1)) {
                    self.expect_type(&Ty::Str, ty, arg.value.span, "text passed to 'json.decode'");
                }
                let target = match args.first().map(|a| &a.value.kind) {
                    Some(ExprKind::Str(name)) => {
                        if self.models.contains_key(name) {
                            Ty::Model(name.clone())
                        } else {
                            let candidates: Vec<String> = self.models.keys().cloned().collect();
                            let span = args[0].value.span;
                            let mut diag = Diagnostic::error(
                                "E0115",
                                "type",
                                format!("Unknown model '{}' in 'json.decode'", name),
                                span,
                            );
                            if let Some(best) = closest_match(name, &candidates) {
                                let repl = format!("\"{}\"", best);
                                diag = diag
                                    .with_hint(format!("Did you mean model '{}'?", best))
                                    .with_fix(format!("Replace with {}", repl), span, repl);
                            } else {
                                diag = diag.with_hint(
                                    "'json.decode' decodes into a declared 'model': json.decode(\"Model\", text).",
                                );
                            }
                            self.diagnostics.push(diag);
                            Ty::Unknown
                        }
                    }
                    _ => Ty::Unknown,
                };
                Ty::Result(Box::new(target), Box::new(Ty::Str))
            }
            _ => Ty::Unknown,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn infer_method_call(
        &mut self,
        receiver: &Expr,
        obj_ty: &Ty,
        method: &str,
        args: &[CallArg],
        method_span: Span,
        _call_span: Span,
        env: &HashMap<String, Binding>,
    ) -> Ty {
        match obj_ty {
            Ty::Unknown => {
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                Ty::Unknown
            }
            Ty::Str => {
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                if !STR_METHODS.contains(&method) {
                    self.emit_unknown_method(obj_ty, method, STR_METHODS, method_span);
                    return Ty::Unknown;
                }
                match method {
                    "len" | "indexOf" => Ty::Int,
                    "is_empty" | "contains" | "includes" | "starts_with" | "ends_with"
                    | "startsWith" | "endsWith" => Ty::Bool,
                    "split" | "chars" => Ty::List(Box::new(Ty::Str)),
                    "parse_int" => Ty::Option(Box::new(Ty::Int)),
                    "parse_float" => Ty::Option(Box::new(Ty::Float)),
                    _ => Ty::Str,
                }
            }
            Ty::Map(val) => {
                if !MAP_METHODS.contains(&method) {
                    for a in args {
                        self.infer_expr(&a.value, env);
                    }
                    self.emit_unknown_method(obj_ty, method, MAP_METHODS, method_span);
                    return Ty::Unknown;
                }
                if matches!(method, "set" | "remove") {
                    if let ExprKind::Ident(name) = &receiver.kind {
                        if let Some(b) = env.get(name) {
                            if !b.mutable {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0112",
                                        "mutability",
                                        format!("Cannot mutate immutable map '{}' with '.{}()'", name, method),
                                        receiver.span,
                                    )
                                    .with_hint(format!(
                                        "Declare '{}' with 'let mut' if you want to mutate it.",
                                        name
                                    )),
                                );
                            }
                        }
                    }
                }
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                match method {
                    "len" => Ty::Int,
                    "is_empty" | "has" | "remove" => Ty::Bool,
                    "set" => Ty::Void,
                    "get" => Ty::Option(val.clone()),
                    "keys" => Ty::List(Box::new(Ty::Str)),
                    "values" => Ty::List(val.clone()),
                    _ => Ty::Unknown,
                }
            }
            Ty::List(elem) => {
                if !LIST_METHODS.contains(&method) {
                    for a in args {
                        self.infer_expr(&a.value, env);
                    }
                    self.emit_unknown_method(obj_ty, method, LIST_METHODS, method_span);
                    return Ty::Unknown;
                }
                match method {
                    "len" | "indexOf" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::Int
                    }
                    "push" => {
                        if let ExprKind::Ident(name) = &receiver.kind {
                            if let Some(b) = env.get(name) {
                                if !b.mutable {
                                    let mut diag = Diagnostic::error(
                                        "E0112",
                                        "mutability",
                                        format!("Cannot mutate immutable list '{}' with '.push()'", name),
                                        receiver.span,
                                    );
                                    if let Some(ins) = b.let_insert_span {
                                        diag = diag
                                            .with_hint(format!(
                                                "Declare '{}' with 'let mut' if you want to push items into it.",
                                                name
                                            ))
                                            .with_fix(
                                                format!("Make '{}' mutable ('let mut')", name),
                                                ins,
                                                "mut ",
                                            );
                                    } else {
                                        diag = diag.with_hint(
                                            "Parameters and derived lists are immutable; copy into a 'let mut' list first.",
                                        );
                                    }
                                    self.diagnostics.push(diag);
                                }
                            }
                        }
                        if let Some(arg0) = args.first() {
                            let aty = self.infer_expr(&arg0.value, env);
                            self.expect_type(elem, &aty, arg0.value.span, "argument of 'push'");
                        }
                        Ty::Void
                    }
                    "filter" => {
                        if let Some(arg0) = args.first() {
                            let rty = self.infer_lambda_with_params(
                                &arg0.value,
                                &[elem.as_ref().clone()],
                                env,
                            );
                            self.check_bool_cond(&rty, arg0.value.span);
                        }
                        Ty::List(elem.clone())
                    }
                    "map" => {
                        let mapped = if let Some(arg0) = args.first() {
                            self.infer_lambda_with_params(&arg0.value, &[elem.as_ref().clone()], env)
                        } else {
                            Ty::Unknown
                        };
                        Ty::List(Box::new(mapped))
                    }
                    "find" => {
                        if let Some(arg0) = args.first() {
                            let rty = self.infer_lambda_with_params(
                                &arg0.value,
                                &[elem.as_ref().clone()],
                                env,
                            );
                            self.check_bool_cond(&rty, arg0.value.span);
                        }
                        Ty::Option(elem.clone())
                    }
                    "reduce" => {
                        let init_ty = args
                            .first()
                            .map(|a| self.infer_expr(&a.value, env))
                            .unwrap_or(Ty::Unknown);
                        if let Some(arg1) = args.get(1) {
                            let rty = self.infer_lambda_with_params(
                                &arg1.value,
                                &[init_ty.clone(), elem.as_ref().clone()],
                                env,
                            );
                            if rty != Ty::Unknown {
                                return rty;
                            }
                        }
                        init_ty
                    }
                    "flat_map" | "flatMap" => {
                        let mapped = if let Some(arg0) = args.first() {
                            self.infer_lambda_with_params(&arg0.value, &[elem.as_ref().clone()], env)
                        } else {
                            Ty::Unknown
                        };
                        match mapped {
                            Ty::List(inner) => Ty::List(inner),
                            _ => Ty::List(Box::new(Ty::Unknown)),
                        }
                    }
                    "sum" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        if matches!(elem.as_ref(), Ty::Float) {
                            Ty::Float
                        } else {
                            Ty::Int
                        }
                    }
                    "unique" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::List(elem.clone())
                    }
                    "findIndex" => {
                        if let Some(arg0) = args.first() {
                            self.infer_lambda_with_params(&arg0.value, &[elem.as_ref().clone()], env);
                        }
                        Ty::Int
                    }
                    "some" | "every" | "any" | "all" => {
                        if let Some(arg0) = args.first() {
                            self.infer_lambda_with_params(&arg0.value, &[elem.as_ref().clone()], env);
                        }
                        Ty::Bool
                    }
                    "is_empty" => Ty::Bool,
                    "first" | "last" => Ty::Option(elem.clone()),
                    "sorted" => {
                        if let Some(arg0) = args.first() {
                            self.infer_lambda_with_params(
                                &arg0.value,
                                &[elem.as_ref().clone(), elem.as_ref().clone()],
                                env,
                            );
                        }
                        Ty::List(elem.clone())
                    }
                    "forEach" => {
                        if let Some(arg0) = args.first() {
                            self.infer_lambda_with_params(&arg0.value, &[elem.as_ref().clone()], env);
                        }
                        Ty::Void
                    }
                    "includes" | "contains" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::Bool
                    }
                    "join" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::Str
                    }
                    "slice" | "take" | "skip" | "concat" | "reverse" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::List(elem.clone())
                    }
                    "flat" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::List(Box::new(Ty::Unknown))
                    }
                    _ => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::Unknown
                    }
                }
            }
            Ty::Int | Ty::Float => {
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                if !NUM_METHODS.contains(&method) {
                    self.emit_unknown_method(obj_ty, method, NUM_METHODS, method_span);
                    return Ty::Unknown;
                }
                Ty::Str
            }
            Ty::Bool => {
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                if !BOOL_METHODS.contains(&method) {
                    self.emit_unknown_method(obj_ty, method, BOOL_METHODS, method_span);
                    return Ty::Unknown;
                }
                Ty::Str
            }
            Ty::Result(ok_t, _) => {
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                if !RESULT_METHODS.contains(&method) {
                    self.emit_unknown_method(obj_ty, method, RESULT_METHODS, method_span);
                    return Ty::Unknown;
                }
                match method {
                    "is_ok" | "is_err" => Ty::Bool,
                    "unwrap" | "unwrap_or" => ok_t.as_ref().clone(),
                    _ => Ty::Unknown,
                }
            }
            Ty::Option(inner) => {
                let arg_tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(&a.value, env)).collect();
                if !OPTION_METHODS.contains(&method) {
                    self.emit_unknown_method(obj_ty, method, OPTION_METHODS, method_span);
                    return Ty::Unknown;
                }
                match method {
                    "is_some" | "is_none" => Ty::Bool,
                    "unwrap" | "unwrap_or" => inner.as_ref().clone(),
                    "ok_or" => {
                        let err_ty = arg_tys.into_iter().next().unwrap_or(Ty::Unknown);
                        Ty::Result(inner.clone(), Box::new(err_ty))
                    }
                    _ => Ty::Unknown,
                }
            }
            Ty::Model(mname) => {
                if method == "with" {
                    if let Some(model) = self.models.get(mname).cloned() {
                        let field_names: Vec<String> =
                            model.fields.iter().map(|f| f.name.clone()).collect();
                        for arg in args {
                            let actual = self.infer_expr(&arg.value, env);
                            if let Some(fname) = &arg.name {
                                if let Some(field) = model.fields.iter().find(|f| f.name == *fname) {
                                    let expected = self.resolve_type(&field.ty);
                                    self.expect_type(
                                        &expected,
                                        &actual,
                                        arg.value.span,
                                        &format!("field '{}.{}' in '.with()'", model.name, fname),
                                    );
                                } else {
                                    let fspan = arg.name_span.unwrap_or(arg.span);
                                    let mut diag = Diagnostic::error(
                                        "E0110",
                                        "type",
                                        format!("Model '{}' has no field '{}'", model.name, fname),
                                        fspan,
                                    );
                                    if let Some(best) = closest_match(fname, &field_names) {
                                        diag = diag
                                            .with_hint(format!("Did you mean field '{}'?", best))
                                            .with_fix(
                                                format!("Replace with '{}'", best),
                                                fspan,
                                                best,
                                            );
                                    } else {
                                        diag = diag.with_hint(format!(
                                            "Fields on '{}': {}.",
                                            model.name,
                                            field_names.join(", ")
                                        ));
                                    }
                                    self.diagnostics.push(diag);
                                }
                            }
                        }
                    } else {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                    }
                    return Ty::Model(mname.clone());
                }
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                self.emit_unknown_method(obj_ty, method, &["with"], method_span);
                Ty::Unknown
            }
            Ty::Void | Ty::Enum(_) | Ty::Action(_) => {
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                self.emit_unknown_method(obj_ty, method, &[], method_span);
                Ty::Unknown
            }
        }
    }

    fn infer_lambda_with_params(
        &mut self,
        expr: &Expr,
        param_tys: &[Ty],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        if let ExprKind::Lambda { params, body } = &expr.kind {
            let mut inner_env = env.clone();
            for (idx, p) in params.iter().enumerate() {
                let pty = param_tys.get(idx).cloned().unwrap_or(Ty::Unknown);
                inner_env.insert(p.clone(), Binding::immutable(pty));
            }
            let prev_ret = self.current_fn_ret.take();
            let ret = self.infer_expr(body, &inner_env);
            self.current_fn_ret = prev_ret;
            ret
        } else {
            self.infer_expr(expr, env)
        }
    }

    fn emit_unknown_method(&mut self, obj_ty: &Ty, method: &str, valid: &[&str], span: Span) {
        let mut diag = Diagnostic::error(
            "E0114",
            "type",
            format!("Type '{}' has no method '{}'", obj_ty.display(), method),
            span,
        );
        let alias = match method {
            "contains" if valid.contains(&"includes") => Some("includes"),
            "length" | "size" | "count" if valid.contains(&"len") => Some("len"),
            "append" | "add" if valid.contains(&"push") => Some("push"),
            "to_lower" | "lowercase" | "lower" if valid.contains(&"toLowerCase") => {
                Some("toLowerCase")
            }
            "to_upper" | "uppercase" | "upper" if valid.contains(&"toUpperCase") => {
                Some("toUpperCase")
            }
            "sort" if valid.contains(&"sorted") => Some("sorted"),
            _ => None,
        };
        let candidates: Vec<String> = valid.iter().map(|s| s.to_string()).collect();
        if let Some(best) = alias
            .map(|s| s.to_string())
            .or_else(|| closest_match(method, &candidates))
        {
            diag = diag
                .with_hint(format!("Did you mean '.{}()'?", best))
                .with_fix(format!("Replace with '{}'", best), span, best);
        } else if !valid.is_empty() {
            diag = diag.with_hint(format!(
                "Available methods on '{}': {}.",
                obj_ty.display(),
                valid.join(", ")
            ));
        } else {
            diag = diag.with_hint(format!("Type '{}' has no callable methods.", obj_ty.display()));
        }
        self.diagnostics.push(diag);
    }

    fn expect_type(&mut self, expected: &Ty, actual: &Ty, span: Span, context: &str) {
        if !is_compatible(expected, actual) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0111",
                    "type",
                    format!(
                        "Type mismatch in {}: expected '{}', found '{}'",
                        context,
                        expected.display(),
                        actual.display()
                    ),
                    span,
                )
                .with_hint(format!(
                    "Provide a value of type '{}' instead of '{}'.",
                    expected.display(),
                    actual.display()
                )),
            );
        }
    }

    fn check_and_bind_pattern(
        &mut self,
        pattern: &Pattern,
        subj_ty: &Ty,
        env: &mut HashMap<String, Binding>,
    ) {
        if *subj_ty != Ty::Unknown {
            match pattern {
                Pattern::Variant { tag, span, .. } if tag == "Ok" || tag == "Err" => {
                    if !matches!(subj_ty, Ty::Result(_, _)) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0111",
                                "type",
                                format!(
                                    "Pattern '{}(...)' does not match subject of type '{}'",
                                    tag,
                                    subj_ty.display()
                                ),
                                *span,
                            )
                            .with_hint(format!(
                                "Match arms must correspond to '{}'.",
                                subj_ty.display()
                            )),
                        );
                    }
                }
                Pattern::Variant { tag, span, .. } if tag == "Some" => {
                    if !matches!(subj_ty, Ty::Option(_)) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0111",
                                "type",
                                format!(
                                    "Pattern 'Some(...)' does not match subject of type '{}'",
                                    subj_ty.display()
                                ),
                                *span,
                            )
                            .with_hint(format!(
                                "Match arms must correspond to '{}'.",
                                subj_ty.display()
                            )),
                        );
                    }
                }
                Pattern::None(span) => {
                    if !matches!(subj_ty, Ty::Option(_)) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0111",
                                "type",
                                format!(
                                    "Pattern 'None' does not match subject of type '{}'",
                                    subj_ty.display()
                                ),
                                *span,
                            )
                            .with_hint(format!(
                                "Match arms must correspond to '{}'.",
                                subj_ty.display()
                            )),
                        );
                    }
                }
                Pattern::EnumVariant {
                    enum_name,
                    variant,
                    span,
                    ..
                } => {
                    if *subj_ty != Ty::Enum(enum_name.clone()) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0111",
                                "type",
                                format!(
                                    "Pattern '{}.{}' does not match subject of type '{}'",
                                    enum_name,
                                    variant,
                                    subj_ty.display()
                                ),
                                *span,
                            )
                            .with_hint(format!(
                                "Match arms must match '{}'.",
                                subj_ty.display()
                            )),
                        );
                    }
                }
                Pattern::Int(_, span) if !subj_ty.is_numeric() => {
                    self.expect_type(subj_ty, &Ty::Int, *span, "match pattern");
                }
                Pattern::Str(_, span) if *subj_ty != Ty::Str => {
                    self.expect_type(subj_ty, &Ty::Str, *span, "match pattern");
                }
                Pattern::Bool(_, span) if *subj_ty != Ty::Bool => {
                    self.expect_type(subj_ty, &Ty::Bool, *span, "match pattern");
                }
                _ => {}
            }
        }
        match pattern {
            Pattern::Variant {
                tag,
                binding: Some(b),
                ..
            } => {
                let bty = match (tag.as_str(), subj_ty) {
                    ("Ok", Ty::Result(ok_t, _)) => (**ok_t).clone(),
                    ("Err", Ty::Result(_, err_t)) => (**err_t).clone(),
                    ("Some", Ty::Option(inner)) => (**inner).clone(),
                    _ => Ty::Unknown,
                };
                env.insert(b.clone(), Binding::immutable(bty));
            }
            Pattern::EnumVariant {
                enum_name,
                variant,
                binding: Some(b),
                ..
            } => {
                let bty = self
                    .enums
                    .get(enum_name)
                    .and_then(|ed| ed.variants.iter().find(|v| v.name == *variant))
                    .and_then(|v| v.payload.as_ref())
                    .map(|te| self.resolve_type(te))
                    .unwrap_or(Ty::Unknown);
                env.insert(b.clone(), Binding::immutable(bty));
            }
            Pattern::Ident(b, _) => {
                env.insert(b.clone(), Binding::immutable(subj_ty.clone()));
            }
            _ => {}
        }
    }

    fn check_bool_cond(&mut self, ty: &Ty, span: Span) {
        if *ty != Ty::Unknown && *ty != Ty::Bool {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0113",
                    "type",
                    format!("Condition must be 'Bool', found '{}'", ty.display()),
                    span,
                )
                .with_hint(
                    "Write an explicit boolean expression (e.g. 'x != 0', 's != \"\"', or 'items.len() > 0').",
                ),
            );
        }
    }
}

fn join_types(a: &Ty, b: &Ty) -> Ty {
    if *a == Ty::Unknown {
        b.clone()
    } else if *b == Ty::Unknown {
        a.clone()
    } else if a == b {
        a.clone()
    } else if a.is_numeric() && b.is_numeric() {
        Ty::Float
    } else {
        match (a, b) {
            (Ty::Result(ok1, err1), Ty::Result(ok2, err2)) => {
                Ty::Result(Box::new(join_types(ok1, ok2)), Box::new(join_types(err1, err2)))
            }
            (Ty::Option(t1), Ty::Option(t2)) => Ty::Option(Box::new(join_types(t1, t2))),
            (Ty::List(t1), Ty::List(t2)) => Ty::List(Box::new(join_types(t1, t2))),
            _ => Ty::Unknown,
        }
    }
}

fn field_tail_span(expr_span: Span, field: &str) -> Span {
    let start = expr_span.end.saturating_sub(field.len());
    if start >= expr_span.start {
        Span::new(start, expr_span.end)
    } else {
        expr_span
    }
}

fn root_ident_of_target(expr: &Expr) -> Option<(&str, bool)> {
    match &expr.kind {
        ExprKind::Ident(n) => Some((n.as_str(), true)),
        ExprKind::Field { object, .. } | ExprKind::Index { object, .. } => {
            root_ident_of_target(object).map(|(n, _)| (n, false))
        }
        _ => None,
    }
}

fn block_always_returns(block: &Block) -> bool {
    let Some(last) = block.stmts.last() else {
        return false;
    };
    match last {
        Stmt::Return { value: Some(_), .. } => true,
        Stmt::Expr(e) => expr_produces_value(e),
        _ => false,
    }
}

fn expr_produces_value(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::If {
            then_block,
            else_block,
            ..
        } => match else_block {
            Some(eb) => block_always_returns(then_block) && block_always_returns(eb),
            None => false,
        },
        ExprKind::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| expr_produces_value(&a.body))
        }
        ExprKind::Block(blk) | ExprKind::Optimistic(blk) => block_always_returns(blk),
        _ => true,
    }
}
