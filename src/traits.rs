//! Trait default method synthesis and static monomorphization for trait-bounded generics.
//!
//! Runs immediately after type-checking so every backend (JS Web/Node/Edge/Mobile, WASM,
//! Native Rust, Zig, and Native C11) compiles trait methods and `<T: Trait>` generic calls
//! with zero runtime dispatch overhead.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::ast::{
    Block, CallArg, Expr, ExprKind, FnDecl, Item, MonoCallsMap, Program, Stmt, TemplatePart,
    TraitDecl, TraitImplDecl, TypeExpr,
};
use crate::span::Span;

const MAX_MONO_SPECIALIZATIONS: usize = 128;

/// Synthesize inherited default trait methods and monomorphize calls to trait-bounded
/// generic functions (`fn f<T: Printable>(x: T)`). Idempotent when called more than once.
pub fn expand(program: &mut Program) {
    let traits: HashMap<String, TraitDecl> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Trait(t) => Some((t.name.clone(), t.clone())),
            _ => None,
        })
        .collect();

    let trait_impls: Vec<TraitImplDecl> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::TraitImpl(ti) => Some(ti.clone()),
            _ => None,
        })
        .collect();

    let mut existing_fns: HashSet<String> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Fn(f) => Some(f.name.clone()),
            _ => None,
        })
        .collect();

    let trait_method_calls = program.trait_method_calls.clone();
    let mono_calls = program.mono_calls.clone();

    let mut generated: Vec<Item> = Vec::new();
    let mut worklist: VecDeque<(String, Vec<(String, String)>)> = VecDeque::new();

    // 1. Materialize inherited default trait methods for every `impl Trait for Type`.
    for ti in &trait_impls {
        let Some(tr) = traits.get(&ti.trait_name) else {
            continue;
        };
        let mut subst = HashMap::new();
        subst.insert("Self".to_string(), ti.target_name.clone());
        for tm in &tr.methods {
            let Some(default_body) = &tm.default_body else {
                continue;
            };
            let mangled = format!("__impl_{}__{}", ti.target_name, tm.name);
            if !existing_fns.insert(mangled.clone()) {
                continue;
            }
            let mut params = tm.params.clone();
            for p in &mut params {
                subst_type_expr(&mut p.ty, &subst);
            }
            let mut return_type = tm.return_type.clone();
            if let Some(rt) = &mut return_type {
                subst_type_expr(rt, &subst);
            }
            let mut body = default_body.clone();
            rewrite_block(
                &mut body,
                &subst,
                &trait_method_calls,
                &mono_calls,
                &mut worklist,
            );
            generated.push(Item::Fn(Box::new(FnDecl {
                type_params: Vec::new(),
                name: mangled,
                name_span: tm.name_span,
                params,
                return_type,
                uses: tm.uses.clone(),
                uses_span: tm.uses_span,
                header_end_span: tm.name_span,
                requires: Vec::new(),
                ensures: Vec::new(),
                body,
                extern_from: None,
                http_route: None,
                http_hook: None,
                middlewares: Vec::new(),
                schedule: None,
                rate_limit_rpm: None,
                cache_ttl_secs: None,
                worker_topic: None,
                worker_retries: None,
                impl_target: Some((ti.target_name.clone(), ti.target_span)),
                impl_trait: Some((ti.trait_name.clone(), ti.trait_span)),
                impl_method: Some(tm.name.clone()),
                has_self: tm.has_self,
                span: tm.span,
            })));
        }
    }

    // 2. Monomorphize concrete calls to trait-bounded generic functions.
    let generic_fns: HashMap<String, FnDecl> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Fn(f) if f.type_params.iter().any(|tp| !tp.bounds.is_empty()) => {
                Some((f.name.clone(), (**f).clone()))
            }
            _ => None,
        })
        .collect();

    let mut extra_impl_calls: Vec<(Span, (String, bool))> = Vec::new();
    for (call_span, (fn_name, subst_pairs)) in mono_calls.iter() {
        if subst_pairs.iter().any(|(_, ty)| ty.starts_with('$')) {
            continue;
        }
        let mono_name = mangle_mono(fn_name, subst_pairs);
        extra_impl_calls.push((*call_span, (mono_name, false)));
        worklist.push_back((fn_name.clone(), subst_pairs.clone()));
    }

    let mut mono_count = 0usize;
    while let Some((fn_name, subst_pairs)) = worklist.pop_front() {
        if mono_count >= MAX_MONO_SPECIALIZATIONS {
            break;
        }
        let mono_name = mangle_mono(&fn_name, &subst_pairs);
        if !existing_fns.insert(mono_name.clone()) {
            continue;
        }
        let Some(template) = generic_fns.get(&fn_name) else {
            continue;
        };
        mono_count += 1;
        let subst: HashMap<String, String> = subst_pairs.into_iter().collect();
        let mut specialized = template.clone();
        specialized.name = mono_name;
        specialized.type_params.clear();
        for p in &mut specialized.params {
            subst_type_expr(&mut p.ty, &subst);
        }
        if let Some(rt) = &mut specialized.return_type {
            subst_type_expr(rt, &subst);
        }
        rewrite_block(
            &mut specialized.body,
            &subst,
            &trait_method_calls,
            &mono_calls,
            &mut worklist,
        );
        generated.push(Item::Fn(Box::new(specialized)));
    }

    if !generated.is_empty() {
        program.items.extend(generated);
    }
    if !extra_impl_calls.is_empty() {
        let mut map = (*program.impl_calls).clone();
        for (span, target) in extra_impl_calls {
            map.insert(span, target);
        }
        program.impl_calls = map.into();
    }
}

