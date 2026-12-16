//! Generic `model Name<T>` and `enum Name<T>` monomorphization for the native C11 backend.
//!
//! Walks all concrete `TypeExpr` applications across the program, stamps out concrete
//! `ModelDecl` / `EnumDecl` specializations (e.g. `Page<User>` -> `Page__G__User`,
//! `Remote<List<User>>` -> `Remote__G__List_of_User`), and rewrites concrete `TypeExpr`
//! references so the C11 backend emits zero-overhead structs and tagged unions.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::ast::*;

const MAX_SPECIALIZATIONS: usize = 128;

pub(crate) fn mangle_type_expr(ty: &TypeExpr) -> String {
    if ty.args.is_empty() {
        return match ty.name.as_str() {
            "String" | "Id" => "Str".to_string(),
            other => other.to_string(),
        };
    }
    let inner: Vec<String> = ty.args.iter().map(mangle_type_expr).collect();
    match ty.name.as_str() {
        "List" => format!("List_of_{}", inner.join("_")),
        "Map" => format!(
            "Map_of_{}",
            inner.last().map(String::as_str).unwrap_or("Str")
        ),
        "Option" => format!("Opt_of_{}", inner.join("_")),
        "Result" => format!("Res_of_{}", inner.join("__")),
        base => format!("{base}__G__{}", inner.join("__")),
    }
}

pub(crate) fn specialize(
    program: &Program,
) -> (
    Program,
    HashMap<String, ModelDecl>,
    HashMap<String, EnumDecl>,
) {
    let mut gen_models: HashMap<String, ModelDecl> = HashMap::new();
    let mut gen_enums: HashMap<String, EnumDecl> = HashMap::new();

    for item in &program.items {
        match item {
            Item::Model(m) if !m.type_params.is_empty() => {
                gen_models.insert(m.name.clone(), m.clone());
            }
            Item::Enum(e) if !e.type_params.is_empty() => {
                gen_enums.insert(e.name.clone(), e.clone());
            }
            _ => {}
        }
    }

    if gen_models.is_empty() && gen_enums.is_empty() {
        return (program.clone(), gen_models, gen_enums);
    }

    let mut cloned = program.clone();
    let mut queue: VecDeque<TypeExpr> = VecDeque::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut concrete_models: Vec<ModelDecl> = Vec::new();
    let mut concrete_enums: Vec<EnumDecl> = Vec::new();

    // Seed worklist from all concrete declarations (functions, services, non-generic models/enums, consts).
    for item in &cloned.items {
        match item {
            Item::Model(m) if m.type_params.is_empty() => {
                for f in &m.fields {
                    collect_type_exprs(&f.ty, &mut queue);
                }
            }
            Item::Enum(e) if e.type_params.is_empty() => {
                for v in &e.variants {
                    if let Some(p) = &v.payload {
                        collect_type_exprs(p, &mut queue);
                    }
                }
            }
            Item::Service(s) => {
                for m in &s.methods {
                    collect_fn_types(m, &mut queue);
                }
            }
            Item::Fn(f) if f.type_params.is_empty() => {
                collect_fn_types(f, &mut queue);
            }
            Item::Const(c) => {
                if let Some(t) = &c.ty {
                    collect_type_exprs(t, &mut queue);
                }
            }
            _ => {}
        }
    }

    // Fixed-point monomorphization worklist.
    while let Some(ty) = queue.pop_front() {
        if ty.args.is_empty() {
            continue;
        }
        for arg in &ty.args {
            collect_type_exprs(arg, &mut queue);
        }
        let mangled = mangle_type_expr(&ty);
        if concrete_models.len() + concrete_enums.len() >= MAX_SPECIALIZATIONS
            || !seen.insert(mangled.clone())
        {
            continue;
        }
        if let Some(template) = gen_models.get(&ty.name) {
            if template.type_params.len() != ty.args.len() {
                continue;
            }
            let subst: HashMap<&str, &TypeExpr> = template
                .type_params
                .iter()
                .zip(ty.args.iter())
                .map(|(tp, arg)| (tp.name.as_str(), arg))
                .collect();
            let mut spec = template.clone();
            spec.name = mangled;
            spec.type_params.clear();
            for f in &mut spec.fields {
                f.ty = subst_type_expr(&f.ty, &subst);
                collect_type_exprs(&f.ty, &mut queue);
                rewrite_type_expr(&mut f.ty, &gen_models, &gen_enums);
            }
            concrete_models.push(spec);
        } else if let Some(template) = gen_enums.get(&ty.name) {
            if template.type_params.len() != ty.args.len() {
                continue;
            }
            let subst: HashMap<&str, &TypeExpr> = template
                .type_params
                .iter()
                .zip(ty.args.iter())
                .map(|(tp, arg)| (tp.name.as_str(), arg))
                .collect();
            let mut spec = template.clone();
            spec.name = mangled;
            spec.type_params.clear();
            for v in &mut spec.variants {
                if let Some(p) = &mut v.payload {
                    *p = subst_type_expr(p, &subst);
                    collect_type_exprs(p, &mut queue);
                    rewrite_type_expr(p, &gen_models, &gen_enums);
                }
            }
            concrete_enums.push(spec);
        }
    }

    // Rewrite concrete TypeExprs throughout cloned items and drop uninstantiated generic templates.
    cloned.items.retain(|item| match item {
        Item::Model(m) => m.type_params.is_empty(),
        Item::Enum(e) => e.type_params.is_empty(),
        _ => true,
    });
    for item in &mut cloned.items {
        rewrite_item(item, &gen_models, &gen_enums);
    }
    for e in concrete_enums {
        cloned.items.push(Item::Enum(e));
    }
    for m in concrete_models {
        cloned.items.push(Item::Model(m));
    }

    (cloned, gen_models, gen_enums)
}

