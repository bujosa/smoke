//! Single-call ultra-compact project snapshot for AI agents (`aether context` & MCP `aether_context`).
//!
//! Designed to give an LLM full situational awareness of a multi-file Aether project
//! (files, diagnostics health, models + FKs, services + REST/cache/rate_limit/cron, views + routes, tests)
//! in a single ~300-600 token response instead of 4-6 separate tool calls.

use crate::ast::*;
use crate::brand::Brand;
use crate::diagnostic::{Diagnostic, Severity};
use crate::json::Json;
use crate::span::FileMap;

fn stylesheet_names(program: &Program, files: &FileMap) -> Vec<String> {
    let root = files
        .entries
        .first()
        .and_then(|e| e.abs_path.as_deref())
        .and_then(|p| p.parent());
    program
        .stylesheets
        .iter()
        .map(|sheet| {
            root.and_then(|dir| sheet.path.strip_prefix(dir).ok())
                .unwrap_or(&sheet.path)
                .display()
                .to_string()
        })
        .collect()
}

pub fn build_context_markdown(
    program: &Program,
    files: &FileMap,
    diagnostics: &[Diagnostic],
) -> String {
    let brand = Brand::from_source(std::path::Path::new(&files.primary().name)).unwrap_or_default();
    build_context_markdown_for(program, files, diagnostics, brand)
}

