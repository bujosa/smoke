//! Zero-dependency OpenAPI 3.1.0 generator (`aether openapi` + `GET /_aether/openapi.json`).
//!
//! Derives JSON Schemas directly from Aether `model` / `enum` ASTs and emits operations
//! for every declarative HTTP route (`@get`/`@post`/`@put`/`@patch`/`@delete`) and RPC endpoint.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ast::*;
use crate::checker::route_param_names;
use crate::json::Json;

pub fn build_openapi_json(program: &Program) -> String {
    build_openapi_value(program).to_pretty()
}

pub fn build_openapi_compact_json(program: &Program) -> String {
    build_openapi_value(program).to_compact()
}

fn app_title(program: &Program) -> String {
    for item in &program.items {
        if let Item::View(v) = item {
            for node in &v.render {
                if let UiNode::Element { tag, props, .. } = node {
                    if tag == "Page" {
                        if let Some(p) = props.iter().find(|p| p.name.as_deref() == Some("title")) {
                            if let ExprKind::Str(s) = &p.value.kind {
                                if !s.trim().is_empty() {
                                    return s.trim().to_string();
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for item in &program.items {
        if let Item::Service(s) = item {
            return format!("{} API", s.name);
        }
    }
    "Aether API".to_string()
}

fn type_to_schema(ty: &TypeExpr, known_schemas: &HashSet<String>) -> Json {
    match ty.name.as_str() {
        "String" | "Id" => Json::obj(vec![("type", Json::s("string"))]),
        "Int" => Json::obj(vec![("type", Json::s("integer"))]),
        "Float" => Json::obj(vec![("type", Json::s("number"))]),
        "Bool" => Json::obj(vec![("type", Json::s("boolean"))]),
        "Void" => Json::obj(vec![("type", Json::s("null"))]),
        "List" => {
            let item = ty
                .args
                .first()
                .map(|a| type_to_schema(a, known_schemas))
                .unwrap_or_else(|| Json::obj(vec![]));
            Json::obj(vec![("type", Json::s("array")), ("items", item)])
        }
        "Option" => {
            let inner = ty
                .args
                .first()
                .map(|a| type_to_schema(a, known_schemas))
                .unwrap_or_else(|| Json::obj(vec![]));
            Json::obj(vec![(
                "anyOf",
                Json::Arr(vec![inner, Json::obj(vec![("type", Json::s("null"))])]),
            )])
        }
        "Map" => {
            let val = ty
                .args
                .first()
                .map(|a| type_to_schema(a, known_schemas))
                .unwrap_or_else(|| Json::obj(vec![]));
            Json::obj(vec![
                ("type", Json::s("object")),
                ("additionalProperties", val),
            ])
        }
        "Result" => ty
            .args
            .first()
            .map(|a| type_to_schema(a, known_schemas))
            .unwrap_or_else(|| Json::obj(vec![])),
        other => {
            if known_schemas.contains(other) {
                Json::obj(vec![("$ref", Json::s(format!("#/components/schemas/{}", other)))])
            } else {
                Json::obj(vec![("type", Json::s("object"))])
            }
        }
    }
}

fn is_scalar_type_name(name: &str) -> bool {
    matches!(name, "String" | "Id" | "Int" | "Float" | "Bool")
}

fn to_openapi_path(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            if let Some(name) = seg.strip_prefix(':') {
                format!("{{{}}}", name)
            } else {
                seg.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub fn build_openapi_value(program: &Program) -> Json {
    let mut known_schemas: HashSet<String> = HashSet::new();
    for item in &program.items {
        match item {
            Item::Model(m) => {
                known_schemas.insert(m.name.clone());
            }
            Item::Enum(e) => {
                known_schemas.insert(e.name.clone());
            }
            _ => {}
        }
    }

    // Build components.schemas
    let mut schemas: Vec<(String, Json)> = Vec::new();
    for item in &program.items {
        match item {
            Item::Model(m) => {
                let mut props: Vec<(String, Json)> = Vec::new();
                let mut required: Vec<Json> = Vec::new();
                for f in &m.fields {
                    let mut schema = type_to_schema(&f.ty, &known_schemas);
                    if let Some(fk) = &f.foreign_key {
                        if let Json::Obj(ref mut pairs) = schema {
                            pairs.push((
                                "x-aether-ref".to_string(),
                                Json::s(format!("{} ({})", fk.target_model, fk.on_delete.as_str())),
                            ));
                        }
                    }
                    props.push((f.name.clone(), schema));
                    if f.ty.name != "Option" && f.default.is_none() {
                        required.push(Json::s(&f.name));
                    }
                }
                let mut obj_fields = vec![
                    ("type".to_string(), Json::s("object")),
                    ("properties".to_string(), Json::Obj(props)),
                ];
                if !required.is_empty() {
                    obj_fields.push(("required".to_string(), Json::Arr(required)));
                }
                schemas.push((m.name.clone(), Json::Obj(obj_fields)));
            }
            Item::Enum(e) => {
                let unit_only = e.variants.iter().all(|v| v.payload.is_none());
                if unit_only {
                    schemas.push((
                        e.name.clone(),
                        Json::obj(vec![
                            ("type", Json::s("string")),
                            (
                                "enum",
                                Json::Arr(e.variants.iter().map(|v| Json::s(&v.name)).collect()),
                            ),
                        ]),
                    ));
                } else {
                    let alts: Vec<Json> = e
                        .variants
                        .iter()
                        .map(|v| match &v.payload {
                            None => Json::obj(vec![
                                ("type", Json::s("object")),
                                (
                                    "properties",
                                    Json::obj(vec![(
                                        "_tag",
                                        Json::obj(vec![
                                            ("type", Json::s("string")),
                                            ("const", Json::s(&v.name)),
                                        ]),
                                    )]),
                                ),
                                ("required", Json::Arr(vec![Json::s("_tag")])),
                            ]),
                            Some(payload_ty) => Json::obj(vec![
                                ("type", Json::s("object")),
                                (
                                    "properties",
                                    Json::obj(vec![
                                        (
                                            "_tag",
                                            Json::obj(vec![
                                                ("type", Json::s("string")),
                                                ("const", Json::s(&v.name)),
                                            ]),
                                        ),
                                        ("value", type_to_schema(payload_ty, &known_schemas)),
                                    ]),
                                ),
                                ("required", Json::Arr(vec![Json::s("_tag"), Json::s("value")])),
                            ]),
                        })
                        .collect();
                    schemas.push((e.name.clone(), Json::obj(vec![("oneOf", Json::Arr(alts))])));
                }
            }
            _ => {}
        }
    }
    schemas.push((
        "ErrorResponse".to_string(),
        Json::obj(vec![
            ("type", Json::s("object")),
            (
                "properties",
                Json::obj(vec![("error", Json::obj(vec![("type", Json::s("string"))]))]),
            ),
            ("required", Json::Arr(vec![Json::s("error")])),
        ]),
    ));

    // Group operations by path (BTreeMap for deterministic output)
    let mut path_ops: BTreeMap<String, Vec<(String, Json)>> = BTreeMap::new();

    for item in &program.items {
        let Item::Service(s) = item else { continue };
        for m in &s.methods {
            let needs_admin = m.uses.iter().any(|u| u.name == "auth.admin");
            let needs_user = needs_admin || m.uses.iter().any(|u| u.name == "auth.user");
            let uses_arr = Json::Arr(m.uses.iter().map(|u| Json::s(&u.name)).collect());

            // 1. Declarative REST/Webhook HTTP Route (if annotated)
            if let Some(hr) = &m.http_route {
                let oa_path = to_openapi_path(&hr.path);
                let path_params = route_param_names(&hr.path);
                let path_set: HashSet<&str> = path_params.iter().map(|x| x.as_str()).collect();
                let non_path: Vec<&Param> = m
                    .params
                    .iter()
                    .filter(|p| !path_set.contains(p.name.as_str()))
                    .collect();
                let has_body_method = matches!(hr.method.as_str(), "POST" | "PUT" | "PATCH");

                let mut params_json: Vec<Json> = Vec::new();
                for p in &m.params {
                    if path_set.contains(p.name.as_str()) {
                        params_json.push(Json::obj(vec![
                            ("name", Json::s(&p.name)),
                            ("in", Json::s("path")),
                            ("required", Json::Bool(true)),
                            ("schema", type_to_schema(&p.ty, &known_schemas)),
                        ]));
                    } else if !has_body_method {
                        params_json.push(Json::obj(vec![
                            ("name", Json::s(&p.name)),
                            ("in", Json::s("query")),
                            ("required", Json::Bool(p.ty.name != "Option")),
                            ("schema", type_to_schema(&p.ty, &known_schemas)),
                        ]));
                    }
                }

                let mut op_fields: Vec<(String, Json)> = vec![
                    ("operationId".to_string(), Json::s(format!("{}.{}", s.name, m.name))),
                    ("tags".to_string(), Json::Arr(vec![Json::s(&s.name)])),
                    (
                        "summary".to_string(),
                        Json::s(format!("{} {}", hr.method, hr.path)),
                    ),
                ];
                if !params_json.is_empty() {
                    op_fields.push(("parameters".to_string(), Json::Arr(params_json)));
                }
                if has_body_method && !non_path.is_empty() {
                    let raw_body_only = non_path.len() == 1
                        && non_path[0].name == "body"
                        && non_path[0].ty.name == "String";
                    let single_complex = non_path.len() == 1
                        && !is_scalar_type_name(&non_path[0].ty.name)
                        && !(non_path[0].ty.name == "Option"
                            && non_path[0]
                                .ty
                                .args
                                .first()
                                .map_or(false, |t| is_scalar_type_name(&t.name)));
                    let req_body = if raw_body_only {
                        Json::obj(vec![
                            ("required", Json::Bool(true)),
                            (
                                "content",
                                Json::obj(vec![(
                                    "text/plain",
                                    Json::obj(vec![(
                                        "schema",
                                        Json::obj(vec![("type", Json::s("string"))]),
                                    )]),
                                )]),
                            ),
                        ])
                    } else if single_complex {
                        Json::obj(vec![
                            ("required", Json::Bool(true)),
                            (
                                "content",
                                Json::obj(vec![(
                                    "application/json",
                                    Json::obj(vec![(
                                        "schema",
                                        type_to_schema(&non_path[0].ty, &known_schemas),
                                    )]),
                                )]),
                            ),
                        ])
                    } else {
                        let mut bprops = Vec::new();
                        let mut breq = Vec::new();
                        for p in &non_path {
                            bprops.push((p.name.clone(), type_to_schema(&p.ty, &known_schemas)));
                            if p.ty.name != "Option" {
                                breq.push(Json::s(&p.name));
                            }
                        }
                        let mut bschema = vec![
                            ("type".to_string(), Json::s("object")),
                            ("properties".to_string(), Json::Obj(bprops)),
                        ];
                        if !breq.is_empty() {
                            bschema.push(("required".to_string(), Json::Arr(breq)));
                        }
                        Json::obj(vec![
                            ("required", Json::Bool(true)),
                            (
                                "content",
                                Json::obj(vec![(
                                    "application/json",
                                    Json::obj(vec![("schema", Json::Obj(bschema))]),
                                )]),
                            ),
                        ])
                    };
                    op_fields.push(("requestBody".to_string(), req_body));
                }

                if needs_user {
                    op_fields.push((
                        "security".to_string(),
                        Json::Arr(vec![Json::obj(vec![("BearerAuth", Json::Arr(vec![]))])]),
                    ));
                }

                let ok_schema = m
                    .return_type
                    .as_ref()
                    .map(|t| type_to_schema(t, &known_schemas))
                    .unwrap_or_else(|| Json::obj(vec![("type", Json::s("null"))]));
                let err_ref = Json::obj(vec![("$ref", Json::s("#/components/schemas/ErrorResponse"))]);
                let mut responses = vec![
                    (
                        "200".to_string(),
                        Json::obj(vec![
                            ("description", Json::s("Success")),
                            (
                                "content",
                                Json::obj(vec![(
                                    "application/json",
                                    Json::obj(vec![("schema", ok_schema)]),
                                )]),
                            ),
                        ]),
                    ),
                    (
                        "400".to_string(),
                        Json::obj(vec![
                            ("description", Json::s("Bad Request / Validation Error")),
                            (
                                "content",
                                Json::obj(vec![(
                                    "application/json",
                                    Json::obj(vec![("schema", err_ref.clone())]),
                                )]),
                            ),
                        ]),
                    ),
                ];
                if needs_user {
                    responses.push((
                        "401".to_string(),
                        Json::obj(vec![("description", Json::s("Unauthorized (missing/invalid Bearer token)"))]),
                    ));
                }
                if needs_admin {
                    responses.push((
                        "403".to_string(),
                        Json::obj(vec![("description", Json::s("Forbidden (requires admin role)"))]),
                    ));
                }
                if m.rate_limit_rpm.is_some() {
                    responses.push((
                        "429".to_string(),
                        Json::obj(vec![("description", Json::s("Too Many Requests"))]),
                    ));
                }
                op_fields.push(("responses".to_string(), Json::Obj(responses)));
                op_fields.push(("x-aether-uses".to_string(), uses_arr.clone()));
                if let Some((rpm, _)) = m.rate_limit_rpm {
                    op_fields.push(("x-aether-rate-limit-rpm".to_string(), Json::Num(rpm)));
                }
                if let Some((ttl, _)) = m.cache_ttl_secs {
                    op_fields.push(("x-aether-cache-ttl".to_string(), Json::Num(ttl)));
                }

                path_ops
                    .entry(oa_path)
                    .or_default()
                    .push((hr.method.to_lowercase(), Json::Obj(op_fields)));
            }

            // 2. Typed RPC Endpoint
            let rpc_path = format!("/_aether/rpc/{}/{}", s.name, m.name);
            let args_items: Vec<Json> = m
                .params
                .iter()
                .map(|p| type_to_schema(&p.ty, &known_schemas))
                .collect();
            let mut rpc_fields: Vec<(String, Json)> = vec![
                ("operationId".to_string(), Json::s(format!("rpc.{}.{}", s.name, m.name))),
                ("tags".to_string(), Json::Arr(vec![Json::s(format!("RPC: {}", s.name))])),
                (
                    "summary".to_string(),
                    Json::s(format!(
                        "{}.{}({})",
                        s.name,
                        m.name,
                        m.params
                            .iter()
                            .map(|p| format!("{}: {}", p.name, p.ty.display()))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                ),
                (
                    "requestBody".to_string(),
                    Json::obj(vec![
                        ("required", Json::Bool(true)),
                        (
                            "content",
                            Json::obj(vec![(
                                "application/json",
                                Json::obj(vec![(
                                    "schema",
                                    Json::obj(vec![
                                        ("type", Json::s("object")),
                                        (
                                            "properties",
                                            Json::obj(vec![(
                                                "args",
                                                Json::obj(vec![
                                                    ("type", Json::s("array")),
                                                    ("prefixItems", Json::Arr(args_items)),
                                                ]),
                                            )]),
                                        ),
                                        ("required", Json::Arr(vec![Json::s("args")])),
                                    ]),
                                )]),
                            )]),
                        ),
                    ]),
                ),
                (
                    "responses".to_string(),
                    Json::obj(vec![(
                        "200",
                        Json::obj(vec![("description", Json::s("RPC result envelope { result }"))]),
                    )]),
                ),
                ("x-aether-uses".to_string(), uses_arr),
            ];
            if needs_user {
                rpc_fields.push((
                    "security".to_string(),
                    Json::Arr(vec![Json::obj(vec![("BearerAuth", Json::Arr(vec![]))])]),
                ));
            }
            if let Some((rpm, _)) = m.rate_limit_rpm {
                rpc_fields.push(("x-aether-rate-limit-rpm".to_string(), Json::Num(rpm)));
            }
            if let Some((ttl, _)) = m.cache_ttl_secs {
                rpc_fields.push(("x-aether-cache-ttl".to_string(), Json::Num(ttl)));
            }
            path_ops
                .entry(rpc_path)
                .or_default()
                .push(("post".to_string(), Json::Obj(rpc_fields)));
        }
    }

    let paths_obj: Vec<(String, Json)> = path_ops
        .into_iter()
        .map(|(p, ops)| (p, Json::Obj(ops)))
        .collect();

    let _unused: HashMap<String, String> = HashMap::new();
    Json::obj(vec![
        ("openapi", Json::s("3.1.0")),
        (
            "info",
            Json::obj(vec![
                ("title", Json::s(app_title(program))),
                ("version", Json::s("1.0.0")),
                (
                    "description",
                    Json::s("Auto-generated by Aether Compiler v0.8.0"),
                ),
            ]),
        ),
        ("paths", Json::Obj(paths_obj)),
        (
            "components",
            Json::obj(vec![
                (
                    "securitySchemes",
                    Json::obj(vec![(
                        "BearerAuth",
                        Json::obj(vec![
                            ("type", Json::s("http")),
                            ("scheme", Json::s("bearer")),
                            ("bearerFormat", Json::s("Aether-HMAC")),
                        ]),
                    )]),
                ),
                ("schemas", Json::Obj(schemas)),
            ]),
        ),
    ])
}
