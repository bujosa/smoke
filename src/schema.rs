//! JSON contracts shared by OpenAPI, agent tools and structured AI extraction.
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::ast::*;
use crate::json::Json;

const DEFS: &str = "#/$defs/";
const COMPONENTS: &str = "#/components/schemas/";

pub fn export_schema(file: &str, model: &str) -> Result<String, String> {
    let res = crate::analyze_file(file)?;
    if res.has_errors() {
        return Err(format!(
            "Cannot export schema. Run 'aether check {file}' to resolve compile errors."
        ));
    }
    Ok(ModelSchemas::new(&res.program).document(model)?.to_pretty())
}

/// References are kept symbolic, including for recursive model graphs.
#[derive(Default)]
pub struct ModelSchemas {
    definitions: BTreeMap<String, Json>,
}

impl ModelSchemas {
    pub fn new(program: &Program) -> Self {
        Self {
            definitions: definitions(program, &names(program), DEFS)
                .into_iter()
                .collect(),
        }
    }

    pub fn document(&self, root: &str) -> Result<Json, String> {
        if !self.definitions.contains_key(root) {
            return Err(format!(
                "Unknown model or enum '{}'. Available types: {}",
                root,
                self.definitions
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        // Only include reachable declarations. Never send unrelated models to a provider.
        let mut seen = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(name) = pending.pop() {
            if seen.insert(name) {
                collect_refs(&self.definitions[name], &mut pending);
            }
        }
        let defs = seen
            .into_iter()
            .map(|name| (name.to_owned(), self.definitions[name].clone()))
            .collect();
        Ok(Json::obj(vec![
            (
                "$schema",
                Json::s("https://json-schema.org/draft/2020-12/schema"),
            ),
            ("$ref", Json::s(format!("{DEFS}{root}"))),
            ("$defs", Json::Obj(defs)),
        ]))
    }
}

fn collect_refs<'a>(schema: &'a Json, pending: &mut Vec<&'a str>) {
    match schema {
        Json::Obj(fields) => {
            for (key, value) in fields {
                if let ("$ref", Json::Str(reference)) = (key.as_str(), value) {
                    if let Some(name) = reference.strip_prefix(DEFS) {
                        pending.push(name);
                    }
                }
                collect_refs(value, pending);
            }
        }
        Json::Arr(items) => {
            for item in items {
                collect_refs(item, pending);
            }
        }
        _ => {}
    }
}

// A dot cannot occur in a source identifier. Include arities for nested applications
// so e.g. Pair<A, B<C>> and Pair<A<B>, C> have distinct OpenAPI component names.
fn schema_key(ty: &TypeExpr) -> String {
    if ty.args.is_empty() {
        return ty.name.clone();
    }
    let args = ty.args.iter().map(schema_key).collect::<Vec<_>>().join(".");
    format!("{}.{}.{}", ty.name, ty.args.len(), args)
}

fn substitute_params(ty: &mut TypeExpr, type_params: &[TypeParam], args: &[TypeExpr]) {
    if let Some(i) = type_params.iter().position(|p| p.name == ty.name) {
        *ty = args[i].clone();
    } else {
        for arg in &mut ty.args {
            substitute_params(arg, type_params, args);
        }
    }
}

fn specializations(program: &Program) -> Vec<Item> {
    if !program.items.iter().any(|item| match item {
        Item::Model(m) => !m.type_params.is_empty(),
        Item::Enum(e) => !e.type_params.is_empty(),
        _ => false,
    }) {
        return Vec::new();
    }
    let mut model_templates = BTreeMap::new();
    let mut enum_templates = BTreeMap::new();
    let mut pending = Vec::new();
    for item in &program.items {
        match item {
            Item::Model(m) if !m.type_params.is_empty() => {
                model_templates.insert(m.name.as_str(), m);
            }
            Item::Enum(e) if !e.type_params.is_empty() => {
                enum_templates.insert(e.name.as_str(), e);
            }
            Item::Model(m) => pending.extend(m.fields.iter().map(|f| f.ty.clone())),
            Item::Enum(e) => pending.extend(e.variants.iter().filter_map(|v| v.payload.clone())),
            Item::Service(s) => {
                for method in &s.methods {
                    pending.extend(method.params.iter().map(|p| p.ty.clone()));
                    pending.extend(method.return_type.clone());
                }
            }
            _ => {}
        }
    }
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    while let Some(ty) = pending.pop() {
        let key = schema_key(&ty);
        if key.len() > 1024 || !seen.insert(key.clone()) {
            continue;
        }
        pending.extend(ty.args.iter().cloned());
        if let Some(model) = model_templates.get(ty.name.as_str()).copied() {
            if model.type_params.len() != ty.args.len() || items.len() >= 512 {
                continue;
            }
            let mut concrete = model.clone();
            concrete.name = key;
            concrete.type_params.clear();
            for field in &mut concrete.fields {
                substitute_params(&mut field.ty, &model.type_params, &ty.args);
                pending.push(field.ty.clone());
            }
            items.push(Item::Model(concrete));
        } else if let Some(en) = enum_templates.get(ty.name.as_str()).copied() {
            if en.type_params.len() != ty.args.len() || items.len() >= 512 {
                continue;
            }
            let mut concrete = en.clone();
            concrete.name = key;
            concrete.type_params.clear();
            for variant in &mut concrete.variants {
                if let Some(p) = &mut variant.payload {
                    substitute_params(p, &en.type_params, &ty.args);
                    pending.push(p.clone());
                }
            }
            items.push(Item::Enum(concrete));
        }
    }
    items
}

pub(crate) fn names(program: &Program) -> HashSet<String> {
    program
        .items
        .iter()
        .chain(specializations(program).iter())
        .filter_map(|item| match item {
            Item::Model(m) if m.type_params.is_empty() => Some(m.name.clone()),
            Item::Enum(e) if e.type_params.is_empty() => Some(e.name.clone()),
            _ => None,
        })
        .collect()
}

pub(crate) fn components(program: &Program, known: &HashSet<String>) -> Vec<(String, Json)> {
    definitions(program, known, COMPONENTS)
}

pub(crate) fn type_to_schema(ty: &TypeExpr, known: &HashSet<String>) -> Json {
    schema(ty, known, COMPONENTS)
}

fn scalar(name: &str) -> Json {
    Json::obj(vec![("type", Json::s(name))])
}

fn tagged(tag: &str, key: &str, value: Json) -> Json {
    Json::obj(vec![
        ("type", Json::s("object")),
        (
            "properties",
            Json::obj(vec![
                ("_tag", Json::obj(vec![("const", Json::s(tag))])),
                (key, value),
            ]),
        ),
        ("required", Json::Arr(vec![Json::s("_tag"), Json::s(key)])),
    ])
}

fn schema(ty: &TypeExpr, known: &HashSet<String>, prefix: &str) -> Json {
    let inner = |arg: Option<&TypeExpr>| {
        arg.map(|t| schema(t, known, prefix))
            .unwrap_or_else(|| Json::obj(vec![]))
    };
    match ty.name.as_str() {
        "String" | "Id" => scalar("string"),
        "Int" => scalar("integer"),
        "Float" => scalar("number"),
        "Bool" => scalar("boolean"),
        "Void" => scalar("null"),
        "List" => Json::obj(vec![
            ("type", Json::s("array")),
            ("items", inner(ty.args.first())),
        ]),
        "Map" => Json::obj(vec![
            ("type", Json::s("object")),
            ("additionalProperties", inner(ty.args.last())),
        ]),
        "Option" => Json::obj(vec![(
            "anyOf",
            Json::Arr(vec![inner(ty.args.first()), scalar("null")]),
        )]),
        "Result" => Json::obj(vec![(
            "oneOf",
            Json::Arr(vec![
                tagged("Ok", "value", inner(ty.args.first())),
                tagged("Err", "error", inner(ty.args.get(1))),
            ]),
        )]),
        _ if known.contains(&schema_key(ty)) => {
            let name = schema_key(ty);
            Json::obj(vec![("$ref", Json::s(format!("{prefix}{name}")))])
        }
        _ => Json::obj(vec![]),
    }
}

fn field_schema(field: &ModelField, known: &HashSet<String>, prefix: &str) -> Json {
    let mut prop = schema(&field.ty, known, prefix);
    let Json::Obj(pairs) = &mut prop else {
        return prop;
    };
    if field.secret {
        pairs.push(("writeOnly".into(), Json::Bool(true)));
    }
    if field.immutable {
        pairs.push(("readOnly".into(), Json::Bool(true)));
    }
    if let (COMPONENTS, Some(fk)) = (prefix, &field.foreign_key) {
        pairs.push((
            "x-aether-ref".into(),
            Json::s(format!("{} ({})", fk.target_model, fk.on_delete.as_str())),
        ));
    }
    if let Some(expr) = &field.constraint {
        let mut rules = Vec::new();
        if !bounds(field, expr, &mut rules) {
            pairs.push(("x-aether-runtime-check".into(), Json::Bool(true)));
        }
        // Preserve every conjunct without duplicate JSON keys.
        let mut extra = Vec::new();
        for (key, value) in rules {
            if pairs.iter().any(|(k, _)| k == key) {
                extra.push(Json::obj(vec![(key, value)]));
            } else {
                pairs.push((key.into(), value));
            }
        }
        if !extra.is_empty() {
            pairs.push(("allOf".into(), Json::Arr(extra)));
        }
    }
    prop
}

fn definitions(program: &Program, known: &HashSet<String>, prefix: &str) -> Vec<(String, Json)> {
    let mut defs = Vec::new();
    for item in program.items.iter().chain(specializations(program).iter()) {
        match item {
            Item::Model(m) if m.type_params.is_empty() => {
                let mut props = Vec::new();
                let mut required = Vec::new();
                for field in &m.fields {
                    props.push((field.name.clone(), field_schema(field, known, prefix)));
                    if field.ty.name != "Option" && field.default.is_none() {
                        required.push(Json::s(&field.name));
                    }
                }
                let mut fields = vec![
                    ("type", Json::s("object")),
                    ("properties", Json::Obj(props)),
                ];
                if let Some(db) = &m.db {
                    fields.push(("x-smoke-db", Json::s(db)));
                }
                if let Some(tbl) = &m.table {
                    fields.push(("x-smoke-table", Json::s(tbl)));
                }
                if m.timestamps {
                    fields.push(("x-smoke-timestamps", Json::Bool(true)));
                }
                if m.soft_delete {
                    fields.push(("x-smoke-soft-delete", Json::Bool(true)));
                }
                if !required.is_empty() {
                    fields.push(("required", Json::Arr(required)));
                }
                defs.push((m.name.clone(), Json::obj(fields)));
            }
            Item::Enum(e) if e.type_params.is_empty() => {
                // Unit variants are strings even when other variants carry payloads.
                let mut choices = Vec::new();
                let mut units = Vec::new();
                for variant in &e.variants {
                    if let Some(ty) = &variant.payload {
                        choices.push(tagged(&variant.name, "value", schema(ty, known, prefix)));
                    } else {
                        units.push(Json::s(&variant.name));
                    }
                }
                if !units.is_empty() {
                    choices.insert(
                        0,
                        Json::obj(vec![
                            ("type", Json::s("string")),
                            ("enum", Json::Arr(units)),
                        ]),
                    );
                }
                let value = match choices.len() {
                    0 => Json::Bool(false), // No value can inhabit an empty enum.
                    1 => choices.pop().unwrap(),
                    _ => Json::obj(vec![("oneOf", Json::Arr(choices))]),
                };
                defs.push((e.name.clone(), value));
            }
            _ => {}
        }
    }
    defs
}

fn number(expr: &Expr) -> Option<Json> {
    match &expr.kind {
        ExprKind::Int(n) => Some(Json::Num(*n)),
        ExprKind::Float(n) if n.is_finite() => Some(Json::Float(*n)),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => match number(expr)? {
            Json::Num(n) => n.checked_neg().map(Json::Num),
            Json::Float(n) => Some(Json::Float(-n)),
            _ => None,
        },
        _ => None,
    }
}

// Project only necessary conditions. Arbitrary expressions stay in the runtime decoder.
fn bounds(field: &ModelField, expr: &Expr, out: &mut Vec<(&'static str, Json)>) -> bool {
    use BinaryOp::*;
    let ExprKind::Binary { left, op, right } = &expr.kind else {
        return false;
    };
    if *op == And {
        let a = bounds(field, left, out);
        let b = bounds(field, right, out);
        return a && b;
    }
    let (subject, op, value) = if let Some(n) = number(right) {
        (left, *op, n)
    } else if let Some(n) = number(left) {
        (
            right,
            match op {
                Lt => Gt,
                LtEq => GtEq,
                Gt => Lt,
                GtEq => LtEq,
                other => *other,
            },
            n,
        )
    } else {
        return false;
    };
    let is_field = |e: &Expr| matches!(&e.kind, ExprKind::Ident(n) if n == &field.name);
    if is_field(subject) && matches!(field.ty.name.as_str(), "Int" | "Float") {
        let key = match op {
            GtEq => "minimum",
            Gt => "exclusiveMinimum",
            LtEq => "maximum",
            Lt => "exclusiveMaximum",
            Eq => "const",
            _ => return false,
        };
        out.push((key, value));
        return true;
    }
    let ExprKind::Call { callee, args } = &subject.kind else {
        return false;
    };
    match (&callee.kind, args.as_slice()) {
        (ExprKind::Ident(n), [arg]) if n == "len" && is_field(&arg.value) => {}
        (ExprKind::Field { object, field }, []) if field == "len" && is_field(object) => {}
        _ => return false,
    }
    let Json::Num(n) = value else { return false };
    let (min, max) = match op {
        GtEq => (Some(n), None),
        Gt => (n.checked_add(1), None),
        LtEq => (None, Some(n)),
        Lt => (None, n.checked_sub(1)),
        Eq => (Some(n), Some(n)),
        _ => return false,
    };
    let (lo, hi) = match field.ty.name.as_str() {
        "List" => ("minItems", "maxItems"),
        "String" | "Id" => ("minLength", "maxLength"),
        _ => return false,
    };
    if min.is_none() && max.is_none() || max.is_some_and(|n| n < 0) {
        return false;
    }
    // JS len counts UTF-16 units. JSON Schema counts Unicode code points.
    // Use necessary bounds so astral characters never reject valid input.
    let string = lo == "minLength";
    if let Some(n) = min.filter(|n| *n > 0) {
        out.push((lo, Json::Num(if string { n / 2 + n % 2 } else { n })));
    }
    if let Some(n) = max {
        out.push((hi, Json::Num(n)));
    }
    !(string && (min.is_some_and(|n| n > 1) || max.is_some_and(|n| n > 0)))
}