pub fn build_context_markdown_for(
    program: &Program,
    files: &FileMap,
    diagnostics: &[Diagnostic],
    brand: Brand,
) -> String {
    let mut out = String::new();
    let errors: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    let fixable = errors
        .iter()
        .filter(|d| !d.suggested_fixes.is_empty())
        .count();

    out.push_str(&format!(
        "# {} Context: {}\n",
        brand.title(),
        files.primary().name
    ));
    let file_parts: Vec<String> = files
        .entries
        .iter()
        .map(|e| {
            let lines = e.file.source.lines().count();
            format!("{} ({}L)", e.file.name, lines)
        })
        .collect();
    out.push_str(&format!("Files: {}\n", file_parts.join(", ")));
    if !program.themes.is_empty() {
        let names: Vec<_> = program.themes.iter().map(|t| t.name.as_str()).collect();
        out.push_str(&format!("Themes: {}\n", names.join(", ")));
    }
    if !program.stylesheets.is_empty() {
        out.push_str(&format!(
            "CSS (web, desktop): {}\n",
            stylesheet_names(program, files).join(", ")
        ));
    }
    let mut seen_pkgs = std::collections::BTreeSet::new();
    let mut pkg_labels = Vec::new();
    for m in &program.modules {
        if let Some(pkg) = &m.package {
            if seen_pkgs.insert(pkg.name.clone()) {
                let perms = match &pkg.allowed_permissions {
                    Some(ps) if ps.is_empty() => "pure".to_string(),
                    Some(ps) => ps.join(","),
                    None => "unrestricted".to_string(),
                };
                pkg_labels.push(format!("{}@{} [{}]", pkg.name, pkg.version, perms));
            }
        }
    }
    if !pkg_labels.is_empty() {
        out.push_str(&format!("Packages: {}\n", pkg_labels.join(", ")));
    }
    if errors.is_empty() {
        out.push_str("Status: OK (0 errors)\n");
    } else {
        out.push_str(&format!(
            "Status: {} error(s) ({} auto-fixable via `{} fix`)\n",
            errors.len(),
            fixable,
            brand.binary()
        ));
        for d in errors.iter().take(6) {
            let (entry, local) = files.resolve_entry(d.span);
            let lc = entry.file.line_col(local.start);
            out.push_str(&format!(
                "  - [{}] {}:{}: {}\n",
                d.code, entry.file.name, lc.line, d.message
            ));
        }
    }

    let mut models = Vec::new();
    let mut enums = Vec::new();
    let mut services = Vec::new();
    let mut views = Vec::new();
    let mut routes = Vec::new();
    let mut fns = Vec::new();
    let mut test_count = 0usize;

    for item in &program.items {
        match item {
            Item::Model(m) => models.push(m),
            Item::Enum(e) => enums.push(e),
            Item::Service(s) => services.push(s),
            Item::View(v) => views.push(v),
            Item::Route(r) => routes.push(r),
            Item::Fn(f) => fns.push(f),
            Item::Test(_) => test_count += 1,
            Item::Import(_)
            | Item::Const(_)
            | Item::TypeAlias(_)
            | Item::Trait(_)
            | Item::TraitImpl(_) => {}
        }
    }

    if !models.is_empty() {
        out.push_str("\n## Models\n");
        for m in models {
            let flds: Vec<String> = m
                .fields
                .iter()
                .map(|f| {
                    let mut tags = Vec::new();
                    if let Some(fk) = &f.foreign_key {
                        tags.push(format!(
                            "@ref({},{})",
                            fk.target_model,
                            fk.on_delete.as_str()
                        ));
                    }
                    if f.unique {
                        tags.push("@unique".to_string());
                    } else if f.indexed {
                        tags.push("@index".to_string());
                    }
                    let pre = if tags.is_empty() {
                        String::new()
                    } else {
                        format!("{} ", tags.join(" "))
                    };
                    format!("{}{}:{}", pre, f.name, f.ty.display())
                })
                .collect();
            out.push_str(&format!("- {} {{ {} }}\n", m.name, flds.join(", ")));
        }
    }

    if !enums.is_empty() {
        out.push_str("\n## Enums\n");
        for e in enums {
            let vs: Vec<String> = e
                .variants
                .iter()
                .map(|v| match &v.payload {
                    Some(ty) => format!("{}({})", v.name, ty.display()),
                    None => v.name.clone(),
                })
                .collect();
            out.push_str(&format!("- {} {{ {} }}\n", e.name, vs.join(" | ")));
        }
    }

    if !services.is_empty() {
        out.push_str("\n## Services\n");
        for s in services {
            let svc_use = if s.middlewares.is_empty() {
                String::new()
            } else {
                let names: Vec<&str> = s.middlewares.iter().map(|(n, _)| n.as_str()).collect();
                format!(" [@use({})]", names.join(", "))
            };
            out.push_str(&format!("- service {}{}:\n", s.name, svc_use));
            for m in &s.methods {
                let ps: Vec<String> = m
                    .params
                    .iter()
                    .map(|p| format!("{}:{}", p.name, p.ty.display()))
                    .collect();
                let ret = m
                    .return_type
                    .as_ref()
                    .map(|t| t.display())
                    .unwrap_or_else(|| "Void".to_string());
                let mut meta = Vec::new();
                if let Some(hr) = &m.http_route {
                    meta.push(format!("{} {}", hr.method, hr.path));
                }
                if !m.middlewares.is_empty() {
                    let names: Vec<&str> = m.middlewares.iter().map(|(n, _)| n.as_str()).collect();
                    meta.push(format!("@use({})", names.join(", ")));
                }
                if let Some((ttl, _)) = m.cache_ttl_secs {
                    meta.push(format!("@cache {}", ttl));
                }
                if let Some((rpm, _)) = m.rate_limit_rpm {
                    meta.push(format!("@rate_limit {}", rpm));
                }
                if let Some((topic, _)) = &m.worker_topic {
                    meta.push(format!("@worker {topic}"));
                    if let Some((attempts, _)) = &m.worker_retries {
                        meta.push(format!("@retries {attempts}"));
                    }
                }
                if let Some(sc) = &m.schedule {
                    match &sc.kind {
                        ScheduleKind::EverySeconds(n) => meta.push(format!("@every {}s", n)),
                        ScheduleKind::CronExpr(expr) => meta.push(format!("@cron \"{}\"", expr)),
                    }
                }
                if !m.uses.is_empty() {
                    let us: Vec<&str> = m.uses.iter().map(|u| u.name.as_str()).collect();
                    meta.push(format!("uses [{}]", us.join(",")));
                }
                let suffix = if meta.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", meta.join(" · "))
                };
                out.push_str(&format!(
                    "  - {}({}) -> {}{}\n",
                    m.name,
                    ps.join(", "),
                    ret,
                    suffix
                ));
            }
        }
    }

    let hooks: Vec<&FnDecl> = fns
        .iter()
        .map(|f| f.as_ref())
        .filter(|f| f.http_hook.is_some())
        .collect();
    if !hooks.is_empty() {
        out.push_str("\n## HTTP Hooks & Middleware\n");
        for f in hooks {
            let tag = match f.http_hook.as_ref().map(|h| &h.kind) {
                Some(HttpHookKind::Before(Some(p))) => format!("@before \"{p}\""),
                Some(HttpHookKind::Before(None)) => "@before".to_string(),
                Some(HttpHookKind::After(Some(p))) => format!("@after \"{p}\""),
                Some(HttpHookKind::After(None)) => "@after".to_string(),
                Some(HttpHookKind::Middleware) => "@middleware".to_string(),
                Some(HttpHookKind::OnError) => "@on_error".to_string(),
                None => String::new(),
            };
            let ret = f
                .return_type
                .as_ref()
                .map(|t| t.display())
                .unwrap_or_else(|| "Void".to_string());
            out.push_str(&format!("- {tag} fn {}() -> {ret}\n", f.name));
        }
    }

    if !views.is_empty() || !routes.is_empty() {
        out.push_str("\n## Views & Routes\n");
        for r in routes {
            out.push_str(&format!("- route \"{}\" -> {}\n", r.path, r.view_name));
        }
        for v in views {
            let kind = if v.params.is_empty() {
                "view"
            } else {
                "component"
            };
            let states: Vec<&str> = v.states.iter().map(|s| s.name.as_str()).collect();
            let live: Vec<&str> = v
                .on_live
                .iter()
                .flat_map(|h| h.models.iter().map(|(m, _)| m.as_str()))
                .collect();
            let mut tags = Vec::new();
            if !states.is_empty() {
                tags.push(format!("state:[{}]", states.join(",")));
            }
            if !live.is_empty() {
                tags.push(format!("on_live:[{}]", live.join(",")));
            }
            let channels: Vec<&str> = v.on_channel.iter().map(|c| c.channel.as_str()).collect();
            if !channels.is_empty() {
                tags.push(format!("on_channel:[{}]", channels.join(",")));
            }
            let extra = if tags.is_empty() {
                String::new()
            } else {
                format!(" {}", tags.join(" "))
            };
            out.push_str(&format!("- {} {}{}\n", kind, v.name, extra));
        }
    }

    if !fns.is_empty() || test_count > 0 {
        out.push_str(&format!(
            "\n## Summary\nTop-level fns: {} · Inline tests: {}\n",
            fns.len(),
            test_count
        ));
    }
    out
}