/// Instantiate unconstrained functions only for native console programs. Reach
/// nested calls from actual entry points, never from tests or an unused template.
/// Keep the checked AST intact for JavaScript, diagnostics and fallback builds.
pub(crate) fn native_console(
    program: &Program,
) -> Result<std::borrow::Cow<'_, Program>, &'static str> {
    use std::borrow::Cow;
    if program.native_calls.is_empty()
        || program
            .items
            .iter()
            .any(|i| matches!(i, Item::View(_) | Item::Service(_)))
    {
        return Ok(Cow::Borrowed(program));
    }
    let templates: HashMap<_, _> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Fn(f)
                if !f.type_params.is_empty()
                    && f.type_params.iter().all(|p| p.bounds.is_empty()) =>
            {
                Some((f.name.as_str(), f))
            }
            _ => None,
        })
        .collect();
    let mut output = program.clone();
    let mut pending = VecDeque::new();
    let empty = HashMap::new();
    let calls = &program.native_calls;
    let methods = HashMap::new();
    output
        .items
        .retain(|i| !matches!(i, Item::Fn(f) if templates.contains_key(f.name.as_str())));
    for item in &mut output.items {
        if let Item::Fn(f) = item {
            rewrite_block(&mut f.body, &empty, &methods, calls, &mut pending);
        }
    }
    let mut seen = HashMap::new();
    while let Some((name, arguments)) = pending.pop_front() {
        let symbol = mangle_mono(&name, &arguments);
        if let Some(earlier) = seen.get(&symbol) {
            if earlier != &(name, arguments) {
                return Err("Ambiguous native specialization.");
            }
            continue;
        }
        if seen.len() == MAX_MONO_SPECIALIZATIONS
            || output
                .items
                .iter()
                .any(|i| matches!(i, Item::Fn(f) if f.name == symbol))
        {
            return Err("Too many native specializations or a conflicting generated name.");
        }
        let template = templates
            .get(name.as_str())
            .ok_or("Unknown generic function.")?;
        let subst: HashMap<_, _> = arguments.iter().cloned().collect();
        if template
            .type_params
            .iter()
            .any(|p| !subst.contains_key(&p.name))
        {
            return Err("Cannot infer all native type arguments.");
        }
        let mut f = (**template).clone();
        f.name = symbol.clone();
        f.type_params.clear();
        for p in &mut f.params {
            subst_type_expr(&mut p.ty, &subst);
        }
        if let Some(ret) = &mut f.return_type {
            subst_type_expr(ret, &subst);
        }
        rewrite_block(&mut f.body, &subst, &methods, calls, &mut pending);
        output.items.push(Item::Fn(f));
        seen.insert(symbol, (name, arguments));
    }
    crate::defaults::positional_calls(&mut output);
    Ok(Cow::Owned(output))
}

fn mangle_mono(fn_name: &str, subst_pairs: &[(String, String)]) -> String {
    let suffix: Vec<&str> = subst_pairs.iter().map(|(_, ty)| ty.as_str()).collect();
    format!("__mono_{fn_name}__{}", suffix.join("_"))
}

fn subst_type_expr(ty: &mut TypeExpr, subst: &HashMap<String, String>) {
    if let Some(concrete) = subst.get(&ty.name) {
        ty.name = concrete.clone();
    }
    for a in &mut ty.args {
        subst_type_expr(a, subst);
    }
}

fn rewrite_block(
    block: &mut Block,
    subst: &HashMap<String, String>,
    trait_method_calls: &HashMap<Span, (String, String, bool)>,
    mono_calls: &MonoCallsMap,
    worklist: &mut VecDeque<(String, Vec<(String, String)>)>,
) {
    for stmt in &mut block.stmts {
        match stmt {
            Stmt::Let { ty, value, .. } => {
                if let Some(t) = ty {
                    subst_type_expr(t, subst);
                }
                rewrite_expr(value, subst, trait_method_calls, mono_calls, worklist);
            }
            Stmt::Assign { target, value, .. } => {
                rewrite_expr(target, subst, trait_method_calls, mono_calls, worklist);
                rewrite_expr(value, subst, trait_method_calls, mono_calls, worklist);
            }
            Stmt::Expr(e) => rewrite_expr(e, subst, trait_method_calls, mono_calls, worklist),
            Stmt::Return { value: Some(v), .. } => {
                rewrite_expr(v, subst, trait_method_calls, mono_calls, worklist);
            }
            Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::While { cond, body, .. } => {
                rewrite_expr(cond, subst, trait_method_calls, mono_calls, worklist);
                rewrite_block(body, subst, trait_method_calls, mono_calls, worklist);
            }
            Stmt::For { iter, body, .. } => {
                rewrite_expr(iter, subst, trait_method_calls, mono_calls, worklist);
                rewrite_block(body, subst, trait_method_calls, mono_calls, worklist);
            }
            Stmt::Assert { cond, message, .. } => {
                rewrite_expr(cond, subst, trait_method_calls, mono_calls, worklist);
                if let Some(m) = message {
                    rewrite_expr(m, subst, trait_method_calls, mono_calls, worklist);
                }
            }
        }
    }
}

