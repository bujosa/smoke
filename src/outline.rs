//! AI-Agent-First Semantic Outline (`aether outline --json`).
//! Produces a token-compact map of an Aether file so AI agents can understand
//! models, RPC endpoints, views, effects, contracts, and target placement
//! without reading implementation bodies.

use crate::ast::*;
use crate::checker::{effect_realm, EffectRealm};
use crate::json::Json;
use crate::span::SourceFile;

pub fn build_outline_json(program: &Program, file: &SourceFile) -> String {
    let mut models = Vec::new();
    let mut enums = Vec::new();
    let mut services = Vec::new();
    let mut views = Vec::new();
    let mut functions = Vec::new();
    let mut routes = Vec::new();
    let mut tests = Vec::new();

    for item in &program.items {
        match item {
            Item::Import(_) => {}
            Item::Model(m) => {
                let start = file.line_col(m.span.start).line;
                let end = file.line_col(m.span.end).line;
                let fields = m
                    .fields
                    .iter()
                    .map(|f| {
                        Json::obj(vec![
                            ("name", Json::s(&f.name)),
                            ("type", Json::s(f.ty.display())),
                            ("has_constraint", Json::Bool(f.constraint.is_some())),
                            ("has_default", Json::Bool(f.default.is_some())),
                        ])
                    })
                    .collect();
                models.push(Json::obj(vec![
                    ("name", Json::s(&m.name)),
                    ("target", Json::s("shared")),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                    ("fields", Json::Arr(fields)),
                ]));
            }
            Item::Enum(e) => {
                let start = file.line_col(e.span.start).line;
                let end = file.line_col(e.span.end).line;
                let variants = e
                    .variants
                    .iter()
                    .map(|v| {
                        Json::obj(vec![
                            ("name", Json::s(&v.name)),
                            (
                                "payload",
                                match &v.payload {
                                    Some(ty) => Json::s(ty.display()),
                                    None => Json::Null,
                                },
                            ),
                        ])
                    })
                    .collect();
                enums.push(Json::obj(vec![
                    ("name", Json::s(&e.name)),
                    ("target", Json::s("shared")),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                    ("variants", Json::Arr(variants)),
                ]));
            }
            Item::Service(s) => {
                let start = file.line_col(s.span.start).line;
                let end = file.line_col(s.span.end).line;
                let methods = s
                    .methods
                    .iter()
                    .map(|m| fn_outline_json(m, file, "server", Some(&s.name)))
                    .collect();
                services.push(Json::obj(vec![
                    ("name", Json::s(&s.name)),
                    ("target", Json::s("server")),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                    ("endpoints", Json::Arr(methods)),
                ]));
            }
            Item::View(v) => {
                let start = file.line_col(v.span.start).line;
                let end = file.line_col(v.span.end).line;
                let has_mobile = v
                    .uses
                    .iter()
                    .any(|e| effect_realm(&e.name) == EffectRealm::MobileOnly);
                let target = if has_mobile { "mobile" } else { "web+mobile" };
                let params = v
                    .params
                    .iter()
                    .map(|p| {
                        Json::obj(vec![
                            ("name", Json::s(&p.name)),
                            ("type", Json::s(p.ty.display())),
                        ])
                    })
                    .collect();
                let states = v
                    .states
                    .iter()
                    .map(|st| {
                        Json::obj(vec![
                            ("name", Json::s(&st.name)),
                            (
                                "type",
                                match &st.ty {
                                    Some(t) => Json::s(t.display()),
                                    None => Json::s("inferred"),
                                },
                            ),
                        ])
                    })
                    .collect();
                let deriveds = v.deriveds.iter().map(|d| Json::s(&d.name)).collect();
                let methods = v
                    .methods
                    .iter()
                    .map(|m| fn_outline_json(m, file, target, None))
                    .collect();
                views.push(Json::obj(vec![
                    ("name", Json::s(&v.name)),
                    ("target", Json::s(target)),
                    ("is_component", Json::Bool(!v.params.is_empty())),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                    ("params", Json::Arr(params)),
                    (
                        "uses",
                        Json::Arr(v.uses.iter().map(|u| Json::s(&u.name)).collect()),
                    ),
                    ("states", Json::Arr(states)),
                    ("derived", Json::Arr(deriveds)),
                    ("actions", Json::Arr(methods)),
                ]));
            }
            Item::Fn(f) => {
                let target = infer_fn_target(f);
                functions.push(fn_outline_json(f, file, target, None));
            }
            Item::Route(r) => {
                routes.push(Json::obj(vec![
                    ("path", Json::s(&r.path)),
                    ("view", Json::s(&r.view_name)),
                    ("line", Json::n(file.line_col(r.span.start).line)),
                ]));
            }
            Item::Test(t) => {
                let start = file.line_col(t.span.start).line;
                let end = file.line_col(t.span.end).line;
                tests.push(Json::obj(vec![
                    ("name", Json::s(&t.name)),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                ]));
            }
        }
    }

    Json::obj(vec![
        ("file", Json::s(&file.name)),
        ("models", Json::Arr(models)),
        ("enums", Json::Arr(enums)),
        ("services", Json::Arr(services)),
        ("views", Json::Arr(views)),
        ("functions", Json::Arr(functions)),
        ("routes", Json::Arr(routes)),
        ("tests", Json::Arr(tests)),
    ])
    .to_pretty()
}

