//! Type checking. Concrete types must match; a type that is not known yet fits anywhere.
//!
//! Callback parameters, collection elements and numeric conversions are checked in
//! the same pass.

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use crate::ast::*;
use crate::checker::closest_match;
use crate::diagnostic::Diagnostic;
use crate::span::Span;

mod tasks;
mod unused;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    Param(String, bool),
    Int,
    Float,
    Str,
    Bool,
    Void,
    List(Box<Ty>),
    Map(Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Model(String, Vec<Ty>),
    Enum(String, Vec<Ty>),
    Action(Vec<Ty>),
    Channel(Box<Ty>),
    Routine(Box<Ty>),
    Unknown,
}

/// A Float sits where an Int is wanted, directly or inside a container.
fn float_for_int(expected: &Ty, actual: &Ty) -> bool {
    match (expected, actual) {
        (Ty::Int, Ty::Float) => true,
        (Ty::List(e), Ty::List(a))
        | (Ty::Map(e), Ty::Map(a))
        | (Ty::Option(e), Ty::Option(a))
        | (Ty::Result(e, _), Ty::Result(a, _)) => float_for_int(e, a),
        _ => false,
    }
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
            Ty::Model(n, args) | Ty::Enum(n, args) if !args.is_empty() => format!(
                "{}<{}>",
                n,
                args.iter().map(Ty::display).collect::<Vec<_>>().join(", ")
            ),
            Ty::Param(n, _) | Ty::Model(n, _) | Ty::Enum(n, _) => n.clone(),
            Ty::Channel(t) => format!("Channel<{}>", t.display()),
            Ty::Routine(t) => format!("Routine<{}>", t.display()),
            Ty::Action(args) if args.is_empty() => "Action".to_string(),
            Ty::Action(args) => format!(
                "Action<{}>",
                args.iter().map(Ty::display).collect::<Vec<_>>().join(", ")
            ),
            Ty::Unknown => "Unknown".to_string(),
        }
    }

    // Bind only the callee's parameters. An actual may itself be a parameter
    // from an enclosing function, including one with the same spelling.
    fn bind(&self, actual: &Ty, types: &mut HashMap<String, Ty>) {
        match (self, actual) {
            (_, Ty::Unknown) => {}
            (Ty::Param(name, _), value) => {
                types.entry(name.clone()).or_insert_with(|| value.clone());
            }
            (Ty::List(t), Ty::List(v))
            | (Ty::Map(t), Ty::Map(v))
            | (Ty::Option(t), Ty::Option(v)) => t.bind(v, types),
            (Ty::Result(t, e), Ty::Result(v, err)) => {
                t.bind(v, types);
                e.bind(err, types);
            }
            (Ty::Model(n, ts), Ty::Model(m, vs)) | (Ty::Enum(n, ts), Ty::Enum(m, vs)) if n == m => {
                for (t, v) in ts.iter().zip(vs) {
                    t.bind(v, types);
                }
            }
            (Ty::Action(ts), Ty::Action(vs)) => {
                for (t, v) in ts.iter().zip(vs) {
                    t.bind(v, types);
                }
            }
            _ => {}
        }
    }

    fn substitute(&self, types: &HashMap<String, Ty>) -> Ty {
        let inner = |t: &Ty| Box::new(t.substitute(types));
        match self {
            Ty::Model(n, ts) => {
                Ty::Model(n.clone(), ts.iter().map(|t| t.substitute(types)).collect())
            }
            Ty::Enum(n, ts) => {
                Ty::Enum(n.clone(), ts.iter().map(|t| t.substitute(types)).collect())
            }
            Ty::Param(n, _) => types.get(n).cloned().unwrap_or(Ty::Unknown),
            Ty::List(t) => Ty::List(inner(t)),
            Ty::Map(t) => Ty::Map(inner(t)),
            Ty::Option(t) => Ty::Option(inner(t)),
            Ty::Result(t, e) => Ty::Result(inner(t), inner(e)),
            Ty::Action(args) => Ty::Action(args.iter().map(|t| t.substitute(types)).collect()),
            _ => self.clone(),
        }
    }

    /// A text needs more than the plain conversion of JavaScript to show this value.
    fn has_parts(&self) -> bool {
        matches!(
            self,
            Ty::List(_)
                | Ty::Map(_)
                | Ty::Option(_)
                | Ty::Result(..)
                | Ty::Model(..)
                | Ty::Enum(..)
                | Ty::Param(..)
        )
    }

    fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float | Ty::Param(_, true))
    }
}

/// `exact` is false only when joining the elements of a list or map: there a decimal
/// may follow a whole number and a handler is compared by its number of parameters.
fn is_compatible(expected: &Ty, actual: &Ty, exact: bool) -> bool {
    if matches!(expected, Ty::Unknown) || matches!(actual, Ty::Unknown) {
        return true;
    }
    match (expected, actual) {
        (Ty::Model(n, ts), Ty::Model(m, vs)) | (Ty::Enum(n, ts), Ty::Enum(m, vs)) => {
            n == m
                && ts.len() == vs.len()
                && ts.iter().zip(vs).all(|(t, v)| is_compatible(t, v, exact))
        }
        (Ty::Float, Ty::Param(_, true)) => true,
        (Ty::Int, Ty::Float) => !exact,
        (Ty::Float, Ty::Int) => true,
        (Ty::List(a), Ty::List(b)) => is_compatible(a, b, exact),
        (Ty::Map(a), Ty::Map(b)) => is_compatible(a, b, exact),
        (Ty::Option(a), Ty::Option(b)) => is_compatible(a, b, exact),
        (Ty::Result(ok1, err1), Ty::Result(ok2, err2)) => {
            is_compatible(ok1, ok2, exact) && is_compatible(err1, err2, exact)
        }
        // An event handler can ignore trailing values. Its parameters must accept
        // the values the caller supplies, hence the reversed argument order.
        (Ty::Action(sent), Ty::Action(handler)) => {
            handler.len() <= sent.len()
                && (!exact
                    || handler
                        .iter()
                        .zip(sent)
                        .all(|(param, value)| is_compatible(param, value, exact)))
        }
        _ => expected == actual,
    }
}

#[derive(Debug, Clone)]
struct Binding {
    ty: Ty,
    // A reference to a value owned outside the current concurrent callback.
    shared: bool,
    view_state: bool,
    mutable: bool,
    let_insert_span: Option<Span>,
    // Stable only for immutable aliases. Resolve once, before a nested scope can shadow it.
    function: Option<String>,
    closure: Option<Rc<Closure>>,
}

type ClosureKey = (Vec<Ty>, bool, bool); // argument types, task callback, inside another task

// Immutable lambdas capture their declaration scope. Cache specializations so
// calling one lambda from another does not repeatedly expand a whole call tree.
#[derive(Debug)]
struct Closure {
    params: Vec<String>,
    body: Arc<Expr>,
    env: HashMap<String, Binding>,
    results: RefCell<HashMap<ClosureKey, Ty>>,
}

impl Binding {
    fn immutable(ty: Ty) -> Self {
        Self {
            ty,
            mutable: false,
            view_state: false,
            let_insert_span: None,
            shared: false,
            function: None,
            closure: None,
        }
    }

    fn view_state(ty: Ty) -> Self {
        Self {
            ty,
            mutable: true,
            view_state: true,
            let_insert_span: None,
            shared: false,
            function: None,
            closure: None,
        }
    }
}

#[derive(Debug, Clone)]
struct FnSig {
    generic: bool,
    numeric: Vec<String>,
    trait_bounds: Vec<(String, Vec<String>)>,
    params: Vec<(String, Ty)>,
    ret: Ty,
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    infer(program).diagnostics
}

/// Type-checks the program and records what code generation needs to know about it.
pub(crate) fn check_and_annotate(program: &mut Program) -> Vec<Diagnostic> {
    let mut checked = infer(program);
    checked
        .local_calls
        .retain(|_, body| !checked.escaping.contains(&body.span));
    program.local_calls = checked.local_calls.into();
    program.model_updates = checked.model_updates.into();
    program.shown_parts = checked.shown_parts.into();
    program.task_calls = checked.task_calls.into();
    program.clipboard_calls = checked.clipboard_calls.into();
    program.task_ops = checked.task_ops.into();
    program.indirect_callbacks = checked.indirect_callbacks.into();
    program.binding_calls = checked.binding_calls.into();
    program.local_receivers = checked.local_receivers.into();
    program.callback_aliases = checked.callback_aliases.into();
    program.impl_calls = checked.impl_calls.into();
    program.trait_method_calls = checked.trait_method_calls.into();
    program.mono_calls = checked.mono_calls.into();
    program.native_calls = checked.native_calls.into();
    program.inferred_lets = checked.inferred_lets.into();
    program.transactions = checked.transactions.into();
    checked.diagnostics
}

fn infer(program: &Program) -> TypeChecker {
    let mut tc = TypeChecker {
        valued_ifs: Default::default(),
        model_updates: HashMap::new(),
        shown_parts: Default::default(),
        task_calls: Default::default(),
        clipboard_calls: Default::default(),
        task_ops: Default::default(),
        impl_methods: HashMap::new(),
        impl_calls: HashMap::new(),
        traits: HashMap::new(),
        trait_impls: HashMap::new(),
        trait_method_calls: HashMap::new(),
        mono_calls: HashMap::new(),
        native_calls: HashMap::new(),
        inferred_lets: HashMap::new(),
        transactions: HashMap::new(),
        local_calls: HashMap::new(),
        escaping: Default::default(),
        task_depth: 0,
        lambda_returns: None,
        indirect_callbacks: HashMap::new(),
        binding_calls: Default::default(),
        local_receivers: Default::default(),
        callback_aliases: HashMap::new(),
        texts: HashMap::new(),
        models: HashMap::new(),
        enums: HashMap::new(),
        services: HashMap::new(),
        views: HashMap::new(),
        functions: HashMap::new(),
        results: Default::default(),
        consts: HashMap::new(),
        current_view_methods: HashMap::new(),
        current_fn_ret: None,
        type_params: Vec::new(),
        diagnostics: Vec::new(),
    };
    tc.run(program);
    tc
}

struct TypeChecker {
    /// `if` expressions without `else` whose branch ends in a value.
    valued_ifs: std::collections::HashSet<Span>,
    local_calls: HashMap<Span, Arc<Expr>>,
    escaping: std::collections::HashSet<Span>,
    task_depth: usize,
    task_calls: std::collections::HashSet<Span>,
    clipboard_calls: std::collections::HashSet<Span>,
    task_ops: HashMap<Span, TaskOp>,
    impl_methods: HashMap<(String, String), (String, bool, FnSig)>,
    impl_calls: HashMap<Span, (String, bool)>,
    traits: HashMap<String, TraitDecl>,
    trait_impls: HashMap<(String, String), Span>,
    trait_method_calls: HashMap<Span, (String, String, bool)>,
    mono_calls: MonoCallsMap,
    native_calls: MonoCallsMap,
    inferred_lets: HashMap<Span, String>,
    transactions: HashMap<Span, String>,
    lambda_returns: Option<Vec<(Ty, Span)>>,
    model_updates: HashMap<Span, String>,
    shown_parts: std::collections::HashSet<Span>,
    indirect_callbacks: HashMap<Span, String>,
    binding_calls: std::collections::HashSet<Span>,
    local_receivers: LocalReceivers,
    callback_aliases: HashMap<Span, String>,
    models: HashMap<String, ModelDecl>,
    enums: HashMap<String, EnumDecl>,
    services: HashMap<String, HashMap<String, FnSig>>,
    views: HashMap<String, ViewDecl>,
    functions: HashMap<String, FnSig>,
    /// Expressions whose type is `Result`, to find the ones nobody reads.
    results: std::collections::HashSet<Span>,
    /// Top-level `let` constants: the starting environment of every function, view and test.
    consts: HashMap<String, Binding>,
    /// Texts written in the program, to tell "2" from a text that comes from elsewhere.
    texts: HashMap<Span, String>,
    current_view_methods: HashMap<String, FnSig>,
    current_fn_ret: Option<Ty>,
    type_params: Vec<TypeParam>,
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
    "replace_all",
    "replaceAll",
    "pad_start",
    "pad_end",
    "padStart",
    "padEnd",
    "index_of",
    "indexOf",
    "char_at",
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
    "appended",
    "filter",
    "map",
    "find",
    "find_index",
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
    "index_of",
    "indexOf",
    "for_each",
    "forEach",
    "reduce",
    "flat",
    "flatMap",
    "flat_map",
    "sum",
    "unique",
];

const MAP_METHODS: &[&str] = &[
    "len", "is_empty", "get", "has", "set", "remove", "keys", "values",
];
const NUM_METHODS: &[&str] = &["to_fixed", "toFixed", "toString", "to_string"];
const BOOL_METHODS: &[&str] = &["toString", "to_string"];
const RESULT_METHODS: &[&str] = &["is_ok", "is_err", "unwrap", "unwrap_or"];
const OPTION_METHODS: &[&str] = &["is_some", "is_none", "unwrap", "unwrap_or", "ok_or"];