fn rewrite_expr(
    expr: &mut Expr,
    subst: &HashMap<String, String>,
    trait_method_calls: &HashMap<Span, (String, String, bool)>,
    mono_calls: &MonoCallsMap,
    worklist: &mut VecDeque<(String, Vec<(String, String)>)>,
) {
    match &mut expr.kind {
        ExprKind::Call { callee, args } => {
            for a in args.iter_mut() {
                rewrite_expr(
                    &mut a.value,
                    subst,
                    trait_method_calls,
                    mono_calls,
                    worklist,
                );
            }
            let callee_span = callee.span;
            if let Some((tparam, method, has_self)) = trait_method_calls.get(&callee_span).cloned()
            {
                if let Some(concrete) = subst.get(&tparam) {
                    let mangled = format!("__impl_{concrete}__{method}");
                    if has_self {
                        if let ExprKind::Field { object, .. } = &mut callee.kind {
                            rewrite_expr(object, subst, trait_method_calls, mono_calls, worklist);
                            let recv = (**object).clone();
                            let recv_span = recv.span;
                            args.insert(
                                0,
                                CallArg {
                                    name: None,
                                    name_span: None,
                                    value: recv,
                                    span: recv_span,
                                },
                            );
                        }
                    }
                    **callee = Expr {
                        kind: ExprKind::Ident(mangled),
                        span: callee_span,
                    };
                    return;
                }
            }
            if let Some((nested_fn, nested_subst)) = mono_calls.get(&callee_span) {
                let mut resolved = Vec::with_capacity(nested_subst.len());
                let mut all_concrete = true;
                for (np, nt) in nested_subst {
                    if let Some(outer_p) = nt.strip_prefix('$') {
                        if let Some(concrete) = subst.get(outer_p) {
                            resolved.push((np.clone(), concrete.clone()));
                        } else {
                            all_concrete = false;
                            break;
                        }
                    } else {
                        resolved.push((np.clone(), nt.clone()));
                    }
                }
                if all_concrete {
                    let target = mangle_mono(nested_fn, &resolved);
                    worklist.push_back((nested_fn.clone(), resolved));
                    **callee = Expr {
                        kind: ExprKind::Ident(target),
                        span: callee_span,
                    };
                    return;
                }
            }
            rewrite_expr(callee, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::Field { object, .. } => {
            rewrite_expr(object, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::Index { object, index } => {
            rewrite_expr(object, subst, trait_method_calls, mono_calls, worklist);
            rewrite_expr(index, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::Binary { left, right, .. } => {
            rewrite_expr(left, subst, trait_method_calls, mono_calls, worklist);
            rewrite_expr(right, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::Unary { expr: inner, .. } | ExprKind::Try(inner) => {
            rewrite_expr(inner, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::Optimistic(blk) => {
            rewrite_block(blk, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::List(items) => {
            for item in items {
                rewrite_expr(item, subst, trait_method_calls, mono_calls, worklist);
            }
        }
        ExprKind::Map(entries) => {
            for (k, v) in entries {
                rewrite_expr(k, subst, trait_method_calls, mono_calls, worklist);
                rewrite_expr(v, subst, trait_method_calls, mono_calls, worklist);
            }
        }
        ExprKind::Template(parts) => {
            for part in parts {
                if let TemplatePart::Expr(e) = part {
                    rewrite_expr(e, subst, trait_method_calls, mono_calls, worklist);
                }
            }
        }
        ExprKind::Lambda { body, .. } => {
            rewrite_expr(body, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::Block(blk) => {
            rewrite_block(blk, subst, trait_method_calls, mono_calls, worklist);
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            rewrite_expr(cond, subst, trait_method_calls, mono_calls, worklist);
            rewrite_block(then_block, subst, trait_method_calls, mono_calls, worklist);
            if let Some(eb) = else_block {
                rewrite_block(eb, subst, trait_method_calls, mono_calls, worklist);
            }
        }
        ExprKind::Match { subject, arms } => {
            rewrite_expr(subject, subst, trait_method_calls, mono_calls, worklist);
            for arm in arms {
                rewrite_expr(
                    &mut arm.body,
                    subst,
                    trait_method_calls,
                    mono_calls,
                    worklist,
                );
            }
        }
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Ident(_)
        | ExprKind::Bind(_) => {}
    }
}