fn infer_fn_target(f: &FnDecl) -> &'static str {
    let mut server = false;
    let mut client = false;
    let mut mobile = false;
    for u in &f.uses {
        match effect_realm(&u.name) {
            EffectRealm::ServerOnly => server = true,
            EffectRealm::ClientOnly => client = true,
            EffectRealm::MobileOnly => mobile = true,
            EffectRealm::Universal => {}
        }
    }
    if server {
        "server"
    } else if mobile {
        "mobile"
    } else if client {
        "web+mobile"
    } else {
        "shared"
    }
}

fn fn_outline_json(
    f: &FnDecl,
    file: &SourceFile,
    target: &str,
    service_name: Option<&str>,
) -> Json {
    let start = file.line_col(f.span.start).line;
    let end = file.line_col(f.span.end).line;
    let params = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty.display()))
        .map(Json::s)
        .collect();
    let ret = f
        .return_type
        .as_ref()
        .map(|t| t.display())
        .unwrap_or_else(|| "Void".to_string());
    let mut fields = vec![
        ("name", Json::s(&f.name)),
        ("target", Json::s(target)),
        ("params", Json::Arr(params)),
        ("returns", Json::s(ret)),
        (
            "uses",
            Json::Arr(f.uses.iter().map(|u| Json::s(&u.name)).collect()),
        ),
        ("requires_count", Json::n(f.requires.len())),
        ("ensures_count", Json::n(f.ensures.len())),
        ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
    ];
    if let Some(svc) = service_name {
        fields.push(("rpc_path", Json::s(format!("/_aether/rpc/{}/{}", svc, f.name))));
    }
    Json::obj(fields)
}

pub fn render_outline_human(program: &Program, file: &SourceFile) -> String {
    let mut out = String::new();
    out.push_str(&format!("Aether Outline: {}\n", file.name));
    for item in &program.items {
        match item {
            Item::Import(_) => {}
            Item::Model(m) => {
                let fields: Vec<String> = m
                    .fields
                    .iter()
                    .map(|f| format!("{}: {}", f.name, f.ty.display()))
                    .collect();
                out.push_str(&format!(
                    "  [shared] model {} {{ {} }}\n",
                    m.name,
                    fields.join(", ")
                ));
            }
            Item::Enum(e) => {
                let variants: Vec<String> = e
                    .variants
                    .iter()
                    .map(|v| match &v.payload {
                        Some(ty) => format!("{}({})", v.name, ty.display()),
                        None => v.name.clone(),
                    })
                    .collect();
                out.push_str(&format!(
                    "  [shared] enum {} {{ {} }}\n",
                    e.name,
                    variants.join(", ")
                ));
            }
            Item::Service(s) => {
                out.push_str(&format!("  [server] service {}\n", s.name));
                for m in &s.methods {
                    let params: Vec<String> = m
                        .params
                        .iter()
                        .map(|p| format!("{}: {}", p.name, p.ty.display()))
                        .collect();
                    let ret = m
                        .return_type
                        .as_ref()
                        .map(|t| t.display())
                        .unwrap_or_else(|| "Void".to_string());
                    let uses: Vec<String> = m.uses.iter().map(|u| u.name.clone()).collect();
                    out.push_str(&format!(
                        "    POST /_aether/rpc/{}/{} ({}) -> {} uses [{}]\n",
                        s.name,
                        m.name,
                        params.join(", "),
                        ret,
                        uses.join(", ")
                    ));
                }
            }
            Item::View(v) => {
                let uses: Vec<String> = v.uses.iter().map(|u| u.name.clone()).collect();
                if !v.params.is_empty() {
                    let params: Vec<String> = v
                        .params
                        .iter()
                        .map(|p| format!("{}: {}", p.name, p.ty.display()))
                        .collect();
                    out.push_str(&format!(
                        "  [web+mobile] component view {}({}) uses [{}]\n",
                        v.name,
                        params.join(", "),
                        uses.join(", ")
                    ));
                } else {
                    let states: Vec<String> = v.states.iter().map(|s| s.name.clone()).collect();
                    out.push_str(&format!(
                        "  [web+mobile] view {} uses [{}] state [{}]\n",
                        v.name,
                        uses.join(", "),
                        states.join(", ")
                    ));
                }
            }
            Item::Route(r) => {
                out.push_str(&format!("  [route] \"{}\" -> {}\n", r.path, r.view_name));
            }
            Item::Fn(f) => {
                let target = infer_fn_target(f);
                let ret = f
                    .return_type
                    .as_ref()
                    .map(|t| t.display())
                    .unwrap_or_else(|| "Void".to_string());
                out.push_str(&format!("  [{}] fn {}() -> {}\n", target, f.name, ret));
            }
            Item::Test(t) => {
                out.push_str(&format!("  [test] \"{}\"\n", t.name));
            }
        }
    }
    out
}