pub fn build_context_json(
    program: &Program,
    files: &FileMap,
    diagnostics: &[Diagnostic],
) -> String {
    let errors: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    let fixable = errors
        .iter()
        .filter(|d| !d.suggested_fixes.is_empty())
        .count();
    let file_items: Vec<Json> = files
        .entries
        .iter()
        .map(|e| {
            Json::obj(vec![
                ("name", Json::s(&e.file.name)),
                ("lines", Json::n(e.file.source.lines().count())),
            ])
        })
        .collect();
    let err_items: Vec<Json> = errors
        .iter()
        .take(10)
        .map(|d| {
            let (entry, local) = files.resolve_entry(d.span);
            let lc = entry.file.line_col(local.start);
            Json::obj(vec![
                ("code", Json::s(&d.code)),
                ("file", Json::s(&entry.file.name)),
                ("line", Json::n(lc.line)),
                ("message", Json::s(&d.message)),
                ("fixable", Json::Bool(!d.suggested_fixes.is_empty())),
            ])
        })
        .collect();
    let mut http_routes = 0usize;
    let mut http_hooks = 0usize;
    let mut jobs = 0usize;
    let mut workers = Vec::new();
    let mut tests = 0usize;
    for item in &program.items {
        match item {
            Item::Fn(f) if f.http_hook.is_some() => http_hooks += 1,
            Item::Service(s) => {
                for m in &s.methods {
                    if m.http_route.is_some() {
                        http_routes += 1;
                    }
                    if let Some((topic, _)) = &m.worker_topic {
                        workers.push(Json::obj(vec![
                            ("topic", Json::s(topic)),
                            (
                                "max_attempts",
                                Json::Num(m.worker_retries.map_or(3, |r| r.0)),
                            ),
                            ("handler", Json::s(format!("{}.{}", s.name, m.name))),
                        ]));
                    }
                    if m.schedule.is_some() {
                        jobs += 1;
                    }
                }
            }
            Item::Test(_) => tests += 1,
            _ => {}
        }
    }
    Json::obj(vec![
        ("ok", Json::Bool(errors.is_empty())),
        ("entry", Json::s(&files.primary().name)),
        ("files", Json::Arr(file_items)),
        (
            "themes",
            Json::Arr(program.themes.iter().map(|t| Json::s(&t.name)).collect()),
        ),
        (
            "stylesheets",
            Json::Arr(
                stylesheet_names(program, files)
                    .into_iter()
                    .map(Json::s)
                    .collect(),
            ),
        ),
        ("error_count", Json::n(errors.len())),
        ("fixable_count", Json::n(fixable)),
        ("http_routes", Json::n(http_routes)),
        ("http_hooks", Json::n(http_hooks)),
        ("jobs", Json::n(jobs)),
        ("workers", Json::Arr(workers)),
        ("tests", Json::n(tests)),
        ("errors", Json::Arr(err_items)),
        (
            "brief",
            Json::s(build_context_markdown(program, files, diagnostics)),
        ),
    ])
    .to_pretty()
}