/// Methods that a program can call with nothing between the parentheses.
const METHODS_WITHOUT_ARGS: &[&str] = &[
    "len",
    "is_empty",
    "trim",
    "to_lower",
    "to_upper",
    "toLowerCase",
    "toUpperCase",
    "to_string",
    "toString",
    "chars",
    "parse_int",
    "parse_float",
    "first",
    "last",
    "reverse",
    "sorted",
    "sum",
    "unique",
    "flat",
    "keys",
    "values",
    "is_some",
    "is_none",
    "is_ok",
    "is_err",
    "unwrap",
];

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
                Item::Trait(tr) => {
                    self.traits.insert(tr.name.clone(), tr.clone());
                }
                Item::View(v) => {
                    self.views.insert(v.name.clone(), v.as_ref().clone());
                }
                _ => {}
            }
        }

        // Pass 2: Collect top-level function and service method signatures
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    for tp in &f.type_params {
                        for (bname, bspan) in &tp.bounds {
                            if !self.traits.contains_key(bname) {
                                let mut cands: Vec<String> = self.traits.keys().cloned().collect();
                                cands.push("Number".to_string());
                                cands.sort();
                                let mut diag = Diagnostic::error(
                                    "E0101",
                                    "type",
                                    format!(
                                        "Unknown constraint '{bname}'. Use Number or a declared trait."
                                    ),
                                    *bspan,
                                );
                                if let Some(best) = closest_match(bname, &cands) {
                                    diag = diag
                                        .with_hint(format!("Did you mean '{best}'?"))
                                        .with_fix(format!("Replace with '{best}'"), *bspan, best);
                                }
                                self.diagnostics.push(diag);
                            }
                        }
                    }
                    let sig = self.fn_sig(f);
                    if let (Some((target, target_span)), Some(method)) =
                        (&f.impl_target, &f.impl_method)
                    {
                        let is_model = self.models.contains_key(target);
                        let is_enum = self.enums.contains_key(target);
                        if !is_model && !is_enum {
                            let mut cands: Vec<String> = self
                                .models
                                .keys()
                                .chain(self.enums.keys())
                                .cloned()
                                .collect();
                            cands.sort();
                            let mut diag = Diagnostic::error(
                                "E0150",
                                "type",
                                format!("Unknown type '{}' in 'impl {}'", target, target),
                                *target_span,
                            );
                            if let Some(best) = closest_match(target, &cands) {
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", best))
                                    .with_fix(
                                        format!("Replace with '{}'", best),
                                        *target_span,
                                        best,
                                    );
                            } else {
                                diag = diag.with_hint(
                                    "'impl' blocks attach methods to a declared 'model' or 'enum'.",
                                );
                            }
                            self.diagnostics.push(diag);
                        } else if is_model && method == "with" {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0151",
                                    "semantic",
                                    format!(
                                        "Cannot override built-in method '.with()' on model '{}'",
                                        target
                                    ),
                                    f.name_span,
                                )
                                .with_hint(
                                    "Choose another method name; '.with(...)' is reserved for immutable model updates.",
                                ),
                            );
                        } else if is_enum
                            && (method == "values"
                                || method == "parse"
                                || self
                                    .enums
                                    .get(target)
                                    .is_some_and(|e| e.variants.iter().any(|v| v.name == *method)))
                        {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0151",
                                    "semantic",
                                    format!(
                                        "Method '{}.{}' collides with an existing enum variant or built-in on '{}'",
                                        target, method, target
                                    ),
                                    f.name_span,
                                )
                                .with_hint("Pick a method name that does not match any variant or built-in ('values', 'parse')."),
                            );
                        } else {
                            let mut call_sig = sig.clone();
                            if f.has_self && !call_sig.params.is_empty() {
                                call_sig.params.remove(0);
                            }
                            if self
                                .impl_methods
                                .insert(
                                    (target.clone(), method.clone()),
                                    (f.name.clone(), f.has_self, call_sig),
                                )
                                .is_some()
                            {
                                self.diagnostics.push(Diagnostic::error(
                                    "E0151",
                                    "semantic",
                                    format!("Duplicate method '{}' in 'impl {}'", method, target),
                                    f.name_span,
                                ));
                            }
                        }
                    }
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

        // Pass 2b: Validate `impl Trait for Type` blocks and register default trait methods
        for item in &program.items {
            let Item::TraitImpl(ti) = item else { continue };
            let is_model = self.models.contains_key(&ti.target_name);
            let is_enum = self.enums.contains_key(&ti.target_name);
            if !is_model && !is_enum {
                if ti.provided_methods.is_empty() {
                    let mut cands: Vec<String> = self
                        .models
                        .keys()
                        .chain(self.enums.keys())
                        .cloned()
                        .collect();
                    cands.sort();
                    let mut diag = Diagnostic::error(
                        "E0150",
                        "type",
                        format!(
                            "Unknown type '{}' in 'impl {} for {}'",
                            ti.target_name, ti.trait_name, ti.target_name
                        ),
                        ti.target_span,
                    );
                    if let Some(best) = closest_match(&ti.target_name, &cands) {
                        diag = diag
                            .with_hint(format!("Did you mean '{}'?", best))
                            .with_fix(format!("Replace with '{}'", best), ti.target_span, best);
                    }
                    self.diagnostics.push(diag);
                }
                continue;
            }
            let Some(tr) = self.traits.get(&ti.trait_name).cloned() else {
                let mut cands: Vec<String> = self.traits.keys().cloned().collect();
                cands.sort();
                let mut diag = Diagnostic::error(
                    "E0152",
                    "type",
                    format!(
                        "Unknown trait '{}' in 'impl {} for {}'",
                        ti.trait_name, ti.trait_name, ti.target_name
                    ),
                    ti.trait_span,
                );
                if let Some(best) = closest_match(&ti.trait_name, &cands) {
                    diag = diag
                        .with_hint(format!("Did you mean '{}'?", best))
                        .with_fix(format!("Replace with '{}'", best), ti.trait_span, best);
                } else {
                    diag = diag.with_hint(format!(
                        "Declare the trait first with 'trait {} {{ ... }}'.",
                        ti.trait_name
                    ));
                }
                self.diagnostics.push(diag);
                continue;
            };
            if self
                .trait_impls
                .insert((ti.target_name.clone(), ti.trait_name.clone()), ti.span)
                .is_some()
            {
                self.diagnostics.push(Diagnostic::error(
                    "E0155",
                    "semantic",
                    format!(
                        "Duplicate implementation of trait '{}' for '{}'",
                        ti.trait_name, ti.target_name
                    ),
                    ti.span,
                ));
                continue;
            }
            let target_ty = if is_model {
                Ty::Model(ti.target_name.clone(), vec![])
            } else {
                Ty::Enum(ti.target_name.clone(), vec![])
            };
            let mut self_map = HashMap::new();
            self_map.insert("Self".to_string(), target_ty);
            for tm in &tr.methods {
                let expected_sig = self.trait_method_sig(tm, &self_map);
                if let Some((_, actual_has_self, actual_sig)) = self
                    .impl_methods
                    .get(&(ti.target_name.clone(), tm.name.clone()))
                    .cloned()
                {
                    if actual_has_self != tm.has_self {
                        self.diagnostics.push(Diagnostic::error(
                            "E0154",
                            "type",
                            format!(
                                "Method '{}' in 'impl {} for {}' does not match trait '{}' ('self' mismatch)",
                                tm.name, ti.trait_name, ti.target_name, ti.trait_name
                            ),
                            ti.span,
                        ));
                        continue;
                    }
                    if actual_sig.params.len() != expected_sig.params.len() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0154",
                            "type",
                            format!(
                                "Method '{}' in 'impl {} for {}' expects {} argument(s), trait '{}' defines {}",
                                tm.name,
                                ti.trait_name,
                                ti.target_name,
                                actual_sig.params.len(),
                                ti.trait_name,
                                expected_sig.params.len()
                            ),
                            ti.span,
                        ));
                        continue;
                    }
                    for ((_, exp_ty), (_, act_ty)) in
                        expected_sig.params.iter().zip(actual_sig.params.iter())
                    {
                        if *exp_ty != Ty::Unknown
                            && *act_ty != Ty::Unknown
                            && !is_compatible(exp_ty, act_ty, true)
                        {
                            self.diagnostics.push(Diagnostic::error(
                                "E0154",
                                "type",
                                format!(
                                    "Method '{}' in 'impl {} for {}' has parameter type '{}', expected '{}'",
                                    tm.name, ti.trait_name, ti.target_name, act_ty.display(), exp_ty.display()
                                ),
                                ti.span,
                            ));
                        }
                    }
                    if expected_sig.ret != Ty::Unknown
                        && actual_sig.ret != Ty::Unknown
                        && !is_compatible(&expected_sig.ret, &actual_sig.ret, true)
                    {
                        self.diagnostics.push(Diagnostic::error(
                            "E0154",
                            "type",
                            format!(
                                "Method '{}' in 'impl {} for {}' returns '{}', trait '{}' requires '{}'",
                                tm.name,
                                ti.trait_name,
                                ti.target_name,
                                actual_sig.ret.display(),
                                ti.trait_name,
                                expected_sig.ret.display()
                            ),
                            ti.span,
                        ));
                    }
                } else if tm.default_body.is_some() {
                    let mangled = format!("__impl_{}__{}", ti.target_name, tm.name);
                    let mut full_sig = expected_sig.clone();
                    if tm.has_self {
                        full_sig
                            .params
                            .insert(0, ("self".to_string(), self_map["Self"].clone()));
                    }
                    self.impl_methods.insert(
                        (ti.target_name.clone(), tm.name.clone()),
                        (mangled.clone(), tm.has_self, expected_sig),
                    );
                    self.functions.insert(mangled, full_sig);
                } else {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0153",
                            "semantic",
                            format!(
                                "Missing required method '{}' in 'impl {} for {}'",
                                tm.name, ti.trait_name, ti.target_name
                            ),
                            ti.span,
                        )
                        .with_hint(format!(
                            "Implement 'fn {}(...)' inside 'impl {} for {}'.",
                            tm.name, ti.trait_name, ti.target_name
                        )),
                    );
                }
            }
        }

        // Constants are typed in order: each one sees the ones declared before it.
        for item in &program.items {
            let Item::Const(c) = item else { continue };
            let env = self.consts.clone();
            let annotation = c.ty.as_ref().map(|t| self.resolve_type(t));
            let value_ty = self.infer_expected(&c.value, annotation.as_ref(), &env);
            let ty = match annotation {
                Some(expected) => {
                    self.expect_type(
                        &expected,
                        &value_ty,
                        c.value.span,
                        &format!("variable '{}'", c.name),
                    );
                    expected
                }
                None => {
                    if !matches!(value_ty, Ty::Unknown | Ty::Void) {
                        self.inferred_lets.insert(c.name_span, value_ty.display());
                    }
                    value_ty
                }
            };
            let mut binding = Binding::immutable(ty);
            // Keeps the 'let mut' repair for a counter written as a plain 'let'.
            binding.let_insert_span = Some(Span::new(c.name_span.start, c.name_span.start));
            self.consts.insert(c.name.clone(), binding);
        }

        // Pass 3: Type-check all items
        let consts = self.consts.clone();
        for item in &program.items {
            match item {
                Item::Model(m) => self.check_model(m),
                Item::Service(s) => {
                    for m in &s.methods {
                        self.check_fn(m, &consts);
                    }
                }
                Item::View(v) => self.check_view(v),
                Item::Fn(f) => self.check_fn(f, &consts),
                Item::Trait(tr) => self.check_trait_defaults(tr, &consts),
                Item::Test(t) => {
                    let mut env = consts.clone();
                    self.current_fn_ret = None;
                    self.check_block(&t.body, &mut env);
                }
                Item::Import(_)
                | Item::Enum(_)
                | Item::TypeAlias(_)
                | Item::TraitImpl(_)
                | Item::Route(_)
                | Item::Const(_) => {}
            }
        }

        let ignored = unused::report(program, &self.results);
        self.diagnostics.extend(ignored);

        // 'let mut' keeps a value to the top-level statements, so it only repairs a change
        // made there. Inside a function it would hide the value from that function.
        let shared: HashMap<usize, &str> = program
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Const(c) => Some((c.name_span.start, c.name.as_str())),
                _ => None,
            })
            .collect();
        let script = program.items.iter().find_map(|item| match item {
            Item::Fn(f) if f.is_script() => Some(f.span),
            _ => None,
        });
        for d in &mut self.diagnostics {
            if d.code != "E0112"
                || script.is_some_and(|s| s.start <= d.span.start && d.span.start < s.end)
            {
                continue;
            }
            let Some(name) = d.suggested_fixes.iter().find_map(|fix| {
                (fix.span.start == fix.span.end)
                    .then(|| shared.get(&fix.span.start))
                    .flatten()
            }) else {
                continue;
            };
            d.hint = Some(format!(
                "'{name}' is a top-level value that every function shares, so a function cannot change it. Return the new value, or keep the changing value in a 'let mut' inside the function."
            ));
            d.suggested_fixes.clear();
        }
    }

    fn resolve_type(&self, te: &TypeExpr) -> Ty {
        self.resolve_scoped(te, &self.type_params)
    }

    fn model_field(&self, model: &ModelDecl, params: &[Ty], field: &TypeExpr) -> Ty {
        let ty = self.resolve_scoped(field, &model.type_params);
        if model.type_params.is_empty() {
            return ty;
        }
        let bindings = model
            .type_params
            .iter()
            .map(|p| p.name.clone())
            .zip(params.iter().cloned())
            .collect();
        ty.substitute(&bindings)
    }

    fn resolve_scoped(&self, te: &TypeExpr, params: &[TypeParam]) -> Ty {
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
                    .map(|a| self.resolve_scoped(a, params))
                    .unwrap_or(Ty::Unknown);
                Ty::List(Box::new(elem))
            }
            "Map" => {
                let val = te
                    .args
                    .last()
                    .map(|a| self.resolve_scoped(a, params))
                    .unwrap_or(Ty::Unknown);
                Ty::Map(Box::new(val))
            }
            "$Channel" => Ty::Channel(Box::new(
                te.args
                    .first()
                    .map(|a| self.resolve_scoped(a, params))
                    .unwrap_or(Ty::Unknown),
            )),
            "Option" => {
                let inner = te
                    .args
                    .first()
                    .map(|a| self.resolve_scoped(a, params))
                    .unwrap_or(Ty::Unknown);
                Ty::Option(Box::new(inner))
            }
            "Result" => {
                let ok = te
                    .args
                    .first()
                    .map(|a| self.resolve_scoped(a, params))
                    .unwrap_or(Ty::Unknown);
                let err = te
                    .args
                    .get(1)
                    .map(|a| self.resolve_scoped(a, params))
                    .unwrap_or(Ty::Unknown);
                Ty::Result(Box::new(ok), Box::new(err))
            }
            "Action" => Ty::Action(
                te.args
                    .iter()
                    .map(|a| self.resolve_scoped(a, params))
                    .collect(),
            ),
            name if params.iter().any(|p| p.name == name) => Ty::Param(
                name.to_owned(),
                params.iter().any(|p| p.name == name && p.numeric),
            ),
            name => {
                if self.models.contains_key(name) {
                    Ty::Model(
                        name.to_string(),
                        te.args
                            .iter()
                            .map(|a| self.resolve_scoped(a, params))
                            .collect(),
                    )
                } else if self.enums.contains_key(name) {
                    Ty::Enum(
                        name.to_string(),
                        te.args
                            .iter()
                            .map(|a| self.resolve_scoped(a, params))
                            .collect(),
                    )
                } else {
                    Ty::Unknown
                }
            }
        }
    }

    fn enter_type_params(&mut self, f: &FnDecl) -> Vec<TypeParam> {
        std::mem::replace(&mut self.type_params, f.type_params.clone())
    }

    fn fn_sig(&mut self, f: &FnDecl) -> FnSig {
        let outer = self.enter_type_params(f);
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
        self.type_params = outer;
        FnSig {
            params,
            ret,
            generic: !f.type_params.is_empty(),
            numeric: f
                .type_params
                .iter()
                .filter(|p| p.numeric)
                .map(|p| p.name.clone())
                .collect(),
            trait_bounds: f
                .type_params
                .iter()
                .filter(|p| !p.bounds.is_empty())
                .map(|p| {
                    (
                        p.name.clone(),
                        p.bounds.iter().map(|(b, _)| b.clone()).collect(),
                    )
                })
                .collect(),
        }
    }

    fn trait_method_sig(&self, tm: &TraitMethod, subst: &HashMap<String, Ty>) -> FnSig {
        let self_param = vec![TypeParam {
            name: "Self".to_string(),
            span: tm.span,
            numeric: false,
            bounds: vec![],
        }];
        let mut params = Vec::new();
        for (idx, p) in tm.params.iter().enumerate() {
            if idx == 0 && tm.has_self {
                continue;
            }
            let ty = self.resolve_scoped(&p.ty, &self_param).substitute(subst);
            params.push((p.name.clone(), ty));
        }
        let ret = tm
            .return_type
            .as_ref()
            .map(|r| self.resolve_scoped(r, &self_param).substitute(subst))
            .unwrap_or(Ty::Void);
        FnSig {
            generic: false,
            numeric: vec![],
            trait_bounds: vec![],
            params,
            ret,
        }
    }

    fn check_trait_defaults(&mut self, tr: &TraitDecl, consts: &HashMap<String, Binding>) {
        let self_tp = TypeParam {
            name: "Self".to_string(),
            span: tr.name_span,
            numeric: false,
            bounds: vec![(tr.name.clone(), tr.name_span)],
        };
        let outer_tp = std::mem::replace(&mut self.type_params, vec![self_tp]);
        for tm in &tr.methods {
            let Some(body) = &tm.default_body else {
                continue;
            };
            let mut env = consts.clone();
            for p in &tm.params {
                let pty = self.resolve_type(&p.ty);
                env.insert(p.name.clone(), Binding::immutable(pty));
            }
            let ret_ty = tm
                .return_type
                .as_ref()
                .map(|t| self.resolve_type(t))
                .unwrap_or(Ty::Void);
            self.current_fn_ret = Some(ret_ty.clone());
            let body_ty = self.check_block(body, &mut env);
            if ret_ty != Ty::Void && body_ty != Ty::Void && !matches!(body_ty, Ty::Unknown) {
                self.expect_type(
                    &ret_ty,
                    &body_ty,
                    body.span,
                    &format!("default body of '{}.{}'", tr.name, tm.name),
                );
            }
            self.current_fn_ret = None;
        }
        self.type_params = outer_tp;
    }

    fn check_model(&mut self, model: &ModelDecl) {
        let outer = std::mem::replace(&mut self.type_params, model.type_params.clone());
        for field in &model.fields {
            let expected = self.resolve_type(&field.ty);
            if let Some(c) = &field.constraint {
                let mut env = self.consts.clone();
                env.insert(field.name.clone(), Binding::immutable(expected.clone()));
                let cty = self.infer_expr(c, &env);
                self.check_bool_cond(&cty, c.span);
            }
            if let Some(d) = &field.default {
                let env = self.consts.clone();
                let dty = self.infer_expr(d, &env);
                self.expect_type(
                    &expected,
                    &dty,
                    d.span,
                    &format!("default value for field '{}.{}'", model.name, field.name),
                );
            }
        }
        self.type_params = outer;
    }

    fn check_view(&mut self, view: &ViewDecl) {
        let mut env: HashMap<String, Binding> = self.consts.clone();
        let mut methods_map = HashMap::new();
        for m in &view.methods {
            methods_map.insert(m.name.clone(), self.fn_sig(m));
        }
        let prev_methods = std::mem::replace(&mut self.current_view_methods, methods_map);

        for p in &view.params {
            let pty = self.resolve_type(&p.ty);
            if let Some(def) = &p.default {
                let dty = self.infer_expr(def, &self.consts.clone());
                self.expect_type(
                    &pty,
                    &dty,
                    def.span,
                    &format!("default value of view parameter '{}'", p.name),
                );
            }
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
            self.inferred_lets.insert(s.name_span, final_ty.display());
            env.insert(s.name.clone(), Binding::view_state(final_ty));
        }
        for d in &view.deriveds {
            let dty = self.infer_expr(&d.expr, &env);
            self.inferred_lets.insert(d.name_span, dty.display());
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
                        let param_ty = prop
                            .name
                            .as_ref()
                            .and_then(|name| comp.params.iter().find(|p| p.name == *name))
                            .map(|p| self.resolve_type(&p.ty));
                        let actual = self.infer_expected(&prop.value, param_ty.as_ref(), env);
                        // Direct UI handlers have a separate async invocation contract.
                        self.indirect_callbacks.remove(&prop.value.span);
                        if let Some(pname) = &prop.name {
                            if pname == "key" {
                                continue;
                            }
                            if let Some(expected) = param_ty {
                                self.expect_handler(
                                    &expected,
                                    &actual,
                                    &prop.value,
                                    &format!("prop '{}' of component '{}'", pname, tag),
                                );
                            }
                        }
                    }
                } else {
                    for prop in props {
                        if tag == "Shader" && prop.name.as_deref() == Some("field") {
                            let mut pixel = env.clone();
                            for name in ["u", "v"] {
                                pixel.insert(name.into(), Binding::immutable(Ty::Float));
                            }
                            let actual = self.infer_expr(&prop.value, &pixel);
                            if !actual.is_numeric() {
                                self.expect_type(
                                    &Ty::Float,
                                    &actual,
                                    prop.value.span,
                                    "Shader.field",
                                );
                            }
                            continue;
                        }
                        let action = match (tag.as_str(), prop.name.as_deref()) {
                            ("Checkbox", Some("on_change")) => Some(Ty::Action(vec![Ty::Bool])),
                            ("Tabs" | "Select" | "Input", Some("on_change"))
                            | ("FileUpload", Some("on_upload" | "on_error")) => {
                                Some(Ty::Action(vec![Ty::Str]))
                            }
                            _ => None,
                        };
                        let actual = self.infer_expected(&prop.value, action.as_ref(), env);
                        // Direct UI handlers have a separate async invocation contract.
                        self.indirect_callbacks.remove(&prop.value.span);
                        if let Some(expected) = action {
                            self.expect_handler(
                                &expected,
                                &actual,
                                &prop.value,
                                &format!(
                                    "prop '{}' of '{}'",
                                    prop.name.as_deref().unwrap_or_default(),
                                    tag
                                ),
                            );
                        } else {
                            self.check_builtin_ui_prop(tag, prop, &actual);
                        }
                    }
                }
                if tag == "Canvas" {
                    let mut frame = env.clone();
                    for (name, ty) in [
                        ("frame_ms", Ty::Int),
                        ("seconds", Ty::Float),
                        ("progress", Ty::Float),
                    ] {
                        frame.insert(name.into(), Binding::immutable(ty));
                    }
                    for child in children {
                        self.check_ui_node(child, &frame);
                    }
                } else {
                    for child in children {
                        self.check_ui_node(child, env);
                    }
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
        let outer = self.enter_type_params(f);
        let mut env = outer_env.clone();
        for p in &f.params {
            let pty = self.resolve_type(&p.ty);
            if let Some(def) = &p.default {
                let dty = self.infer_expr(def, outer_env);
                self.expect_type(
                    &pty,
                    &dty,
                    def.span,
                    &format!("default value of parameter '{}'", p.name),
                );
            }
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
                        .with_hint(missing_value_hint(&f.body, expected, &f.name)),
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
        self.type_params = outer;
    }

    /// Checks each string literal that can become `Shape.path`. Interpolated
    /// strings, variables and calls are left alone: their text exists only at
    /// run time. An empty literal inside a branch draws nothing on purpose.
    fn check_shape_path(&mut self, value: &Expr, in_branch: bool) {
        match &value.kind {
            ExprKind::Str(text) => {
                let blank = crate::svg_path::is_blank(text);
                if in_branch && blank {
                    return;
                }
                let Err(problem) = crate::svg_path::validate(text) else {
                    return;
                };
                // A plain "..." literal maps byte for byte onto its source. Escapes
                // and raw strings do not, so those report the whole literal.
                let plain = value.span.end.saturating_sub(value.span.start) == text.len() + 2;
                let span = if plain && problem.end > problem.start {
                    let base = value.span.start + 1;
                    Span::new(base + problem.start, base + problem.end)
                } else {
                    value.span
                };
                let message = if blank {
                    format!("Invalid Shape.path: {}", problem.message)
                } else {
                    format!(
                        "Invalid Shape.path: {} (character {})",
                        problem.message,
                        text[..problem.start].chars().count() + 1
                    )
                };
                self.diagnostics
                    .push(Diagnostic::error("E0137", "ui", message, span).with_hint(problem.hint));
            }
            ExprKind::If {
                then_block,
                else_block,
                ..
            } => {
                for block in std::iter::once(then_block).chain(else_block) {
                    if let Some(Stmt::Expr(tail)) = block.stmts.last() {
                        self.check_shape_path(tail, true);
                    }
                }
            }
            ExprKind::Match { arms, .. } => {
                for arm in arms {
                    self.check_shape_path(&arm.body, true);
                }
            }
            ExprKind::Block(block) => {
                if let Some(Stmt::Expr(tail)) = block.stmts.last() {
                    self.check_shape_path(tail, in_branch);
                }
            }
            _ => {}
        }
    }

    fn check_builtin_ui_prop(&mut self, tag: &str, prop: &UiProp, actual: &Ty) {
        if tag == "Shape" && prop.name.as_deref() == Some("path") {
            self.check_shape_path(&prop.value, false);
        }
        if *actual == Ty::Unknown {
            return;
        }
        let Some(pname) = prop.name.as_deref() else {
            // Positional arg on Heading/Subheading/Text/Badge/Banner/EmptyState/Button is always String
            if matches!(
                tag,
                "Heading"
                    | "Subheading"
                    | "Text"
                    | "Badge"
                    | "Banner"
                    | "EmptyState"
                    | "Button"
                    | "Link"
                    | "Spinner"
                    | "CodeBlock"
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
        let bounds = match (tag, pname) {
            ("Canvas", "width" | "height") => Some((1, 4096)),
            ("Canvas", "duration") => Some((16, 120_000)),
            ("Canvas", "fps") => Some((1, 60)),
            ("Canvas", "time") => Some((0, 120_000)),
            ("Shader", "intensity") => Some((0, 100)),
            ("Shader" | "Particles", "speed") => Some((0, 300)),
            ("Particles", "count") => Some((0, 2000)),
            ("Particles", "seed") => Some((0, 65535)),
            ("Particles", "wind" | "gravity") => Some((-1000, 1000)),
            ("Particles", "size") => Some((1, 100)),
            ("Circle" | "Line" | "Rect" | "Particles", "opacity") => Some((0, 100)),
            ("Circle" | "Line" | "Rect", "weight") => Some((0, 1000)),
            ("Landscape", "intensity" | "wind") => Some((0, 100)),
            ("Landscape", "speed") => Some((0, 300)),
            ("Landscape", "time") => Some((0, 20_000)),
            ("Landscape", "seed") => Some((0, 65_535)),
            ("Solid", "particles") => Some((0, 160)),
            ("Solid", "speed") => Some((-180, 180)),
            ("Motion", "duration") => Some((16, 120_000)),
            ("Motion", "delay") => Some((0, 120_000)),
            ("Motion", "amount") => Some((-360, 360)),
            ("Scene", "width" | "height") => Some((1, 10_000)),
            ("Shape", "opacity") => Some((0, 100)),
            ("Shape", "weight") => Some((0, 1000)),
            _ => None,
        };
        if let Some((min, max)) = bounds {
            self.expect_type(&Ty::Int, actual, prop.value.span, &ctx_label);
            let literal = match &prop.value.kind {
                ExprKind::Int(n) => Some(*n),
                ExprKind::Unary {
                    op: UnaryOp::Neg,
                    expr,
                } => match expr.kind {
                    ExprKind::Int(n) => n.checked_neg(),
                    _ => None,
                },
                _ => None,
            };
            if literal.is_some_and(|n| !(min..=max).contains(&n)) {
                self.diagnostics.push(Diagnostic::error(
                    "E0137",
                    "ui",
                    format!("{tag}.{pname} must be between {min} and {max}"),
                    prop.value.span,
                ));
            }
            return;
        }
        match (tag, pname) {
            (
                "Circle" | "Rect" | "Line",
                "x" | "y" | "x1" | "y1" | "x2" | "y2" | "radius" | "width" | "height",
            ) => {
                if !actual.is_numeric() {
                    self.expect_type(&Ty::Float, actual, prop.value.span, &ctx_label);
                }
                if matches!(pname, "radius" | "width" | "height")
                    && matches!(&prop.value.kind, ExprKind::Unary { op: UnaryOp::Neg,expr } if matches!(expr.kind, ExprKind::Int(_) | ExprKind::Float(_)))
                {
                    self.diagnostics.push(Diagnostic::error(
                        "E0137",
                        "ui",
                        format!("{tag}.{pname} cannot be negative"),
                        prop.value.span,
                    ));
                }
            }
            ("Motion" | "Solid" | "Landscape" | "Canvas", "paused") | ("Landscape", "village") => {
                self.expect_type(&Ty::Bool, actual, prop.value.span, &ctx_label)
            }
            ("Shape", "path") => self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label),
            ("Shape" | "Rect" | "Line" | "Circle", "fill" | "end" | "stroke")
            | ("Canvas", "background")
            | ("Shader" | "Particles", "color" | "accent") => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
                if let ExprKind::Str(s) = &prop.value.kind {
                    if (s != "none" || matches!(pname, "background" | "color" | "accent"))
                        && !(s.len() == 7
                            && s.starts_with('#')
                            && s[1..].bytes().all(|b| b.is_ascii_hexdigit()))
                    {
                        self.diagnostics.push(Diagnostic::error(
                            "E0137",
                            "ui",
                            format!("Use #RRGGBB for {tag}.{pname}"),
                            prop.value.span,
                        ));
                    }
                }
            }
            ("FileUpload", "accept") => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
            }
            ("Input" | "Textarea", "value") => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
            }
            ("Select", "value") => {
                if !matches!(actual, Ty::Str | Ty::Enum(_, _)) {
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
            ("Button", "on_click" | "on_long_press")
            | ("Image", "on_click")
            | ("Modal", "on_close")
            | ("Input" | "Textarea", "on_submit" | "on_cancel")
            | ("Select", "on_cancel")
            | ("Button", "on_cancel") => {
                self.expect_handler(&Ty::Action(vec![]), actual, &prop.value, &ctx_label);
            }
            ("Tabs", "items") | ("Table", "columns") | ("Chart" | "Select", "labels") => {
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
            (
                _,
                "disabled" | "active" | "current" | "strike" | "muted" | "checked" | "grow"
                | "visible" | "open" | "copyable",
            ) => {
                self.expect_type(&Ty::Bool, actual, prop.value.span, &ctx_label);
            }
            (
                _,
                "title"
                | "theme"
                | "text"
                | "subtitle"
                | "placeholder"
                | "label"
                | "variant"
                | "size"
                | "tone"
                | "align"
                | "justify"
                | "compact"
                | "src"
                | "alt"
                | "class"
                | "control_id"
                | "badge"
                | "to"
                | "width"
                | "radius"
                | "hide_on"
                | "sky"
                | "terrain"
                | "kind"
                | "autocomplete"
                | "name"
                | "empty_text"
                | "code"
                | "lang"
                | "effect"
                | "accessibility_label",
            ) => {
                self.expect_type(&Ty::Str, actual, prop.value.span, &ctx_label);
                if let ExprKind::Str(lit) = &prop.value.kind {
                    if let Some(opts) = crate::checker::ui_prop_allowed_values(tag, pname) {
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
            ("Heading", "level") => {
                self.expect_type(&Ty::Int, actual, prop.value.span, &ctx_label);
                if matches!(prop.value.kind, ExprKind::Int(n) if !(1..=6).contains(&n)) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0137",
                            "ui",
                            "'Heading.level' goes from 1 to 6",
                            prop.value.span,
                        )
                        .with_hint("Use 1 for the title of the page, 2 for its sections and 3 for their parts."),
                    );
                }
            }
            _ => {}
        }
    }

    // Track direct aliases through 'let' chains, fields and indexing. Rebinding a
    // primitive copies it, but rebinding a collection does not make a private copy.
    fn check_binding_source(
        &mut self,
        value: &Expr,
        ty: &Ty,
        writable: bool,
        env: &HashMap<String, Binding>,
    ) -> bool {
        if !matches!(ty, Ty::List(_) | Ty::Map(_) | Ty::Model(_, _)) {
            return false;
        }
        let Some(source) = root_ident_of_target(value).and_then(|(name, _)| env.get(name)) else {
            return false;
        };
        if writable && (source.shared || !source.mutable) {
            self.diagnostics.push(Diagnostic::error(
                "E0112", "mutability",
                "A mutable alias cannot take ownership of a read-only collection or record", value.span,
            ).with_hint("Keep the alias immutable or construct a new local value. For a list of scalars, use items.map((x) => x)."));
        }
        source.shared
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
                    let annotation = ty.as_ref().map(|ann| self.resolve_type(ann));
                    // A second immutable name keeps the original lexical closure.
                    let alias = match &value.kind {
                        ExprKind::Ident(name) if !mutable && annotation.is_none() => {
                            local.get(name).filter(|b| b.closure.is_some())
                        }
                        _ => None,
                    };
                    let val_ty = match alias {
                        Some(b) => b.ty.clone(),
                        None => self.infer_expected(value, annotation.as_ref(), &local),
                    };
                    let shared = self.check_binding_source(value, &val_ty, *mutable, &local);
                    let bound_ty = if let Some(expected) = annotation {
                        self.expect_type(
                            &expected,
                            &val_ty,
                            value.span,
                            &format!("variable '{}'", name),
                        );
                        expected
                    } else {
                        if !matches!(val_ty, Ty::Unknown | Ty::Void) && name != "_" {
                            self.inferred_lets.insert(*name_span, val_ty.display());
                        }
                        val_ty
                    };
                    let function = if !mutable && matches!(bound_ty, Ty::Action(_)) {
                        self.indirect_callbacks.remove(&value.span);
                        self.function_name(value, &local).map(str::to_owned)
                    } else {
                        None
                    };
                    let closure = if !*mutable && ty.is_none() {
                        match &value.kind {
                            ExprKind::Lambda { params, body } => Some(Rc::new(Closure {
                                params: params.clone(),
                                body: Arc::new((**body).clone()),
                                env: local.clone(),
                                results: RefCell::default(),
                            })),
                            ExprKind::Ident(alias) => {
                                local.get(alias).and_then(|b| b.closure.clone())
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(c) = &closure {
                        self.local_calls.insert(value.span, c.body.clone());
                    }
                    let insert_span = if !*mutable {
                        Some(Span::new(name_span.start, name_span.start))
                    } else {
                        None
                    };
                    local.insert(
                        name.clone(),
                        Binding {
                            ty: bound_ty,
                            shared,
                            view_state: false,
                            mutable: *mutable,
                            let_insert_span: insert_span,
                            function,
                            closure,
                        },
                    );
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::Assign { target, value, .. } => {
                    let target_ty = self.infer_expr(target, &local);
                    let val_ty = self.infer_expr(value, &local);
                    // Replacing a view's state with a service response is a state
                    // update. It does not introduce a new writable local binding.
                    let replaces_state = matches!(&target.kind, ExprKind::Ident(name) if local.get(name).is_some_and(|b| b.view_state));
                    if !replaces_state {
                        self.check_binding_source(value, &val_ty, true, &local);
                    }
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
                                let mut diag =
                                    Diagnostic::error("E0112", "mutability", msg, target.span);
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
                                            "'{}' is immutable. Construct a new local value before modifying it.",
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
                    let object_ty = match &target.kind {
                        ExprKind::Index { object, .. } => self.infer_expr(object, &local),
                        _ => Ty::Unknown,
                    };
                    if object_ty == Ty::Str {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0112",
                                "mutability",
                                "The characters of a text cannot change",
                                target.span,
                            )
                            .with_hint(
                                "Build a new text, for example with .replace(\"a\", \"b\").",
                            ),
                        );
                    }
                    self.expect_type(&target_ty, &val_ty, value.span, "assignment");
                    if is_last {
                        last_ty = Ty::Void;
                    }
                }
                Stmt::Return { value, span } => {
                    if let Some(v) = value {
                        let vty = self.infer_expr(v, &local);
                        if let Some(values) = &mut self.lambda_returns {
                            values.push((vty.clone(), v.span));
                        }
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
                    if value.is_none() {
                        if let Some(exits) = &mut self.lambda_returns {
                            exits.push((Ty::Void, *span));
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

    /// `total(5)` where `total` is a variable that holds a number.
    fn call_of_a_value(
        &self,
        name: &str,
        args: &[CallArg],
        span: Span,
        env: &HashMap<String, Binding>,
    ) -> Option<Diagnostic> {
        let binding = env.get(name)?;
        if self.consts.contains_key(name) && self.functions.contains_key(name) {
            // Two declarations with one name are already an error.
            return None;
        }
        let is_function = binding.closure.is_some() || binding.function.is_some();
        if is_function
            || matches!(
                binding.ty,
                Ty::Unknown
                    | Ty::Void
                    | Ty::Param(..)
                    | Ty::Action(_)
                    | Ty::Channel(_)
                    | Ty::Routine(_)
            )
        {
            return None;
        }
        let hides = self.functions.contains_key(name)
            || self.models.contains_key(name)
            || self.current_view_methods.contains_key(name)
            || matches!(
                name,
                "print" | "min" | "max" | "abs" | "floor" | "ceil" | "round"
            );
        let hint = match &binding.ty {
            _ if hides => {
                format!("The variable '{name}' hides the function '{name}'. Give the variable another name.")
            }
            Ty::List(_) | Ty::Map(_) if args.len() == 1 => {
                format!("Write {name}[...] to read an item.")
            }
            _ => format!("Write '{name}' without the parentheses."),
        };
        let message = format!(
            "'{name}' is a value of type '{}' here, not a function",
            binding.ty.display()
        );
        Some(Diagnostic::error("E0111", "type", message, span).with_hint(hint))
    }

    /// A variable called `queue` is that variable, not the built-in module.
    fn module_before_dot<'e>(
        &mut self,
        object: &'e Expr,
        env: &HashMap<String, Binding>,
    ) -> Option<&'e String> {
        let ExprKind::Ident(name) = &object.kind else {
            return None;
        };
        if !env.contains_key(name) {
            return Some(name);
        }
        let hides = crate::checker::BUILTIN_MODULES.contains(&name.as_str())
            || self.services.contains_key(name)
            || self.enums.contains_key(name)
            || self.models.contains_key(name);
        if hides {
            self.local_receivers.insert((object.span, name.clone()));
        }
        None
    }

    fn infer_expr(&mut self, expr: &Expr, env: &HashMap<String, Binding>) -> Ty {
        let ty = self.infer_expr_kind(expr, env);
        if matches!(ty, Ty::Result(_, _)) {
            self.results.insert(expr.span);
        }
        ty
    }

    fn infer_expr_kind(&mut self, expr: &Expr, env: &HashMap<String, Binding>) -> Ty {
        match &expr.kind {
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Float(_) => Ty::Float,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Str(text) => {
                self.texts.insert(expr.span, text.clone());
                Ty::Str
            }
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        let diag_start = self.diagnostics.len();
                        let part = self.infer_expr(e, env);
                        if part.has_parts() {
                            self.shown_parts.insert(e.span);
                        }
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
                // Direct calls and typed callbacks are handled separately.
                // Keep track of references stored in data so the effect checker
                // can reject erased async contracts before JavaScript emission.
                if let Some(original) = self.function_name(expr, env) {
                    self.indirect_callbacks
                        .insert(expr.span, original.to_owned());
                }
                if let Some(b) = env.get(name) {
                    // Passed as data or through an untyped Action: do not infer
                    // asynchronous invocation outside a statically known use.
                    if let Some(c) = &b.closure {
                        self.escaping.insert(c.body.span);
                    }
                    return b.ty.clone();
                }
                if name == "none" {
                    return Ty::Option(Box::new(Ty::Unknown));
                }
                if let Some(sig) = self.current_view_methods.get(name) {
                    return Ty::Action(sig.params.iter().map(|(_, ty)| ty.clone()).collect());
                }
                if let Some(sig) = self.functions.get(name) {
                    return Ty::Action(sig.params.iter().map(|(_, ty)| ty.clone()).collect());
                }
                Ty::Unknown
            }
            ExprKind::Bind(name) => env.get(name).map(|b| b.ty.clone()).unwrap_or(Ty::Unknown),
            ExprKind::List(items) => {
                let mut elem = Ty::Unknown;
                for item in items {
                    let it = self.infer_expr(item, env);
                    elem = self.collection_element(elem, it, item.span, "list element");
                }
                Ty::List(Box::new(elem))
            }
            ExprKind::Map(entries) => {
                let mut val_ty = Ty::Unknown;
                for (k, v) in entries {
                    let kt = self.infer_expr(k, env);
                    self.expect_type(&Ty::Str, &kt, k.span, "map literal key");
                    let vt = self.infer_expr(v, env);
                    val_ty = self.collection_element(val_ty, vt, v.span, "map value");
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
                        if it.is_numeric() {
                            it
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
                    BinaryOp::Range | BinaryOp::RangeInclusive => {
                        self.expect_type(&Ty::Int, &lt, left.span, "start of range");
                        self.expect_type(&Ty::Int, &rt, right.span, "end of range");
                    }
                    BinaryOp::Add if lt == Ty::Str || rt == Ty::Str => {
                        for (side, ty) in [(left, &lt), (right, &rt)] {
                            if ty.has_parts() {
                                self.shown_parts.insert(side.span);
                            }
                        }
                    }
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod => {
                        self.expect_type(&Ty::Float, &lt, left.span, "left numeric operand");
                        self.expect_type(&Ty::Float, &rt, right.span, "right numeric operand");
                    }
                    _ => {}
                }
                match op {
                    BinaryOp::Eq | BinaryOp::Neq => {
                        if !is_compatible(&lt, &rt, false) {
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
                    BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => {
                        self.check_order(expr.span, (left, &lt), (right, &rt));
                        Ty::Bool
                    }
                    BinaryOp::And | BinaryOp::Or => {
                        self.check_bool_cond(&lt, left.span);
                        self.check_bool_cond(&rt, right.span);
                        Ty::Bool
                    }
                    BinaryOp::Range | BinaryOp::RangeInclusive => Ty::List(Box::new(Ty::Int)),
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Mod
                        if matches!(lt, Ty::Param(_, true)) && (lt == rt || rt == Ty::Int) =>
                    {
                        lt
                    }
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Mod
                        if lt == Ty::Int && matches!(rt, Ty::Param(_, true)) =>
                    {
                        rt
                    }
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
                        if lt == Ty::Float
                            || rt == Ty::Float
                            || (matches!(op, BinaryOp::Div) && lt.is_numeric() && rt.is_numeric())
                        {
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
                if let Some(root) = self.module_before_dot(object, env) {
                    if let Some(ed) = self.enums.get(root) {
                        if ed.variants.iter().any(|v| v.name == *field) {
                            return Ty::Enum(
                                ed.name.clone(),
                                vec![Ty::Unknown; ed.type_params.len()],
                            );
                        }
                        return Ty::Unknown;
                    }
                    if root == "auth" && field == "admin" {
                        return Ty::Bool;
                    }
                }
                let obj_ty = self.infer_expr(object, env);
                match obj_ty {
                    Ty::Model(mname, type_args) => {
                        if let Some(model) = self.models.get(&mname).cloned() {
                            if let Some(f) = model.fields.iter().find(|f| f.name == *field) {
                                return self.model_field(&model, &type_args, &f.ty);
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
                    Ty::Channel(_) | Ty::Routine(_) => {
                        self.diagnostics.push(Diagnostic::error(
                            "E0114",
                            "type",
                            format!("Call '{field}' as a method on '{}'", obj_ty.display()),
                            expr.span,
                        ));
                        Ty::Unknown
                    }
                    Ty::Str | Ty::List(_)
                        if matches!(field.as_str(), "length" | "size" | "count") =>
                    {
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
                            .with_fix(
                                "Replace with 'len()'",
                                fspan,
                                "len()",
                            ),
                        );
                        Ty::Int
                    }
                    _ => self.field_of_value(&obj_ty, object, field, expr.span),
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
                    Ty::Int
                    | Ty::Float
                    | Ty::Bool
                    | Ty::Model(..)
                    | Ty::Enum(..)
                    | Ty::Option(_)
                    | Ty::Result(..) => {
                        let hint = match (&obj_ty, self.texts.get(&index.span)) {
                            (Ty::Model(..), Some(name)) => format!("Write the field after a dot: .{name}."),
                            (Ty::Model(..), None) => "The fields of a model are read with a dot: value.name.".into(),
                            (Ty::Option(_), _) => "The value may be missing. Look inside with 'if let some(value) = ... { }'.".into(),
                            (Ty::Result(..), _) => "This can fail. Pass the error on with '?', or use 'match'.".into(),
                            _ => "Only a List, a Map and a String have items.".into(),
                        };
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0114",
                                "type",
                                format!(
                                    "Type '{}' has no items to read with [ ]",
                                    obj_ty.display()
                                ),
                                expr.span,
                            )
                            .with_hint(hint),
                        );
                        Ty::Unknown
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Try(inner) => {
                let inner_ty = self.infer_expr(inner, env);
                // A local lambda infers its return type. A propagated error (or None)
                // contributes only the failure side, never the inner success type.
                if self.current_fn_ret.is_none() {
                    if let Some(exits) = &mut self.lambda_returns {
                        match &inner_ty {
                            Ty::Result(_, error) => exits.push((
                                Ty::Result(Box::new(Ty::Unknown), error.clone()),
                                expr.span,
                            )),
                            Ty::Option(_) => {
                                exits.push((Ty::Option(Box::new(Ty::Unknown)), expr.span))
                            }
                            _ => {}
                        }
                    }
                }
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
                    Ty::Result(ok_ty, error_ty) => {
                        if let Some(Ty::Result(_, expected)) = self.current_fn_ret.clone() {
                            self.expect_type(
                                &expected,
                                &error_ty,
                                expr.span,
                                "error propagated by '?'",
                            );
                        }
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
                self.infer_lambda_body(params, body, &[], env);
                Ty::Action(vec![Ty::Unknown; params.len()])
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
                    self.join_branches(&t1, &t2, eb.span, "if branches")
                } else {
                    if !matches!(t1, Ty::Void | Ty::Unknown) {
                        self.valued_ifs.insert(expr.span);
                    }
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
                            Some(prev) => {
                                self.join_branches(&prev, &arm_ty, arm.body.span, "match arms")
                            }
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
                if let Some(diag) = self.call_of_a_value(name, args, callee.span, env) {
                    self.diagnostics.push(diag);
                    for a in args {
                        self.infer_expr(&a.value, env);
                    }
                    return Ty::Unknown;
                }
                match name.as_str() {
                    "$spawn" => {
                        self.task_ops.insert(callee.span, TaskOp::Spawn);
                        let value = self.task_callback(&args[0].value, &[], env);
                        return Ty::Routine(Box::new(value));
                    }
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
                                self.expect_type(
                                    &Ty::Float,
                                    &t,
                                    a.value.span,
                                    &format!("argument of '{}'", name),
                                );
                            }
                        }
                        return Ty::Int;
                    }
                    "abs" | "min" | "max" => {
                        let mut numeric = Ty::Int;
                        for a in args {
                            let t = self.infer_expr(&a.value, env);
                            if t.is_numeric() {
                                numeric = match (&numeric, &t) {
                                    (Ty::Int, _) => t,
                                    (_, Ty::Int) => numeric,
                                    _ => join_types(&numeric, &t),
                                };
                            } else if t != Ty::Unknown && !t.is_numeric() {
                                self.expect_type(
                                    &Ty::Int,
                                    &t,
                                    a.value.span,
                                    &format!("argument of '{}'", name),
                                );
                            }
                        }
                        return numeric;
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
                    let mut bindings = HashMap::new();
                    for (idx, arg) in args.iter().enumerate() {
                        let actual = self.infer_expr(&arg.value, env);
                        let field_opt = match &arg.name {
                            Some(fname) => model.fields.iter().find(|f| f.name == *fname),
                            None => model.fields.get(idx),
                        };
                        if let Some(field) = field_opt {
                            let declared = self.resolve_scoped(&field.ty, &model.type_params);
                            declared.bind(&actual, &mut bindings);
                            let expected = declared.substitute(&bindings);
                            self.expect_type(
                                &expected,
                                &actual,
                                arg.value.span,
                                &format!("field '{}.{}'", model.name, field.name),
                            );
                        }
                    }
                    return Ty::Model(
                        model.name,
                        model
                            .type_params
                            .iter()
                            .map(|p| bindings.remove(&p.name).unwrap_or(Ty::Unknown))
                            .collect(),
                    );
                }

                if let Some(binding) = env.get(name) {
                    if binding.function.is_none() {
                        self.binding_calls.insert(callee.span);
                    }
                    if let Some(closure) = &binding.closure {
                        self.local_calls.insert(callee.span, closure.body.clone());
                        let types = self.lambda_arguments(&closure.params, args, env, call_span);
                        return self.infer_stored(closure, &types, false);
                    }
                    if let Some(original) = &binding.function {
                        if let Some(sig) = self
                            .current_view_methods
                            .get(original)
                            .or_else(|| self.functions.get(original))
                            .cloned()
                        {
                            self.callback_aliases.insert(callee.span, original.clone());
                            return self.check_call_args(original, &sig, args, env);
                        }
                    }
                }
                if let Some(Binding {
                    ty: Ty::Action(params),
                    ..
                }) = env.get(name)
                {
                    if params.len() != args.len() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0111",
                            "type",
                            format!(
                                "Action '{}' expects {} argument(s), found {}",
                                name,
                                params.len(),
                                args.len()
                            ),
                            call_span,
                        ));
                    }
                    for (index, arg) in args.iter().enumerate() {
                        let expected = params.get(index);
                        let ty = self.infer_expected(&arg.value, expected, env);
                        if let Some(expected) = expected {
                            self.expect_type(
                                expected,
                                &ty,
                                arg.value.span,
                                &format!("argument {} of action '{}'", index + 1, name),
                            );
                        }
                    }
                    return Ty::Void;
                }
                // View method or top-level function call
                let sig = self
                    .current_view_methods
                    .get(name)
                    .or_else(|| self.functions.get(name))
                    .cloned();
                if let Some(sig) = sig {
                    return self.check_call_args_at(name, &sig, args, env, Some(callee.span));
                }

                for a in args {
                    self.infer_expr(&a.value, env);
                }
                Ty::Unknown
            }
            ExprKind::Field { object, field } => {
                if let Some(root) = self.module_before_dot(object, env) {
                    if root == "parallel" && crate::tasks::METHODS.contains(&field.as_str()) {
                        if field == "select" {
                            self.task_ops.insert(callee.span, TaskOp::Select);
                            return self.infer_select(args, env);
                        }
                        self.task_calls.insert(callee.span);
                        return self.infer_parallel(field, args, env);
                    }
                    // Pure numeric namespaces.
                    if let Some(function) = crate::numeric::namespace(root)
                        .and_then(|fns| fns.iter().find(|f| f.name == field))
                    {
                        for (index, arg) in args.iter().enumerate() {
                            let actual = self.infer_expr(&arg.value, env);
                            if let Some(param) = function.params.get(index) {
                                self.expect_type(
                                    &Ty::Float,
                                    &actual,
                                    arg.value.span,
                                    &format!("argument '{param}' of '{root}.{field}'"),
                                );
                            }
                        }
                        return if function.returns_bool {
                            Ty::Bool
                        } else {
                            Ty::Float
                        };
                    }
                    // Database capabilities
                    if root == "db" {
                        return self.infer_db_call(field, args, env);
                    }
                    // Other capability namespaces (ui, net, fs, device, log, storage, time)
                    if root == "time" {
                        if field == "wait" {
                            if let Some(arg0) = args.first() {
                                let aty = self.infer_expr(&arg0.value, env);
                                self.expect_type(
                                    &Ty::Int,
                                    &aty,
                                    arg0.value.span,
                                    "argument of 'time.wait'",
                                );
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
                    if root == "clipboard" {
                        for arg in args {
                            let actual = self.infer_expr(&arg.value, env);
                            if field == "write_text" {
                                self.expect_type(
                                    &Ty::Str,
                                    &actual,
                                    arg.value.span,
                                    "argument of 'clipboard.write_text'",
                                );
                            }
                        }
                        let value = match field.as_str() {
                            "read_text" | "next_text" => Ty::Str,
                            "write_text" => Ty::Bool,
                            _ => return Ty::Unknown,
                        };
                        self.clipboard_calls.insert(callee.span);
                        return Ty::Result(Box::new(value), Box::new(Ty::Str));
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
                            "header" | "cookie" | "ctx" => Ty::Option(Box::new(Ty::Str)),
                            "method" | "path" | "ip" => Ty::Str,
                            "set_ctx"
                            | "set_response_header"
                            | "set_cookie"
                            | "mock_header"
                            | "mock_clear"
                            | "set_header"
                            | "clear" => Ty::Void,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "rand" {
                        let arg_tys: Vec<Ty> = args
                            .iter()
                            .map(|a| self.infer_expr(&a.value, env))
                            .collect();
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
                            self.expect_type(
                                &Ty::Str,
                                &aty,
                                a.value.span,
                                &format!("argument of 'realtime.{}'", field),
                            );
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
                            self.expect_type(
                                &Ty::Str,
                                &aty,
                                a.value.span,
                                &format!("argument of 'queue.{}'", field),
                            );
                        }
                        return match field.as_str() {
                            "enqueue" => Ty::Str,
                            "retry" => Ty::Bool,
                            "pending" | "dead_letters" | "drain" => Ty::Int,
                            _ => Ty::Unknown,
                        };
                    }
                    if root == "email" {
                        for a in args {
                            let aty = self.infer_expr(&a.value, env);
                            self.expect_type(
                                &Ty::Str,
                                &aty,
                                a.value.span,
                                &format!("argument of 'email.{}'", field),
                            );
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
                            self.expect_type(
                                &Ty::Str,
                                &aty,
                                a.value.span,
                                &format!("argument of 'crypto.{}'", field),
                            );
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
                        let tys: Vec<Ty> = args
                            .iter()
                            .map(|a| self.infer_expr(&a.value, env))
                            .collect();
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
                    // Static `impl` method on a Model: Model.method(...)
                    if self.models.contains_key(root) {
                        if let Some((mangled, has_self, sig)) = self
                            .impl_methods
                            .get(&(root.clone(), field.clone()))
                            .cloned()
                        {
                            if has_self {
                                for a in args {
                                    self.infer_expr(&a.value, env);
                                }
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0102",
                                        "type",
                                        format!(
                                            "Method '{}.{}' takes 'self' and must be called on a '{}' value",
                                            root, field, root
                                        ),
                                        call_span,
                                    )
                                    .with_hint(format!(
                                        "Call it on an instance, e.g. 'item.{}(...)'.",
                                        field
                                    )),
                                );
                                return sig.ret;
                            }
                            self.impl_calls.insert(callee.span, (mangled, false));
                            return self.check_call_args(
                                &format!("{}.{}", root, field),
                                &sig,
                                args,
                                env,
                            );
                        }
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        let mspan = field_tail_span(callee.span, field);
                        let statics: Vec<String> = self
                            .impl_methods
                            .iter()
                            .filter(|((t, _), (_, has_self, _))| t == root && !*has_self)
                            .map(|((_, m), _)| m.clone())
                            .collect();
                        let refs: Vec<&str> = statics.iter().map(|s| s.as_str()).collect();
                        self.emit_unknown_method(
                            &Ty::Model(root.clone(), vec![]),
                            field,
                            &refs,
                            mspan,
                        );
                        return Ty::Unknown;
                    }
                    // Enum constructor, Enum.values(), Enum.parse(text), or static `impl` method
                    if let Some(ed) = self.enums.get(root).cloned() {
                        if field == "values" {
                            return Ty::List(Box::new(Ty::Enum(
                                ed.name,
                                vec![Ty::Unknown; ed.type_params.len()],
                            )));
                        }
                        if field == "parse" {
                            if let Some(arg0) = args.first() {
                                let actual = self.infer_expr(&arg0.value, env);
                                self.expect_type(
                                    &Ty::Str,
                                    &actual,
                                    arg0.value.span,
                                    &format!("argument of '{}.parse'", ed.name),
                                );
                            }
                            for a in args.iter().skip(1) {
                                self.infer_expr(&a.value, env);
                            }
                            return Ty::Option(Box::new(Ty::Enum(
                                ed.name,
                                vec![Ty::Unknown; ed.type_params.len()],
                            )));
                        }
                        if let Some(ev) = ed.variants.iter().find(|v| v.name == *field) {
                            let mut inferred_args = vec![Ty::Unknown; ed.type_params.len()];
                            if let (Some(payload_te), Some(arg0)) = (&ev.payload, args.first()) {
                                if ed.type_params.is_empty() {
                                    let expected = self.resolve_type(payload_te);
                                    let actual = self.infer_expr(&arg0.value, env);
                                    self.expect_type(
                                        &expected,
                                        &actual,
                                        arg0.value.span,
                                        &format!("payload of '{}.{}'", ed.name, ev.name),
                                    );
                                } else {
                                    let template = self.resolve_scoped(payload_te, &ed.type_params);
                                    let actual = self.infer_expr(&arg0.value, env);
                                    let mut bindings = HashMap::new();
                                    template.bind(&actual, &mut bindings);
                                    let concrete = template.substitute(&bindings);
                                    self.expect_type(
                                        &concrete,
                                        &actual,
                                        arg0.value.span,
                                        &format!("payload of '{}.{}'", ed.name, ev.name),
                                    );
                                    inferred_args = ed
                                        .type_params
                                        .iter()
                                        .map(|tp| {
                                            bindings.get(&tp.name).cloned().unwrap_or(Ty::Unknown)
                                        })
                                        .collect();
                                }
                            }
                            return Ty::Enum(ed.name, inferred_args);
                        }
                        if let Some((mangled, has_self, sig)) = self
                            .impl_methods
                            .get(&(ed.name.clone(), field.clone()))
                            .cloned()
                        {
                            if has_self {
                                for a in args {
                                    self.infer_expr(&a.value, env);
                                }
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0102",
                                        "type",
                                        format!(
                                            "Method '{}.{}' takes 'self' and must be called on a '{}' value",
                                            ed.name, field, ed.name
                                        ),
                                        call_span,
                                    )
                                    .with_hint(format!(
                                        "Call it on an instance, e.g. 'value.{}(...)'.",
                                        field
                                    )),
                                );
                                return sig.ret;
                            }
                            self.impl_calls.insert(callee.span, (mangled, false));
                            return self.check_call_args(
                                &format!("{}.{}", ed.name, field),
                                &sig,
                                args,
                                env,
                            );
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
                    if let Some(root) = self.module_before_dot(inner_obj, env) {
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
                if matches!(obj_ty, Ty::Channel(_) | Ty::Routine(_)) {
                    return self.infer_task_method(callee.span, &obj_ty, field, args, env);
                }
                let mspan = field_tail_span(callee.span, field);
                self.infer_method_call(
                    object,
                    &obj_ty,
                    field,
                    args,
                    mspan,
                    callee.span,
                    call_span,
                    env,
                )
            }
            ExprKind::Lambda { params, body } => {
                self.local_calls
                    .insert(callee.span, Arc::new((**body).clone()));
                let types = self.lambda_arguments(params, args, env, call_span);
                self.infer_lambda_body(params, body, &types, env)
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

    fn check_parameter(
        &mut self,
        sig: &FnSig,
        bindings: &mut HashMap<String, Ty>,
        parameter: &(String, Ty),
        actual: &Ty,
        span: Span,
        fn_label: &str,
    ) {
        let (pname, expected) = parameter;
        let bound;
        let expected = if sig.generic {
            expected.bind(actual, bindings);
            for param in &sig.numeric {
                if bindings.get(param).is_some_and(|v| !v.is_numeric()) {
                    self.diagnostics.push(Diagnostic::error("E0111","type",format!("Type parameter '{param}' of '{fn_label}' requires Number (Int or Float)"),span));
                    bindings.insert(param.clone(), Ty::Unknown);
                }
            }
            bound = expected.substitute(bindings);
            &bound
        } else {
            expected
        };
        self.expect_type(
            expected,
            actual,
            span,
            &format!("argument '{pname}' of '{fn_label}'"),
        );
    }

    fn check_call_args(
        &mut self,
        fn_label: &str,
        sig: &FnSig,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        self.check_call_args_at(fn_label, sig, args, env, None)
    }

    fn check_call_args_at(
        &mut self,
        fn_label: &str,
        sig: &FnSig,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
        call_callee: Option<Span>,
    ) -> Ty {
        let mut bindings = HashMap::new();
        for (idx, arg) in args.iter().enumerate() {
            let param_opt = match &arg.name {
                Some(n) => sig.params.iter().find(|(pn, _)| pn == n),
                None => sig.params.get(idx),
            };
            let hint = param_opt.map(|(_, ty)| ty);
            let resolved = hint
                .filter(|_| sig.generic)
                .map(|t| t.substitute(&bindings));
            let actual = self.infer_expected(&arg.value, resolved.as_ref().or(hint), env);
            if let Some(param) = param_opt {
                self.check_parameter(sig, &mut bindings, param, &actual, arg.value.span, fn_label);
            }
        }
        if !sig.trait_bounds.is_empty() {
            let mut subst = Vec::new();
            let mut ok_bounds = true;
            let err_span = call_callee
                .or_else(|| args.first().map(|a| a.value.span))
                .unwrap_or_default();
            for (tparam, req_traits) in &sig.trait_bounds {
                match bindings.get(tparam) {
                    Some(Ty::Model(mname, _)) | Some(Ty::Enum(mname, _)) => {
                        for tr_name in req_traits {
                            if !self
                                .trait_impls
                                .contains_key(&(mname.clone(), tr_name.clone()))
                            {
                                ok_bounds = false;
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0155",
                                        "type",
                                        format!(
                                            "Type '{mname}' does not implement trait '{tr_name}' required by '{fn_label}'"
                                        ),
                                        err_span,
                                    )
                                    .with_hint(format!(
                                        "Add 'impl {tr_name} for {mname} {{ ... }}' to satisfy the bound."
                                    )),
                                );
                            }
                        }
                        subst.push((tparam.clone(), mname.clone()));
                    }
                    Some(Ty::Param(outer_p, _)) => {
                        let outer_bounds: Vec<String> = self
                            .type_params
                            .iter()
                            .find(|tp| tp.name == *outer_p)
                            .map(|tp| tp.bounds.iter().map(|(b, _)| b.clone()).collect())
                            .unwrap_or_default();
                        for tr_name in req_traits {
                            if !outer_bounds.iter().any(|b| b == tr_name) {
                                ok_bounds = false;
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0155",
                                        "type",
                                        format!(
                                            "Type parameter '{outer_p}' does not have trait bound '{tr_name}' required by '{fn_label}'"
                                        ),
                                        err_span,
                                    )
                                    .with_hint(format!(
                                        "Add ': {tr_name}' to type parameter '{outer_p}'."
                                    )),
                                );
                            }
                        }
                        subst.push((tparam.clone(), format!("${outer_p}")));
                    }
                    Some(other) if *other != Ty::Unknown => {
                        ok_bounds = false;
                        let tr_name = req_traits.first().map(|s| s.as_str()).unwrap_or("Trait");
                        self.diagnostics.push(Diagnostic::error(
                            "E0155",
                            "type",
                            format!(
                                "Type '{}' does not implement trait '{tr_name}' required by '{fn_label}'",
                                other.display()
                            ),
                            err_span,
                        ));
                    }
                    _ => {
                        ok_bounds = false;
                    }
                }
            }
            if ok_bounds {
                if let Some(cspan) = call_callee {
                    if !subst.is_empty() {
                        self.mono_calls.insert(cspan, (fn_label.to_string(), subst));
                    }
                }
            }
        }
        // Leave complex or incomplete substitutions to the normal backend check.
        // A nested generic call may refer to the surrounding specialization.
        if sig.generic && sig.trait_bounds.is_empty() && !bindings.is_empty() {
            if let Some(span) = call_callee {
                let pairs: Option<Vec<_>> = bindings
                    .iter()
                    .map(|(param, ty)| {
                        let name = match ty {
                            Ty::Int | Ty::Float | Ty::Bool | Ty::Str => ty.display(),
                            Ty::Param(name, _) => format!("${name}"),
                            _ => return None,
                        };
                        Some((param.clone(), name))
                    })
                    .collect();
                if let Some(mut pairs) = pairs {
                    pairs.sort();
                    self.native_calls
                        .insert(span, (fn_label.to_string(), pairs));
                }
            }
        }
        if sig.generic {
            sig.ret.substitute(&bindings)
        } else {
            sig.ret.clone()
        }
    }

    fn infer_db_call(
        &mut self,
        method: &str,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        let mut table_model: Option<String> = None;
        if method != "exec" && method != "reset" && method != "transaction" {
            if let Some(arg0) = args.first() {
                if let ExprKind::Str(table_name) = &arg0.value.kind {
                    if self
                        .models
                        .get(table_name)
                        .is_some_and(|m| !m.type_params.is_empty())
                    {
                        self.diagnostics.push(Diagnostic::error(
                            "E0115",
                            "type",
                            "A generic value model is not a database table",
                            arg0.value.span,
                        ));
                    } else if self.models.contains_key(table_name) {
                        table_model = Some(table_name.clone());
                    } else {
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
        }

        if method == "transaction" {
            return self.infer_transaction(args, env);
        }

        // Infer all arguments (SQL parameter lists allow heterogeneous bind values like [Int, String])
        let sql_params_idx = match method {
            "sql" => Some(2usize),
            "exec" => Some(1usize),
            _ => None,
        };
        let arg_tys: Vec<Ty> = args
            .iter()
            .enumerate()
            .map(|(i, a)| {
                if sql_params_idx == Some(i) {
                    if let ExprKind::List(items) = &a.value.kind {
                        for item in items {
                            self.infer_expr(item, env);
                        }
                        return Ty::List(Box::new(Ty::Unknown));
                    }
                }
                self.infer_expr(&a.value, env)
            })
            .collect();
        match method {
            "sql" => {
                if let (Some(q_arg), Some(q_ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(
                        &Ty::Str,
                        q_ty,
                        q_arg.value.span,
                        "SQL query passed to 'db.sql'",
                    );
                }
                if let (Some(p_arg), Some(p_ty)) = (args.get(2), arg_tys.get(2)) {
                    if !matches!(p_ty, Ty::List(_) | Ty::Unknown) {
                        self.expect_type(
                            &Ty::List(Box::new(Ty::Unknown)),
                            p_ty,
                            p_arg.value.span,
                            "parameter list passed to 'db.sql'",
                        );
                    }
                }
                match table_model {
                    Some(m) => Ty::List(Box::new(Ty::Model(m, vec![]))),
                    None => Ty::List(Box::new(Ty::Unknown)),
                }
            }
            "exec" => {
                if let (Some(q_arg), Some(q_ty)) = (args.first(), arg_tys.first()) {
                    self.expect_type(
                        &Ty::Str,
                        q_ty,
                        q_arg.value.span,
                        "SQL statement passed to 'db.exec'",
                    );
                }
                if let (Some(p_arg), Some(p_ty)) = (args.get(1), arg_tys.get(1)) {
                    if !matches!(p_ty, Ty::List(_) | Ty::Unknown) {
                        self.expect_type(
                            &Ty::List(Box::new(Ty::Unknown)),
                            p_ty,
                            p_arg.value.span,
                            "parameter list passed to 'db.exec'",
                        );
                    }
                }
                Ty::Int
            }
            "all" => match table_model {
                Some(m) => Ty::List(Box::new(Ty::Model(m, vec![]))),
                None => Ty::List(Box::new(Ty::Unknown)),
            },
            "find" => {
                if let (Some(arg), Some(ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(&Ty::Str, ty, arg.value.span, "id passed to 'db.find'");
                }
                match table_model {
                    Some(m) => Ty::Option(Box::new(Ty::Model(m, vec![]))),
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
                        self.expect_type(
                            &Ty::Str,
                            ty,
                            arg.value.span,
                            "foreign key passed to 'db.parent'",
                        );
                    }
                }
                match table_model {
                    Some(m) => Ty::Option(Box::new(Ty::Model(m, vec![]))),
                    None => Ty::Option(Box::new(Ty::Unknown)),
                }
            }
            "search" => {
                if let (Some(q_arg), Some(q_ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(
                        &Ty::Str,
                        q_ty,
                        q_arg.value.span,
                        "query passed to 'db.search'",
                    );
                }
                for (arg, actual) in args.iter().zip(arg_tys.iter()).skip(2) {
                    if let Some(n) = &arg.name {
                        if matches!(n.as_str(), "limit" | "offset") {
                            self.expect_type(
                                &Ty::Int,
                                actual,
                                arg.value.span,
                                &format!("'{}' option of 'db.search'", n),
                            );
                        }
                    }
                }
                match table_model {
                    Some(m) => Ty::List(Box::new(Ty::Model(m, vec![]))),
                    None => Ty::List(Box::new(Ty::Unknown)),
                }
            }
            "children" => {
                if let (Some(fk_arg), Some(fk_ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(
                        &Ty::Str,
                        fk_ty,
                        fk_arg.value.span,
                        "foreign key field name passed to 'db.children'",
                    );
                    if let ExprKind::Str(fk_name) = &fk_arg.value.kind {
                        if let Some(model) = table_model
                            .as_ref()
                            .and_then(|m| self.models.get(m))
                            .cloned()
                        {
                            if !model.fields.iter().any(|f| f.name == *fk_name) {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0112",
                                        "type",
                                        format!(
                                            "Model '{}' has no field '{}' for 'db.children'",
                                            model.name, fk_name
                                        ),
                                        fk_arg.value.span,
                                    )
                                    .with_hint(format!(
                                        "Available fields on '{}': {}",
                                        model.name,
                                        model
                                            .fields
                                            .iter()
                                            .map(|f| f.name.as_str())
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    )),
                                );
                            }
                        }
                    }
                }
                if let (Some(id_arg), Some(id_ty)) = (args.get(2), arg_tys.get(2)) {
                    self.expect_type(
                        &Ty::Str,
                        id_ty,
                        id_arg.value.span,
                        "parent id passed to 'db.children'",
                    );
                }
                match table_model {
                    Some(m) => Ty::List(Box::new(Ty::Model(m, vec![]))),
                    None => Ty::List(Box::new(Ty::Unknown)),
                }
            }
            "patch" => {
                if let (Some(arg), Some(ty)) = (args.get(1), arg_tys.get(1)) {
                    self.expect_type(&Ty::Str, ty, arg.value.span, "id passed to 'db.patch'");
                }
                if let Some(model) = table_model
                    .as_ref()
                    .and_then(|m| self.models.get(m))
                    .cloned()
                {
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
                    Some(m) => Ty::Option(Box::new(Ty::Model(m, vec![]))),
                    None => Ty::Option(Box::new(Ty::Unknown)),
                }
            }
            "where" | "first" | "count" | "delete_where" => {
                if let Some(model) = table_model
                    .as_ref()
                    .and_then(|m| self.models.get(m))
                    .cloned()
                {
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
                                    &format!(
                                        "filter '{}.{}' of 'db.{}'",
                                        model.name, fname, method
                                    ),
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
                                    &format!(
                                        "filter '{}.{}' of 'db.{}'",
                                        model.name, fname, method
                                    ),
                                );
                            }
                            _ => {
                                // An `Option<T>` column can be filtered by a plain `T` or by `none`.
                                let accepts_inner = matches!(&expected, Ty::Option(inner) if is_compatible(inner, actual, true));
                                if !accepts_inner {
                                    self.expect_type(
                                        &expected,
                                        actual,
                                        arg.value.span,
                                        &format!(
                                            "filter '{}.{}' of 'db.{}'",
                                            model.name, fname, method
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
                match method {
                    "where" => Ty::List(Box::new(
                        table_model
                            .map(|m| Ty::Model(m, vec![]))
                            .unwrap_or(Ty::Unknown),
                    )),
                    "first" => Ty::Option(Box::new(
                        table_model
                            .map(|m| Ty::Model(m, vec![]))
                            .unwrap_or(Ty::Unknown),
                    )),
                    _ => Ty::Int,
                }
            }
            "insert" | "upsert" => {
                if let (Some(m), Some(rec_arg), Some(rec_ty)) =
                    (&table_model, args.get(1), arg_tys.get(1))
                {
                    self.expect_type(
                        &Ty::Model(m.clone(), vec![]),
                        rec_ty,
                        rec_arg.value.span,
                        &format!(
                            "record {} table '{}'",
                            if method == "insert" {
                                "inserted into"
                            } else {
                                "upserted into"
                            },
                            m
                        ),
                    );
                    return Ty::Model(m.clone(), vec![]);
                }
                Ty::Unknown
            }
            "update" => {
                if let (Some(m), Some(rec_arg), Some(rec_ty)) =
                    (&table_model, args.get(2), arg_tys.get(2))
                {
                    self.expect_type(
                        &Ty::Model(m.clone(), vec![]),
                        rec_ty,
                        rec_arg.value.span,
                        &format!("record updated in table '{}'", m),
                    );
                    return Ty::Model(m.clone(), vec![]);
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
        let outer_returns = self.lambda_returns.take();
        let ret = self.infer_expr(body, &inner_env);
        self.lambda_returns = outer_returns;
        self.current_fn_ret = prev_ret;
        match ret {
            Ty::Result(_, _) => {
                self.transactions.insert(arg0.value.span, ret.display());
                ret
            }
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
        let tys: Vec<Ty> = args
            .iter()
            .map(|a| self.infer_expr(&a.value, env))
            .collect();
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
                        ("dns", 1) => (Ty::Str, "host of 'net.dns'".to_string()),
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
            "dns" => Ty::Result(Box::new(Ty::List(Box::new(Ty::Str))), Box::new(Ty::Str)),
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
        let tys: Vec<Ty> = args
            .iter()
            .map(|a| self.infer_expr(&a.value, env))
            .collect();
        let mut positional = 0usize;
        let mut first_pos_arg: Option<&CallArg> = None;
        for (arg, ty) in args.iter().zip(tys.iter()) {
            let (expected, label) = match (&arg.name, method) {
                (Some(n), "complete" | "stream" | "extract" | "embed") => match n.as_str() {
                    "system" | "model" | "channel" => {
                        (Ty::Str, format!("option '{}' of 'ai.{}'", n, method))
                    }
                    "temperature" => (
                        Ty::Float,
                        format!("option 'temperature' of 'ai.{}'", method),
                    ),
                    "max_tokens" | "timeout_ms" => {
                        (Ty::Int, format!("option '{}' of 'ai.{}'", n, method))
                    }
                    _ => continue,
                },
                (Some(_), _) => continue,
                (None, _) => {
                    positional += 1;
                    if positional == 1 {
                        first_pos_arg = Some(arg);
                    }
                    match (method, positional) {
                        ("complete" | "stream", 1) => {
                            (Ty::Str, format!("prompt of 'ai.{}'", method))
                        }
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
                        if let Some(model) = self.models.get(name) {
                            if !model.type_params.is_empty() {
                                self.diagnostics.push(Diagnostic::error("E0101","type",format!("Model '{name}' requires type arguments. Use a concrete wrapper model for decoding."), args[0].value.span));
                            }
                            Ty::Model(name.clone(), vec![])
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
        let tys: Vec<Ty> = args
            .iter()
            .map(|a| self.infer_expr(&a.value, env))
            .collect();
        match method {
            "encode" => Ty::Str,
            "decode" => {
                if let (Some(arg), Some(ty)) = (args.get(1), tys.get(1)) {
                    self.expect_type(&Ty::Str, ty, arg.value.span, "text passed to 'json.decode'");
                }
                let target = match args.first().map(|a| &a.value.kind) {
                    Some(ExprKind::Str(name)) => {
                        if let Some(model) = self.models.get(name) {
                            if !model.type_params.is_empty() {
                                self.diagnostics.push(Diagnostic::error("E0101","type",format!("Model '{name}' requires type arguments. Use a concrete wrapper model for decoding."), args[0].value.span));
                            }
                            Ty::Model(name.clone(), vec![])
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

    fn method_arity(&mut self, method: &str, span: Span, actual: usize, min: usize, max: usize) {
        if !(min..=max).contains(&actual) {
            let count = if min == max {
                min.to_string()
            } else {
                format!("{min} to {max}")
            };
            self.diagnostics.push(Diagnostic::error(
                "E0102",
                "type",
                format!("Method '{method}' expects {count} argument(s), got {actual}"),
                span,
            ));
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
        callee_span: Span,
        call_span: Span,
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
                    "len" | "index_of" | "indexOf" => Ty::Int,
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
                    if let Some((name, _)) = root_ident_of_target(receiver) {
                        if let Some(b) = env.get(name) {
                            if !b.mutable {
                                let mut diag = Diagnostic::error(
                                    "E0112",
                                    "mutability",
                                    format!(
                                        "Cannot mutate immutable map '{}' with '.{}()'",
                                        name, method
                                    ),
                                    receiver.span,
                                )
                                .with_hint(format!(
                                    "Declare '{}' with 'let mut' if you want to mutate it.",
                                    name
                                ));
                                if let Some(ins) = b.let_insert_span {
                                    diag = diag.with_fix(
                                        format!("Make '{}' mutable ('let mut')", name),
                                        ins,
                                        "mut ",
                                    );
                                }
                                self.diagnostics.push(diag);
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
                let arity = match method {
                    "sorted" | "flat" => (0, 1),
                    "reduce" => (2, 2),
                    "filter" | "map" | "find" | "find_index" | "findIndex" | "some" | "any"
                    | "all" | "every" | "for_each" | "forEach" | "flat_map" | "flatMap"
                    | "contains" | "includes" | "index_of" | "indexOf" | "take" | "skip"
                    | "push" | "appended" => (1, 1),
                    "len" | "is_empty" | "first" | "last" | "sum" | "unique" => (0, 0),
                    _ => (0, usize::MAX),
                };
                self.method_arity(method, method_span, args.len(), arity.0, arity.1);
                match method {
                    "len" | "index_of" | "indexOf" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::Int
                    }
                    "appended" => {
                        if let Some(arg) = args.first() {
                            let val_ty = self.infer_expr(&arg.value, env);
                            let next = self.collection_element(
                                elem.as_ref().clone(),
                                val_ty,
                                arg.value.span,
                                "argument of 'appended'",
                            );
                            return Ty::List(Box::new(next));
                        }
                        Ty::List(elem.clone())
                    }
                    "push" => {
                        if let Some((name, _)) = root_ident_of_target(receiver) {
                            if let Some(b) = env.get(name) {
                                if !b.mutable {
                                    let mut diag = Diagnostic::error(
                                        "E0112",
                                        "mutability",
                                        format!(
                                            "Cannot mutate immutable list '{}' with '.push()'",
                                            name
                                        ),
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
                                            "Use a new local list. For scalar values, use let mut copy = items.map((x) => x).",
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
                            let rty = self.infer_list_callback(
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
                            self.infer_list_callback(&arg0.value, &[elem.as_ref().clone()], env)
                        } else {
                            Ty::Unknown
                        };
                        Ty::List(Box::new(mapped))
                    }
                    "find" => {
                        if let Some(arg0) = args.first() {
                            let rty = self.infer_list_callback(
                                &arg0.value,
                                &[elem.as_ref().clone()],
                                env,
                            );
                            self.check_bool_cond(&rty, arg0.value.span);
                        }
                        Ty::Option(elem.clone())
                    }
                    "reduce" => {
                        // reduce((a, b) => a + b, 0), as in JavaScript
                        if let [step, start] = args {
                            if matches!(step.value.kind, ExprKind::Lambda { .. })
                                && !matches!(start.value.kind, ExprKind::Lambda { .. })
                            {
                                let start_ty = self.infer_expr(&start.value, env);
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0111",
                                        "type",
                                        "The starting value of 'reduce' goes first",
                                        step.span.merge(start.span),
                                    )
                                    .with_hint(
                                        "Write items.reduce(0, (total, item) => total + item).",
                                    ),
                                );
                                return start_ty;
                            }
                        }
                        let init_ty = args
                            .first()
                            .map(|a| self.infer_expr(&a.value, env))
                            .unwrap_or(Ty::Unknown);
                        if let Some(arg1) = args.get(1) {
                            let rty = self.infer_list_callback(
                                &arg1.value,
                                &[init_ty.clone(), elem.as_ref().clone()],
                                env,
                            );
                            self.expect_type(
                                &init_ty,
                                &rty,
                                arg1.value.span,
                                "return type of 'reduce' callback",
                            );
                            if init_ty == Ty::Unknown {
                                return rty;
                            }
                        }
                        init_ty
                    }
                    "flat_map" | "flatMap" => {
                        let mapped = if let Some(arg0) = args.first() {
                            self.infer_list_callback(&arg0.value, &[elem.as_ref().clone()], env)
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
                        if elem.is_numeric() {
                            elem.as_ref().clone()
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
                    "find_index" | "findIndex" | "some" | "every" | "any" | "all" => {
                        if let Some(arg) = args.first() {
                            let ty = self.infer_list_callback(
                                &arg.value,
                                std::slice::from_ref(elem.as_ref()),
                                env,
                            );
                            self.check_bool_cond(&ty, arg.value.span);
                        }
                        if matches!(method, "find_index" | "findIndex") {
                            Ty::Int
                        } else {
                            Ty::Bool
                        }
                    }
                    "is_empty" => Ty::Bool,
                    "first" | "last" => Ty::Option(elem.clone()),
                    "sorted" => {
                        if let Some(arg0) = args.first() {
                            let ty = self.infer_list_callback(
                                &arg0.value,
                                &[elem.as_ref().clone(), elem.as_ref().clone()],
                                env,
                            );
                            self.expect_type(
                                &Ty::Float,
                                &ty,
                                arg0.value.span,
                                "return type of 'sorted' comparator",
                            );
                        } else if !elem.is_numeric()
                            && !matches!(elem.as_ref(), Ty::Str | Ty::Bool | Ty::Unknown)
                        {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0111",
                                    "type",
                                    "Provide a comparator to sort this list",
                                    method_span,
                                )
                                .with_hint("Use .sorted((a, b) => a.rank - b.rank) for records."),
                            );
                        }
                        Ty::List(elem.clone())
                    }
                    "for_each" | "forEach" => {
                        if let Some(arg0) = args.first() {
                            self.infer_list_callback(&arg0.value, &[elem.as_ref().clone()], env);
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
                    "concat" => {
                        // concat spreads each list by one level and appends scalars as-is.
                        let mut result = elem.as_ref().clone();
                        for arg in args {
                            let next = match self.infer_expr(&arg.value, env) {
                                Ty::List(inner) => *inner,
                                other => other,
                            };
                            result = self.collection_element(
                                result,
                                next,
                                arg.value.span,
                                "argument of 'concat'",
                            );
                        }
                        Ty::List(Box::new(result))
                    }
                    "slice" | "take" | "skip" | "reverse" => {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        Ty::List(elem.clone())
                    }
                    "flat" => {
                        let depth = if let Some(arg) = args.first() {
                            let ty = self.infer_expr(&arg.value, env);
                            self.expect_type(&Ty::Int, &ty, arg.value.span, "depth of 'flat'");
                            integer_literal(&arg.value)
                        } else {
                            Some(1)
                        };
                        // Visit at most the known nesting, even for a very large literal.
                        let mut item = elem.as_ref();
                        if let Some(mut remaining) = depth {
                            while let Ty::List(inner) = item {
                                if remaining <= 0 {
                                    break;
                                }
                                item = inner;
                                remaining -= 1;
                            }
                        } else if matches!(item, Ty::List(_)) {
                            return Ty::List(Box::new(Ty::Unknown));
                        }
                        Ty::List(Box::new(item.clone()))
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
                let range = match method {
                    "to_fixed" | "toFixed" => Some((0, 100, "decimal places")),
                    "toString" => Some((2, 36, "radix")),
                    "to_string" => None,
                    _ => {
                        for arg in args {
                            self.infer_expr(&arg.value, env);
                        }
                        self.emit_unknown_method(obj_ty, method, NUM_METHODS, method_span);
                        return Ty::Unknown;
                    }
                };
                self.method_arity(
                    method,
                    method_span,
                    args.len(),
                    0,
                    usize::from(range.is_some()),
                );
                for arg in args {
                    let actual = self.infer_expr(&arg.value, env);
                    if let Some((min, max, label)) = range {
                        let span = arg.value.span;
                        self.expect_type(&Ty::Int, &actual, span, label);
                        if let Some(n) = integer_literal(&arg.value) {
                            if !(min..=max).contains(&n) {
                                self.diagnostics.push(Diagnostic::error(
                                    "E0145", "type",
                                    format!("Invalid {label} for '{method}': expected {min}..{max} inclusive, got {n}"),
                                    span,
                                ).with_hint(format!("Use an integer from {min} to {max} or omit the argument.")));
                            }
                        }
                    }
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
            Ty::Enum(ename, _) => {
                if let Some((mangled, has_self, sig)) = self
                    .impl_methods
                    .get(&(ename.clone(), method.to_string()))
                    .cloned()
                {
                    if !has_self {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0102",
                                "type",
                                format!(
                                    "Method '{}.{}' has no 'self' parameter and must be called on the type",
                                    ename, method
                                ),
                                call_span,
                            )
                            .with_hint(format!("Call it as '{}.{}(...)'.", ename, method)),
                        );
                        return sig.ret;
                    }
                    self.impl_calls.insert(callee_span, (mangled, true));
                    return self.check_call_args(&format!("{}.{}", ename, method), &sig, args, env);
                }
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                if method != "to_string" {
                    let mut valid: Vec<String> = vec!["to_string".to_string()];
                    for ((t, m), (_, has_self, _)) in &self.impl_methods {
                        if t == ename && *has_self {
                            valid.push(m.clone());
                        }
                    }
                    let refs: Vec<&str> = valid.iter().map(|s| s.as_str()).collect();
                    self.emit_unknown_method(obj_ty, method, &refs, method_span);
                    return Ty::Unknown;
                }
                self.method_arity(method, method_span, args.len(), 0, 0);
                Ty::Str
            }
            Ty::Result(inner, _) | Ty::Option(inner) => {
                let valid = if matches!(obj_ty, Ty::Option(_)) {
                    OPTION_METHODS
                } else {
                    RESULT_METHODS
                };
                if !valid.contains(&method) {
                    self.emit_unknown_method(obj_ty, method, valid, method_span);
                } else {
                    let count = usize::from(matches!(method, "unwrap_or" | "ok_or"));
                    self.method_arity(method, method_span, args.len(), count, count);
                }
                let mut first = Ty::Unknown;
                for (index, arg) in args.iter().enumerate() {
                    let ty = self.infer_expr(&arg.value, env);
                    if index == 0 {
                        first = ty;
                    }
                }
                match method {
                    "is_some" | "is_none" | "is_ok" | "is_err" => Ty::Bool,
                    "unwrap_or" => {
                        if let Some(arg) = args.first() {
                            self.expect_type(
                                inner,
                                &first,
                                arg.value.span,
                                "fallback of 'unwrap_or'",
                            );
                        }
                        if **inner == Ty::Unknown {
                            first
                        } else {
                            inner.as_ref().clone()
                        }
                    }
                    "unwrap" => inner.as_ref().clone(),
                    "ok_or" => Ty::Result(inner.clone(), Box::new(first)),
                    _ => Ty::Unknown,
                }
            }
            Ty::Model(mname, type_args) => {
                if method == "with" {
                    if let Some(model) = self.models.get(mname).cloned() {
                        if model.fields.iter().any(|f| f.constraint.is_some()) {
                            self.model_updates.insert(call_span, mname.clone());
                        }
                        let field_names: Vec<String> =
                            model.fields.iter().map(|f| f.name.clone()).collect();
                        for arg in args {
                            let actual = self.infer_expr(&arg.value, env);
                            if let Some(fname) = &arg.name {
                                if let Some(field) = model.fields.iter().find(|f| f.name == *fname)
                                {
                                    let expected = self.model_field(&model, type_args, &field.ty);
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
                    return obj_ty.clone();
                }
                if let Some((mangled, has_self, sig)) = self
                    .impl_methods
                    .get(&(mname.clone(), method.to_string()))
                    .cloned()
                {
                    if !has_self {
                        for a in args {
                            self.infer_expr(&a.value, env);
                        }
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0102",
                                "type",
                                format!(
                                    "Method '{}.{}' has no 'self' parameter and must be called on the type",
                                    mname, method
                                ),
                                call_span,
                            )
                            .with_hint(format!("Call it as '{}.{}(...)'.", mname, method)),
                        );
                        return sig.ret;
                    }
                    self.impl_calls.insert(callee_span, (mangled, true));
                    return self.check_call_args(&format!("{}.{}", mname, method), &sig, args, env);
                }
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                let mut valid: Vec<String> = vec!["with".to_string()];
                for ((t, m), (_, has_self, _)) in &self.impl_methods {
                    if t == mname && *has_self {
                        valid.push(m.clone());
                    }
                }
                let refs: Vec<&str> = valid.iter().map(|s| s.as_str()).collect();
                self.emit_unknown_method(obj_ty, method, &refs, method_span);
                Ty::Unknown
            }
            Ty::Param(pname, _) => {
                let bounds: Vec<String> = self
                    .type_params
                    .iter()
                    .find(|tp| tp.name == *pname)
                    .map(|tp| tp.bounds.iter().map(|(b, _)| b.clone()).collect())
                    .unwrap_or_default();
                let mut subst = HashMap::new();
                subst.insert("Self".to_string(), obj_ty.clone());
                let mut available = Vec::new();
                for tr_name in &bounds {
                    if let Some(tr) = self.traits.get(tr_name).cloned() {
                        for tm in &tr.methods {
                            if tm.has_self {
                                available.push(tm.name.clone());
                            }
                            if tm.name == method {
                                if !tm.has_self {
                                    for a in args {
                                        self.infer_expr(&a.value, env);
                                    }
                                    self.diagnostics.push(Diagnostic::error(
                                        "E0102",
                                        "type",
                                        format!(
                                            "Trait method '{}.{}' has no 'self' parameter",
                                            tr.name, method
                                        ),
                                        call_span,
                                    ));
                                    return Ty::Unknown;
                                }
                                let sig = self.trait_method_sig(tm, &subst);
                                self.trait_method_calls
                                    .insert(callee_span, (pname.clone(), method.to_string(), true));
                                return self.check_call_args(
                                    &format!("{}.{}", tr.name, method),
                                    &sig,
                                    args,
                                    env,
                                );
                            }
                        }
                    }
                }
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                let refs: Vec<&str> = available.iter().map(|s| s.as_str()).collect();
                self.emit_unknown_method(obj_ty, method, &refs, method_span);
                Ty::Unknown
            }
            Ty::Channel(_) | Ty::Routine(_) | Ty::Void | Ty::Action(_) => {
                for a in args {
                    self.infer_expr(&a.value, env);
                }
                self.emit_unknown_method(obj_ty, method, &[], method_span);
                Ty::Unknown
            }
        }
    }

    // Give anonymous handlers the parameter types of the action they implement.
    fn infer_expected(
        &mut self,
        expr: &Expr,
        expected: Option<&Ty>,
        env: &HashMap<String, Binding>,
    ) -> Ty {
        if let (Some(ty @ Ty::Channel(_)), ExprKind::Call { callee, args }) = (expected, &expr.kind)
        {
            if matches!(&callee.kind,ExprKind::Ident(name) if name=="$channel") {
                self.task_ops.insert(callee.span, TaskOp::Channel);
                self.task_bound(&args[0].value, 0, 65536, "Channel capacity", env);
                return ty.clone();
            }
        }
        if let (Some(Ty::Action(types)), ExprKind::Lambda { params, body }) = (expected, &expr.kind)
        {
            self.infer_lambda_body(params, body, types, env);
            return Ty::Action(
                (0..params.len())
                    .map(|i| types.get(i).cloned().unwrap_or(Ty::Unknown))
                    .collect(),
            );
        }
        self.infer_expr(expr, env)
    }

    fn collection_element(&mut self, first: Ty, next: Ty, span: Span, context: &str) -> Ty {
        // Whole and decimal numbers may share a list, which then holds decimals.
        if !is_compatible(&first, &next, false) {
            self.expect_type(&first, &next, span, context);
            return first;
        }
        join_types(&first, &next)
    }

    fn function_name<'a>(
        &self,
        expr: &'a Expr,
        env: &'a HashMap<String, Binding>,
    ) -> Option<&'a str> {
        let ExprKind::Ident(name) = &expr.kind else {
            return None;
        };
        if let Some(binding) = env.get(name) {
            return binding.function.as_deref();
        }
        (self.current_view_methods.contains_key(name) || self.functions.contains_key(name))
            .then_some(name.as_str())
    }

    fn infer_lambda_body(
        &mut self,
        params: &[String],
        body: &Expr,
        types: &[Ty],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        self.infer_closure(params, body, types, env, false)
    }

    // A return nested in a callback belongs to that callback, even when nested
    // inside a second task, list operation or transaction.
    fn infer_closure(
        &mut self,
        params: &[String],
        body: &Expr,
        types: &[Ty],
        env: &HashMap<String, Binding>,
        task: bool,
    ) -> Ty {
        let mut inner = env.clone();
        if task {
            self.task_depth += 1;
        }
        if self.task_depth > 0 {
            // Concurrent callbacks can capture values, but must own their writes.
            for binding in inner.values_mut() {
                binding.mutable = false;
                binding.shared = true;
                binding.let_insert_span = None;
            }
        }
        for (i, name) in params.iter().enumerate() {
            let mut parameter = Binding::immutable(types.get(i).cloned().unwrap_or(Ty::Unknown));
            parameter.shared = self.task_depth > 0;
            inner.insert(name.clone(), parameter);
        }
        let previous = self.current_fn_ret.take();
        if task {
            self.current_fn_ret = Some(Ty::Result(Box::new(Ty::Unknown), Box::new(Ty::Str)));
        }
        let outer = self.lambda_returns.replace(Vec::new());
        let mut ret = self.infer_expr(body, &inner);
        if task {
            self.task_depth -= 1;
        }
        let exits = std::mem::replace(&mut self.lambda_returns, outer).unwrap_or_default();
        self.current_fn_ret = previous;
        for (ty, span) in exits {
            // A stored lambda has no declared return type to catch the case
            // where one path bails with a value and another falls through.
            if (ret == Ty::Void) != (ty == Ty::Void) {
                self.expect_type(&ret, &ty, span, "lambda return");
            }
            ret = self.join_branches(&ret, &ty, span, "lambda return");
        }
        ret
    }

    fn infer_stored(&mut self, closure: &Closure, types: &[Ty], task: bool) -> Ty {
        let key = (types.to_vec(), task, self.task_depth > 0);
        if let Some(previous) = closure.results.borrow().get(&key) {
            return previous.clone();
        }
        let value = self.infer_closure(&closure.params, &closure.body, types, &closure.env, task);
        closure.results.borrow_mut().insert(key, value.clone());
        value
    }

    fn lambda_arguments(
        &mut self,
        params: &[String],
        args: &[CallArg],
        env: &HashMap<String, Binding>,
        span: Span,
    ) -> Vec<Ty> {
        if args.len() != params.len() || args.iter().any(|a| a.name.is_some()) {
            self.diagnostics.push(Diagnostic::error(
                "E0102",
                "type",
                format!(
                    "Lambda expects {} positional argument(s), got {}",
                    params.len(),
                    args.len()
                ),
                span,
            ));
        }
        args.iter()
            .map(|a| self.infer_expr(&a.value, env))
            .collect()
    }

    fn check_callback_arity(&mut self, span: Span, declared: usize, supplied: usize) {
        // Anonymous callbacks may ignore trailing values, as event handlers do.
        if declared > supplied {
            self.diagnostics.push(Diagnostic::error(
                "E0102",
                "type",
                format!("This callback takes at most {supplied} parameter(s), got {declared}"),
                span,
            ));
        }
    }

    fn infer_list_callback(
        &mut self,
        expr: &Expr,
        param_tys: &[Ty],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        if let ExprKind::Lambda { params, body } = &expr.kind {
            self.check_callback_arity(expr.span, params.len(), param_tys.len());
            return self.infer_lambda_body(params, body, param_tys, env);
        }
        if let ExprKind::Ident(name) = &expr.kind {
            if let Some(closure) = env.get(name).and_then(|b| b.closure.as_ref()) {
                self.escaping.insert(closure.body.span);
                self.check_callback_arity(expr.span, closure.params.len(), param_tys.len());
                return self.infer_stored(closure, param_tys, false);
            }
        }
        if let Some(name) = self.function_name(expr, env) {
            if let Some(sig) = self
                .current_view_methods
                .get(name)
                .or_else(|| self.functions.get(name))
                .cloned()
            {
                if matches!(&expr.kind, ExprKind::Ident(local) if env.contains_key(local)) {
                    self.callback_aliases.insert(expr.span, name.to_owned());
                }
                if sig.params.len() != param_tys.len() {
                    self.diagnostics.push(Diagnostic::error(
                        "E0102",
                        "type",
                        format!(
                            "Callback '{name}' expects {} parameter(s), this operation supplies {}",
                            sig.params.len(),
                            param_tys.len()
                        ),
                        expr.span,
                    ));
                }
                let mut bindings = HashMap::new();
                for (param, ty) in sig.params.iter().zip(param_tys) {
                    self.check_parameter(&sig, &mut bindings, param, ty, expr.span, name);
                }
                return if sig.generic {
                    sig.ret.substitute(&bindings)
                } else {
                    sig.ret
                };
            }
        }
        let ty = self.infer_expr(expr, env);
        if let Ty::Action(params) = &ty {
            self.check_callback_arity(expr.span, params.len(), param_tys.len());
            for (param, value) in params.iter().zip(param_tys) {
                self.expect_type(param, value, expr.span, "callback parameter");
            }
        } else if ty != Ty::Unknown {
            self.diagnostics.push(Diagnostic::error(
                "E0111",
                "type",
                format!("Expected a callback, found '{}'", ty.display()),
                expr.span,
            ));
        }
        Ty::Unknown
    }

    /// `.name` on a value that has no fields: a method without its `()`, a key of a Map, or
    /// a value that may be missing.
    fn field_of_value(&mut self, ty: &Ty, object: &Expr, field: &str, span: Span) -> Ty {
        let methods = match ty {
            Ty::Str => STR_METHODS,
            Ty::List(_) => LIST_METHODS,
            Ty::Map(_) => MAP_METHODS,
            Ty::Int | Ty::Float => NUM_METHODS,
            Ty::Bool => BOOL_METHODS,
            Ty::Option(_) => OPTION_METHODS,
            Ty::Result(..) => RESULT_METHODS,
            Ty::Enum(..) => &["to_string"],
            _ => return Ty::Unknown,
        };
        let at = field_tail_span(span, field);
        let error = |message: String| Diagnostic::error("E0114", "type", message, at);
        let shown = ty.display();
        let own = matches!(ty, Ty::Enum(name, _) if self
            .impl_methods
            .contains_key(&(name.clone(), field.to_string())));
        let method = methods
            .iter()
            .find(|m| **m == field || **m == usual_method(field))
            .copied()
            .or(own.then_some(field));
        if let Some(method) = method {
            let mut diag = error(format!("'{method}' is a method of '{shown}': call it"));
            if METHODS_WITHOUT_ARGS.contains(&method) || own {
                diag = diag.with_hint(format!("Write .{method}().")).with_fix(
                    "Add ()",
                    at,
                    format!("{method}()"),
                );
            } else {
                diag = diag.with_hint(format!("Write .{method}(...) with its value inside."));
            }
            self.diagnostics.push(diag);
            return if method == "len" {
                Ty::Int
            } else {
                Ty::Unknown
            };
        }
        if let Ty::Map(value) = ty {
            let key = Span::new(object.span.end.min(at.start), span.end);
            self.diagnostics.push(
                error("The keys of a Map are read with [ ]".into())
                    .with_hint(format!(
                        "Write [\"{field}\"], or .get(\"{field}\") when the key may be missing."
                    ))
                    .with_fix("Read the key", key, format!("[\"{field}\"]")),
            );
            return value.as_ref().clone();
        }
        let inside = match ty {
            Ty::Option(inner) | Ty::Result(inner, _) => match inner.as_ref() {
                Ty::Model(name, _) => self
                    .models
                    .get(name)
                    .is_some_and(|m| m.fields.iter().any(|f| f.name == field)),
                _ => false,
            },
            _ => false,
        };
        let hint = match ty {
            Ty::Option(_) if inside => format!(
                "The value may be missing. Look inside with 'if let some(value) = ... {{ value.{field} }}'."
            ),
            Ty::Result(..) if inside => format!(
                "This can fail. Pass the error on with ?.{field}, or use 'match'."
            ),
            Ty::Enum(..) => "Read what an enum holds with 'match'.".into(),
            Ty::Option(inner) | Ty::Result(inner, _) if conversion_hint(inner, ty).is_some() => {
                conversion_hint(inner, ty).unwrap_or_default()
            }
            _ => {
                let one_spelling = |m: &&&str| !m.contains(|c: char| c.is_ascii_uppercase());
                let names: Vec<&str> = methods.iter().filter(one_spelling).copied().collect();
                format!("Methods of '{shown}': {}.", names.join(", "))
            }
        };
        self.diagnostics
            .push(error(format!("Type '{shown}' has no field '{field}'")).with_hint(hint));
        Ty::Unknown
    }

    fn emit_unknown_method(&mut self, obj_ty: &Ty, method: &str, valid: &[&str], span: Span) {
        let mut diag = Diagnostic::error(
            "E0114",
            "type",
            format!("Type '{}' has no method '{}'", obj_ty.display(), method),
            span,
        );
        let canonical = usual_method(method);
        // Any value turns into text inside a text.
        if matches!(method, "to_string" | "toString") || canonical == "to_string" {
            self.diagnostics
                .push(diag.with_hint("Write the value inside a text: \"{value}\"."));
            return;
        }
        // The value inside has the method: say how to reach it.
        if let Ty::Option(inner) | Ty::Result(inner, _) = obj_ty {
            let methods = match inner.as_ref() {
                Ty::Str => STR_METHODS,
                Ty::List(_) => LIST_METHODS,
                Ty::Map(_) => MAP_METHODS,
                Ty::Int | Ty::Float => NUM_METHODS,
                Ty::Bool => BOOL_METHODS,
                _ => &[],
            };
            if methods.contains(&method) && !valid.contains(&method) {
                if let Some(hint) = conversion_hint(inner, obj_ty) {
                    self.diagnostics.push(diag.with_hint(hint));
                    return;
                }
            }
        }
        let alias = Some(canonical).filter(|name| valid.contains(name));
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
            diag = diag.with_hint(format!(
                "Type '{}' has no callable methods.",
                obj_ty.display()
            ));
        }
        self.diagnostics.push(diag);
    }

    // Conflicting concrete values must not disappear into Unknown. An explicit
    // return already has its own check. Statement-only branches may be Void.
    fn join_branches(&mut self, first: &Ty, next: &Ty, span: Span, context: &str) -> Ty {
        // Sibling expressions infer a common type; narrowing is checked at the destination.
        if *first == Ty::Void || *next == Ty::Void {
            return Ty::Void;
        }
        if !is_compatible(first, next, false) {
            self.expect_type(first, next, span, context);
        }
        join_types(first, next)
    }

    /// An event needs a function to call later. `on_click: save()` calls it now.
    fn expect_handler(&mut self, expected: &Ty, actual: &Ty, value: &Expr, context: &str) {
        let (Ty::Action(sent), ExprKind::Call { callee, args }) = (expected, &value.kind) else {
            return self.expect_type(expected, actual, value.span, context);
        };
        let own =
            matches!(&callee.kind, ExprKind::Ident(n) if self.current_view_methods.contains_key(n));
        if matches!(actual, Ty::Action(_) | Ty::Unknown) && !own {
            return self.expect_type(expected, actual, value.span, context);
        }
        let start = Span::new(value.span.start, value.span.start);
        let mut diag = Diagnostic::error(
            "E0304",
            "boundary",
            format!("The {context} needs a function, and this calls it while the view draws"),
            value.span,
        );
        diag = match &callee.kind {
            ExprKind::Ident(name) if args.is_empty() && sent.is_empty() => diag
                .with_hint(format!("Give the name without parentheses: {name}."))
                .with_fix(
                    format!("Write '{name}'"),
                    Span::new(callee.span.end, value.span.end),
                    "",
                ),
            _ => {
                let head = if sent.is_empty() {
                    "() => "
                } else {
                    "(value) => "
                };
                diag.with_hint(format!("Put '{head}' before the call, so it runs later."))
                    .with_fix(format!("Add '{head}'"), start, head)
            }
        };
        self.diagnostics.push(diag);
    }

    fn expect_type(&mut self, expected: &Ty, actual: &Ty, span: Span, context: &str) {
        if is_compatible(expected, actual, true) {
            return;
        }
        let mut diagnostic = Diagnostic::error(
            "E0111",
            "type",
            format!(
                "Type mismatch in {}: expected '{}', found '{}'",
                context,
                expected.display(),
                actual.display()
            ),
            span,
        );
        let quoted = self.texts.get(&span).filter(|_| expected.is_numeric());
        diagnostic = if let Some(text) = quoted {
            let number = text.trim();
            let fits = match expected {
                Ty::Int => number.parse::<i64>().is_ok(),
                _ => number.parse::<f64>().is_ok_and(f64::is_finite),
            };
            if fits {
                diagnostic
                    .with_hint(format!("A number goes without quotes: {number}."))
                    .with_fix("Remove the quotes", span, number)
            } else {
                diagnostic.with_hint(format!(
                    "Write a number, without quotes: {}.",
                    if *expected == Ty::Int { "2" } else { "2.5" }
                ))
            }
        } else if float_for_int(expected, actual) {
            diagnostic.with_hint(
                "This value is a Float, and '/' always gives a Float. Use floor(), ceil() or round() to get an Int, or declare Float.",
            )
        } else if let Some(hint) = conversion_hint(expected, actual) {
            diagnostic.with_hint(hint)
        } else {
            diagnostic.with_hint(format!(
                "Provide a value of type '{}' instead of '{}'.",
                expected.display(),
                actual.display()
            ))
        };
        self.diagnostics.push(diagnostic);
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
                    if !matches!(subj_ty, Ty::Enum(n, _) if n == enum_name) {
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
                            .with_hint(format!("Match arms must match '{}'.", subj_ty.display())),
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
                    .and_then(|ed| {
                        let v = ed.variants.iter().find(|v| v.name == *variant)?;
                        let te = v.payload.as_ref()?;
                        if ed.type_params.is_empty() {
                            Some(self.resolve_type(te))
                        } else {
                            let template = self.resolve_scoped(te, &ed.type_params);
                            let mut subst = HashMap::new();
                            if let Ty::Enum(_, subj_args) = subj_ty {
                                for (tp, arg) in ed.type_params.iter().zip(subj_args.iter()) {
                                    subst.insert(tp.name.clone(), arg.clone());
                                }
                            }
                            Some(template.substitute(&subst))
                        }
                    })
                    .unwrap_or(Ty::Unknown);
                env.insert(b.clone(), Binding::immutable(bty));
            }
            Pattern::Ident(b, _) => {
                env.insert(b.clone(), Binding::immutable(subj_ty.clone()));
            }
            _ => {}
        }
    }

    /// `<`, `<=`, `>` and `>=` compare two numbers or two texts. Anything else has no
    /// order that every target agrees on.
    fn check_order(&mut self, span: Span, left: (&Expr, &Ty), right: (&Expr, &Ty)) {
        let ((left, lt), (right, rt)) = (left, right);
        let has_order =
            |ty: &Ty| ty.is_numeric() || matches!(ty, Ty::Str | Ty::Unknown | Ty::Param(..));
        let same = lt.is_numeric() && rt.is_numeric() || is_compatible(lt, rt, false);
        if has_order(lt) && has_order(rt) && same {
            return;
        }
        let mut diagnostic = Diagnostic::error(
            "E0111",
            "type",
            format!(
                "Only two numbers or two texts have an order, found '{}' and '{}'",
                lt.display(),
                rt.display()
            ),
            span,
        );
        // 1 < n < 5
        if let ExprKind::Binary {
            op: BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq,
            right: middle,
            ..
        } = &left.kind
        {
            diagnostic =
                diagnostic.with_hint("Compare one pair at a time: low < value && value < high.");
            if let ExprKind::Ident(name) = &middle.kind {
                diagnostic = diagnostic.with_fix(
                    format!("Repeat '{name}' for the second comparison"),
                    middle.span,
                    format!("{name} && {name}"),
                );
            }
        } else if let Some(hint) = conversion_hint(rt, lt).or_else(|| conversion_hint(lt, rt)) {
            diagnostic = diagnostic.with_hint(hint);
        } else {
            let unordered = if has_order(lt) { right } else { left };
            diagnostic = diagnostic.with_hint(match &unordered.kind {
                ExprKind::Ident(name) => {
                    format!("Compare a number or a text of it, such as {name}.len() or a field.")
                }
                _ => "Compare a number or a text of each value.".to_owned(),
            });
        }
        self.diagnostics.push(diagnostic);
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

fn integer_literal(expr: &Expr) -> Option<i64> {
    match &expr.kind {
        ExprKind::Int(n) => Some(*n),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => integer_literal(expr)?.checked_neg(),
        _ => None,
    }
}

fn join_types(a: &Ty, b: &Ty) -> Ty {
    if *a == Ty::Unknown {
        b.clone()
    } else if *b == Ty::Unknown || a == b {
        a.clone()
    } else if a.is_numeric() && b.is_numeric() {
        Ty::Float
    } else {
        match (a, b) {
            (Ty::Result(ok1, err1), Ty::Result(ok2, err2)) => Ty::Result(
                Box::new(join_types(ok1, ok2)),
                Box::new(join_types(err1, err2)),
            ),
            (Ty::Option(t1), Ty::Option(t2)) => Ty::Option(Box::new(join_types(t1, t2))),
            (Ty::List(t1), Ty::List(t2)) => Ty::List(Box::new(join_types(t1, t2))),
            (Ty::Map(t1), Ty::Map(t2)) => Ty::Map(Box::new(join_types(t1, t2))),
            (Ty::Model(n, ts), Ty::Model(m, vs)) if n == m && ts.len() == vs.len() => Ty::Model(
                n.clone(),
                ts.iter().zip(vs).map(|(x, y)| join_types(x, y)).collect(),
            ),
            (Ty::Enum(n, ts), Ty::Enum(m, vs)) if n == m && ts.len() == vs.len() => Ty::Enum(
                n.clone(),
                ts.iter().zip(vs).map(|(x, y)| join_types(x, y)).collect(),
            ),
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

/// Why the last line of a function gives nothing back, and what to write.
fn missing_value_hint(body: &Block, expected: &Ty, name: &str) -> String {
    let ty = expected.display();
    match body.stmts.last() {
        Some(Stmt::Let { name: last, .. }) if last != "_" => {
            format!("The last line is the value of the function. Add '{last}' after the 'let'.")
        }
        Some(Stmt::Expr(Expr {
            kind: ExprKind::If { else_block: None, .. },
            ..
        })) => format!(
            "This 'if' gives nothing when its condition is false. Add 'else {{ ... }}' with a value of type '{ty}', or one on the last line."
        ),
        Some(Stmt::For { .. } | Stmt::While { .. }) => format!(
            "A loop gives no value. Write one of type '{ty}' on the line after it."
        ),
        _ => format!("Return a value of type '{ty}' at the end of '{name}'."),
    }
}

/// Names from other languages, mapped to the one spelling the reference teaches.
fn usual_method(method: &str) -> &'static str {
    match method {
        "length" | "size" | "count" => "len",
        "append" | "add" | "push_back" => "push",
        "lowercase" | "lower" | "toLower" | "downcase" => "to_lower",
        "uppercase" | "upper" | "toUpper" | "upcase" => "to_upper",
        "strip" => "trim",
        "startswith" | "hasPrefix" => "starts_with",
        "endswith" | "hasSuffix" => "ends_with",
        "substring" | "substr" => "slice",
        "str" | "toStr" => "to_string",
        "sort" | "sort_by" | "sortBy" => "sorted",
        "has" | "include" => "contains",
        "isEmpty" | "empty" => "is_empty",
        "size_hint" => "len",
        "forEach" | "each" => "map",
        "flatMap" => "flat_map",
        "distinct" | "uniq" => "unique",
        "head" => "first",
        "tail" => "skip",
        "delete" => "remove",
        "containsKey" | "has_key" => "has",
        _ => "",
    }
}

/// How to get from the type a value has to the one it needs, when there is a usual way.
fn conversion_hint(expected: &Ty, actual: &Ty) -> Option<String> {
    let fits = |inner: &Ty| {
        is_compatible(expected, inner, true) || *expected == Ty::Float && *inner == Ty::Int
    };
    let sample = |ty: &Ty| match ty {
        Ty::Int => "0",
        Ty::Float => "0.0",
        Ty::Str => "\"\"",
        Ty::Bool => "false",
        Ty::List(_) => "[]",
        _ => "other",
    };
    Some(match (expected, actual) {
        (Ty::Option(e), a) if is_compatible(e, a, true) => {
            "The value may be missing here, so wrap it: some(value).".into()
        }
        (Ty::Result(e, _), a) if is_compatible(e, a, true) => {
            "The function can fail, so say that it went well: ok(value).".into()
        }
        (_, Ty::Option(inner)) if fits(inner) && matches!(**inner, Ty::Model(..)) => format!(
            "The value may be missing. Look inside with 'if let some(value) = ... {{ }}', or say it in the type: {}.",
            actual.display()
        ),
        (_, Ty::Option(inner)) if fits(inner) => format!(
            "The value may be missing. Give a default with .unwrap_or({}), or look inside with 'if let some(value) = ... {{ }}'.",
            sample(inner)
        ),
        (_, Ty::Result(inner, _)) if fits(inner) => format!(
            "This can fail. Pass the error on with '?', give a default with .unwrap_or({}), or use 'match'.",
            sample(inner)
        ),
        (Ty::Str, Ty::Int | Ty::Float | Ty::Bool) => {
            "Turn it into text with .to_string(), or write it inside a text: \"{value}\".".into()
        }
        (Ty::Int, Ty::Str) => {
            "Read the number with text.parse_int(), which returns Option<Int>: text.parse_int().unwrap_or(0).".into()
        }
        (Ty::Float, Ty::Str) => {
            "Read the number with text.parse_float(), which returns Option<Float>: text.parse_float().unwrap_or(0.0).".into()
        }
        _ => return None,
    })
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