fn collect_type_exprs(ty: &TypeExpr, out: &mut VecDeque<TypeExpr>) {
    if !ty.args.is_empty() {
        out.push_back(ty.clone());
    }
    for arg in &ty.args {
        collect_type_exprs(arg, out);
    }
}

fn collect_fn_types(f: &FnDecl, out: &mut VecDeque<TypeExpr>) {
    for p in &f.params {
        collect_type_exprs(&p.ty, out);
    }
    if let Some(r) = &f.return_type {
        collect_type_exprs(r, out);
    }
    collect_block_types(&f.body, out);
}

fn collect_block_types(b: &Block, out: &mut VecDeque<TypeExpr>) {
    for stmt in &b.stmts {
        match stmt {
            Stmt::Let { ty, value, .. } => {
                if let Some(t) = ty {
                    collect_type_exprs(t, out);
                }
                collect_expr_types(value, out);
            }
            Stmt::For { body, .. } | Stmt::While { body, .. } => collect_block_types(body, out),
            Stmt::Return { value: Some(v), .. } | Stmt::Expr(v) => collect_expr_types(v, out),
            _ => {}
        }
    }
}

fn collect_expr_types(e: &Expr, out: &mut VecDeque<TypeExpr>) {
    match &e.kind {
        ExprKind::Block(b) | ExprKind::Optimistic(b) => collect_block_types(b, out),
        ExprKind::If {
            then_block,
            else_block,
            ..
        } => {
            collect_block_types(then_block, out);
            if let Some(eb) = else_block {
                collect_block_types(eb, out);
            }
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                collect_expr_types(&arm.body, out);
            }
        }
        _ => {}
    }
}

fn subst_type_expr(ty: &TypeExpr, subst: &HashMap<&str, &TypeExpr>) -> TypeExpr {
    if ty.args.is_empty() {
        if let Some(rep) = subst.get(ty.name.as_str()) {
            return (*rep).clone();
        }
    }
    TypeExpr {
        name: ty.name.clone(),
        args: ty.args.iter().map(|a| subst_type_expr(a, subst)).collect(),
        span: ty.span,
    }
}

fn rewrite_type_expr(
    ty: &mut TypeExpr,
    gen_models: &HashMap<String, ModelDecl>,
    gen_enums: &HashMap<String, EnumDecl>,
) {
    if !ty.args.is_empty()
        && (gen_models.contains_key(&ty.name) || gen_enums.contains_key(&ty.name))
    {
        ty.name = mangle_type_expr(ty);
        ty.args.clear();
        return;
    }
    for arg in &mut ty.args {
        rewrite_type_expr(arg, gen_models, gen_enums);
    }
}

fn rewrite_item(
    item: &mut Item,
    gen_models: &HashMap<String, ModelDecl>,
    gen_enums: &HashMap<String, EnumDecl>,
) {
    match item {
        Item::Model(m) => {
            for f in &mut m.fields {
                rewrite_type_expr(&mut f.ty, gen_models, gen_enums);
            }
        }
        Item::Enum(e) => {
            for v in &mut e.variants {
                if let Some(p) = &mut v.payload {
                    rewrite_type_expr(p, gen_models, gen_enums);
                }
            }
        }
        Item::Service(s) => {
            for m in &mut s.methods {
                rewrite_fn(m, gen_models, gen_enums);
            }
        }
        Item::Fn(f) if f.type_params.is_empty() => {
            rewrite_fn(f, gen_models, gen_enums);
        }
        Item::Const(c) => {
            if let Some(t) = &mut c.ty {
                rewrite_type_expr(t, gen_models, gen_enums);
            }
        }
        _ => {}
    }
}

fn rewrite_fn(
    f: &mut FnDecl,
    gen_models: &HashMap<String, ModelDecl>,
    gen_enums: &HashMap<String, EnumDecl>,
) {
    for p in &mut f.params {
        rewrite_type_expr(&mut p.ty, gen_models, gen_enums);
    }
    if let Some(r) = &mut f.return_type {
        rewrite_type_expr(r, gen_models, gen_enums);
    }
    rewrite_block(&mut f.body, gen_models, gen_enums);
}

fn rewrite_block(
    b: &mut Block,
    gen_models: &HashMap<String, ModelDecl>,
    gen_enums: &HashMap<String, EnumDecl>,
) {
    for stmt in &mut b.stmts {
        match stmt {
            Stmt::Let { ty, value, .. } => {
                if let Some(t) = ty {
                    rewrite_type_expr(t, gen_models, gen_enums);
                }
                rewrite_expr(value, gen_models, gen_enums);
            }
            Stmt::For { body, .. } | Stmt::While { body, .. } => {
                rewrite_block(body, gen_models, gen_enums);
            }
            Stmt::Return { value: Some(v), .. } | Stmt::Expr(v) => {
                rewrite_expr(v, gen_models, gen_enums);
            }
            _ => {}
        }
    }
}

fn rewrite_expr(
    e: &mut Expr,
    gen_models: &HashMap<String, ModelDecl>,
    gen_enums: &HashMap<String, EnumDecl>,
) {
    match &mut e.kind {
        ExprKind::Block(b) | ExprKind::Optimistic(b) => rewrite_block(b, gen_models, gen_enums),
        ExprKind::If {
            then_block,
            else_block,
            ..
        } => {
            rewrite_block(then_block, gen_models, gen_enums);
            if let Some(eb) = else_block {
                rewrite_block(eb, gen_models, gen_enums);
            }
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                rewrite_expr(&mut arm.body, gen_models, gen_enums);
            }
        }
        _ => {}
    }
}
