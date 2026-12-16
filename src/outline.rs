//! AI-Agent-First Semantic Outline (`aether outline --json`).
//! Produces a token-compact map of an Aether file so AI agents can understand
//! models, RPC endpoints, views, effects, contracts, and target placement
//! without reading implementation bodies.

use crate::ast::*;
use crate::checker::{effect_realm, EffectRealm};
use crate::json::Json;
use crate::span::{FileMap, SourceFile, Span};

pub fn build_outline_json(program: &Program, file: &SourceFile) -> String {
    let files = FileMap::single(file.clone());
    build_outline_json_with_map(program, &files)
}

fn resolve_loc(files: &FileMap, span: Span) -> (String, usize, usize) {
    let (sf, local) = files.resolve(span);
    let start = sf.line_col(local.start).line;
    let end = sf.line_col(local.end).line;
    (sf.name.clone(), start, end)
}

pub fn build_outline_json_with_map(program: &Program, files: &FileMap) -> String {
    let mut models = Vec::new();
    let mut enums = Vec::new();
    let mut services = Vec::new();
    let mut views = Vec::new();
    let mut functions = Vec::new();
    let mut constants = Vec::new();
    let mut routes = Vec::new();
    let mut tests = Vec::new();

    for item in &program.items {
        match item {
            Item::Import(_) => {}
            Item::Model(m) => {
                let (fname, start, end) = resolve_loc(files, m.span);
                let fields = m
                    .fields
                    .iter()
                    .map(|f| {
                        let mut fobj = vec![
                            ("name", Json::s(&f.name)),
                            ("type", Json::s(f.ty.display())),
                            ("indexed", Json::Bool(f.indexed)),
                            ("unique", Json::Bool(f.unique)),
                            ("has_constraint", Json::Bool(f.constraint.is_some())),
                            ("has_default", Json::Bool(f.default.is_some())),
                        ];
                        if let Some(fk) = &f.foreign_key {
                            fobj.push((
                                "ref",
                                Json::s(format!("{} ({})", fk.target_model, fk.on_delete.as_str())),
                            ));
                        }
                        Json::obj(fobj)
                    })
                    .collect();
                models.push(Json::obj(vec![
                    ("name", Json::s(&m.name)),
                    (
                        "type_params",
                        Json::Arr(m.type_params.iter().map(|p| Json::s(&p.name)).collect()),
                    ),
                    ("file", Json::s(&fname)),
                    ("target", Json::s("shared")),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                    ("fields", Json::Arr(fields)),
                ]));
            }
            Item::Enum(e) => {
                let (fname, start, end) = resolve_loc(files, e.span);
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
                    ("file", Json::s(&fname)),
                    ("target", Json::s("shared")),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                    ("variants", Json::Arr(variants)),
                ]));
            }
            Item::TypeAlias(_) | Item::Trait(_) | Item::TraitImpl(_) => {}
            Item::Service(s) => {
                let (fname, start, end) = resolve_loc(files, s.span);
                let methods = s
                    .methods
                    .iter()
                    .map(|m| fn_outline_json(m, files, "server", Some(&s.name)))
                    .collect();
                services.push(Json::obj(vec![
                    ("name", Json::s(&s.name)),
                    ("file", Json::s(&fname)),
                    ("target", Json::s("server")),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                    ("endpoints", Json::Arr(methods)),
                ]));
            }
            Item::View(v) => {
                let (fname, start, end) = resolve_loc(files, v.span);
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
                    .map(|m| fn_outline_json(m, files, target, None))
                    .collect();
                views.push(Json::obj(vec![
                    ("name", Json::s(&v.name)),
                    ("file", Json::s(&fname)),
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
                    (
                        "on_live",
                        Json::Arr(
                            v.on_live
                                .iter()
                                .flat_map(|h| h.models.iter().map(|(m, _)| Json::s(m)))
                                .collect(),
                        ),
                    ),
                    (
                        "on_channel",
                        Json::Arr(v.on_channel.iter().map(|c| Json::s(&c.channel)).collect()),
                    ),
                    ("actions", Json::Arr(methods)),
                ]));
            }
            Item::Fn(f) => {
                let target = infer_fn_target(f);
                functions.push(fn_outline_json(f, files, target, None));
            }
            Item::Const(c) => {
                let (fname, start, _) = resolve_loc(files, c.span);
                constants.push(Json::obj(vec![
                    ("name", Json::s(&c.name)),
                    ("file", Json::s(&fname)),
                    ("line", Json::n(start)),
                ]));
            }
            Item::Route(r) => {
                let (fname, start, _) = resolve_loc(files, r.span);
                routes.push(Json::obj(vec![
                    ("path", Json::s(&r.path)),
                    ("view", Json::s(&r.view_name)),
                    ("file", Json::s(&fname)),
                    ("line", Json::n(start)),
                ]));
            }
            Item::Test(t) => {
                let (fname, start, end) = resolve_loc(files, t.span);
                tests.push(Json::obj(vec![
                    ("name", Json::s(&t.name)),
                    ("file", Json::s(&fname)),
                    ("lines", Json::Arr(vec![Json::n(start), Json::n(end)])),
                ]));
            }
        }
    }

    let file_names = files
        .entries
        .iter()
        .map(|e| Json::s(&e.file.name))
        .collect();
    Json::obj(vec![
        ("file", Json::s(&files.primary().name)),
        ("files", Json::Arr(file_names)),
        (
            "themes",
            Json::Arr(
                program
                    .themes
                    .iter()
                    .map(|t| {
                        let (file, line, _) = resolve_loc(files, t.span);
                        Json::obj(vec![
                            ("name", Json::s(&t.name)),
                            ("file", Json::s(file)),
                            ("line", Json::n(line)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("models", Json::Arr(models)),
        ("enums", Json::Arr(enums)),
        ("services", Json::Arr(services)),
        ("views", Json::Arr(views)),
        ("functions", Json::Arr(functions)),
        ("constants", Json::Arr(constants)),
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

fn fn_outline_json(f: &FnDecl, files: &FileMap, target: &str, service_name: Option<&str>) -> Json {
    let (fname, start, end) = resolve_loc(files, f.span);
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
        ("name", Json::s(f.display_name())),
        ("file", Json::s(&fname)),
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
    if !f.type_params.is_empty() {
        fields.push((
            "type_params",
            Json::Arr(f.type_params.iter().map(|p| Json::s(&p.name)).collect()),
        ));
    }
    if let Some(svc) = service_name {
        fields.push((
            "rpc_path",
            Json::s(format!("/_aether/rpc/{}/{}", svc, f.name)),
        ));
    }
    if let Some(hr) = &f.http_route {
        fields.push(("http", Json::s(format!("{} {}", hr.method, hr.path))));
    }
    if let Some(sc) = &f.schedule {
        let label = match &sc.kind {
            ScheduleKind::EverySeconds(n) => format!("every {}s", n),
            ScheduleKind::CronExpr(expr) => format!("cron {}", expr),
        };
        fields.push(("schedule", Json::s(label)));
    }
    if let Some((rpm, _)) = f.rate_limit_rpm {
        fields.push(("rate_limit_rpm", Json::Num(rpm)));
    }
    if let Some((ttl, _)) = f.cache_ttl_secs {
        fields.push(("cache_ttl_secs", Json::Num(ttl)));
    }
    Json::obj(fields)
}

pub fn render_outline_human(program: &Program, file: &SourceFile) -> String {
    let files = FileMap::single(file.clone());
    render_outline_human_with_map(program, &files)
}

pub fn render_outline_human_with_map(program: &Program, files: &FileMap) -> String {
    let mut out = String::new();
    let multi = files.entries.len() > 1;
    out.push_str(&format!(
        "Aether Outline: {}{}\n",
        files.primary().name,
        if multi {
            format!(" ({} files)", files.entries.len())
        } else {
            String::new()
        }
    ));
    let fmt_loc = |span: Span| -> String {
        if !multi {
            return String::new();
        }
        let (fname, start, end) = resolve_loc(files, span);
        format!("  [{}:{}-{}]", fname, start, end)
    };
    for t in &program.themes {
        out.push_str(&format!("theme {}{}\n", t.name, fmt_loc(t.span)));
    }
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
                    "  [shared] model {} {{ {} }}{}\n",
                    m.name,
                    fields.join(", "),
                    fmt_loc(m.span)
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
                    "  [shared] enum {} {{ {} }}{}\n",
                    e.name,
                    variants.join(", "),
                    fmt_loc(e.span)
                ));
            }
            Item::Trait(tr) => {
                let methods: Vec<String> = tr.methods.iter().map(|m| m.name.clone()).collect();
                out.push_str(&format!(
                    "  [shared] trait {} {{ {} }}{}\n",
                    tr.name,
                    methods.join(", "),
                    fmt_loc(tr.span)
                ));
            }
            Item::TypeAlias(ta) => {
                let tparams = if ta.type_params.is_empty() {
                    String::new()
                } else {
                    format!(
                        "<{}>",
                        ta.type_params
                            .iter()
                            .map(|p| p.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                out.push_str(&format!(
                    "  [shared] type {}{} = {}{}\n",
                    ta.name,
                    tparams,
                    ta.target.display(),
                    fmt_loc(ta.span)
                ));
            }
            Item::TraitImpl(ti) => {
                out.push_str(&format!(
                    "  [shared] impl {} for {}{}\n",
                    ti.trait_name,
                    ti.target_name,
                    fmt_loc(ti.span)
                ));
            }
            Item::Service(s) => {
                out.push_str(&format!(
                    "  [server] service {}{}\n",
                    s.name,
                    fmt_loc(s.span)
                ));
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
                    let mut tags = Vec::new();
                    if let Some(hr) = &m.http_route {
                        tags.push(format!("{} {}", hr.method, hr.path));
                    }
                    if let Some(sc) = &m.schedule {
                        match &sc.kind {
                            ScheduleKind::EverySeconds(n) => tags.push(format!("@every {}s", n)),
                            ScheduleKind::CronExpr(e) => tags.push(format!("@cron \"{}\"", e)),
                        }
                    }
                    if let Some((rpm, _)) = m.rate_limit_rpm {
                        tags.push(format!("@rate_limit {}/min", rpm));
                    }
                    if let Some((ttl, _)) = m.cache_ttl_secs {
                        tags.push(format!("@cache {}s", ttl));
                    }
                    let extra = if tags.is_empty() {
                        String::new()
                    } else {
                        format!("  [{}]", tags.join(", "))
                    };
                    out.push_str(&format!(
                        "    POST /_aether/rpc/{}/{} ({}) -> {} uses [{}]{}\n",
                        s.name,
                        m.name,
                        params.join(", "),
                        ret,
                        uses.join(", "),
                        extra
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
                        "  [web+mobile] component view {}({}) uses [{}]{}\n",
                        v.name,
                        params.join(", "),
                        uses.join(", "),
                        fmt_loc(v.span)
                    ));
                } else {
                    let states: Vec<String> = v.states.iter().map(|s| s.name.clone()).collect();
                    out.push_str(&format!(
                        "  [web+mobile] view {} uses [{}] state [{}]{}\n",
                        v.name,
                        uses.join(", "),
                        states.join(", "),
                        fmt_loc(v.span)
                    ));
                }
            }
            Item::Route(r) => {
                out.push_str(&format!(
                    "  [route] \"{}\" -> {}{}\n",
                    r.path,
                    r.view_name,
                    fmt_loc(r.span)
                ));
            }
            Item::Fn(f) => {
                let target = infer_fn_target(f);
                let ret = f
                    .return_type
                    .as_ref()
                    .map(|t| t.display())
                    .unwrap_or_else(|| "Void".to_string());
                out.push_str(&format!(
                    "  [{}] fn {}() -> {}{}\n",
                    target,
                    f.name,
                    ret,
                    fmt_loc(f.span)
                ));
            }
            Item::Const(c) => {
                out.push_str(&format!("  [shared] let {}{}\n", c.name, fmt_loc(c.span)));
            }
            Item::Test(t) => {
                out.push_str(&format!("  [test] \"{}\"{}\n", t.name, fmt_loc(t.span)));
            }
        }
    }
    out
}
