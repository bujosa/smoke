use std::collections::HashSet;

use crate::ast::*;
use crate::checker::route_param_names;
use crate::codegen::find_root_view;
use crate::codegen::js_expr::*;
use crate::codegen::sourcemap::{self, Content};
use crate::json::escape_str;
use crate::span::{FileMap, Span};

pub struct WebBundle {
    pub html: String,
    pub js: String,
    pub css: String,
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[derive(Default)]
struct StaticSeoMeta {
    page_title: Option<String>,
    theme: Option<String>,
    lang: Option<String>,
    heading: Option<String>,
    description: Option<String>,
}

fn extract_str_lit(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Str(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

fn collect_static_seo(nodes: &[UiNode], meta: &mut StaticSeoMeta) {
    for node in nodes {
        if let UiNode::Element {
            tag,
            props,
            children,
            ..
        } = node
        {
            if tag == "Page" {
                for p in props {
                    if let Some(name) = &p.name {
                        if name == "title" && meta.page_title.is_none() {
                            meta.page_title = extract_str_lit(&p.value);
                        } else if name == "theme" && meta.theme.is_none() {
                            meta.theme = extract_str_lit(&p.value);
                        } else if name == "lang" && meta.lang.is_none() {
                            meta.lang = extract_str_lit(&p.value);
                        }
                    }
                }
            } else if tag == "Heading" && meta.heading.is_none() {
                meta.heading = get_prop(props, "text")
                    .or_else(|| get_positional_prop(props, 0))
                    .and_then(extract_str_lit);
            } else if tag == "Text" && meta.description.is_none() {
                meta.description = get_prop(props, "text")
                    .or_else(|| get_positional_prop(props, 0))
                    .and_then(extract_str_lit)
                    .filter(|s| s.len() >= 18);
            }
            collect_static_seo(children, meta);
        }
    }
}

/// A view may take its `Page` from a layout: `Layout(title: "Jobs") { ... }`.
/// The language and theme of the document come from there.
fn collect_layout_seo(
    program: &Program,
    nodes: &[UiNode],
    seen: &mut Vec<String>,
    meta: &mut StaticSeoMeta,
) {
    for node in nodes {
        let UiNode::Element { tag, children, .. } = node else {
            continue;
        };
        let layout = program.items.iter().find_map(|item| match item {
            Item::View(v) if v.name == *tag => Some(v),
            _ => None,
        });
        if let Some(view) = layout.filter(|v| !seen.contains(&v.name)) {
            seen.push(view.name.clone());
            let mut inner = StaticSeoMeta::default();
            collect_static_seo(&view.render, &mut inner);
            collect_layout_seo(program, &view.render, seen, &mut inner);
            meta.theme = meta.theme.take().or(inner.theme);
            meta.lang = meta.lang.take().or(inner.lang);
        }
        collect_layout_seo(program, children, seen, meta);
    }
}

pub fn emit_web(program: &Program) -> WebBundle {
    emit_bundle(program, false)
}

pub(super) fn emit_bundle(program: &Program, minify: bool) -> WebBundle {
    let root_view = find_root_view(program);
    let js = emit_web_js(program, root_view, false);
    WebBundle {
        html: emit_html(program),
        js: if minify {
            super::minify::minify_js(&js)
        } else {
            js
        },
        css: emit_styles(program, minify),
    }
}

/// The same bundle with a Source Map v3 for `app.js`, written next to it in
/// `map_dir`. Without the project files there are no positions to map and the
/// bundle is identical to [`emit_bundle`].
pub(super) fn emit_bundle_mapped(
    program: &Program,
    minify: bool,
    files: Option<&FileMap>,
    map_dir: &std::path::Path,
) -> (WebBundle, Option<String>) {
    let root_view = find_root_view(program);
    let marked = emit_web_js(program, root_view, files.is_some());
    let (js, map) = sourcemap::finish(
        &marked,
        minify,
        "app.js",
        files,
        map_dir,
        Content::Browser(program),
    );
    let bundle = WebBundle {
        html: emit_html(program),
        js,
        css: emit_styles(program, minify),
    };
    (bundle, map)
}

/// The static document. A server that renders the route replaces the shell
/// inside `#app`; any other host serves this file unchanged.
pub(super) fn emit_html(program: &Program) -> String {
    let format = crate::brand::Brand::for_program(program);
    let root_view = find_root_view(program);
    let mut seo = StaticSeoMeta::default();
    if let Some(v) = root_view {
        collect_static_seo(&v.render, &mut seo);
        collect_layout_seo(program, &v.render, &mut Vec::new(), &mut seo);
    }
    let title = seo
        .page_title
        .clone()
        .or_else(|| seo.heading.clone())
        .or_else(|| root_view.map(|v| v.name.clone()))
        .unwrap_or_else(|| format!("{} App", format.title()));
    let description = seo
        .description
        .clone()
        .unwrap_or_else(|| format!("{} — Built with {}", title, format.title()));
    let description_short: String = description.chars().take(180).collect();
    let theme = seo.theme.as_deref().unwrap_or("focus");
    let design = program.themes.iter().find(|t| t.name == theme);
    let dark = design.map_or(!matches!(theme, "focus" | "store"), |t| t.dark());
    let (theme_color, boot_bg, boot_fg) = if let Some(custom) = design {
        (
            custom.background.as_str(),
            custom.background.as_str(),
            custom.text.as_str(),
        )
    } else {
        match theme {
            "ocean" => ("#081526", "#081526", "#F2FAFF"),
            "dark" => ("#0b0d14", "#0b0d14", "#e5e7eb"),
            "docs" => ("#090b10", "#090b10", "#e6edf3"),
            "store" => ("#0f172a", "#f8fafc", "#0f172a"),
            _ => ("#6366f1", "#f8fafc", "#0f172a"),
        }
    };

    // Use relative asset paths when the app has no nested SPA routes (works on both Aether Server & static subpaths like GitHub Pages)
    let has_nested_route = program.items.iter().any(|it| match it {
        Item::Route(r) => r.path.trim_matches('/').contains('/'),
        _ => false,
    });
    let asset_prefix = if has_nested_route { "/" } else { "./" };

    let title_esc = html_escape(&title);
    let desc_esc = html_escape(&description_short);
    let heading_esc = html_escape(seo.heading.as_deref().unwrap_or(&title));
    let generator = format!("{} v{}", format.title(), env!("CARGO_PKG_VERSION"));
    let symbol = match format {
        crate::brand::Brand::Aether | crate::brand::Brand::OrcaPreview => None,
        _ => Some(include_str!("../../brand/smoke-app.svg")),
    };
    let encoded_icon;
    let favicon_svg = if let Some(svg) = symbol {
        encoded_icon = format!(
            "data:image/svg+xml,{}",
            svg.replace('%', "%25")
                .replace('#', "%23")
                .replace('<', "%3C")
                .replace('>', "%3E")
                .replace('"', "%22")
                .replace('\n', "")
        );
        &encoded_icon
    } else {
        "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Cdefs%3E%3ClinearGradient id='g' x1='0' y1='0' x2='1' y2='1'%3E%3Cstop offset='0%25' stop-color='%236366f1'/%3E%3Cstop offset='100%25' stop-color='%2306b6d4'/%3E%3C/linearGradient%3E%3C/defs%3E%3Crect width='32' height='32' rx='8' fill='url(%23g)'/%3E%3Cpath d='M16 6l8.5 20h-4.1l-1.8-4.5h-5.2L11.6 26H7.5L16 6zm0 7.1l-1.7 4.6h3.4L16 13.1z' fill='%23fff'/%3E%3C/svg%3E"
    };

    let lang_esc = html_escape(seo.lang.as_deref().unwrap_or("en"));
    format!(
        r#"<!DOCTYPE html>
<html lang="{lang}" data-theme="{theme}" data-ae-theme="{theme}" data-ae-scheme="{scheme}">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>{title}</title>
  <meta name="description" content="{desc}" />
  <meta name="theme-color" content="{theme_color}" />
  <meta name="generator" content="{generator}" />
  <meta property="og:type" content="website" />
  <meta property="og:title" content="{title}" />
  <meta property="og:description" content="{desc}" />
  <link rel="icon" type="image/svg+xml" href="{favicon}" />
  <style>html,body{{background:{boot_bg};color:{boot_fg};margin:0}}.ae-ssr-shell{{max-width:780px;margin:0 auto;padding:48px 24px;font-family:system-ui,-apple-system,sans-serif}}.ae-ssr-shell h1{{margin:0 0 12px;font-size:1.75rem}}.ae-ssr-shell p{{margin:0;opacity:.72;line-height:1.6}}</style>
  <link rel="stylesheet" href="{prefix}styles.css" />
</head>
<body>
  <div id="app" data-ae-ssr="1"><main class="ae-ssr-shell"><h1>{heading}</h1><p>{desc}</p></main></div>
  <noscript><p style="text-align:center;padding:16px">Enable JavaScript to interact with {title}.</p></noscript>
  <script type="module" src="{prefix}app.js"></script>
</body>
</html>
"#,
        lang = lang_esc,
        theme = html_escape(theme),
        scheme = if dark { "dark" } else { "light" },
        title = title_esc,
        desc = desc_esc,
        theme_color = theme_color,
        favicon = favicon_svg,
        boot_bg = boot_bg,
        boot_fg = boot_fg,
        prefix = asset_prefix,
        heading = heading_esc,
    )
}

/// Encode UTF-8 bytes, including delimiters and percent signs, so arbitrary
/// strings in the source cannot terminate script, style or attribute contexts.
pub(super) fn standalone_document(bundle: WebBundle) -> String {
    fn data_uri(mime: &str, source: &str) -> String {
        const HEX: &[u8] = b"0123456789ABCDEF";
        let mut uri = format!("data:{mime};charset=utf-8,");
        uri.reserve(source.len());
        for byte in source.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                uri.push(byte as char);
            } else {
                uri.push('%');
                uri.push(HEX[(byte >> 4) as usize] as char);
                uri.push(HEX[(byte & 15) as usize] as char);
            }
        }
        uri
    }
    bundle
        .html
        .replacen(
            r#"href="./styles.css""#,
            &format!(r#"href="{}""#, data_uri("text/css", &bundle.css)),
            1,
        )
        .replacen(
            r#"src="./app.js""#,
            &format!(r#"src="{}""#, data_uri("text/javascript", &bundle.js)),
            1,
        )
}

fn uses_page_theme(program: &Program, theme_name: &str) -> bool {
    program.items.iter().any(|item| {
        let Item::View(view) = item else {
            return false;
        };
        let mut found = false;
        super::visit_ui_tags(&view.render, false, &mut |tag, props| {
            if tag == "Page"
                && get_prop(props, "theme")
                    .is_some_and(|v| !matches!(&v.kind, ExprKind::Str(name) if name != theme_name))
            {
                found = true;
            }
        });
        found
    })
}

fn program_uses_view_channels(program: &Program) -> bool {
    program
        .items
        .iter()
        .any(|it| matches!(it, Item::View(v) if !v.on_channel.is_empty()))
}

fn program_uses_view_live(program: &Program) -> bool {
    program
        .items
        .iter()
        .any(|it| matches!(it, Item::View(v) if !v.on_live.is_empty()))
}

pub(crate) fn emit_styles(program: &Program, minify: bool) -> String {
    let mut css = WEB_STYLES_CSS.to_string();
    let uses_ui_api = program_uses_ident_in_exprs(program, "ui", false);
    if uses_page_theme(program, "store") || super::uses_ui(program, &["Image", "Price"]) {
        css.push_str(STORE_MEDIA_CSS);
    }
    if super::uses_ui(program, &["Stat"]) {
        css.push_str(STAT_CSS);
    }
    if super::uses_ui(program, &["ProgressBar"]) {
        css.push_str(PROGRESS_CSS);
    }
    if super::uses_ui(program, &["Badge"]) {
        css.push_str(BADGE_CSS);
    }
    if super::uses_ui(program, &["Checkbox"]) {
        css.push_str(CHECKBOX_CSS);
    }
    if super::uses_ui(program, &["Banner"]) {
        css.push_str(BANNER_CSS);
    }
    if super::uses_ui(program, &["EmptyState"]) {
        css.push_str(EMPTY_CSS);
    }
    if uses_ui_api || super::uses_ui(program, &["CodeBlock", "FileUpload"]) {
        css.push_str(UI_FX_CSS);
    }
    if super::uses_ui(program, &["SpecRow"]) {
        css.push_str(SPECROW_CSS);
    }
    if super::uses_ui(program, &["Link"]) {
        css.push_str(LINK_CSS);
    }
    if super::uses_ui(program, &["Textarea"]) {
        css.push_str(TEXTAREA_CSS);
    }
    if super::uses_ui(program, &["Spinner"]) {
        css.push_str(SPINNER_CSS);
    }
    if super::uses_ui(program, &["Tabs"]) {
        css.push_str(TABS_CSS);
    }
    if super::uses_ui(program, &["Avatar"]) {
        css.push_str(AVATAR_CSS);
    }
    if super::uses_ui(program, &["Table"]) {
        css.push_str(TABLE_CSS);
    }
    if super::uses_ui(program, &["Splash"]) {
        css.push_str(SPLASH_CSS);
    }
    if super::uses_ui(program, &["Modal"]) {
        css.push_str(MODAL_CSS);
    }
    if super::uses_ui(program, &["CodeBlock"]) {
        css.push_str(CODEBLOCK_CSS);
    }
    if uses_page_theme(program, "docs") {
        css.push_str(DOCS_THEME_CSS);
    }
    if super::uses_ui(program, &["FileUpload"]) {
        css.push_str(FILEUPLOAD_CSS);
    }
    if super::uses_ui(program, &["Chart"]) {
        css.push_str(CHART_CSS);
    }
    if super::uses_ui(program, &["Accordion"]) {
        css.push_str(ACCORDION_CSS);
    }
    if super::uses_ui(program, &["Motion"]) {
        css.push_str(include_str!("motion.css"));
    }
    if super::uses_ui(program, &["Scene", "Shape"]) {
        css.push_str(include_str!("scene.css"));
    }
    if uses_page_theme(program, "ocean") {
        css.push_str(include_str!("ocean.css"));
    }
    for theme in &program.themes {
        super::themes::css(theme, &mut css);
    }
    // Only minify compiler-owned rules. The built-in minifier doesn't parse
    // arbitrary author CSS (e.g. escaped identifiers or custom properties).
    if minify {
        css = super::minify::minify_css(&css);
    }
    for sheet in &program.stylesheets {
        css.push('\n');
        css.push_str(sheet.source.trim_start_matches('\u{feff}'));
    }
    css
}

/// How a `render` tree is being emitted.
#[derive(Clone, Copy, Default)]
pub(super) struct UiMode {
    /// Inside a reusable view, whose instance keys extend the caller's.
    in_component: bool,
    /// Rendering to HTML on a server: there is no document and the engines
    /// that need a browser leave a placeholder.
    ssr: bool,
    /// Leave a source map marker in front of each node.
    mark: bool,
}

fn mark_at(mark: bool, span: Span) -> String {
    if mark {
        sourcemap::mark(span.start)
    } else {
        String::new()
    }
}

fn routed_views<'a>(program: &'a Program, routes: &[&RouteDecl]) -> Vec<&'a ViewDecl> {
    let mut seen = HashSet::new();
    routes
        .iter()
        .filter(|r| seen.insert(r.view_name.as_str()))
        .filter_map(|r| {
            program.items.iter().find_map(|it| match it {
                Item::View(v) if v.name == r.view_name => Some(&**v),
                _ => None,
            })
        })
        .collect()
}

fn emit_web_js(program: &Program, root_view: Option<&ViewDecl>, mark: bool) -> String {
    let mut base_ctx = EmitCtx::from_program(program);
    base_ctx.async_service_calls = true;

    let routes: Vec<&RouteDecl> = program
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Route(r) => Some(r),
            _ => None,
        })
        .collect();
    let multi_route = routes.len() > 1
        || routes
            .iter()
            .any(|r| !route_param_names(&r.path).is_empty());

    let uses_modal = super::uses_ui(program, &["Modal"]);
    let uses_card = super::uses_ui(program, &["Card"]);
    let uses_tabs = super::uses_ui(program, &["Tabs"]);
    let uses_svg = super::uses_ui(program, &["Chart", "Scene", "Shape"]);
    let uses_ui_api = program_uses_ident_in_exprs(program, "ui", false);
    let uses_ui_core = uses_ui_api || super::uses_ui(program, &["Link", "CodeBlock", "FileUpload"]);
    let uses_channel =
        program_uses_view_channels(program) || program_uses_ident(program, "realtime");
    let uses_rpc = program
        .items
        .iter()
        .any(|it| matches!(it, Item::Service(_)));
    let needs_client_decoders = program_uses_ident_in_exprs(program, "json", false)
        || program
            .items
            .iter()
            .any(|it| matches!(it, Item::Fn(f) if f.extern_from.is_some()));

    let mut body = String::new();
    body.push_str(&super::themes::web_registry(&program.themes));
    if uses_rpc || uses_channel || uses_ui_core || multi_route {
        body.push_str(WEB_RUNTIME_HEAD_JS);
    }
    if uses_channel {
        body.push_str(WEB_CHANNEL_JS);
    }
    if program_uses_view_live(program) {
        body.push_str(WEB_LIVE_JS);
    }
    if uses_rpc {
        body.push_str(WEB_RPC_JS);
    }
    if uses_ui_core {
        body.push_str(WEB_UI_CORE_JS);
    }
    if uses_ui_api || super::uses_ui(program, &["CodeBlock", "FileUpload"]) {
        body.push_str(WEB_UI_TOAST_COPY_JS);
    }
    if uses_ui_api {
        body.push_str(WEB_UI_FX_JS);
    }
    if program_uses_ident_in_exprs(program, "storage", false) {
        body.push_str(WEB_STORAGE_JS);
    }
    if !program.clipboard_calls.is_empty() {
        body.push_str(include_str!("desktop_clipboard.js"));
    }
    if program_uses_ident_in_exprs(program, "device", false) {
        body.push_str(WEB_DEVICE_JS);
    }
    if uses_card {
        body.push_str(WEB_CARD_SPOTLIGHT_JS);
    }
    if uses_modal {
        body.push_str(WEB_MODAL_ESC_JS);
    }
    body.push_str(WEB_VDOM_HEAD_JS);
    if uses_tabs {
        body.push_str(WEB_TABS_JS);
    }
    body.push_str(if uses_svg {
        WEB_VDOM_CREATE_SVG_JS
    } else {
        WEB_VDOM_CREATE_HTML_JS
    });
    body.push_str(WEB_VDOM_PATCH_JS);
    if root_view.is_some() {
        body.push_str(WEB_HYDRATE_JS);
    }
    if super::uses_ui(program, &["CodeBlock"]) {
        body.push_str(WEB_CODEBLOCK_HL_JS);
    }
    if super::uses_ui(program, &["Chart"]) {
        body.push_str(CHART_WEB_JS);
    }
    if super::uses_ui(program, &["Motion"]) {
        body.push_str(include_str!("motion.js"));
        body.push_str(include_str!("motion_web.js"));
    }
    if super::uses_ui(program, &["Scene", "Shape"]) {
        body.push_str(include_str!("scene.js"));
        body.push_str(include_str!("scene_web.js"));
    }
    if super::uses_ui(program, &["Canvas"]) {
        body.push_str(&super::film::runtime(program));
        body.push_str(include_str!("film_player.js"));
        body.push_str(include_str!("film_web.js"));
    }
    if super::uses_ui(program, &["Landscape"]) {
        body.push_str(super::LANDSCAPE_ENGINE);
        body.push_str(include_str!("landscape_web.js"));
    }
    if super::uses_ui(program, &["Solid"]) {
        body.push_str(include_str!("solid.js"));
        body.push_str(include_str!("solid_web.js"));
    }
    if super::uses_ui(program, &["FileUpload"]) {
        body.push_str(include_str!("upload.js"));
        body.push_str(include_str!("file_upload_web.js"));
    }
    body.push_str(&emit_enums_js_opt(program, needs_client_decoders));
    body.push_str(&emit_models_js_opt(
        program,
        &base_ctx,
        needs_client_decoders,
    ));
    let client_fns = emit_client_fns_js(program, &base_ctx);
    if mark {
        body.push_str(&sourcemap::annotate_decls(&client_fns, program, &base_ctx));
    } else {
        body.push_str(&client_fns);
    }

    for item in &program.items {
        if let Item::Service(s) = item {
            body.push_str(&format!("const {} = {{\n", s.name));
            for m in &s.methods {
                let expect_result = m.return_type.as_ref().is_some_and(|t| t.name == "Result");
                body.push_str(&format!(
                    "  async {}(...args) {{ return __ae_rpc({}, {}, args, {}); }},\n",
                    m.name,
                    escape_str(&s.name),
                    escape_str(&m.name),
                    if expect_result { "true" } else { "false" }
                ));
            }
            body.push_str("};\n\n");
        }
    }

    // Only emit __view_<V> for views actually rendered as child components (avoids duplicating mounted route views!)
    let mut referenced_children = HashSet::new();
    let mut has_hold = false;
    for item in &program.items {
        if let Item::View(v) = item {
            super::visit_ui_tags(&v.render, false, &mut |tag, props| {
                has_hold |= tag == "Button" && get_prop(props, "on_long_press").is_some();
                if base_ctx.views.contains(tag) {
                    referenced_children.insert(tag.to_owned());
                }
            });
        }
    }
    if has_hold {
        body.push_str(include_str!("hold_web.js"));
    }
    for item in &program.items {
        if let Item::View(v) = item {
            if referenced_children.contains(&v.name) {
                let mode = UiMode {
                    in_component: true,
                    ssr: false,
                    mark,
                };
                body.push_str(&emit_component_web(v, &base_ctx, mode));
                body.push('\n');
            }
        }
    }

    if multi_route {
        body.push_str(include_str!("routes.js"));
        for v in routed_views(program, &routes) {
            body.push_str(&emit_view_web(v, &base_ctx, uses_modal, uses_ui_core, mark));
            body.push('\n');
        }
        body.push_str("const __ae_routes = __ae_routeTable([\n");
        for r in &routes {
            body.push_str(&format!(
                "  {{ path: {}, mount: mount_{} }},\n",
                escape_str(&r.path),
                r.view_name
            ));
        }
        body.push_str("]);\n");
        body.push_str("let __ae_cleanup = null;\n");
        body.push_str("let __ae_mountedPath = null;\n");
        body.push_str("function __ae_mountCurrentRoute() {\n");
        body.push_str("  const root = document.getElementById(\"app\");\n");
        body.push_str("  if (!root) return;\n");
        body.push_str("  if (typeof __ae_cleanup === \"function\") { __ae_cleanup(); __ae_cleanup = null; }\n");
        // The first call finds the page the server rendered and takes it over.
        body.push_str(
            "  if (!(root.getAttribute && root.getAttribute(\"data-ae-ssr\"))) root.innerHTML = \"\";\n",
        );
        body.push_str("  const pathname = typeof window !== \"undefined\" ? window.location.pathname : \"/\";\n");
        body.push_str("  __ae_mountedPath = pathname;\n");
        body.push_str("  const matched = __ae_matchRoute(__ae_routes, pathname);\n");
        body.push_str("  if (matched) {\n");
        body.push_str("    __ae_cleanup = matched.route.mount(root, matched.params);\n");
        body.push_str("  }\n");
        body.push_str("}\n");
        body.push_str("__ae_onRouteChange = __ae_mountCurrentRoute;\n");
        body.push_str("if (typeof window !== \"undefined\") {\n");
        // A link to "#id" also ends here, and stays on the same page.
        body.push_str("  window.addEventListener(\"popstate\", () => { if (window.location.pathname !== __ae_mountedPath) __ae_mountCurrentRoute(); });\n");
        body.push_str("}\n");
        body.push_str("__ae_mountCurrentRoute();\n");
    } else if let Some(view) = root_view {
        body.push_str(&emit_view_web(
            view,
            &base_ctx,
            uses_modal,
            uses_ui_core,
            mark,
        ));
        body.push_str(&format!(
            "\nmount_{}(document.getElementById(\"app\"));\n",
            view.name
        ));
    } else {
        body.push_str(
            "document.getElementById(\"app\").innerHTML = \"<main class='ae-page'><h1>Backend ready</h1></main>\";\n",
        );
    }

    let core = emit_core_runtime_pruned(program, false, &body);
    let mut out = String::with_capacity(core.len() + body.len() + 32);
    out.push_str("// Generated web application\n");
    out.push_str(&core);
    out.push_str(&body);
    out
}

fn view_ctx(view: &ViewDecl, base_ctx: &EmitCtx) -> EmitCtx {
    let mut ctx = base_ctx.clone();
    ctx.state_prefix = "state".to_string();
    ctx.schedule_fn = "__ae_schedule".to_string();
    ctx.state_setter_mode = StateMode::SyncState;
    ctx.async_service_calls = true;
    for s in &view.states {
        ctx.state_vars.insert(s.name.clone());
    }
    for d in &view.deriveds {
        ctx.derived_vars.insert(d.name.clone());
    }
    for m in &view.methods {
        ctx.async_fns.insert(m.name.clone());
    }
    ctx
}

fn emit_method(m: &FnDecl, ctx: &EmitCtx, mark: bool) -> String {
    let text = indent_block(&emit_fn_js(m, ctx, true), "  ");
    if mark {
        sourcemap::annotate_fn(&text, m, ctx)
    } else {
        text
    }
}

fn emit_hook_body(block: &Block, ctx: &EmitCtx, indent: &str, mark: bool) -> String {
    let text = emit_block_body(block, ctx, false, indent);
    if mark {
        format!(
            "{}{}",
            sourcemap::mark(block.span.start),
            sourcemap::annotate_block(&text, 0, block, ctx)
        )
    } else {
        text
    }
}

fn emit_component_web(view: &ViewDecl, base_ctx: &EmitCtx, mode: UiMode) -> String {
    let ctx = view_ctx(view, base_ctx);
    let here = mark_at(mode.mark, view.name_span);

    let has_lifecycle = !view.states.is_empty()
        || view.on_mount.is_some()
        || !view.on_live.is_empty()
        || !view.on_channel.is_empty()
        || !view.methods.is_empty();

    let mut out = String::new();
    out.push_str(&format!(
        "{here}function __view_{}(__p, __instKey, __compCtx) {{\n",
        view.name
    ));
    out.push_str("  const __p_safe = __p || {};\n");
    if !view.params.is_empty() {
        let pnames: Vec<String> = view.params.iter().map(|p| p.name.clone()).collect();
        out.push_str(&format!(
            "  const {{ {} }} = __p_safe;\n",
            pnames.join(", ")
        ));
    }
    if has_lifecycle {
        out.push_str(&format!(
            "  const __ck = \"{}\" + \":\" + (__p_safe.key != null ? String(__p_safe.key) : String(__instKey || \"0\"));\n",
            view.name
        ));
        out.push_str("  if (__compCtx) __compCtx.active.add(__ck);\n");
        out.push_str("  let state = __compCtx ? __compCtx.states.get(__ck) : null;\n");
        out.push_str("  if (!state) {\n");
        out.push_str("    state = {};\n");
        for s in &view.states {
            out.push_str(&format!(
                "{}    state.{} = {};\n",
                mark_at(mode.mark, s.span),
                s.name,
                emit_expr(&s.init, &ctx)
            ));
        }
        out.push_str(&format!(
            "{here}    if (__compCtx) __compCtx.states.set(__ck, state);\n"
        ));
        out.push_str("  }\n");
        out.push_str("  const __ae_schedule = __compCtx ? __compCtx.schedule : () => {};\n");
        out.push_str("  const __ae_snapshotState = () => Object.fromEntries(Object.entries(state).map(([k, v]) => [k, Array.isArray(v) ? v.slice() : v]));\n");
        out.push_str("  const __ae_restoreState = (snap) => { Object.assign(state, snap); __ae_schedule(); };\n");
    }
    for d in &view.deriveds {
        out.push_str(&format!(
            "{}  const derived_{} = () => ({});\n",
            mark_at(mode.mark, d.span),
            d.name,
            emit_expr(&d.expr, &ctx)
        ));
    }
    for m in &view.methods {
        out.push_str(&emit_method(m, &ctx, mode.mark));
    }
    // Hooks start when the browser mounts the instance. A server render has no
    // instance to mount.
    let has_hooks =
        view.on_mount.is_some() || !view.on_live.is_empty() || !view.on_channel.is_empty();
    if has_hooks && !mode.ssr {
        out.push_str(&format!(
            "{here}  if (__compCtx && !__compCtx.mounted.has(__ck)) {{\n"
        ));
        out.push_str("    __compCtx.mounted.add(__ck);\n");
        out.push_str("    __compCtx.queueMount(() => {\n");
        if let Some(on_mount) = &view.on_mount {
            out.push_str("      (async () => {\n");
            out.push_str(&emit_hook_body(on_mount, &ctx, "        ", mode.mark));
            out.push_str("      })();\n");
        }
        for hook in &view.on_live {
            let models_js: Vec<String> = hook.models.iter().map(|(m, _)| escape_str(m)).collect();
            out.push_str(&format!(
                "      __compCtx.addCleanup(__ck, __ae_subscribeLive([{}], async () => {{\n",
                models_js.join(", ")
            ));
            out.push_str(&emit_hook_body(&hook.body, &ctx, "        ", mode.mark));
            out.push_str("      }));\n");
        }
        for ch in &view.on_channel {
            let mut ch_ctx = ctx.clone();
            ch_ctx.state_vars.remove(&ch.param);
            ch_ctx.derived_vars.remove(&ch.param);
            out.push_str(&format!(
                "      __compCtx.addCleanup(__ck, __ae_subscribeChannel({}, async ({}) => {{\n",
                escape_str(&ch.channel),
                ch.param
            ));
            out.push_str(&emit_hook_body(&ch.body, &ch_ctx, "        ", mode.mark));
            out.push_str("      }));\n");
        }
        out.push_str("    });\n");
        out.push_str("  }\n");
    }
    out.push_str(&format!("{here}  const __children = [];\n"));
    let mut counter = 0usize;
    let empty_loops: Vec<String> = Vec::new();
    for node in &view.render {
        out.push_str(&emit_ui_node_web(
            node,
            &ctx,
            "__children",
            "  ",
            &mut counter,
            &empty_loops,
            mode,
        ));
    }
    out.push_str(&format!("{here}  const __root = __children.length === 1 ? __children[0] : __ae_h(\"div\", {{ className: \"ae-root\" }}, __children);\n"));
    out.push_str("  if (__p_safe.key != null && __root && typeof __root === \"object\") __root.key = __p_safe.key;\n");
    out.push_str("  return __root;\n");
    out.push_str("}\n");
    if mode.mark {
        out.push_str(&sourcemap::mark_end());
    }
    out
}

fn emit_view_web(
    view: &ViewDecl,
    base_ctx: &EmitCtx,
    uses_modal: bool,
    uses_ui_core: bool,
    mark: bool,
) -> String {
    let ctx = view_ctx(view, base_ctx);
    let here = mark_at(mark, view.name_span);
    let mode = UiMode {
        in_component: false,
        ssr: false,
        mark,
    };

    let mut out = String::new();
    out.push_str(&format!(
        "{here}function mount_{}(root, __routeParams = {{}}) {{\n  const __ssr = __ae_ssrTake(root, {});\n",
        view.name,
        escape_str(&view.name)
    ));
    if !view.params.is_empty() {
        let pnames: Vec<String> = view.params.iter().map(|p| p.name.clone()).collect();
        out.push_str(&format!(
            "  const {{ {} }} = __routeParams || {{}};\n",
            pnames.join(", ")
        ));
    }
    out.push_str("  const state = {};\n");
    for s in &view.states {
        out.push_str(&format!(
            "{}  state.{} = {};\n",
            mark_at(mark, s.span),
            s.name,
            emit_expr(&s.init, &ctx)
        ));
    }
    if !view.states.is_empty() {
        out.push_str("  const __ssrInit = __ae_ssrStateTake(__ssr);\n");
        out.push_str("  if (__ssrInit) {\n");
        out.push_str("    for (const __k of Object.keys(__ssrInit)) {\n");
        out.push_str("      if (Object.prototype.hasOwnProperty.call(state, __k)) state[__k] = __ssrInit[__k];\n");
        out.push_str("    }\n");
        out.push_str("  }\n");
    }
    out.push('\n');

    for d in &view.deriveds {
        out.push_str(&format!(
            "{}  const derived_{} = () => ({});\n",
            mark_at(mark, d.span),
            d.name,
            emit_expr(&d.expr, &ctx)
        ));
    }
    out.push('\n');

    out.push_str(&format!("{here}  const __ae_snapshotState = () => Object.fromEntries(Object.entries(state).map(([k, v]) => [k, Array.isArray(v) ? v.slice() : v]));\n"));
    out.push_str(
        "  const __ae_restoreState = (snap) => { Object.assign(state, snap); __ae_schedule(); };\n",
    );
    out.push_str("  let __disposed = false;\n");
    out.push_str("  let __scheduled = false;\n");
    out.push_str("  let __prevVNode = null;\n");
    out.push_str("  const __compStates = new Map();\n");
    out.push_str("  const __compMounted = new Set();\n");
    out.push_str("  const __compCleanups = new Map();\n");
    out.push_str("  const __liveCleanups = [];\n");
    out.push_str("  let __pendingCompMounts = [];\n");
    out.push_str("  const __compCtx = {\n");
    out.push_str("    states: __compStates,\n");
    out.push_str("    mounted: __compMounted,\n");
    out.push_str("    active: new Set(),\n");
    out.push_str("    schedule: __ae_schedule,\n");
    out.push_str("    queueMount(fn) { __pendingCompMounts.push(fn); },\n");
    out.push_str("    addCleanup(ck, fn) { if (!__compCleanups.has(ck)) __compCleanups.set(ck, []); __compCleanups.get(ck).push(fn); },\n");
    out.push_str("  };\n");
    out.push_str("  function __flushCompMounts() {\n");
    out.push_str("    const q = __pendingCompMounts;\n");
    out.push_str("    __pendingCompMounts = [];\n");
    out.push_str("    for (const mf of q) { if (!__disposed) mf(); }\n");
    out.push_str("  }\n");
    out.push_str("  function __ae_schedule() {\n");
    out.push_str("    if (__disposed || __scheduled) return;\n");
    out.push_str("    __scheduled = true;\n");
    out.push_str("    queueMicrotask(() => {\n");
    out.push_str("      __scheduled = false;\n");
    out.push_str("      if (__disposed) return;\n");
    out.push_str("      const next = renderView();\n");
    out.push_str("      __prevVNode = __ae_patch(root, __prevVNode, next);\n");
    if uses_modal {
        out.push_str("      __ae_modalFocus();\n");
    }
    if uses_ui_core {
        out.push_str("      __ae_flushFocus();\n");
    }
    out.push_str("      __flushCompMounts();\n");
    out.push_str("    });\n");
    out.push_str("  }\n\n");

    for m in &view.methods {
        out.push_str(&emit_method(m, &ctx, mark));
        out.push('\n');
    }

    out.push_str(&format!("{here}  function renderView() {{\n"));
    // A route can render a fragment without Page. Do not carry over the
    // preceding screen's palette or motion defaults in that case.
    if !has_page(view) {
        out.push_str("    __ae_useTheme(\"dark\");\n");
    }
    if uses_modal {
        out.push_str("    __aeModalClose = null;\n");
    }
    out.push_str("    __compCtx.active = new Set();\n");
    out.push_str("    const __children = [];\n");
    let mut counter = 0usize;
    let empty_loops: Vec<String> = Vec::new();
    for node in &view.render {
        out.push_str(&emit_ui_node_web(
            node,
            &ctx,
            "__children",
            "    ",
            &mut counter,
            &empty_loops,
            mode,
        ));
    }
    out.push_str(&format!(
        "{here}    for (const __ck of Array.from(__compStates.keys())) {{\n"
    ));
    out.push_str("      if (!__compCtx.active.has(__ck)) {\n");
    out.push_str("        __compStates.delete(__ck);\n");
    out.push_str("        __compMounted.delete(__ck);\n");
    out.push_str("        const __cl = __compCleanups.get(__ck);\n");
    out.push_str("        if (__cl) { for (const __fn of __cl) { try { __fn(); } catch (_) {} } __compCleanups.delete(__ck); }\n");
    out.push_str("      }\n");
    out.push_str("    }\n");
    out.push_str("    return __children.length === 1 ? __children[0] : __ae_h(\"div\", { className: \"ae-root\" }, __children);\n");
    out.push_str("  }\n\n");

    // A page rendered by the server for this view is taken over in place. Any
    // other content of the root is replaced in one step, with no empty frame.
    out.push_str("  __prevVNode = __ae_mount(root, renderView(), __ssr);\n");
    if uses_modal {
        out.push_str("  __ae_modalFocus();\n");
    }
    if uses_ui_core {
        out.push_str("  __ae_flushFocus();\n");
    }
    out.push_str("  __flushCompMounts();\n");

    if let Some(on_mount) = &view.on_mount {
        out.push_str("  (async () => {\n");
        out.push_str(&emit_hook_body(on_mount, &ctx, "    ", mark));
        out.push_str("  })();\n");
    }

    for hook in &view.on_live {
        let models_js: Vec<String> = hook.models.iter().map(|(m, _)| escape_str(m)).collect();
        out.push_str(&format!(
            "  __liveCleanups.push(__ae_subscribeLive([{}], async () => {{\n    if (__disposed) return;\n",
            models_js.join(", ")
        ));
        out.push_str(&emit_hook_body(&hook.body, &ctx, "    ", mark));
        out.push_str("  }));\n");
    }

    for ch in &view.on_channel {
        let mut ch_ctx = ctx.clone();
        ch_ctx.state_vars.remove(&ch.param);
        ch_ctx.derived_vars.remove(&ch.param);
        out.push_str(&format!(
            "  __liveCleanups.push(__ae_subscribeChannel({}, async ({}) => {{\n    if (__disposed) return;\n",
            escape_str(&ch.channel),
            ch.param
        ));
        out.push_str(&emit_hook_body(&ch.body, &ch_ctx, "    ", mark));
        out.push_str("  }));\n");
    }

    out.push_str(&format!("{here}  return () => {{\n"));
    out.push_str("    __disposed = true;\n");
    out.push_str("    for (const __fn of __liveCleanups) { try { __fn(); } catch (_) {} }\n");
    out.push_str("    __liveCleanups.length = 0;\n");
    out.push_str("    for (const __cl of __compCleanups.values()) { for (const __fn of __cl) { try { __fn(); } catch (_) {} } }\n");
    out.push_str("    __compCleanups.clear();\n");
    out.push_str("    __compStates.clear();\n");
    out.push_str("    __compMounted.clear();\n");
    out.push_str("  };\n");
    out.push_str("}\n");
    if mark {
        out.push_str(&sourcemap::mark_end());
    }
    out
}

fn has_page(view: &ViewDecl) -> bool {
    view.render
        .iter()
        .any(|node| matches!(node, UiNode::Element { tag, .. } if tag == "Page"))
}

/// The same view as a pure function from route parameters (and optional
/// prefetched state) to its first tree, plus an optional async `on_mount`
/// loader that runs statically safe read/GET service calls in-process on the
/// server before SSR rendering.
fn emit_ssr_view(view: &ViewDecl, base_ctx: &EmitCtx, service_names: &[String]) -> String {
    let ctx = view_ctx(view, base_ctx);
    let mode = UiMode {
        in_component: false,
        ssr: true,
        mark: false,
    };
    let mut out = format!(
        "function __ssr_{}(__routeParams, __ssrInit) {{\n",
        view.name
    );
    if !view.params.is_empty() {
        let pnames: Vec<String> = view.params.iter().map(|p| p.name.clone()).collect();
        out.push_str(&format!(
            "  const {{ {} }} = __routeParams || {{}};\n",
            pnames.join(", ")
        ));
    }
    out.push_str("  const state = {};\n");
    for s in &view.states {
        out.push_str(&format!(
            "  state.{} = {};\n",
            s.name,
            emit_expr(&s.init, &ctx)
        ));
    }
    if !view.states.is_empty() {
        out.push_str("  if (__ssrInit && typeof __ssrInit === \"object\") {\n");
        out.push_str("    for (const __k of Object.keys(__ssrInit)) {\n");
        out.push_str("      if (Object.prototype.hasOwnProperty.call(state, __k)) state[__k] = __ssrInit[__k];\n");
        out.push_str("    }\n");
        out.push_str("  }\n");
    }
    for d in &view.deriveds {
        out.push_str(&format!(
            "  const derived_{} = () => ({});\n",
            d.name,
            emit_expr(&d.expr, &ctx)
        ));
    }
    // Handlers are built but never called, so the names they close over only
    // have to exist.
    out.push_str("  const __ae_schedule = () => {};\n");
    out.push_str("  const __ae_snapshotState = () => ({});\n");
    out.push_str("  const __ae_restoreState = () => {};\n");
    out.push_str("  const __compCtx = null;\n");
    for m in &view.methods {
        out.push_str(&emit_method(m, &ctx, false));
    }
    if !has_page(view) {
        out.push_str("  __ae_useTheme(\"dark\");\n");
    }
    out.push_str("  const __children = [];\n");
    let mut counter = 0usize;
    for node in &view.render {
        out.push_str(&emit_ui_node_web(
            node,
            &ctx,
            "__children",
            "  ",
            &mut counter,
            &[],
            mode,
        ));
    }
    out.push_str("  return __children.length === 1 ? __children[0] : __ae_h(\"div\", { className: \"ae-root\" }, __children);\n");
    out.push_str("}\n");

    if let Some(on_mount) = &view.on_mount {
        if !view.states.is_empty() && !service_names.is_empty() {
            out.push_str(&format!(
                "async function __ssr_{}_load(__routeParams, __services) {{\n",
                view.name
            ));
            if !view.params.is_empty() {
                let pnames: Vec<String> = view.params.iter().map(|p| p.name.clone()).collect();
                out.push_str(&format!(
                    "  const {{ {} }} = __routeParams || {{}};\n",
                    pnames.join(", ")
                ));
            }
            for sname in service_names {
                out.push_str(&format!(
                    "  const {} = (__services && __services.{}) || __ae_ssrIdle;\n",
                    sname, sname
                ));
            }
            out.push_str("  const state = {};\n");
            for s in &view.states {
                out.push_str(&format!(
                    "  state.{} = {};\n",
                    s.name,
                    emit_expr(&s.init, &ctx)
                ));
            }
            out.push_str("  const __before = __ae_ssrSafeJson(state);\n");
            for d in &view.deriveds {
                out.push_str(&format!(
                    "  const derived_{} = () => ({});\n",
                    d.name,
                    emit_expr(&d.expr, &ctx)
                ));
            }
            out.push_str("  const __ae_schedule = () => {};\n");
            out.push_str("  const __ae_snapshotState = () => ({ ...state });\n");
            out.push_str(
                "  const __ae_restoreState = (snap) => { Object.assign(state, snap); };\n",
            );
            out.push_str("  const __compCtx = null;\n");
            for m in &view.methods {
                out.push_str(&emit_method(m, &ctx, false));
            }
            out.push_str("  try {\n");
            out.push_str(&emit_hook_body(on_mount, &ctx, "    ", false));
            out.push_str("  } catch (_) {}\n");
            out.push_str("  const __after = __ae_ssrSafeJson(state);\n");
            out.push_str("  if (!__after || __after === __before) return null;\n");
            out.push_str("  try { return JSON.parse(__after); } catch (_) { return null; }\n");
            out.push_str("}\n");
        }
    }
    out
}

fn js_opt_str(value: Option<&str>) -> String {
    value.map_or_else(|| "null".to_string(), escape_str)
}

/// One row of the server route table: the view, its renderer, optional async
/// prefetch loader, and the head values known at compile time.
fn ssr_route_js(path: Option<&str>, view: &ViewDecl, has_services: bool) -> String {
    let mut seo = StaticSeoMeta::default();
    collect_static_seo(&view.render, &mut seo);
    let title = seo
        .page_title
        .or(seo.heading)
        .unwrap_or_else(|| view.name.clone());
    let description: Option<String> = seo.description.map(|d| d.chars().take(180).collect());
    let load_prop = if view.on_mount.is_some() && !view.states.is_empty() && has_services {
        format!(", load: __ssr_{}_load", view.name)
    } else {
        String::new()
    };
    format!(
        "{{ {}view: {}, render: __ssr_{}{}, title: {}, description: {} }}",
        path.map(|p| format!("path: {}, ", escape_str(p)))
            .unwrap_or_default(),
        escape_str(&view.name),
        view.name,
        load_prop,
        escape_str(&title),
        js_opt_str(description.as_deref())
    )
}

fn ssr_safe_service_methods(program: &Program) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for item in &program.items {
        let Item::Service(s) = item else { continue };
        let mut methods = Vec::new();
        for m in &s.methods {
            if !m.middlewares.is_empty() || m.schedule.is_some() || m.worker_topic.is_some() {
                continue;
            }
            let has_unsafe_eff = m.uses.iter().any(|u| {
                matches!(
                    u.name.as_str(),
                    "auth"
                        | "auth.user"
                        | "auth.admin"
                        | "fs.write"
                        | "email"
                        | "queue"
                        | "realtime"
                        | "net"
                )
            });
            if has_unsafe_eff {
                continue;
            }
            let safe_verb = match &m.http_route {
                Some(r) => r.method == "GET",
                None => !m
                    .uses
                    .iter()
                    .any(|u| u.name == "db.write" || u.name == "db"),
            };
            if safe_verb {
                methods.push(m.name.clone());
            }
        }
        if !methods.is_empty() {
            out.push((s.name.clone(), methods));
        }
    }
    out
}

/// The server renderer: every routed view as a pure function to a tree, a
/// serializer from tree to HTML and the function that places the result in the
/// document. It declares the same names as the browser bundle, so anything a
/// view can reference there resolves here. Returns nothing for a program with
/// no view. `shares_router` is set where the host module already has the router.
fn emit_ssr_body(program: &Program, shares_router: bool) -> Option<String> {
    let root_view = find_root_view(program)?;
    let mut base_ctx = EmitCtx::from_program(program);
    base_ctx.async_service_calls = true;

    let routes: Vec<&RouteDecl> = program
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Route(r) => Some(r),
            _ => None,
        })
        .collect();
    let multi_route = routes.len() > 1
        || routes
            .iter()
            .any(|r| !route_param_names(&r.path).is_empty());
    let uses_ui_api = program_uses_ident_in_exprs(program, "ui", false);
    let uses_ui_core = uses_ui_api || super::uses_ui(program, &["Link", "CodeBlock", "FileUpload"]);
    let uses_channel =
        program_uses_view_channels(program) || program_uses_ident(program, "realtime");
    let needs_client_decoders = program_uses_ident_in_exprs(program, "json", false)
        || program
            .items
            .iter()
            .any(|it| matches!(it, Item::Fn(f) if f.extern_from.is_some()));

    let mut body = String::new();
    body.push_str(&super::themes::web_registry(&program.themes));
    body.push_str(WEB_SSR_RUNTIME_JS);
    // Browser APIs are only named by handlers, which a server never calls.
    if uses_ui_core {
        body.push_str("const ui = __ae_ssrIdle;\n");
    }
    if program_uses_ident_in_exprs(program, "storage", false) {
        body.push_str("const storage = { get: () => \"\", set() {}, remove() {} };\n");
    }
    if program_uses_ident_in_exprs(program, "device", false) {
        body.push_str("const device = __ae_ssrIdle;\n");
    }
    if uses_channel {
        body.push_str("const realtime = __ae_ssrIdle;\n");
    }
    if super::uses_ui(program, &["Tabs"]) {
        body.push_str(WEB_TABS_JS);
    }
    if super::uses_ui(program, &["CodeBlock"]) {
        body.push_str(WEB_CODEBLOCK_HL_JS);
    }
    if super::uses_ui(program, &["Chart"]) {
        body.push_str(CHART_WEB_JS);
    }
    if super::uses_ui(program, &["Motion"]) {
        body.push_str(include_str!("motion.js"));
        body.push_str(include_str!("motion_web.js"));
    }
    let uses_scene = super::uses_ui(program, &["Scene", "Shape"]);
    if uses_scene {
        body.push_str(include_str!("scene.js"));
        body.push_str(include_str!("scene_web.js"));
    }
    if super::uses_ui(program, &["FileUpload"]) {
        body.push_str(include_str!("file_upload_web.js"));
    }
    body.push_str(&emit_enums_js_opt(program, needs_client_decoders));
    body.push_str(&emit_models_js_opt(
        program,
        &base_ctx,
        needs_client_decoders,
    ));
    body.push_str(&emit_client_fns_js(program, &base_ctx));
    let mut service_names = Vec::new();
    for item in &program.items {
        if let Item::Service(s) = item {
            service_names.push(s.name.clone());
            body.push_str(&format!("const {} = __ae_ssrIdle;\n", s.name));
        }
    }
    let safe_svcs = ssr_safe_service_methods(program);
    let allow_entries: Vec<String> = safe_svcs
        .iter()
        .map(|(sname, ms)| {
            let mlist: Vec<String> = ms.iter().map(|m| escape_str(m)).collect();
            format!("{}: [{}]", escape_str(sname), mlist.join(", "))
        })
        .collect();
    body.push_str(&format!(
        "const __ae_ssrAllow = {{ {} }};\n",
        allow_entries.join(", ")
    ));
    let mut result_entries: Vec<String> = Vec::new();
    for item in &program.items {
        if let Item::Service(s) = item {
            let rmethods: Vec<String> = s
                .methods
                .iter()
                .filter(|m| m.return_type.as_ref().is_some_and(|t| t.name == "Result"))
                .map(|m| escape_str(&m.name))
                .collect();
            if !rmethods.is_empty() {
                result_entries.push(format!(
                    "{}: [{}]",
                    escape_str(&s.name),
                    rmethods.join(", ")
                ));
            }
        }
    }
    body.push_str(&format!(
        "const __ae_ssrResultMethods = {{ {} }};\n",
        result_entries.join(", ")
    ));
    let has_safe_services = !safe_svcs.is_empty();

    let mut referenced_children = HashSet::new();
    let mut has_hold = false;
    for item in &program.items {
        if let Item::View(v) = item {
            super::visit_ui_tags(&v.render, false, &mut |tag, props| {
                has_hold |= tag == "Button" && get_prop(props, "on_long_press").is_some();
                if base_ctx.views.contains(tag) {
                    referenced_children.insert(tag.to_owned());
                }
            });
        }
    }
    if has_hold {
        body.push_str(include_str!("hold_web.js"));
    }
    let mode = UiMode {
        in_component: true,
        ssr: true,
        mark: false,
    };
    for item in &program.items {
        if let Item::View(v) = item {
            if referenced_children.contains(&v.name) {
                body.push_str(&emit_component_web(v, &base_ctx, mode));
            }
        }
    }

    if multi_route {
        if !shares_router {
            body.push_str(include_str!("routes.js"));
        }
        for v in routed_views(program, &routes) {
            body.push_str(&emit_ssr_view(v, &base_ctx, &service_names));
        }
        body.push_str("const __ae_ssrTable = __ae_routeTable([\n");
        for r in &routes {
            if let Some(v) = program.items.iter().find_map(|it| match it {
                Item::View(v) if v.name == r.view_name => Some(v),
                _ => None,
            }) {
                body.push_str(&format!(
                    "  {},\n",
                    ssr_route_js(Some(&r.path), v, has_safe_services)
                ));
            }
        }
        body.push_str("]);\n");
        body.push_str("const __ae_ssrDeclared = { ...__ae_ssrTable, fallback: null };\n");
        body.push_str("function __ae_ssrFind(pathname, declared) {\n  return __ae_matchRoute(declared ? __ae_ssrDeclared : __ae_ssrTable, pathname);\n}\n");
    } else {
        body.push_str(&emit_ssr_view(root_view, &base_ctx, &service_names));
        body.push_str(&format!(
            "const __ae_ssrOnly = {};\n",
            ssr_route_js(None, root_view, has_safe_services)
        ));
        body.push_str("function __ae_ssrFind(pathname, declared) {\n  if (declared && String(pathname || \"/\").split(/[?#]/)[0].replace(/\\/+$/, \"\") !== \"\") return null;\n  return { route: __ae_ssrOnly, params: {} };\n}\n");
    }
    body.push_str(&format!(
        "const __ae_ssrBrand = {};\n",
        escape_str(crate::brand::Brand::for_program(program).title())
    ));
    if uses_scene {
        body.push_str("function __ae_ssrReset() { __ae_paintId = 0; }\n");
    } else {
        body.push_str("function __ae_ssrReset() {}\n");
    }
    body.push_str(WEB_SSR_PAGE_JS);
    Some(body)
}

/// `ssr.mjs`, the renderer as its own ES module next to the Node server. The
/// server imports it on the first page request, so a view edit never changes
/// `server.mjs` and a renderer that fails to load only costs the prerender.
pub(super) fn emit_ssr_module(program: &Program) -> Option<String> {
    let body = emit_ssr_body(program, false)?;
    let core = emit_core_runtime_pruned(program, false, &body);
    let mut out = String::with_capacity(core.len() + body.len() + 160);
    out.push_str("// Generated server renderer: route -> HTML, with no DOM\n");
    out.push_str(&core);
    out.push_str(&body);
    out.push_str(
        "export { __ae_ssrPage as page, __ae_ssrPageAsync as pageAsync, __ae_ssrRender as render, __ae_ssrDeclares as declares };\n",
    );
    Some(out)
}

/// The renderer for a single-file worker: `const __ae_ssr`, or null without a
/// view. It reads the core runtime and the router of the module around it and
/// carries the document, because a worker has no file to read it from.
pub(super) fn emit_ssr_inline(program: &Program) -> String {
    let Some(body) = emit_ssr_body(program, true) else {
        return "const __ae_ssr = null;\n".to_string();
    };
    format!(
        "const __ae_ssr = (() => {{\n  try {{\n{body}const __ae_ssrDocument = {};\nreturn {{ document: __ae_ssrDocument, page: (pathname) => __ae_ssrPage(__ae_ssrDocument, pathname), pageAsync: (pathname, services) => __ae_ssrPageAsync(__ae_ssrDocument, pathname, services), declares: __ae_ssrDeclares }};\n  }} catch (_) {{\n    return null;\n  }}\n}})();\n",
        escape_str(&emit_html(program))
    )
}

fn emit_ui_node_web(
    node: &UiNode,
    ctx: &EmitCtx,
    target: &str,
    indent: &str,
    counter: &mut usize,
    loop_keys: &[String],
    mode: UiMode,
) -> String {
    let text = emit_ui_node_inner(node, ctx, target, indent, counter, loop_keys, mode);
    if !mode.mark {
        return text;
    }
    let (UiNode::Element { span, .. }
    | UiNode::If { span, .. }
    | UiNode::IfLet { span, .. }
    | UiNode::Match { span, .. }
    | UiNode::For { span, .. }) = node;
    format!("{}{}", sourcemap::mark(span.start), text)
}

fn emit_ui_node_inner(
    node: &UiNode,
    ctx: &EmitCtx,
    target: &str,
    indent: &str,
    counter: &mut usize,
    loop_keys: &[String],
    mode: UiMode,
) -> String {
    match node {
        UiNode::If {
            cond,
            then_nodes,
            else_nodes,
            ..
        } => {
            let mut out = format!("{}if ({}) {{\n", indent, emit_expr(cond, ctx));
            let next_indent = format!("{}  ", indent);
            for n in then_nodes {
                out.push_str(&emit_ui_node_web(
                    n,
                    ctx,
                    target,
                    &next_indent,
                    counter,
                    loop_keys,
                    mode,
                ));
            }
            if !else_nodes.is_empty() {
                out.push_str(&format!("{}}} else {{\n", indent));
                for n in else_nodes {
                    out.push_str(&emit_ui_node_web(
                        n,
                        ctx,
                        target,
                        &next_indent,
                        counter,
                        loop_keys,
                        mode,
                    ));
                }
            }
            out.push_str(&format!("{}}}\n", indent));
            out
        }
        UiNode::IfLet {
            pattern,
            expr,
            then_nodes,
            else_nodes,
            ..
        } => {
            let id = *counter;
            *counter += 1;
            let mvar = format!("__ul_{}", id);
            let (cond, binding_stmt, bound_var) = pattern_match_parts(pattern, &mvar, ctx);
            let mut then_ctx = ctx.clone();
            if let Some(bv) = bound_var {
                then_ctx.state_vars.remove(&bv);
                then_ctx.derived_vars.remove(&bv);
            }
            let inner = format!("{}  ", indent);
            let body_indent = format!("{}    ", indent);
            let mut out = format!(
                "{}{{\n{}const {} = {};\n{}if ({}) {{\n",
                indent,
                inner,
                mvar,
                emit_expr(expr, ctx),
                inner,
                cond
            );
            if !binding_stmt.is_empty() {
                out.push_str(&format!("{}{}\n", body_indent, binding_stmt));
            }
            for n in then_nodes {
                out.push_str(&emit_ui_node_web(
                    n,
                    &then_ctx,
                    target,
                    &body_indent,
                    counter,
                    loop_keys,
                    mode,
                ));
            }
            if !else_nodes.is_empty() {
                out.push_str(&format!("{}}} else {{\n", inner));
                for n in else_nodes {
                    out.push_str(&emit_ui_node_web(
                        n,
                        ctx,
                        target,
                        &body_indent,
                        counter,
                        loop_keys,
                        mode,
                    ));
                }
            }
            out.push_str(&format!("{}}}\n{}}}\n", inner, indent));
            out
        }
        UiNode::Match { subject, arms, .. } => {
            let id = *counter;
            *counter += 1;
            let mvar = format!("__um_{}", id);
            let inner = format!("{}  ", indent);
            let body_indent = format!("{}    ", indent);
            let mut out = format!(
                "{}{{\n{}const {} = {};\n",
                indent,
                inner,
                mvar,
                emit_expr(subject, ctx)
            );
            for (idx, arm) in arms.iter().enumerate() {
                let kw = if idx == 0 { "if" } else { "else if" };
                let (cond, binding_stmt, bound_var) = pattern_match_parts(&arm.pattern, &mvar, ctx);
                let mut arm_ctx = ctx.clone();
                if let Some(bv) = bound_var {
                    arm_ctx.state_vars.remove(&bv);
                    arm_ctx.derived_vars.remove(&bv);
                }
                out.push_str(&format!("{}{} ({}) {{\n", inner, kw, cond));
                if !binding_stmt.is_empty() {
                    out.push_str(&format!("{}{}\n", body_indent, binding_stmt));
                }
                for n in &arm.body {
                    out.push_str(&emit_ui_node_web(
                        n,
                        &arm_ctx,
                        target,
                        &body_indent,
                        counter,
                        loop_keys,
                        mode,
                    ));
                }
                out.push_str(&format!("{}}}\n", inner));
            }
            out.push_str(&format!("{}}}\n", indent));
            out
        }
        UiNode::For {
            var, iter, body, ..
        } => {
            let loop_id = *counter;
            *counter += 1;
            let idx_var = format!("__fi_{}", loop_id);
            let key_var = format!("__fk_{}", loop_id);
            let mut inner_ctx = ctx.clone();
            inner_ctx.state_vars.remove(var);
            inner_ctx.derived_vars.remove(var);
            let mut next_loops = loop_keys.to_vec();
            let mut out = String::new();
            if target != "__ae_ink" {
                next_loops.push(key_var.clone());
                out.push_str(&format!("{}let {} = 0;\n", indent, idx_var));
            }
            let items = emit_expr(iter, ctx);
            out.push_str(&format!("{indent}for (const {var} of {items}) {{\n"));
            let next_indent = format!("{}  ", indent);
            if target != "__ae_ink" {
                out.push_str(&format!("{next_indent}const {key_var} = ({var} && typeof {var} === \"object\" && {var}.id != null) ? String({var}.id) : String({idx_var}++);\n"));
            }
            for n in body {
                out.push_str(&emit_ui_node_web(
                    n,
                    &inner_ctx,
                    target,
                    &next_indent,
                    counter,
                    &next_loops,
                    mode,
                ));
            }
            out.push_str(&format!("{}}}\n", indent));
            out
        }
        UiNode::Element {
            tag,
            props,
            children,
            span,
            ..
        } => emit_element_web(
            (tag, props, children, *span),
            ctx,
            target,
            indent,
            counter,
            loop_keys,
            mode,
        ),
    }
}

fn get_prop<'a>(props: &'a [UiProp], name: &str) -> Option<&'a Expr> {
    props
        .iter()
        .find(|p| p.name.as_deref() == Some(name))
        .map(|p| &p.value)
}

fn get_positional_prop(props: &[UiProp], idx: usize) -> Option<&Expr> {
    props
        .iter()
        .filter(|p| p.name.is_none())
        .nth(idx)
        .map(|p| &p.value)
}

fn opt_expr(props: &[UiProp], name: &str, ctx: &EmitCtx, fallback: &str) -> String {
    get_prop(props, name)
        .map(|e| emit_expr(e, ctx))
        .unwrap_or_else(|| fallback.to_string())
}

fn token_class_suffix(props: &[UiProp], ctx: &EmitCtx) -> String {
    let mut parts = Vec::new();
    if let Some(w) = get_prop(props, "width") {
        parts.push(format!(" ae-w-${{{}}}", emit_expr(w, ctx)));
    }
    if let Some(g) = get_prop(props, "grow") {
        parts.push(format!(
            "${{({}) ? \" ae-grow\" : \"\"}}",
            emit_expr(g, ctx)
        ));
    }
    if let Some(r) = get_prop(props, "radius") {
        parts.push(format!(" ae-r-${{{}}}", emit_expr(r, ctx)));
    }
    if let Some(t) = get_prop(props, "tone") {
        parts.push(format!(" ae-tone-${{{}}}", emit_expr(t, ctx)));
    }
    if let Some(h) = get_prop(props, "hide_on") {
        parts.push(format!(" ae-hide-${{{}}}", emit_expr(h, ctx)));
    }
    parts.join("")
}

// Layout defaults belong in CSS so a class can override them. Explicit
// values still use the existing inline styles, including reactive values.
fn layout_style(props: &[UiProp], ctx: &EmitCtx) -> String {
    let mut rules = Vec::new();
    for prop in props {
        let Some(name) = prop.name.as_deref() else {
            continue;
        };
        match name {
            "gap" | "padding" | "height" => rules.push(format!("{name}:${{{}}}px", emit_expr(&prop.value, ctx))),
            "columns" => rules.push(format!("--ae-cols:${{{}}}", emit_expr(&prop.value, ctx))),
            "align" => rules.push(format!(
                r#"align-items:${{(v => v === "start" ? "flex-start" : v === "end" ? "flex-end" : v)({})}}"#,
                emit_expr(&prop.value, ctx)
            )),
            "justify" => rules.push(format!(
                r#"justify-content:${{(v => v === "between" ? "space-between" : v === "around" ? "space-around" : v === "evenly" ? "space-evenly" : v === "end" ? "flex-end" : v === "center" ? "center" : "flex-start")({})}}"#,
                emit_expr(&prop.value, ctx)
            )),
            _ => {}
        }
    }
    if rules.is_empty() {
        String::new()
    } else {
        format!(", style: `{}`", rules.join(";"))
    }
}

// Reuse the existing UI control-flow emitter for if, if let, match and for.
// The draw closure captures view state, but the clock belongs to this Canvas.
pub(super) fn canvas_spec(props: &[UiProp], children: &[UiNode], ctx: &EmitCtx) -> String {
    canvas_spec_mode(props, children, ctx, UiMode::default())
}

fn canvas_spec_mode(props: &[UiProp], children: &[UiNode], ctx: &EmitCtx, mode: UiMode) -> String {
    let options = drawing_props(props, ctx);
    let mut inner = ctx.clone();
    for name in ["seconds", "frame_ms", "progress"] {
        inner.state_vars.remove(name);
        inner.derived_vars.remove(name);
    }
    let mut id = 0;
    let mut body = String::new();
    for node in children {
        body.push_str(&emit_ui_node_web(
            node,
            &inner,
            "__ae_ink",
            "    ",
            &mut id,
            &[],
            mode,
        ));
    }
    format!("{{ {options} draw: (frame_ms, seconds, progress) => {{\n    const __ae_ink = [];\n{body}    return __ae_ink;\n  }} }}")
}

fn drawing_props(props: &[UiProp], ctx: &EmitCtx) -> String {
    props
        .iter()
        .filter_map(|p| {
            let name = p.name.as_deref()?;
            if name == "field" {
                let field = super::field::Field::compile(&p.value).ok()?;
                return Some(format!("field: {}, ", field.emit(ctx)));
            }
            (!matches!(name, "key" | "class"))
                .then(|| format!("{name}: {}, ", emit_expr(&p.value, ctx)))
        })
        .collect()
}

fn emit_element_web(
    element: (&str, &[UiProp], &[UiNode], Span),
    ctx: &EmitCtx,
    target: &str,
    indent: &str,
    counter: &mut usize,
    loop_keys: &[String],
    mode: UiMode,
) -> String {
    let (tag, props, children, span) = element;
    let my_id = *counter;
    *counter += 1;
    let child_var = format!("__c_{}", my_id);
    let mut out = String::new();
    // Set the active theme before rendering the descendants (including Motion
    // inside reusable views). Evaluate a reactive theme expression only once.
    if tag == "Page" {
        let theme = opt_expr(props, "theme", ctx, "\"dark\"");
        out.push_str(&format!(
            "{indent}const __pageTheme_{my_id} = __ae_useTheme({theme});\n"
        ));
    }
    if target == "__ae_ink" {
        let args = drawing_props(props, ctx);
        return format!("{indent}{target}.push({{ op: \"{tag}\", {args}}});\n");
    }
    let has_children = tag != "Canvas" && tag != "Modal" && !children.is_empty();
    if has_children {
        out.push_str(&format!("{}const {} = [];\n", indent, child_var));
        let next_indent = format!("{}  ", indent);
        for c in children {
            out.push_str(&emit_ui_node_web(
                c,
                ctx,
                &child_var,
                &next_indent,
                counter,
                loop_keys,
                mode,
            ));
        }
    }
    let children_arg = if has_children {
        // The children came first. Point the line that builds this node at it too.
        out.push_str(&mark_at(mode.mark, span));
        child_var.as_str()
    } else {
        "[]"
    };
    // All built-in node constructors share the trailing (key, cssClass?) arguments.
    // A conditional sibling can change position on each keystroke. Identify
    // form controls by their source site and the enclosing list items.
    let mut node_args = if let Some(key) = get_prop(props, "key") {
        emit_expr(key, ctx)
    } else if matches!(
        tag,
        "Input" | "Textarea" | "Select" | "Checkbox" | "FileUpload"
    ) {
        if loop_keys.is_empty() {
            format!("\"__ae_form_{my_id}\"")
        } else {
            format!(
                "JSON.stringify([\"__ae_form_{my_id}\", {}])",
                loop_keys.join(", ")
            )
        }
    } else {
        "null".to_string()
    };
    if let Some(class) = get_prop(props, "class") {
        node_args.push_str(", ");
        node_args.push_str(&emit_expr(class, ctx));
    }

    // Engines that draw in the browser leave a sized, labelled placeholder on a
    // server. The browser replaces it with the live element while taking over.
    if mode.ssr && matches!(tag, "Canvas" | "Solid" | "Landscape" | "Modal") {
        let label = get_prop(props, if tag == "Modal" { "title" } else { "alt" })
            .map_or_else(|| "\"\"".to_string(), |e| emit_expr(e, ctx));
        let size: String = ["width", "height", "background", "kind"]
            .iter()
            .filter_map(|name| {
                get_prop(props, name).map(|e| format!(", {name}: {}", emit_expr(e, ctx)))
            })
            .collect();
        let hole = format!(
            "{target}.push(__ae_ssrHole(\"{}\", {{ alt: {label}{size} }}, {node_args}));",
            tag.to_ascii_lowercase()
        );
        if tag == "Modal" {
            let open = opt_expr(props, "open", ctx, "false");
            out.push_str(&format!("{indent}if (Boolean({open})) {{ {hole} }}\n"));
        } else {
            out.push_str(&format!("{indent}{hole}\n"));
        }
        return out;
    }

    match tag {
        "Canvas" => {
            let spec = canvas_spec_mode(
                props,
                children,
                ctx,
                UiMode {
                    mark: mode.mark,
                    ..UiMode::default()
                },
            );
            out.push_str(&format!(
                "{indent}{target}.push(__ae_film({spec}, {node_args}));\n"
            ));
        }
        "Motion" | "Scene" | "Shape" | "Solid" | "Landscape" => {
            let options = props
                .iter()
                .filter_map(|p| {
                    let name = p.name.as_deref()?;
                    if name == "field" {
                        let field = super::field::Field::compile(&p.value).ok()?;
                        return Some(format!("field: {}, ", field.emit(ctx)));
                    }
                    (!matches!(name, "key" | "class"))
                        .then(|| format!("{name}: {}", emit_expr(&p.value, ctx)))
                })
                .collect::<Vec<_>>()
                .join(", ");
            let defaults = if tag == "Motion" {
                "...__ae_activeMotion, "
            } else {
                ""
            };
            let helper = tag.to_ascii_lowercase();
            out.push_str(&format!("{indent}{target}.push(__ae_{helper}({{ {defaults}{options} }}, {children_arg}, {node_args}));\n"));
        }
        "Page" => {
            if let Some(title_expr) = get_prop(props, "title") {
                let title = emit_expr(title_expr, ctx);
                out.push_str(&if mode.ssr {
                    format!("{indent}__ae_ssrMeta.title = String({title});\n")
                } else {
                    format!(
                        "{indent}if (typeof document !== \"undefined\") document.title = String({title});\n"
                    )
                });
            }
            if let Some(lang_expr) = get_prop(props, "lang") {
                let lang = emit_expr(lang_expr, ctx);
                out.push_str(&if mode.ssr {
                    format!("{indent}__ae_ssrMeta.lang = String({lang});\n")
                } else {
                    format!(
                        "{indent}if (typeof document !== \"undefined\" && document.documentElement) document.documentElement.lang = String({lang});\n"
                    )
                });
            }
            let width_cls = if let Some(w_expr) = get_prop(props, "width") {
                format!(" ae-page-w-${{{}}}", emit_expr(w_expr, ctx))
            } else {
                String::new()
            };
            out.push_str(&format!(
                "{indent}{target}.push(__ae_h(\"main\", {{ className: `ae-page ae-page-${{__pageTheme_{my_id}}}{width_cls}` }}, {children_arg}, {node_args}));\n"
            ));
        }
        "Column" | "Grid" | "Split" | "Row" | "Card" => {
            let base = match tag {
                "Column" => "ae-col".to_string(),
                "Grid" => "ae-grid".to_string(),
                "Split" => "ae-split".to_string(),
                "Row" => format!(
                    "ae-row ae-row-compact-${{{}}}",
                    opt_expr(props, "compact", ctx, "\"wrap\"")
                ),
                _ => format!(
                    "ae-card ae-card-${{{}}}",
                    opt_expr(props, "variant", ctx, "\"default\"")
                ),
            };
            let tokens = token_class_suffix(props, ctx);
            let style = layout_style(props, ctx);
            out.push_str(&format!(
                "{indent}{target}.push(__ae_h(\"div\", {{ className: `{base}{tokens}`{style} }}, {children_arg}, {node_args}));\n"
            ));
        }
        "Image" => {
            let src = opt_expr(props, "src", ctx, "\"\"");
            let alt = opt_expr(props, "alt", ctx, "\"\"");
            let style = layout_style(props, ctx);
            let has_click = get_prop(props, "on_click").is_some();
            let on_click = opt_expr(props, "on_click", ctx, "null");
            let cls = if has_click {
                "ae-image ae-image-clickable"
            } else {
                "ae-image"
            };
            out.push_str(&format!(
                "{indent}{target}.push(__ae_h(\"img\", {{ className: \"{cls}\", src: String({src}), alt: String({alt}){style}, onClick: {on_click} }}, [], {node_args}));\n"
            ));
        }
        "Price" => {
            let cents = opt_expr(props, "cents", ctx, "0");
            let size = opt_expr(props, "size", ctx, "\"md\"");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"span\", {{ className: `ae-price ae-price-${{{}}}` }}, [`$${{(Number({}) / 100).toFixed(2)}}`], {}));\n",
                indent, target, size, cents, node_args
            ));
        }
        "SpecRow" => {
            let label = opt_expr(props, "label", ctx, "\"\"");
            let value = opt_expr(props, "value", ctx, "\"\"");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"div\", {{ className: \"ae-spec-row\" }}, [__ae_h(\"span\", {{ className: \"ae-spec-label\" }}, [String({})]), __ae_h(\"span\", {{ className: \"ae-spec-value\" }}, [String({})])], {}));\n",
                indent, target, label, value, node_args
            ));
        }
        "Splash" => {
            let title = opt_expr(props, "title", ctx, "\"Aether\"");
            let subtitle = opt_expr(props, "subtitle", ctx, "\"\"");
            let badge = opt_expr(props, "badge", ctx, "\"\"");
            let visible = opt_expr(props, "visible", ctx, "true");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"div\", {{ className: \"ae-splash\", \"data-visible\": Boolean({}) ? \"true\" : \"false\", \"aria-hidden\": Boolean({}) ? \"false\" : \"true\" }}, [\n",
                indent, target, visible, visible
            ));
            out.push_str(&format!(
                "{}  __ae_h(\"div\", {{ className: \"ae-splash-orb ae-splash-orb-a\" }}, []),\n",
                indent
            ));
            out.push_str(&format!(
                "{}  __ae_h(\"div\", {{ className: \"ae-splash-orb ae-splash-orb-b\" }}, []),\n",
                indent
            ));
            out.push_str(&format!(
                "{}  __ae_h(\"div\", {{ className: \"ae-splash-inner\" }}, [\n",
                indent
            ));
            out.push_str(&format!(
                "{}    __ae_h(\"div\", {{ className: \"ae-splash-mark\" }}, [\"✦\"]),\n",
                indent
            ));
            out.push_str(&format!("{}    ...(String({}) ? [__ae_h(\"span\", {{ className: \"ae-splash-badge\" }}, [String({})])] : []),\n", indent, badge, badge));
            out.push_str(&format!(
                "{}    __ae_h(\"h1\", {{ className: \"ae-splash-title\" }}, [String({})]),\n",
                indent, title
            ));
            out.push_str(&format!("{}    ...(String({}) ? [__ae_h(\"p\", {{ className: \"ae-splash-sub\" }}, [String({})])] : []),\n", indent, subtitle, subtitle));
            out.push_str(&format!("{}    __ae_h(\"div\", {{ className: \"ae-splash-bar\" }}, [__ae_h(\"div\", {{ className: \"ae-splash-bar-fill\" }}, [])]),\n", indent));
            out.push_str(&format!("{}    ...(Array.isArray({}) && {}.length ? [__ae_h(\"div\", {{ className: \"ae-splash-actions\" }}, {})] : [])\n", indent, children_arg, children_arg, children_arg));
            out.push_str(&format!("{}  ])\n", indent));
            out.push_str(&format!("{}], {}));\n", indent, node_args));
        }
        "Modal" => {
            let open = opt_expr(props, "open", ctx, "false");
            let title = opt_expr(props, "title", ctx, "\"\"");
            let subtitle = opt_expr(props, "subtitle", ctx, "\"\"");
            let on_close = opt_expr(props, "on_close", ctx, "null");
            out.push_str(&format!("{}if (Boolean({})) {{\n", indent, open));
            let modal_children = if children.is_empty() {
                "[]".to_string()
            } else {
                out.push_str(&format!("{}  const {} = [];\n", indent, child_var));
                let next_indent = format!("{}  ", indent);
                for c in children {
                    out.push_str(&emit_ui_node_web(
                        c,
                        ctx,
                        &child_var,
                        &next_indent,
                        counter,
                        loop_keys,
                        mode,
                    ));
                }
                child_var.clone()
            };
            out.push_str(&format!(
                "{}  const __mc = {};\n{}  __aeModalClose = typeof __mc === \"function\" ? __mc : null;\n",
                indent, on_close, indent
            ));
            out.push_str(&format!(
                "{}  {}.push(__ae_h(\"div\", {{ className: \"ae-modal-backdrop\", role: \"dialog\", \"aria-modal\": \"true\", \"aria-label\": String({}), onClick: (e) => {{ if (e.target === e.currentTarget && typeof __mc === \"function\") __mc(); }} }}, [\n",
                indent, target, title
            ));
            out.push_str(&format!(
                "{}    __ae_h(\"div\", {{ className: \"ae-modal-dialog\", tabindex: -1 }}, [\n",
                indent
            ));
            out.push_str(&format!(
                "{}      __ae_h(\"div\", {{ className: \"ae-modal-header\" }}, [\n",
                indent
            ));
            out.push_str(&format!(
                "{}        __ae_h(\"div\", {{ className: \"ae-modal-titles\" }}, [\n",
                indent
            ));
            out.push_str(&format!(
                "{}          __ae_h(\"h2\", {{ className: \"ae-modal-title\" }}, [String({})]),\n",
                indent, title
            ));
            out.push_str(&format!(
                "{}          ...(String({}) ? [__ae_h(\"p\", {{ className: \"ae-modal-sub\" }}, [String({})])] : [])\n",
                indent, subtitle, subtitle
            ));
            out.push_str(&format!("{}        ]),\n", indent));
            out.push_str(&format!(
                "{}        __ae_h(\"button\", {{ type: \"button\", className: \"ae-modal-close\", \"aria-label\": \"Close\", onClick: () => {{ if (typeof __mc === \"function\") __mc(); }} }}, [\"✕\"])\n",
                indent
            ));
            out.push_str(&format!("{}      ]),\n", indent));
            out.push_str(&format!(
                "{}      __ae_h(\"div\", {{ className: \"ae-modal-body\" }}, {})\n",
                indent, modal_children
            ));
            out.push_str(&format!("{}    ])\n", indent));
            out.push_str(&format!("{}  ], {}));\n", indent, node_args));
            out.push_str(&format!("{}}}\n", indent));
        }
        "Heading" => {
            let text = get_prop(props, "text")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            let focus = get_prop(props, "control_id")
                // The id is what a Link to "#id" looks for.
                .map(|id| {
                    let id = emit_expr(id, ctx);
                    format!(", id: {id}, \"data-ae-id\": {id}, tabindex: -1")
                })
                .unwrap_or_default();
            let (tag, class) = match get_prop(props, "level") {
                None => ("\"h1\"".to_string(), "\"ae-heading\"".to_string()),
                Some(level) => {
                    let level = emit_expr(level, ctx);
                    let level = format!("Math.min(6, Math.max(1, {level}))");
                    (
                        format!("\"h\" + {level}"),
                        format!("\"ae-heading ae-heading-\" + {level}"),
                    )
                }
            };
            out.push_str(&format!(
                "{indent}{target}.push(__ae_h({tag}, {{ className: {class}{focus} }}, [String({text})], {node_args}));\n"
            ));
        }
        "Subheading" => {
            let text = get_prop(props, "text")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"p\", {{ className: \"ae-subheading\" }}, [String({})], {}));\n",
                indent, target, text, node_args
            ));
        }
        "Text" => {
            let text = get_prop(props, "text")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            let strike = opt_expr(props, "strike", ctx, "false");
            let muted = opt_expr(props, "muted", ctx, "false");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"span\", {{ className: `ae-text${{({}) ? \" ae-strike\" : \"\"}}${{({}) ? \" ae-muted\" : \"\"}}` }}, [String({})], {}));\n",
                indent, target, strike, muted, text, node_args
            ));
        }
        "Badge" => {
            let text = get_prop(props, "text")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            let tone = opt_expr(props, "tone", ctx, "\"neutral\"");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"span\", {{ className: `ae-badge ae-badge-${{{}}}`, \"data-ae-id\": {} }}, [String({})], {}));\n",
                indent, target, tone, control_id, text, node_args
            ));
        }
        "Stat" => {
            let label = opt_expr(props, "label", ctx, "\"\"");
            let value = opt_expr(props, "value", ctx, "\"0\"");
            let tone = opt_expr(props, "tone", ctx, "\"neutral\"");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"div\", {{ className: `ae-stat ae-stat-${{{}}}` }}, [__ae_h(\"div\", {{ className: \"ae-stat-top\" }}, [__ae_h(\"span\", {{ className: `ae-dot ae-dot-${{{}}}` }}, []), __ae_h(\"span\", {{ className: \"ae-stat-label\" }}, [String({})])]), __ae_h(\"div\", {{ className: \"ae-stat-value\" }}, [String({})])], {}));\n",
                indent, target, tone, tone, label, value, node_args
            ));
        }
        "ProgressBar" => {
            let value = opt_expr(props, "value", ctx, "0");
            let max = opt_expr(props, "max", ctx, "100");
            let label = opt_expr(props, "label", ctx, "\"Progreso\"");
            out.push_str(&format!(
                "{}{{ const __pv = Number({}) || 0; const __pm = Number({}) || 0; const __pct = __pm <= 0 ? 0 : Math.min(100, Math.max(0, Math.round((__pv / __pm) * 100))); {}.push(__ae_h(\"div\", {{ className: \"ae-progress-wrap\" }}, [__ae_h(\"div\", {{ className: \"ae-progress-head\" }}, [__ae_h(\"span\", {{ className: \"ae-progress-label\" }}, [String({})]), __ae_h(\"span\", {{ className: \"ae-progress-pct\" }}, [`${{__pct}} %`])]), __ae_h(\"div\", {{ className: \"ae-progress-track\", role: \"progressbar\", \"aria-label\": String({}), \"aria-valuemin\": \"0\", \"aria-valuemax\": \"100\", \"aria-valuenow\": String(__pct) }}, [__ae_h(\"div\", {{ className: \"ae-progress-fill\", style: `width:${{__pct}}%` }}, [])])], {})); }}\n",
                indent, value, max, target, label, label, node_args
            ));
        }
        "Banner" => {
            let text = get_prop(props, "text")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            let tone = opt_expr(props, "tone", ctx, "\"info\"");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"div\", {{ className: `ae-banner ae-banner-${{{}}}` }}, [__ae_h(\"span\", {{ className: \"ae-banner-msg\", role: \"status\", \"aria-live\": \"polite\" }}, [String({})]), ...(Array.isArray({}) && {}.length ? [__ae_h(\"div\", {{ className: \"ae-banner-actions\" }}, {})] : [])], {}));\n",
                indent, target, tone, text, children_arg, children_arg, children_arg, node_args
            ));
        }
        "EmptyState" => {
            let title = get_prop(props, "title")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"Sin elementos\"".to_string());
            let subtitle = opt_expr(props, "subtitle", ctx, "\"\"");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"div\", {{ className: \"ae-empty\" }}, [__ae_h(\"div\", {{ className: \"ae-empty-title\" }}, [String({})]), __ae_h(\"div\", {{ className: \"ae-empty-sub\" }}, [String({})]), ...(Array.isArray({}) && {}.length ? [__ae_h(\"div\", {{ className: \"ae-empty-actions\" }}, {})] : [])], {}));\n",
                indent, target, title, subtitle, children_arg, children_arg, children_arg, node_args
            ));
        }
        "Divider" => {
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"hr\", {{ className: \"ae-divider\" }}, [], {}));\n",
                indent, target, node_args
            ));
        }
        "Slot" => {
            out.push_str(&format!(
                "{}if (typeof __p_safe !== \"undefined\" && Array.isArray(__p_safe.children) && __p_safe.children.length > 0) {{ {}.push(...__p_safe.children); }}",
                indent, target
            ));
            if has_children {
                out.push_str(&format!(
                    " else {{ {}.push(...{}); }}\n",
                    target, children_arg
                ));
            } else {
                out.push('\n');
            }
        }
        "Input" => {
            let placeholder = opt_expr(props, "placeholder", ctx, "\"\"");
            let label = opt_expr(props, "label", ctx, "null");
            let kind = opt_expr(props, "kind", ctx, "\"text\"");
            let disabled = opt_expr(props, "disabled", ctx, "false");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            let grow = opt_expr(props, "grow", ctx, "true");
            let fill = get_prop(props, "autocomplete")
                .map(|e| format!(", autocomplete: {}", emit_expr(e, ctx)))
                .unwrap_or_default();
            // The state changes before the handler runs, so the handler can read it.
            let notify = get_prop(props, "on_change")
                .map(|e| format!(" ({})(e.target.value);", emit_expr(e, ctx)));
            let (val_js, on_input_js) = match get_prop(props, "value") {
                Some(Expr {
                    kind: ExprKind::Bind(state_name),
                    ..
                }) => (
                    format!("state.{}", state_name),
                    format!(
                        "(e) => {{ state.{} = e.target.value; __ae_schedule();{} }}",
                        state_name,
                        notify.unwrap_or_default()
                    ),
                ),
                value => (
                    value.map_or("\"\"".to_string(), |e| emit_expr(e, ctx)),
                    notify.map_or("null".to_string(), |call| format!("(e) => {{{call} }}")),
                ),
            };
            let submit_js = get_prop(props, "on_submit").map(|h| emit_expr(h, ctx));
            let cancel_js = get_prop(props, "on_cancel").map(|h| emit_expr(h, ctx));
            let on_keydown_js = match (submit_js, cancel_js) {
                (Some(sub), Some(can)) => format!(
                    "(e) => {{ if (e.key === \"Enter\") {{ e.preventDefault(); ({})(); }} else if (e.key === \"Escape\") {{ e.preventDefault(); ({})(); }} }}",
                    sub, can
                ),
                (Some(sub), None) => format!(
                    "(e) => {{ if (e.key === \"Enter\") {{ e.preventDefault(); ({})(); }} }}",
                    sub
                ),
                (None, Some(can)) => format!(
                    "(e) => {{ if (e.key === \"Escape\") {{ e.preventDefault(); ({})(); }} }}",
                    can
                ),
                (None, None) => "null".to_string(),
            };
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"input\", {{ type: ({} || \"text\"), className: ({}) ? \"ae-input ae-input-grow\" : \"ae-input\", value: {}, placeholder: {}, \"aria-label\": {}, disabled: Boolean({}), \"data-ae-id\": {}{fill}, onInput: {}, onKeyDown: {} }}, [], {}));\n",
                indent, target, kind, grow, val_js, placeholder, label, disabled, control_id, on_input_js, on_keydown_js, node_args
            ));
        }
        "Select" => {
            let options = opt_expr(props, "options", ctx, "[]");
            let label = opt_expr(props, "label", ctx, "null");
            let disabled = opt_expr(props, "disabled", ctx, "false");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            let on_keydown_js = match get_prop(props, "on_cancel") {
                Some(can) => format!(
                    "(e) => {{ if (e.key === \"Escape\") {{ e.preventDefault(); ({})(); }} }}",
                    emit_expr(can, ctx)
                ),
                None => "null".to_string(),
            };
            // Without a label for every option, the value itself is what people read.
            let (item, shown) = match get_prop(props, "labels") {
                Some(e) => ("opt, __at", format!("({})[__at] ?? opt", emit_expr(e, ctx))),
                None => ("opt", "opt".to_string()),
            };
            let user_on_change = get_prop(props, "on_change").map(|e| emit_expr(e, ctx));
            let (val_js, on_change_js) = match (get_prop(props, "value"), user_on_change) {
                (
                    Some(Expr {
                        kind: ExprKind::Bind(state_name),
                        ..
                    }),
                    Some(cb),
                ) => (
                    format!("state.{}", state_name),
                    format!(
                        "(e) => {{ const __v = e.target.value; state.{} = __v; __ae_schedule(); ({})(__v); }}",
                        state_name, cb
                    ),
                ),
                (
                    Some(Expr {
                        kind: ExprKind::Bind(state_name),
                        ..
                    }),
                    None,
                ) => (
                    format!("state.{}", state_name),
                    format!(
                        "(e) => {{ state.{} = e.target.value; __ae_schedule(); }}",
                        state_name
                    ),
                ),
                (Some(e), Some(cb)) => (
                    emit_expr(e, ctx),
                    format!("(e) => {{ ({})(e.target.value); }}", cb),
                ),
                (Some(e), None) => (emit_expr(e, ctx), "null".to_string()),
                (None, Some(cb)) => (
                    "\"\"".to_string(),
                    format!("(e) => {{ ({})(e.target.value); }}", cb),
                ),
                (None, None) => ("\"\"".to_string(), "null".to_string()),
            };
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"select\", {{ className: \"ae-select\", value: {}, \"aria-label\": {}, disabled: Boolean({}), \"data-ae-id\": {}, onChange: {}, onKeyDown: {} }}, ({}).map(({item}) => __ae_h(\"option\", {{ value: String(opt), selected: String(opt) === String({}) }}, [String({shown})])), {}));\n",
                indent, target, val_js, label, disabled, control_id, on_change_js, on_keydown_js, options, val_js, node_args
            ));
        }
        "Button" => {
            let label = get_prop(props, "label")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"Button\"".to_string());
            let variant = opt_expr(props, "variant", ctx, "\"primary\"");
            let size = opt_expr(props, "size", ctx, "\"md\"");
            let has_active = get_prop(props, "active").is_some();
            let active = opt_expr(props, "active", ctx, "false");
            let disabled = opt_expr(props, "disabled", ctx, "false");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            let on_click = opt_expr(props, "on_click", ctx, "null");
            let on_keydown_js = match get_prop(props, "on_cancel") {
                Some(can) => format!(
                    "(e) => {{ if (e.key === \"Escape\") {{ e.preventDefault(); ({})(); }} }}",
                    emit_expr(can, ctx)
                ),
                None => "null".to_string(),
            };
            let accessible = opt_expr(props, "accessibility_label", ctx, "null");
            let events = match get_prop(props, "on_long_press") {
                Some(hold) => format!(
                    "...__ae_hold({on_click}, {}, {on_keydown_js})",
                    emit_expr(hold, ctx)
                ),
                None => format!("onClick: {on_click}, onKeyDown: {on_keydown_js}"),
            };
            let aria_pressed = if has_active {
                format!("String(Boolean({}))", active)
            } else {
                "null".to_string()
            };
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"button\", {{ type: \"button\", className: `ae-btn ae-btn-${{{}}} ae-btn-size-${{{}}}${{({}) ? \" ae-btn-active\" : \"\"}}`, \"aria-pressed\": {}, disabled: Boolean({}), \"data-ae-id\": {}, \"aria-label\": {accessible}, {events} }}, [String({})], {}));\n",
                indent, target, variant, size, active, aria_pressed, disabled, control_id, label, node_args
            ));
        }
        "Checkbox" => {
            let label = opt_expr(props, "label", ctx, "null");
            let disabled = opt_expr(props, "disabled", ctx, "false");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            let user_on_change = get_prop(props, "on_change").map(|e| emit_expr(e, ctx));
            let (checked_js, on_change_js) = match (get_prop(props, "checked"), user_on_change) {
                (
                    Some(Expr {
                        kind: ExprKind::Bind(state_name),
                        ..
                    }),
                    Some(cb),
                ) => (
                    format!("state.{}", state_name),
                    format!(
                        "(e) => {{ const __next = Boolean(e.target.checked); state.{} = __next; __ae_schedule(); ({})(__next); }}",
                        state_name, cb
                    ),
                ),
                (
                    Some(Expr {
                        kind: ExprKind::Bind(state_name),
                        ..
                    }),
                    None,
                ) => (
                    format!("state.{}", state_name),
                    format!(
                        "(e) => {{ state.{} = Boolean(e.target.checked); __ae_schedule(); }}",
                        state_name
                    ),
                ),
                (Some(e), Some(cb)) => {
                    let expr_js = emit_expr(e, ctx);
                    (
                        expr_js.clone(),
                        format!(
                            "(e) => {{ const __next = Boolean(e.target.checked); e.target.checked = Boolean({}); ({})(__next); }}",
                            expr_js, cb
                        ),
                    )
                }
                (Some(e), None) => (emit_expr(e, ctx), "null".to_string()),
                (None, Some(cb)) => (
                    "false".to_string(),
                    format!(
                        "(e) => {{ const __next = Boolean(e.target.checked); e.target.checked = false; ({})(__next); }}",
                        cb
                    ),
                ),
                (None, None) => ("false".to_string(), "null".to_string()),
            };
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"input\", {{ type: \"checkbox\", className: \"ae-checkbox\", checked: Boolean({}), \"aria-label\": {}, disabled: Boolean({}), \"data-ae-id\": {}, onChange: {} }}, [], {}));\n",
                indent, target, checked_js, label, disabled, control_id, on_change_js, node_args
            ));
        }
        "Link" => {
            let to = opt_expr(props, "to", ctx, "\"/\"");
            let label = get_prop(props, "label")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            let variant = opt_expr(props, "variant", ctx, "\"default\"");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            let current = get_prop(props, "current")
                .map(|e| {
                    format!(
                        ", \"aria-current\": ({}) ? \"page\" : null",
                        emit_expr(e, ctx)
                    )
                })
                .unwrap_or_default();
            out.push_str(&format!(
                "{}{{ const __rawTo = String({} || \"/\").replace(/[\\u0000-\\u001F\\u007F]+/g, \"\").trim(); const __safeTo = (!__rawTo.includes(\"..\") && /^(\\/(?!\\/)|\\.\\/|#|https?:\\/\\/|mailto:|tel:)/i.test(__rawTo)) ? __rawTo : \"#\"; const __isExt = /^https?:\\/\\//i.test(__safeTo); const __linkChildren = Array.isArray({}) && {}.length ? {} : [String({})]; {}.push(__ae_h(\"a\", {{ className: `ae-link ae-link-${{{}}}`, href: __safeTo, target: __isExt ? \"_blank\" : null, rel: __isExt ? \"noopener noreferrer\" : null, \"data-ae-id\": {}{current}, onClick: (e) => {{ if (!__isExt && __safeTo.startsWith(\"/\") && e.button === 0 && !e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey) {{ e.preventDefault(); ui.navigate(__safeTo); }} }} }}, __linkChildren, {})); }}\n",
                indent, to, children_arg, children_arg, children_arg, label, target, variant, control_id, node_args
            ));
        }
        "Textarea" => {
            let rows = opt_expr(props, "rows", ctx, "3");
            let placeholder = opt_expr(props, "placeholder", ctx, "\"\"");
            let label = opt_expr(props, "label", ctx, "null");
            let disabled = opt_expr(props, "disabled", ctx, "false");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            let max_length = opt_expr(props, "max_length", ctx, "null");
            let (val_js, on_input_js) = match get_prop(props, "value") {
                Some(Expr {
                    kind: ExprKind::Bind(state_name),
                    ..
                }) => (
                    format!("state.{}", state_name),
                    format!(
                        "(e) => {{ state.{} = e.target.value; if (!e.isComposing) __ae_schedule(); }}",
                        state_name
                    ),
                ),
                Some(e) => (emit_expr(e, ctx), "null".to_string()),
                None => ("\"\"".to_string(), "null".to_string()),
            };
            let on_comp_end = match get_prop(props, "value") {
                Some(Expr {
                    kind: ExprKind::Bind(state_name),
                    ..
                }) => format!(
                    "(e) => {{ e.target.__aeComposing = false; state.{} = e.target.value; __ae_schedule(); }}",
                    state_name
                ),
                _ => "null".to_string(),
            };
            let submit_js = get_prop(props, "on_submit").map(|h| emit_expr(h, ctx));
            let cancel_js = get_prop(props, "on_cancel").map(|h| emit_expr(h, ctx));
            let on_keydown_js = match (submit_js, cancel_js) {
                (Some(sub), Some(can)) => format!(
                    "(e) => {{ if ((e.metaKey || e.ctrlKey) && e.key === \"Enter\") {{ e.preventDefault(); ({})(); }} else if (e.key === \"Escape\") {{ e.preventDefault(); ({})(); }} }}",
                    sub, can
                ),
                (Some(sub), None) => format!(
                    "(e) => {{ if ((e.metaKey || e.ctrlKey) && e.key === \"Enter\") {{ e.preventDefault(); ({})(); }} }}",
                    sub
                ),
                (None, Some(can)) => format!(
                    "(e) => {{ if (e.key === \"Escape\") {{ e.preventDefault(); ({})(); }} }}",
                    can
                ),
                (None, None) => "null".to_string(),
            };
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"textarea\", {{ className: \"ae-textarea\", rows: Number({}) || 3, value: {}, placeholder: {}, \"aria-label\": {}, disabled: Boolean({}), maxLength: {}, \"data-ae-id\": {}, onCompositionStart: (e) => {{ e.target.__aeComposing = true; }}, onCompositionEnd: {}, onInput: {}, onKeyDown: {} }}, [], {}));\n",
                indent, target, rows, val_js, placeholder, label, disabled, max_length, control_id, on_comp_end, on_input_js, on_keydown_js, node_args
            ));
        }
        "Spinner" => {
            let label = get_prop(props, "label")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            let size = opt_expr(props, "size", ctx, "\"md\"");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"div\", {{ className: `ae-spinner ae-spinner-${{{}}}`, role: \"status\", \"aria-live\": \"polite\" }}, [__ae_h(\"span\", {{ className: \"ae-spinner-ring\" }}, []), ...(String({}) ? [__ae_h(\"span\", {{ className: \"ae-spinner-label\" }}, [String({})])] : [])], {}));\n",
                indent, target, size, label, label, node_args
            ));
        }
        "Tabs" => {
            let items = opt_expr(props, "items", ctx, "[]");
            let active = opt_expr(props, "active", ctx, "\"\"");
            let control_id = opt_expr(props, "control_id", ctx, "null");
            let on_change = match get_prop(props, "on_change") {
                Some(h) => emit_expr(h, ctx),
                None => "null".to_string(),
            };
            out.push_str(&format!(
                "{}{{ const __tabItems = Array.isArray({}) ? {} : []; const __tabActive = String({}); const __tabCb = {}; {}.push(__ae_h(\"div\", {{ className: \"ae-tabs\", role: \"tablist\", \"data-ae-id\": {} }}, __tabItems.map((__t, __i) => {{ const __tv = String(__t); const __sel = __tv === __tabActive; return __ae_h(\"button\", {{ type: \"button\", role: \"tab\", \"aria-selected\": String(__sel), tabindex: __sel || (__i === 0 && !__tabItems.some(t => String(t) === __tabActive)) ? 0 : -1, onKeyDown: __ae_tabKey, className: __sel ? \"ae-tab ae-tab-active\" : \"ae-tab\", onClick: (event) => {{ event.currentTarget.focus(); if (typeof __tabCb === \"function\") __tabCb(__tv); }} }}, [__tv], __tv); }}), {})); }}\n",
                indent, items, items, active, on_change, target, control_id, node_args
            ));
        }
        "Avatar" => {
            let name = opt_expr(props, "name", ctx, "\"\"");
            let src = opt_expr(props, "src", ctx, "\"\"");
            let size = opt_expr(props, "size", ctx, "\"md\"");
            let tone = opt_expr(props, "tone", ctx, "\"accent\"");
            out.push_str(&format!(
                "{}{{ const __avName = String({} || \"\").trim(); const __avSrc = String({} || \"\").trim(); const __avParts = __avName ? __avName.split(/\\s+/).filter(Boolean) : []; const __avInit = __avParts.length >= 2 ? (__avParts[0][0] + __avParts[__avParts.length - 1][0]).toUpperCase() : (__avName.slice(0, 2).toUpperCase() || \"?\"); {}.push(__ae_h(\"div\", {{ className: `ae-avatar ae-avatar-${{{}}} ae-avatar-${{{}}}`, title: __avName || null, \"aria-label\": __avName || \"Avatar\" }}, __avSrc ? [__ae_h(\"img\", {{ className: \"ae-avatar-img\", src: __avSrc, alt: __avName }}, [])] : [__ae_h(\"span\", {{ className: \"ae-avatar-initials\" }}, [__avInit])], {})); }}\n",
                indent, name, src, target, size, tone, node_args
            ));
        }
        "Table" => {
            let columns = opt_expr(props, "columns", ctx, "[]");
            let rows = opt_expr(props, "rows", ctx, "[]");
            let empty_text = opt_expr(props, "empty_text", ctx, "\"Sin registros\"");
            out.push_str(&format!(
                "{}{{ const __tCols = Array.isArray({}) ? {} : []; const __tRows = Array.isArray({}) ? {} : []; const __tEmpty = String({}); {}.push(__ae_h(\"div\", {{ className: \"ae-table-wrap\" }}, [__ae_h(\"table\", {{ className: \"ae-table\" }}, [__ae_h(\"thead\", {{}}, [__ae_h(\"tr\", {{}}, __tCols.map((__c) => __ae_h(\"th\", {{}}, [String(__c)])))]), __ae_h(\"tbody\", {{}}, __tRows.length ? __tRows.map((__r, __ri) => __ae_h(\"tr\", {{}}, (Array.isArray(__r) ? __r : []).map((__cell) => __ae_h(\"td\", {{}}, [String(__cell ?? \"\")])), String(__ri))) : [__ae_h(\"tr\", {{ className: \"ae-table-empty-row\" }}, [__ae_h(\"td\", {{ colSpan: String(Math.max(1, __tCols.length)) }}, [__tEmpty])])])])], {})); }}\n",
                indent, columns, columns, rows, rows, empty_text, target, node_args
            ));
        }
        "CodeBlock" => {
            let code = get_prop(props, "code")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"\"".to_string());
            let lang = opt_expr(props, "lang", ctx, "\"ae\"");
            let title = opt_expr(props, "title", ctx, "\"\"");
            let copyable = opt_expr(props, "copyable", ctx, "true");
            out.push_str(&format!(
                "{}{{ const __cbCode = String({}); const __cbLang = String({}); const __cbTitle = String({}) || __cbLang; const __cbCopy = Boolean({}); {}.push(__ae_h(\"div\", {{ className: \"ae-codeblock\" }}, [__ae_h(\"div\", {{ className: \"ae-codeblock-head\" }}, [__ae_h(\"span\", {{ className: \"ae-codeblock-title\" }}, [__cbTitle]), ...(__cbCopy ? [__ae_h(\"button\", {{ type: \"button\", className: \"ae-codeblock-copy\", onClick: () => {{ ui.copy(__cbCode); ui.toast(\"Copied to clipboard\"); }} }}, [\"Copy\"])] : [])]), __ae_h(\"pre\", {{ className: \"ae-codeblock-pre\" }}, [__ae_h(\"code\", {{ className: `ae-codeblock-code ae-lang-${{__cbLang}}` }}, __ae_hlCode(__cbCode, __cbLang))])], {})); }}\n",
                indent, code, lang, title, copyable, target, node_args
            ));
        }
        "FileUpload" => {
            let label = get_prop(props, "label")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"Upload file\"".to_string());
            let accept = opt_expr(props, "accept", ctx, "\"*/*\"");
            let disabled = opt_expr(props, "disabled", ctx, "false");
            let control_id = opt_expr(props, "control_id", ctx, "\"\"");
            let on_upload = opt_expr(props, "on_upload", ctx, "null");
            let on_error = opt_expr(props, "on_error", ctx, "ui.toast");
            out.push_str(&format!(
                "{}{}.push(__ae_fileInput({}, {}, {}, {}, {}, {}, {}));\n",
                indent, target, label, accept, disabled, control_id, on_upload, on_error, node_args
            ));
        }
        "Chart" => {
            let kind = opt_expr(props, "kind", ctx, "\"bar\"");
            let title = opt_expr(props, "title", ctx, "\"\"");
            let labels = opt_expr(props, "labels", ctx, "[]");
            let values = opt_expr(props, "values", ctx, "[]");
            let tone = opt_expr(props, "tone", ctx, "\"accent\"");
            let height = opt_expr(props, "height", ctx, "180");
            out.push_str(&format!(
                "{}{}.push(__ae_renderChart({}, {}, {}, {}, {}, {}, {}));\n",
                indent, target, kind, title, labels, values, tone, height, node_args
            ));
        }
        "Accordion" => {
            let title = get_prop(props, "title")
                .or_else(|| get_positional_prop(props, 0))
                .map(|e| emit_expr(e, ctx))
                .unwrap_or_else(|| "\"Details\"".to_string());
            let open = opt_expr(props, "open", ctx, "false");
            out.push_str(&format!(
                "{}{}.push(__ae_h(\"details\", {{ className: \"ae-accordion\", open: Boolean({}) ? \"open\" : undefined }}, [__ae_h(\"summary\", {{ className: \"ae-accordion-head\" }}, [String({})]), __ae_h(\"div\", {{ className: \"ae-accordion-body\" }}, {})], {}));\n",
                indent, target, open, title, children_arg, node_args
            ));
        }
        other => {
            if ctx.views.contains(other) {
                let mut pairs = Vec::new();
                for prop in props {
                    if let Some(pname) = &prop.name {
                        pairs.push(format!("{}: {}", pname, emit_expr(&prop.value, ctx)));
                    }
                }
                if has_children {
                    pairs.push(format!("children: {}", children_arg));
                }
                let mut key_parts = Vec::new();
                if mode.in_component {
                    key_parts.push("${__instKey || \"\"}".to_string());
                }
                key_parts.push(format!("s{}", my_id));
                for lk in loop_keys {
                    key_parts.push(format!("${{{}}}", lk));
                }
                let inst_key_js = format!("`{}`", key_parts.join("/"));
                out.push_str(&format!(
                    "{}{}.push(__view_{}({{ {} }}, {}, __compCtx));\n",
                    indent,
                    target,
                    other,
                    pairs.join(", "),
                    inst_key_js
                ));
            } else {
                out.push_str(&format!(
                    "{}{}.push(__ae_h(\"div\", {{ \"data-aether\": {} }}, {}, {}));\n",
                    indent,
                    target,
                    escape_str(other),
                    children_arg,
                    node_args
                ));
            }
        }
    }
    out
}

fn indent_block(s: &str, prefix: &str) -> String {
    s.lines()
        .map(|l| {
            if l.is_empty() {
                String::new()
            } else {
                format!("{}{}", prefix, l)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

const WEB_RUNTIME_HEAD_JS: &str = r##"
const __AE_NET_ERR = "Could not connect. Please try again.";
let __aeAuthToken = (() => {
  try {
    if (typeof localStorage !== "undefined") return localStorage.getItem("__ae_token") || "";
  } catch (_) {}
  return "";
})();
let __ae_onRouteChange = null;
"##;

const WEB_CHANNEL_JS: &str = r##"
function __ae_subscribeChannel(channel, handler) {
  if (typeof WebSocket === "undefined" || typeof location === "undefined") {
    return () => {};
  }
  let closed = false;
  let ws = null;
  let timer = null;
  let delay = 800;
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  const url = `${proto}//${location.host}/_aether/ws?channel=${encodeURIComponent(String(channel))}`;
  function connect() {
    if (closed) return;
    try {
      ws = new WebSocket(url);
      ws.onopen = () => { delay = 800; };
      ws.onmessage = (ev) => {
        if (closed) return;
        let payload = String(ev.data ?? "");
        try {
          const parsed = JSON.parse(payload);
          if (parsed && typeof parsed.payload === "string") payload = parsed.payload;
        } catch (_) {}
        try { Promise.resolve(handler(payload)).catch(() => {}); } catch (_) {}
      };
      ws.onclose = () => {
        ws = null;
        if (!closed) {
          timer = setTimeout(connect, delay);
          delay = Math.min(delay * 2, 5000);
        }
      };
      ws.onerror = () => { try { ws && ws.close(); } catch (_) {} };
    } catch (_) {}
  }
  connect();
  return () => {
    closed = true;
    if (timer) clearTimeout(timer);
    if (ws) { try { ws.close(); } catch (_) {} }
  };
}

const realtime = {
  async publish(channel, payload) {
    try {
      const headers = { "Content-Type": "application/json" };
      if (__aeAuthToken) headers["Authorization"] = `Bearer ${__aeAuthToken}`;
      const res = await fetch("/_aether/ws/publish", {
        method: "POST",
        headers,
        body: JSON.stringify({ channel: String(channel), payload: String(payload) }),
      });
      return res.ok;
    } catch (_) {
      return false;
    }
  },
  async presence(channel) {
    try {
      const res = await fetch(`/_aether/ws/stats?channel=${encodeURIComponent(String(channel))}`);
      if (!res.ok) return 0;
      const data = await res.json();
      return Number((data && data.channels && data.channels[String(channel)]) || 0);
    } catch (_) {
      return 0;
    }
  },
};
"##;

const WEB_LIVE_JS: &str = r##"
function __ae_subscribeLive(models, handler) {
  if (typeof EventSource === "undefined" || !Array.isArray(models) || models.length === 0) {
    return () => {};
  }
  let closed = false;
  let es = null;
  let reconnectTimer = null;
  let debounceTimer = null;
  let delay = 1000;
  let reconnecting = false;
  const url = `/_aether/events?models=${encodeURIComponent(models.join(","))}`;
  function trigger() {
    if (closed) return;
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      if (!closed) {
        try { Promise.resolve(handler()).catch(() => {}); } catch (_) {}
      }
    }, 60);
  }
  function connect() {
    if (closed) return;
    try {
      const stream = new EventSource(url);
      es = stream;
      stream.onopen = () => {
        if (closed || es !== stream) return;
        delay = 1000;
        // Events are transient. A single refresh covers the offline interval.
        if (reconnecting) trigger();
        reconnecting = false;
      };
      stream.addEventListener("change", trigger);
      stream.onerror = () => {
        if (es !== stream) return;
        es = null;
        try { stream.close(); } catch (_) {}
        retry();
      };
    } catch (_) { retry(); }
  }
  function retry() {
    if (closed) return;
    reconnecting = true;
    reconnectTimer = setTimeout(connect, delay);
    delay = Math.min(delay * 2, 5000);
  }
  connect();
  return () => {
    closed = true;
    if (debounceTimer) clearTimeout(debounceTimer);
    if (reconnectTimer) clearTimeout(reconnectTimer);
    if (es) { try { es.close(); } catch (_) {} es = null; }
  };
}
"##;

const WEB_RPC_JS: &str = r##"
async function __ae_rpc(service, method, args, expectResult = false) {
  const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
  const timer = controller ? setTimeout(() => controller.abort(), 10000) : null;
  try {
    const headers = { "Content-Type": "application/json" };
    if (__aeAuthToken) headers["Authorization"] = `Bearer ${__aeAuthToken}`;
    const res = await fetch(`/_aether/rpc/${service}/${method}`, {
      method: "POST",
      headers,
      body: JSON.stringify({ args }),
      signal: controller ? controller.signal : undefined,
    });
    if (!res.ok) {
      try {
        const errBody = await res.json();
        if (errBody && typeof errBody.error === "string") return err(errBody.error);
      } catch (_) {}
      return err(__AE_NET_ERR);
    }
    const data = await res.json();
    if (!data || typeof data !== "object" || !Object.prototype.hasOwnProperty.call(data, "result")) {
      return err(__AE_NET_ERR);
    }
    const r = data.result;
    if (expectResult) {
      if (!r || typeof r !== "object" || (r._tag !== "Ok" && r._tag !== "Err")) {
        return err(__AE_NET_ERR);
      }
      if (r._tag === "Err" && typeof r.error !== "string") {
        return err(__AE_NET_ERR);
      }
    }
    return r;
  } catch (_) {
    return err(__AE_NET_ERR);
  } finally {
    if (timer) clearTimeout(timer);
  }
}
"##;

const WEB_UI_CORE_JS: &str = r##"
let __aePendingFocus = null;
function __ae_flushFocus() {
  if (!__aePendingFocus || typeof document === "undefined") return;
  const id = __aePendingFocus;
  __aePendingFocus = null;
  const target = document.querySelector(`[data-ae-id="${CSS.escape(String(id))}"]`);
  if (target && typeof target.focus === "function" && !target.disabled) {
    target.focus();
  }
}

const ui = {
  alert(msg) { if (typeof window !== "undefined") window.alert(msg); },
  focus(controlId) {
    if (!controlId) return;
    __aePendingFocus = String(controlId);
    setTimeout(() => __ae_flushFocus(), 0);
  },
  set_token(token) {
    __aeAuthToken = String(token || "");
    try { if (typeof localStorage !== "undefined") localStorage.setItem("__ae_token", __aeAuthToken); } catch (_) {}
  },
  clear_token() {
    __aeAuthToken = "";
    try { if (typeof localStorage !== "undefined") localStorage.removeItem("__ae_token"); } catch (_) {}
  },
  get_token() {
    return __aeAuthToken;
  },
  navigate(path) {
    if (typeof window !== "undefined") {
      const target = String(path || "/");
      if (window.location.pathname !== target) {
        window.history.pushState({}, "", target);
      }
      if (typeof __ae_onRouteChange === "function") __ae_onRouteChange();
      if (typeof window.scrollTo === "function") window.scrollTo(0, 0);
    }
  },
  back() {
    if (typeof window !== "undefined") {
      if (window.history.length > 1) {
        window.history.back();
      } else {
        ui.navigate("/");
      }
    }
  },
};
"##;

const WEB_UI_TOAST_COPY_JS: &str = r##"
ui.toast = function(msg) {
  if (typeof document === "undefined") {
    console.log("[ui.toast]", msg);
    return;
  }
  let host = document.getElementById("__ae_toast_host");
  if (!host) {
    host = document.createElement("div");
    host.id = "__ae_toast_host";
    host.className = "ae-toast-host";
    host.setAttribute("role", "status");
    host.setAttribute("aria-live", "polite");
    document.body.appendChild(host);
  }
  const item = document.createElement("div");
  item.className = "ae-toast";
  item.innerHTML = `<span class="ae-toast-dot"></span><span class="ae-toast-text"></span>`;
  item.querySelector(".ae-toast-text").textContent = String(msg);
  host.appendChild(item);
  setTimeout(() => {
    item.classList.add("ae-toast-out");
    setTimeout(() => item.remove(), 260);
  }, 2600);
};
ui.copy = function(text) {
  const val = String(text ?? "");
  try {
    if (typeof navigator !== "undefined" && navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(val).catch(() => {});
      return;
    }
  } catch (_) {}
  if (typeof document !== "undefined") {
    try {
      const ta = document.createElement("textarea");
      ta.value = val;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    } catch (_) {}
  }
};
"##;

const WEB_UI_FX_JS: &str = r##"
ui.celebrate = function() {
  if (typeof document === "undefined" || typeof window === "undefined") return;
  if (window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const canvas = document.createElement("canvas");
  canvas.className = "ae-confetti-canvas";
  canvas.width = window.innerWidth;
  canvas.height = window.innerHeight;
  document.body.appendChild(canvas);
  const ctx = canvas.getContext("2d");
  if (!ctx) { canvas.remove(); return; }
  const colors = ["#14634C", "#10B981", "#F59E0B", "#6366F1", "#EC4899", "#34D399"];
  const pieces = Array.from({ length: 72 }, (_, i) => {
    const angle = (Math.PI * 2 * i) / 72 + (Math.random() - 0.5) * 0.4;
    const speed = 4 + Math.random() * 7;
    return {
      x: canvas.width * (0.35 + Math.random() * 0.3),
      y: canvas.height * 0.35,
      vx: Math.cos(angle) * speed,
      vy: Math.sin(angle) * speed - 4.5,
      size: 5 + Math.random() * 6,
      rot: Math.random() * Math.PI * 2,
      vrot: (Math.random() - 0.5) * 0.25,
      color: colors[i % colors.length],
      life: 1,
    };
  });
  let frame = 0;
  function tick() {
    frame++;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    let alive = false;
    for (const p of pieces) {
      p.x += p.vx;
      p.y += p.vy;
      p.vy += 0.22;
      p.vx *= 0.985;
      p.rot += p.vrot;
      p.life -= 0.014;
      if (p.life > 0 && p.y < canvas.height + 20) {
        alive = true;
        ctx.save();
        ctx.globalAlpha = Math.max(0, p.life);
        ctx.translate(p.x, p.y);
        ctx.rotate(p.rot);
        ctx.fillStyle = p.color;
        ctx.fillRect(-p.size / 2, -p.size / 3, p.size, p.size * 0.6);
        ctx.restore();
      }
    }
    if (alive && frame < 110) requestAnimationFrame(tick);
    else canvas.remove();
  }
  requestAnimationFrame(tick);
};
ui.pulse = function(controlId) {
  if (typeof document === "undefined" || !controlId) return;
  setTimeout(() => {
    const el = document.querySelector(`[data-ae-id="${CSS.escape(String(controlId))}"]`);
    if (!el) return;
    el.classList.remove("ae-pop-anim");
    void el.offsetWidth;
    el.classList.add("ae-pop-anim");
    setTimeout(() => el.classList.remove("ae-pop-anim"), 380);
  }, 0);
};
ui.burst = function(controlId, label = "+1") {
  if (typeof document === "undefined" || !controlId) return;
  if (window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const el = document.querySelector(`[data-ae-id="${CSS.escape(String(controlId))}"]`);
  if (!el) return;
  const rect = el.getBoundingClientRect();
  const chip = document.createElement("span");
  chip.className = "ae-float-chip";
  chip.textContent = String(label);
  chip.style.left = `${rect.left + rect.width / 2}px`;
  chip.style.top = `${rect.top}px`;
  document.body.appendChild(chip);
  setTimeout(() => chip.remove(), 700);
};
"##;

const WEB_STORAGE_JS: &str = r##"
const __aeMemStorage = new Map();
const storage = {
  get(key) {
    const k = String(key);
    try {
      if (typeof localStorage !== "undefined") {
        const v = localStorage.getItem(`__ae_s:${k}`);
        if (v !== null) return v;
      }
    } catch (_) {}
    return __aeMemStorage.get(k) || "";
  },
  set(key, val) {
    const k = String(key);
    const v = String(val ?? "");
    __aeMemStorage.set(k, v);
    try {
      if (typeof localStorage !== "undefined") localStorage.setItem(`__ae_s:${k}`, v);
    } catch (_) {}
  },
  remove(key) {
    const k = String(key);
    __aeMemStorage.delete(k);
    try {
      if (typeof localStorage !== "undefined") localStorage.removeItem(`__ae_s:${k}`);
    } catch (_) {}
  },
};
"##;

const WEB_DEVICE_JS: &str = r##"
const device = {
  haptics: {
    impact(style = "medium") {
      try {
        if (typeof navigator !== "undefined" && typeof navigator.vibrate === "function") {
          navigator.vibrate(style === "heavy" ? 35 : style === "light" ? 10 : 20);
        }
      } catch (_) {}
    },
  },
  camera: {
    async capture() {
      return err("device.camera.capture requires a mobile runtime");
    },
  },
  gps: {
    async current() {
      if (typeof navigator === "undefined" || !navigator.geolocation) {
        return err("Geolocation unavailable in this browser");
      }
      return new Promise((resolve) => {
        navigator.geolocation.getCurrentPosition(
          (pos) => resolve(ok(`${pos.coords.latitude},${pos.coords.longitude}`)),
          (e) => resolve(err(String((e && e.message) || "Location denied"))),
          { timeout: 8000 }
        );
      });
    },
  },
  biometrics: {
    async authenticate(_reason = "") {
      return err("device.biometrics.authenticate requires a mobile runtime");
    },
  },
  push: {
    async request_permission() {
      if (typeof Notification === "undefined" || typeof Notification.requestPermission !== "function") {
        return err("Notifications unavailable in this browser");
      }
      try {
        const res = await Notification.requestPermission();
        return res === "granted" ? ok("granted") : err("Notification permission denied");
      } catch (e) {
        return err(String((e && e.message) || e));
      }
    },
  },
};
"##;

const WEB_CARD_SPOTLIGHT_JS: &str = r##"
if (typeof document !== "undefined") {
  document.addEventListener("pointermove", (e) => {
    const card = e.target && e.target.closest ? e.target.closest(".ae-card-product, .ae-card-elevated") : null;
    if (!card) return;
    const rect = card.getBoundingClientRect();
    card.style.setProperty("--mx", `${e.clientX - rect.left}px`);
    card.style.setProperty("--my", `${e.clientY - rect.top}px`);
  }, { passive: true });
}
"##;

const WEB_MODAL_ESC_JS: &str = r##"
let __aeModalClose = null;
let __aeModalDialog = null;
let __aeModalReturn = null;
// Moves the focus into a dialog that opens and back to where it was when it closes.
function __ae_modalFocus() {
  const dialog = Array.from(document.querySelectorAll(".ae-modal-dialog")).pop() || null;
  if (dialog === __aeModalDialog) return;
  if (dialog) {
    if (!__aeModalDialog) __aeModalReturn = document.activeElement;
    if (!dialog.contains(document.activeElement)) dialog.focus({ preventScroll: true });
  } else {
    const back = __aeModalReturn;
    const active = document.activeElement;
    __aeModalReturn = null;
    if (back && back.isConnected && (!active || active === document.body)) back.focus({ preventScroll: true });
  }
  __aeModalDialog = dialog;
}
if (typeof document !== "undefined") {
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && typeof __aeModalClose === "function") {
      e.preventDefault();
      __aeModalClose();
    }
    if (e.key !== "Tab" || !__aeModalDialog || !__aeModalDialog.isConnected) return;
    const stops = Array.from(__aeModalDialog.querySelectorAll('a[href],button,input,select,textarea,[tabindex="0"]')).filter((el) => !el.disabled && el.getClientRects().length);
    const active = document.activeElement;
    const inside = __aeModalDialog.contains(active);
    const edge = e.shiftKey ? stops[0] : stops[stops.length - 1];
    if (inside && active !== edge && active !== (e.shiftKey ? __aeModalDialog : null) && stops.length) return;
    e.preventDefault();
    (e.shiftKey ? stops[stops.length - 1] : stops[0])?.focus();
  });
}
"##;

const WEB_VDOM_HEAD_JS: &str = r##"
const __ae_builtinBars = new Map([["ocean","#081526"],["dark","#0b0d14"],["docs","#090b10"],["store","#0f172a"],["focus","#6366f1"]]);
let __ae_activeMotion = {};
function __ae_useTheme(value) {
  const name = __ae_themes.has(value) || __ae_builtinBars.has(value) ? value : "dark";
  const custom = __ae_themes.get(name);
  __ae_activeMotion = custom?.motion || {};
  if (typeof document !== "undefined") {
    const root = document.documentElement;
    if (root.dataset.aeTheme !== name) {
      root.dataset.aeTheme = root.dataset.theme = name;
      const dark = custom?.dark ?? (name !== "focus" && name !== "store");
      root.dataset.aeScheme = dark ? "dark" : "light";
      const meta = document.querySelector('meta[name="theme-color"]');
      if (meta) meta.content = custom?.background ?? __ae_builtinBars.get(name);
    }
  }
  return name;
}

function __ae_h(tag, props, children, key = null, cssClass) {
  if (cssClass) {
    props.className = props.className ? props.className + " " + cssClass : cssClass;
  }
  return { tag, props: props || {}, children: (children || []).flat(), key };
}
"##;

const WEB_TABS_JS: &str = r##"
function __ae_tabKey(event) {
  const current = event.currentTarget;
  const tabs = Array.from(current.parentElement.children);
  const index = tabs.indexOf(current);
  let next;
  switch (event.key) {
    case "Home": next = 0; break;
    case "End": next = tabs.length - 1; break;
    case "ArrowRight": next = (index + 1) % tabs.length; break;
    case "ArrowLeft": next = (index + tabs.length - 1) % tabs.length; break;
    default: return;
  }
  event.preventDefault();
  tabs[next].click();
}
"##;

const WEB_VDOM_CREATE_SVG_JS: &str = r##"
const __aeSvgTags = new Set(["svg", "g", "defs", "linearGradient", "stop", "path", "rect", "polyline", "polygon", "circle", "line", "text", "title"]);
function __ae_createEl(tag) {
  return __aeSvgTags.has(tag) ? document.createElementNS("http://www.w3.org/2000/svg", tag) : document.createElement(tag);
}
"##;

const WEB_VDOM_CREATE_HTML_JS: &str = r##"
function __ae_createEl(tag) {
  return document.createElement(tag);
}
"##;

const WEB_VDOM_PATCH_JS: &str = r##"
function __ae_applyProps(el, prevProps, nextProps) {
  el.__aeHandlers = el.__aeHandlers || {};
  const keys = new Set([...Object.keys(prevProps || {}), ...Object.keys(nextProps || {})]);
  for (const k of keys) {
    const v = nextProps[k];
    if (k === "__film" && el.localName === "smoke-canvas") {
      el.scene = v;
      continue;
    }
    if (k === "className") {
      const nextCls = v || "";
      if (typeof SVGElement !== "undefined" && el instanceof SVGElement) {
        if (el.getAttribute("class") !== nextCls) el.setAttribute("class", nextCls);
      } else if (el.className !== nextCls) {
        el.className = nextCls;
      }
    } else if (k === "style") {
      if (v == null) el.removeAttribute("style");
      else if (el.getAttribute("style") !== v) el.setAttribute("style", v);
    } else if (k === "value") {
      if (!el.__aeComposing) {
        const nextVal = String(v ?? "");
        if (el.value !== nextVal) el.value = nextVal;
      }
    } else if (k === "maxLength") {
      if (v == null) el.removeAttribute("maxlength");
      else el.setAttribute("maxlength", String(v));
    } else if (k === "checked") {
      el.checked = Boolean(v);
    } else if (k === "selected") {
      el.selected = Boolean(v);
    } else if (k === "disabled") {
      el.disabled = Boolean(v);
    } else if (k.startsWith("on")) {
      const ev = k.slice(2).toLowerCase();
      if (el.__aeHandlers[ev]) {
        el.removeEventListener(ev, el.__aeHandlers[ev]);
        delete el.__aeHandlers[ev];
      }
      if (typeof v === "function") {
        el.__aeHandlers[ev] = v;
        el.addEventListener(ev, v);
      }
    } else if (v === null || v === undefined || v === false) {
      if (el.hasAttribute(k)) el.removeAttribute(k);
    } else if (prevProps[k] !== v) {
      el.setAttribute(k, String(v));
    }
  }
}

function __ae_createDom(vnode) {
  if (typeof vnode === "string" || typeof vnode === "number") {
    return document.createTextNode(String(vnode));
  }
  const el = __ae_createEl(vnode.tag);
  for (const child of vnode.children) {
    el.appendChild(__ae_createDom(child));
  }
  __ae_applyProps(el, {}, vnode.props);
  vnode._el = el;
  return el;
}

function __ae_isKeyed(vnode) {
  return vnode && typeof vnode === "object" && vnode.key !== null && vnode.key !== undefined;
}

function __ae_patchChildren(parent, oldChildren, newChildren) {
  const hasKeyed = newChildren.some(__ae_isKeyed) || oldChildren.some(__ae_isKeyed);
  if (!hasKeyed) {
    const maxLen = Math.max(oldChildren.length, newChildren.length);
    for (let i = 0; i < maxLen; i++) {
      __ae_patchNode(parent, oldChildren[i], newChildren[i], i);
    }
    while (parent.childNodes.length > newChildren.length) {
      parent.removeChild(parent.lastChild);
    }
    return;
  }

  const oldByKey = new Map();
  for (let i = 0; i < oldChildren.length; i++) {
    const oc = oldChildren[i];
    if (__ae_isKeyed(oc)) {
      oldByKey.set(String(oc.key), oc);
    }
  }

  const usedKeys = new Set();
  for (let i = 0; i < newChildren.length; i++) {
    const nc = newChildren[i];
    let dom = null;
    if (__ae_isKeyed(nc)) {
      const k = String(nc.key);
      const match = oldByKey.get(k);
      if (match && match.tag === nc.tag && match._el) {
        usedKeys.add(k);
        dom = match._el;
        nc._el = dom;
        __ae_applyProps(dom, match.props, nc.props);
        __ae_patchChildren(dom, match.children, nc.children);
      } else {
        dom = __ae_createDom(nc);
      }
    } else {
      // A keyed replay must not recreate unrelated animations or inputs.
      const previous = oldChildren[i];
      if (previous && !__ae_isKeyed(previous) && previous._el?.parentNode === parent && previous.tag === nc.tag) {
        dom = previous._el;
        nc._el = dom;
        __ae_applyProps(dom, previous.props, nc.props);
        __ae_patchChildren(dom, previous.children, nc.children);
      } else {
        dom = __ae_createDom(nc);
      }
    }
    const refNode = parent.childNodes[i] || null;
    if (refNode !== dom) {
      // insertBefore detaches an existing node, losing focus and selection.
      // Move the preceding siblings instead if this subtree owns the cursor.
      if (dom.parentNode === parent && dom.contains(document.activeElement)) {
        const after = dom.nextSibling;
        while (parent.childNodes[i] !== dom) parent.insertBefore(parent.childNodes[i], after);
      } else {
        parent.insertBefore(dom, refNode);
      }
    }
  }

  for (const [k, oc] of oldByKey.entries()) {
    if (!usedKeys.has(k) && oc._el && oc._el.parentNode === parent) {
      parent.removeChild(oc._el);
    }
  }
  while (parent.childNodes.length > newChildren.length) {
    parent.removeChild(parent.lastChild);
  }
}

function __ae_patchNode(parent, oldVNode, newVNode, index) {
  const existing = parent.childNodes[index];
  if (oldVNode == null) {
    if (newVNode != null) parent.appendChild(__ae_createDom(newVNode));
    return newVNode;
  }
  if (newVNode == null) {
    if (existing) parent.removeChild(existing);
    return null;
  }
  const oldText = typeof oldVNode === "string" || typeof oldVNode === "number";
  const newText = typeof newVNode === "string" || typeof newVNode === "number";
  if (oldText || newText || oldVNode.tag !== newVNode.tag) {
    const dom = __ae_createDom(newVNode);
    if (existing) parent.replaceChild(dom, existing);
    else parent.appendChild(dom);
    return newVNode;
  }
  const el = oldVNode._el || existing;
  newVNode._el = el;
  __ae_applyProps(el, oldVNode.props, newVNode.props);
  __ae_patchChildren(el, oldVNode.children, newVNode.children);
  return newVNode;
}

function __ae_patch(root, oldVNode, newVNode) {
  return __ae_patchNode(root, oldVNode, newVNode, 0);
}
"##;

// Take over a page the server rendered. The tree the browser builds is the
// truth: nodes that already match are kept, with their focus, scroll, running
// animations and typed text, and anything that differs is corrected in place.
const WEB_HYDRATE_JS: &str = r##"
function __ae_ssrTake(root, view) {
  if (!root || !root.getAttribute || !root.getAttribute("data-ae-ssr")) return 0;
  const mine = root.getAttribute("data-ae-ssr-view") === view;
  for (const name of ["data-ae-ssr", "data-ae-ssr-view", "data-ae-ssr-route"]) root.removeAttribute(name);
  return mine ? 2 : 1;
}

function __ae_ssrStateTake(ssrMode) {
  if (typeof document === "undefined") return null;
  const el = document.getElementById("__ae_ssr_state");
  if (!el) return null;
  const raw = el.textContent || "";
  if (el.parentNode) el.parentNode.removeChild(el);
  if (ssrMode !== 2 || !raw) return null;
  try {
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? parsed : null;
  } catch (_) {
    return null;
  }
}

function __ae_hydrateEl(el, vnode) {
  const props = vnode.props;
  const own = new Set(["value", "checked", "selected", "disabled"]);
  for (const k of Object.keys(props)) {
    if (props[k] != null && props[k] !== false) own.add(k === "className" ? "class" : k.toLowerCase());
  }
  // What the server wrote and the tree repeats is left untouched.
  const prev = {};
  for (const attr of Array.from(el.attributes)) {
    if (!own.has(attr.name.toLowerCase())) el.removeAttribute(attr.name);
    else if (typeof props[attr.name] === "string") prev[attr.name] = attr.value;
  }
  if (vnode.tag !== "textarea") __ae_hydrate(el, vnode.children);
  // Text typed before the script arrived belongs to the user: keep it and
  // let the bound state catch up through its own input handler.
  const typed = (vnode.tag === "input" || vnode.tag === "textarea")
    && typeof props.onInput === "function" && el.value !== String(props.value ?? "");
  let live = props;
  if (typed) {
    live = { ...props };
    delete live.value;
    delete prev.value;
  }
  __ae_applyProps(el, prev, live);
  vnode._el = el;
  if (typed) el.dispatchEvent(new Event("input", { bubbles: true }));
}

function __ae_hydrate(parent, vnodes) {
  let cur = parent.firstChild;
  for (const vnode of vnodes) {
    if (typeof vnode === "string" || typeof vnode === "number") {
      const text = String(vnode);
      if (text !== "" && cur && cur.nodeType === 3) {
        if (cur.nodeValue !== text) {
          // Neighbouring texts arrive from the server as one node.
          if (cur.nodeValue.startsWith(text)) cur.splitText(text.length);
          else cur.nodeValue = text;
        }
        cur = cur.nextSibling;
      } else {
        parent.insertBefore(document.createTextNode(text), cur);
      }
    } else if (cur && cur.nodeType === 1 && cur.localName === vnode.tag) {
      const el = cur;
      cur = cur.nextSibling;
      __ae_hydrateEl(el, vnode);
    } else {
      const dom = __ae_createDom(vnode);
      if (cur && cur.nodeType === 1) {
        const stale = cur;
        cur = cur.nextSibling;
        parent.replaceChild(dom, stale);
      } else {
        parent.insertBefore(dom, cur);
      }
    }
  }
  while (cur) {
    const next = cur.nextSibling;
    parent.removeChild(cur);
    cur = next;
  }
}

function __ae_mount(root, vnode, ssr) {
  if (!ssr) return __ae_patch(root, null, vnode);
  if (ssr === 2) {
    try {
      __ae_hydrate(root, [vnode]);
      return vnode;
    } catch (_) {}
  }
  // A static shell, another view's page or a failed takeover: build the tree
  // off the document and exchange it in one step, so no frame is empty.
  const dom = __ae_createDom(vnode);
  if (typeof root.replaceChildren === "function") root.replaceChildren(dom);
  else {
    root.textContent = "";
    root.appendChild(dom);
  }
  return vnode;
}
"##;

// The tree builder without a document, and the tree as HTML text.
const WEB_SSR_RUNTIME_JS: &str = r##"
const __ae_builtinBars = new Map([["ocean","#081526"],["dark","#0b0d14"],["docs","#090b10"],["store","#0f172a"],["focus","#6366f1"]]);
let __ae_activeMotion = {};
let __ae_ssrMeta = {};
function __ae_useTheme(value) {
  const name = __ae_themes.has(value) || __ae_builtinBars.has(value) ? value : "dark";
  const custom = __ae_themes.get(name);
  __ae_activeMotion = custom?.motion || {};
  __ae_ssrMeta.theme = name;
  __ae_ssrMeta.scheme = (custom?.dark ?? (name !== "focus" && name !== "store")) ? "dark" : "light";
  __ae_ssrMeta.themeColor = custom?.background ?? __ae_builtinBars.get(name);
  return name;
}

function __ae_h(tag, props, children, key = null, cssClass) {
  if (cssClass) {
    props.className = props.className ? props.className + " " + cssClass : cssClass;
  }
  return { tag, props: props || {}, children: (children || []).flat(), key };
}

// Stands in for the browser APIs and services that a handler names.
const __ae_ssrIdle = new Proxy(function () {}, {
  get: (_, name) => (name === "then" ? undefined : name === Symbol.toPrimitive ? () => "" : __ae_ssrIdle),
  apply: () => "",
});

// A canvas, a solid, a landscape or an open modal exists only in a browser.
// The placeholder keeps its box and its label until the browser takes over.
function __ae_ssrHole(kind, o, key, cssClass) {
  const props = { className: "ae-ssr-hole", "data-ae-hole": kind, "aria-label": String(o.alt || o.kind || kind) };
  if (kind === "modal") {
    props.role = "dialog";
    props.hidden = "";
  } else {
    const side = (v, d) => Math.min(4096, Math.max(1, Math.trunc(Number(v)) || d));
    const ratio = kind === "canvas" ? side(o.width, 960) + "/" + side(o.height, 540) : kind === "solid" ? "800/510" : "16/9";
    const paint = /^#[0-9a-f]{3,8}$/i.test(String(o.background)) ? o.background
      : kind === "canvas" ? "#07132A" : kind === "solid" ? "#08172F" : "#081731";
    props.role = "img";
    props.style = "display:block;width:100%;overflow:hidden;aspect-ratio:" + ratio + ";background:" + paint;
  }
  return __ae_h("div", props, [], key, cssClass);
}

const __ae_ssrVoid = new Set(["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"]);
const __ae_ssrEntities = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
function __ae_ssrEsc(value) {
  return String(value).replace(/[&<>"']/g, (c) => __ae_ssrEntities[c]);
}

function __ae_ssrHtml(node) {
  if (node == null || node === false) return "";
  if (typeof node !== "object") return __ae_ssrEsc(node);
  const tag = node.tag;
  const props = node.props || {};
  let out = "<" + tag;
  let text = null;
  for (const k of Object.keys(props)) {
    const v = props[k];
    // Handlers and the drawing closure of a canvas stay in the browser.
    if (v == null || v === false || k === "__film" || k.startsWith("on") || /[\s"'<>\/=]/.test(k)) continue;
    if (k === "className") {
      if (v !== "") out += ' class="' + __ae_ssrEsc(v) + '"';
    } else if (k === "value" && tag === "textarea") {
      text = __ae_ssrEsc(v);
    } else if (k === "value" && tag === "select") {
      // The matching option carries `selected`.
    } else if (k === "checked" || k === "selected" || k === "disabled") {
      if (v) out += " " + k;
    } else {
      out += " " + (k === "maxLength" ? "maxlength" : k) + '="' + __ae_ssrEsc(v) + '"';
    }
  }
  out += ">";
  if (__ae_ssrVoid.has(tag)) return out;
  // A parser drops one newline after <textarea>; write it so the text survives.
  if (text != null) out += "\n" + text;
  else for (const child of node.children) out += __ae_ssrHtml(child);
  return out + "</" + tag + ">";
}
"##;

// Route to page. The document is the compiled `index.html`: the shell inside
// `#app` becomes the rendered view and the head takes the values of this route.
const WEB_SSR_PAGE_JS: &str = r##"
function __ae_ssrSafeJson(value) {
  try {
    return JSON.stringify(value)
      .replace(/</g, "\\u003c")
      .replace(/>/g, "\\u003e")
      .replace(/&/g, "\\u0026")
      .replace(/\u2028/g, "\\u2028")
      .replace(/\u2029/g, "\\u2029");
  } catch (_) {
    return "";
  }
}

function __ae_ssrPickServices(raw) {
  if (!raw || typeof raw !== "object") return null;
  const safe = {};
  for (const sname of Object.keys(raw)) {
    const src = Object.prototype.hasOwnProperty.call(raw, sname) ? raw[sname] : null;
    if (!src || typeof src !== "object") continue;
    const allowed = new Set(__ae_ssrAllow[sname] || []);
    const returnsResult = new Set(__ae_ssrResultMethods[sname] || []);
    safe[sname] = new Proxy({}, {
      get(_, prop) {
        if (typeof prop === "string" && allowed.has(prop) && typeof src[prop] === "function") {
          return (...args) => src[prop](...args);
        }
        if (typeof prop === "string" && returnsResult.has(prop)) {
          return () => Promise.resolve({ _tag: "Err", error: "SSR skipped non-prefetchable method" });
        }
        return () => Promise.reject(new Error("SSR skipped non-prefetchable method"));
      },
    });
  }
  return safe;
}

function __ae_ssrRender(pathname, initState) {
  const hit = __ae_ssrFind(pathname, false);
  if (!hit || !hit.route) return null;
  __ae_ssrMeta = {};
  __ae_activeMotion = {};
  __ae_ssrReset();
  const html = __ae_ssrHtml(hit.route.render(hit.params, initState));
  const meta = __ae_ssrMeta;
  __ae_ssrMeta = {};
  const title = meta.title || hit.route.title || "";
  return {
    html,
    view: hit.route.view,
    route: String(pathname || "/"),
    title,
    description: hit.route.description || (title ? title + " — Built with " + __ae_ssrBrand : ""),
    lang: meta.lang || "",
    theme: meta.theme || "",
    scheme: meta.scheme || "",
    themeColor: meta.themeColor || "",
  };
}

function __ae_ssrDeclares(pathname) {
  const hit = __ae_ssrFind(pathname, true);
  return Boolean(hit && hit.route);
}

function __ae_ssrBuildDoc(doc, page, stateJson) {
  doc = String(doc || "");
  const start = doc.indexOf('<div id="app"');
  const open = start < 0 ? -1 : doc.indexOf(">", start);
  const after = open < 0 ? -1 : doc.indexOf("<noscript>", open);
  const end = after < 0 ? -1 : doc.lastIndexOf("</div>", after);
  if (!page || end <= open) return null;
  let head = doc.slice(0, start);
  const put = (pattern, value) => {
    if (value) head = head.replace(pattern, (_, before, close) => before + __ae_ssrEsc(value) + close);
  };
  put(/(<title>)[^<]*(<\/title>)/, page.title);
  put(/(<meta property="og:title" content=")[^"]*(")/, page.title);
  put(/(<meta name="description" content=")[^"]*(")/, page.description);
  put(/(<meta property="og:description" content=")[^"]*(")/, page.description);
  put(/(<html lang=")[^"]*(")/, page.lang);
  put(/(<html [^>]*data-theme=")[^"]*(")/, page.theme);
  put(/(<html [^>]*data-ae-theme=")[^"]*(")/, page.theme);
  put(/(<html [^>]*data-ae-scheme=")[^"]*(")/, page.scheme);
  put(/(<meta name="theme-color" content=")[^"]*(")/, page.themeColor);
  let tail = doc.slice(end);
  if (page.title) {
    // The note for readers without scripts names the page they are on.
    tail = tail.replace(/(<noscript><p[^>]*>Enable JavaScript to interact with )[^<]*(\.<\/p>)/,
      (_, before, close) => before + __ae_ssrEsc(page.title) + close);
  }
  const stateTag = stateJson
    ? '<script id="__ae_ssr_state" type="application/json">' + stateJson + "</script>"
    : "";
  const closeEnd = tail.startsWith("</div>") ? 6 : 0;
  return head + '<div id="app" data-ae-ssr="1" data-ae-ssr-view="' + __ae_ssrEsc(page.view)
    + '" data-ae-ssr-route="' + __ae_ssrEsc(page.route) + '">' + page.html
    + tail.slice(0, closeEnd) + stateTag + tail.slice(closeEnd);
}

// Returns null when the route cannot be rendered or the document is not the
// compiled one. The caller then serves the static shell.
function __ae_ssrPage(doc, pathname) {
  let page;
  try {
    page = __ae_ssrRender(pathname, null);
  } catch (_) {
    return null;
  }
  return __ae_ssrBuildDoc(doc, page, "");
}

// Async server renderer: runs statically safe read/GET on_mount prefetch
// calls in-process with a tight timeout, renders populated HTML, and embeds
// the hydrated initial state right after `#app`.
async function __ae_ssrPageAsync(doc, pathname, services) {
  let initState = null;
  let stateJson = "";
  try {
    const hit = __ae_ssrFind(pathname, false);
    if (hit && hit.route && typeof hit.route.load === "function" && services) {
      const safeSvcs = __ae_ssrPickServices(services);
      if (safeSvcs && Object.keys(safeSvcs).length > 0) {
        let timer = null;
        const loaded = await Promise.race([
          hit.route.load(hit.params, safeSvcs),
          new Promise((resolve) => { timer = setTimeout(() => resolve(null), 250); }),
        ]);
        if (timer) clearTimeout(timer);
        if (loaded && typeof loaded === "object") {
          const encoded = __ae_ssrSafeJson(loaded);
          if (encoded && encoded.length <= 262144) {
            initState = loaded;
            stateJson = encoded;
          }
        }
      }
    }
  } catch (_) {
    initState = null;
    stateJson = "";
  }
  let page;
  try {
    page = __ae_ssrRender(pathname, initState);
  } catch (_) {
    return null;
  }
  return __ae_ssrBuildDoc(doc, page, stateJson);
}
"##;

const WEB_CODEBLOCK_HL_JS: &str = r##"
function __ae_hlCode(code, lang) {
  const src = String(code ?? "");
  const l = String(lang || "ae").toLowerCase();
  if (!["ae", "aether", "toco", "oki", "orkalio", "oz", "onza", "smoke"].includes(l)) return [src];
  const re = new RegExp(
    "(\\/\\/[^\\n]*)|(r#\"(?:[^\"]|\"(?!#))*\"#|r\"[^\"]*\"|\"(?:\\\\.|[^\"\\\\])*\")|(@[a-z_]+)|\\b(model|(?:app|resource)(?=\\s+[A-Z])|api|crud|page|service|view|enum|route|test|import|as|from|extern|fn|let|mut|state|derived|render|on_mount|on_live|uses|requires|ensures|where|if|else|match|for|in|while|break|continue|return|assert|bind|true|false|ok|err|some|None|Ok|Err|Some)\\b|\\b(String|Int|Float|Bool|Void|List|Map|Option|Result|Action|Page|Column|Row|Grid|Split|Card|Motion|Scene|Shape|Solid|Landscape|Canvas|Circle|Rect|Line|Particles|Shader|Divider|Slot|Heading|Subheading|Text|Badge|Stat|ProgressBar|Banner|EmptyState|Image|Price|SpecRow|Link|Spinner|Avatar|Table|CodeBlock|Splash|Modal|Input|Textarea|Select|Button|Checkbox|Tabs)\\b|\\b(\\d+(?:\\.\\d+)?)\\b",
    "g"
  );
  const out = [];
  let last = 0;
  let m;
  while ((m = re.exec(src)) !== null) {
    if (m.index > last) out.push(src.slice(last, m.index));
    const cls = m[1] ? "ae-tok-cm" : m[2] ? "ae-tok-str" : m[3] ? "ae-tok-dec" : m[4] ? "ae-tok-kw" : m[5] ? "ae-tok-ty" : "ae-tok-num";
    out.push(__ae_h("span", { className: cls }, [m[0]]));
    last = re.lastIndex;
  }
  if (last < src.length) out.push(src.slice(last));
  return out;
}
"##;

const WEB_STYLES_CSS: &str = r##":root {
  --bg: #050811;
  --surface: rgba(15, 21, 36, 0.85);
  --surface-2: rgba(24, 33, 56, 0.85);
  --surface-border: rgba(148, 163, 184, 0.16);
  --surface-border-strong: rgba(148, 163, 184, 0.28);
  --text: #f8fafc;
  --muted: #94a3b8;
  --accent: #6366f1;
  --accent-hover: #818cf8;
  --success: #10b981;
  --warning: #f59e0b;
  --danger: #f43f5e;
  --radius: 12px;
  --focus-ring: #6366f1;
}

:root[data-ae-scheme="light"] {
  --bg: #F5F6F1;
  --surface: #FFFFFF;
  --surface-2: #EEF1EB;
  --surface-border: #DDE3DB;
  --surface-border-strong: #C5CEC4;
  --text: #172721;
  --muted: #53645B;
  --accent: #14634C;
  --accent-hover: #0F523E;
  --success: #14634C;
  --warning: #6E4A0D;
  --danger: #8B302B;
  --radius: 12px;
  --focus-ring: #14634C;
}

* { box-sizing: border-box; }

body {
  margin: 0;
  font-family: var(--font, -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", Roboto, sans-serif);
  background-color: var(--bg);
  color: var(--text);
  font-size: var(--font-size, 16px);
  line-height: 1.5;
  min-height: 100vh;
  -webkit-font-smoothing: antialiased;
}

:focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: 2px;
}

.ae-page {
  display: var(--page-layout, block);
  flex-direction: column;
  gap: var(--spacing, 0px);
  max-width: 880px;
  margin: 0 auto;
  padding: 24px;
}
.ae-page-store {
  max-width: 1120px;
}
.ae-page-w-full {
  max-width: none;
  width: 100%;
  padding: 0;
}
.ae-page-w-wide {
  max-width: 1420px;
}
.ae-page-w-lg {
  max-width: 1120px;
}
.ae-page-w-md {
  max-width: 880px;
}
.ae-page-w-sm {
  max-width: 640px;
}
.ae-col { display: flex; flex-direction: column; gap: var(--spacing, 12px); }
.ae-row { display: flex; flex-direction: row; gap: var(--spacing, 8px); justify-content: flex-start; align-items: center; flex-wrap: wrap; }
.ae-row-compact-keep { flex-wrap: nowrap; }
.ae-grid {
  gap: var(--spacing, 16px);
  display: grid;
  grid-template-columns: repeat(var(--ae-cols, 3), minmax(0, 1fr));
  align-items: stretch;
}
.ae-split {
  gap: var(--spacing, 20px);
  display: grid;
  grid-template-columns: minmax(0, 1fr) 340px;
  align-items: start;
}
.ae-split > :last-child {
  position: sticky;
  top: 20px;
}

.ae-heading {
  margin: 0;
  font-size: var(--title-size, 32px);
  font-weight: 700;
  letter-spacing: -0.025em;
  line-height: 1.15;
  color: var(--text);
}
.ae-heading-2 { font-size: calc(var(--title-size, 32px) * 0.75); }
.ae-heading-3 { font-size: calc(var(--title-size, 32px) * 0.6); }
.ae-heading-4, .ae-heading-5, .ae-heading-6 { font-size: var(--font-size, 16px); letter-spacing: 0; }
.ae-subheading {
  margin: 0;
  font-size: 13px;
  font-weight: 500;
  color: var(--muted);
}
.ae-text {
  font-size: var(--font-size, 16px);
  color: var(--text);
  line-height: 1.45;
  overflow-wrap: anywhere;
}
.ae-muted { color: var(--muted); }
.ae-strike { text-decoration: line-through; color: var(--muted); }

.ae-card {
  padding: var(--spacing, 16px);
  background: var(--surface);
  border: 1px solid var(--surface-border);
  border-radius: var(--radius);
  transition: border-color 150ms ease, background-color 150ms ease;
}
.ae-card-elevated {
  background: var(--surface);
  border: 1px solid var(--surface-border);
  box-shadow: 0 1px 3px rgba(23, 39, 33, 0.05);
}
.ae-card-list {
  background: var(--surface);
  border: 1px solid var(--surface-border);
  border-radius: var(--radius);
  overflow: hidden;
  padding: 0 !important;
}
.ae-card-list .ae-card-item {
  border: none;
  border-radius: 0;
  border-bottom: 1px solid var(--surface-border);
  box-shadow: none;
}
.ae-card-list .ae-card-item:last-child {
  border-bottom: none;
}
.ae-card-item:hover {
  background: rgba(20, 99, 76, 0.025);
}

.ae-input, .ae-select {
  min-height: 44px;
  background: var(--surface);
  border: 1px solid var(--surface-border-strong);
  color: var(--text);
  border-radius: var(--control-radius, 10px);
  padding: 8px 12px;
  font-size: var(--font-size, 15px);
  font-family: inherit;
  transition: border-color 150ms ease, background-color 150ms ease;
}
.ae-input::placeholder { color: var(--muted); }
.ae-input-grow { flex: 1 1 120px; min-width: 0; width: 100%; }
.ae-col > .ae-input,
.ae-col > .ae-input-grow,
.ae-col > .ae-select { flex: 0 0 auto; width: 100%; }
.ae-input:disabled, .ae-select:disabled { opacity: 0.55; cursor: not-allowed; }

.ae-btn {
  min-height: 44px;
  border: 1px solid transparent;
  border-radius: var(--control-radius, 10px);
  padding: 8px 16px;
  font-weight: 600;
  cursor: pointer;
  font-size: 14px;
  font-family: inherit;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  white-space: nowrap;
  transition: background-color 150ms ease, border-color 150ms ease, color 150ms ease;
}
.ae-btn-size-sm {
  min-height: 34px;
  padding: 5px 10px;
  font-size: 13px;
}
.ae-btn:disabled { opacity: 0.5; cursor: not-allowed; }
.ae-btn-primary { background: var(--accent); color: var(--on-primary, #FFFFFF); }
.ae-btn-primary:hover:not(:disabled) { background: var(--accent-hover); }
.ae-btn-secondary {
  background: var(--surface);
  border-color: var(--surface-border-strong);
  color: var(--text);
}
.ae-btn-secondary:hover:not(:disabled) { background: var(--surface-2); }
.ae-btn-ghost {
  background: transparent;
  border-color: transparent;
  color: var(--muted);
  padding: 8px 12px;
}
.ae-btn-ghost:hover:not(:disabled) { color: var(--text); background: var(--surface-2); }
.ae-btn-danger {
  background: transparent;
  border-color: transparent;
  color: var(--danger);
  padding: 8px 12px;
}
.ae-btn-danger:hover:not(:disabled) { background: #FBE9E6; }
:root[data-ae-scheme="dark"] .ae-btn-danger:hover:not(:disabled) { background: rgba(244, 63, 94, 0.16); }
.ae-btn-active {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--on-primary, #FFFFFF);
}
.ae-btn-active:hover:not(:disabled) { background: var(--accent-hover); color: var(--on-primary, #FFFFFF); }

.ae-divider { border: none; border-top: 1px solid var(--surface-border); margin: 4px 0; width: 100%; }

@media (max-width: 860px) {
  .ae-split {
    grid-template-columns: 1fr;
  }
  .ae-split > :last-child {
    position: static;
  }
  .ae-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 639px) {
  .ae-grid {
    grid-template-columns: 1fr;
  }
  .ae-page { padding: 16px; }
  .ae-heading { font-size: var(--title-size, 26px); }
  .ae-row-compact-stack {
    flex-direction: row;
    flex-wrap: wrap;
    align-items: stretch !important;
  }
  .ae-row-compact-stack > .ae-input,
  .ae-row-compact-stack > .ae-btn-primary {
    flex: 1 1 100%;
    width: 100%;
  }
  .ae-row-compact-stack > .ae-select {
    flex: 1 1 calc(50% - 4px);
    min-width: 130px;
  }
  .ae-row-compact-wrap > .ae-input-grow {
    flex: 1 1 100%;
    width: 100%;
  }
}

@media (prefers-reduced-motion: reduce) {
  *, *::before, *::after {
    transition-duration: 0.01ms !important;
    animation-duration: 0.01ms !important;
    animation-iteration-count: 1 !important;
  }
}

/* ---- Aether Core Button Motion & Layout Tokens ---- */
@keyframes ae-shimmer {
  0%   { transform: translateX(-100%); }
  100% { transform: translateX(220%); }
}
.ae-card-elevated {
  position: relative;
  overflow: hidden;
}
.ae-btn-primary {
  position: relative;
  overflow: hidden;
  transition: transform 160ms cubic-bezier(0.22, 1, 0.36, 1), background-color 150ms ease, box-shadow 200ms ease;
}
.ae-btn-primary::after {
  content: "";
  position: absolute;
  top: 0;
  left: -40%;
  width: 40%;
  height: 100%;
  background: linear-gradient(100deg, transparent, rgba(255, 255, 255, 0.28), transparent);
  transform: skewX(-20deg) translateX(-140%);
  pointer-events: none;
}
.ae-btn-primary:hover:not(:disabled) {
  transform: translateY(-1px);
  box-shadow: 0 8px 20px rgba(20, 99, 76, 0.26);
}
.ae-btn-primary:hover:not(:disabled)::after {
  animation: ae-shimmer 750ms ease;
}
.ae-btn:active:not(:disabled) {
  transform: scale(0.96);
}

@media (max-width: 639px) {
  .ae-hide-mobile { display: none !important; }
}
@media (min-width: 640px) {
  .ae-hide-desktop { display: none !important; }
}

/* ---- v0.5 Typed Layout Tokens ---- */
.ae-w-auto { width: auto; }
.ae-w-full { width: 100%; }
.ae-w-sm { width: 100%; max-width: 440px; margin-inline: auto; }
.ae-w-md { width: 100%; max-width: 680px; margin-inline: auto; }
.ae-w-lg { width: 100%; max-width: 980px; margin-inline: auto; }
.ae-grow { flex: 1 1 0%; min-width: 0; }
.ae-r-none { border-radius: 0 !important; }
.ae-r-sm { border-radius: 8px !important; }
.ae-r-md { border-radius: 14px !important; }
.ae-r-lg { border-radius: 20px !important; }
.ae-r-full { border-radius: 999px !important; }
.ae-tone-muted { background: var(--surface-2) !important; }
.ae-tone-accent { border-color: var(--accent) !important; }
.ae-tone-success { border-color: #10b981 !important; }
.ae-tone-warning { border-color: #f59e0b !important; }
.ae-tone-danger { border-color: var(--danger) !important; }
"##;

const STORE_MEDIA_CSS: &str = r##"
@keyframes ae-fade-up {
  from { opacity: 0; transform: translateY(12px) scale(0.985); }
  to   { opacity: 1; transform: translateY(0) scale(1); }
}
@keyframes ae-aurora {
  0%   { transform: translate3d(0, 0, 0) scale(1); opacity: 0.7; }
  50%  { transform: translate3d(24px, -12px, 0) scale(1.06); opacity: 0.95; }
  100% { transform: translate3d(0, 0, 0) scale(1); opacity: 0.7; }
}
.ae-image {
  height: 150px;
  width: 100%;
  object-fit: cover;
  border-radius: 9px;
  display: block;
  background: var(--surface-2);
}
.ae-image-clickable { cursor: pointer; }
.ae-price {
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  color: var(--text);
  white-space: nowrap;
}
.ae-price-lg { font-size: 20px; }
.ae-price-md { font-size: 16px; }
.ae-price-sm { font-size: 14px; color: var(--muted); }
:root[data-ae-theme="store"] body {
  background-image:
    radial-gradient(760px 380px at 14% -8%, rgba(20, 99, 76, 0.10), transparent 62%),
    radial-gradient(640px 340px at 88% -6%, rgba(245, 158, 11, 0.08), transparent 58%);
  background-attachment: fixed;
}
.ae-card-product {
  position: relative;
  overflow: hidden;
  background: var(--surface);
  border: 1px solid var(--surface-border);
  box-shadow: 0 2px 10px rgba(23, 39, 33, 0.04);
  animation: ae-fade-up 280ms cubic-bezier(0.22, 1, 0.36, 1) both;
  transition: transform 240ms cubic-bezier(0.22, 1, 0.36, 1),
              box-shadow 240ms cubic-bezier(0.22, 1, 0.36, 1),
              border-color 220ms ease;
}
.ae-grid > .ae-card-product:nth-child(2) { animation-delay: 25ms; }
.ae-grid > .ae-card-product:nth-child(3) { animation-delay: 50ms; }
.ae-grid > .ae-card-product:nth-child(4) { animation-delay: 75ms; }
.ae-grid > .ae-card-product:nth-child(5) { animation-delay: 100ms; }
.ae-grid > .ae-card-product:nth-child(6) { animation-delay: 125ms; }
.ae-card-product::before,
.ae-card-elevated::before {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: inherit;
  pointer-events: none;
  opacity: 0;
  background: radial-gradient(260px circle at var(--mx, 50%) var(--my, 50%), rgba(20, 99, 76, 0.11), transparent 65%);
  transition: opacity 220ms ease;
}
.ae-card-product:hover::before,
.ae-card-elevated:hover::before { opacity: 1; }
.ae-card-product:hover {
  transform: translateY(-4px);
  border-color: rgba(20, 99, 76, 0.35);
  box-shadow: 0 14px 32px rgba(23, 39, 33, 0.10), 0 2px 6px rgba(20, 99, 76, 0.08);
}
.ae-card-product .ae-image { transition: transform 320ms cubic-bezier(0.22, 1, 0.36, 1); }
.ae-card-product:hover .ae-image { transform: scale(1.055) translateY(-2px); }
"##;

const STAT_CSS: &str = r##"
.ae-stat {
  flex: 1;
  min-width: 120px;
  background: var(--surface);
  border: 1px solid var(--surface-border);
  border-radius: var(--radius);
  padding: 12px 16px;
}
.ae-stat-top { display: flex; align-items: center; gap: 6px; margin-bottom: 4px; }
.ae-stat-value {
  font-size: 22px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  color: var(--text);
  line-height: 1.1;
}
.ae-stat-label { font-size: 13px; font-weight: 500; color: var(--muted); }
.ae-dot { width: 8px; height: 8px; border-radius: 999px; display: inline-block; }
.ae-dot-neutral { background: var(--muted); }
.ae-dot-info { background: #0284c7; }
.ae-dot-accent { background: var(--accent); }
.ae-dot-warning { background: var(--warning); }
.ae-dot-success { background: var(--success); }
.ae-dot-danger { background: var(--danger); }
"##;

const PROGRESS_CSS: &str = r##"
.ae-progress-wrap { width: 100%; }
.ae-progress-head {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  gap: 12px;
  margin-bottom: 8px;
}
.ae-progress-label { font-size: 14px; color: var(--text); font-weight: 600; }
.ae-progress-pct {
  font-size: 14px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  color: var(--text);
  white-space: nowrap;
  flex-shrink: 0;
}
.ae-progress-track {
  width: 100%;
  height: 8px;
  border-radius: 999px;
  background: var(--surface-2);
  overflow: hidden;
}
.ae-progress-fill {
  height: 100%;
  border-radius: 999px;
  background: var(--accent);
  position: relative;
  overflow: hidden;
  transition: width 360ms cubic-bezier(0.22, 1, 0.36, 1);
}
.ae-progress-fill::after {
  content: "";
  position: absolute;
  inset: 0;
  width: 45%;
  background: linear-gradient(90deg, transparent, rgba(255, 255, 255, 0.42), transparent);
  animation: ae-shimmer 2.2s infinite ease-in-out;
}
"##;

const BADGE_CSS: &str = r##"
.ae-badge {
  display: inline-flex;
  align-items: center;
  padding: 3px 10px;
  border-radius: 999px;
  font-size: 13px;
  font-weight: 600;
  line-height: 1.3;
  white-space: nowrap;
}
.ae-badge-neutral { background: var(--badge-neutral-bg, #EEF1EB); color: var(--badge-neutral-fg, #53645B); }
.ae-badge-info { background: #E0F2FE; color: #075985; }
.ae-badge-accent { background: var(--badge-accent-bg, #E3F1EC); color: var(--badge-accent-fg, #14634C); }
.ae-badge-success { background: #E3F1EC; color: #14634C; }
.ae-badge-warning { background: #FFF1D2; color: #6E4A0D; }
.ae-badge-danger { background: #FBE9E6; color: #8B302B; }
:root[data-ae-scheme="dark"] .ae-badge-neutral { background: var(--badge-neutral-bg, rgba(148, 163, 184, 0.16)); color: var(--badge-neutral-fg, #cbd5e1); }
:root[data-ae-scheme="dark"] .ae-badge-info { background: rgba(56, 189, 248, 0.18); color: #7dd3fc; }
:root[data-ae-scheme="dark"] .ae-badge-accent { background: var(--badge-accent-bg, rgba(99, 102, 241, 0.2)); color: var(--badge-accent-fg, #c7d2fe); }
:root[data-ae-scheme="dark"] .ae-badge-success { background: rgba(16, 185, 129, 0.18); color: #6ee7b7; }
:root[data-ae-scheme="dark"] .ae-badge-warning { background: rgba(245, 158, 11, 0.18); color: #fcd34d; }
:root[data-ae-scheme="dark"] .ae-badge-danger { background: rgba(244, 63, 94, 0.2); color: #fda4af; }
"##;

const CHECKBOX_CSS: &str = r##"
.ae-checkbox {
  appearance: none;
  -webkit-appearance: none;
  width: 44px;
  height: 44px;
  min-width: 44px;
  min-height: 44px;
  margin: -10px 0 -10px -10px;
  padding: 0;
  border: none;
  border-radius: var(--control-radius, 10px);
  background: transparent;
  cursor: pointer;
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}
.ae-checkbox::before {
  content: "";
  width: 22px;
  height: 22px;
  border-radius: 6px;
  border: 1.5px solid var(--surface-border-strong);
  background: var(--surface);
  transition: background-color 150ms ease, border-color 150ms ease;
}
.ae-checkbox:disabled { opacity: 0.5; cursor: not-allowed; }
.ae-checkbox:checked::before { background: var(--accent); border-color: var(--accent); }
.ae-checkbox:checked::after {
  content: "";
  position: absolute;
  width: 10px;
  height: 6px;
  border-left: 2px solid #FFFFFF;
  border-bottom: 2px solid #FFFFFF;
  transform: rotate(-45deg) translate(1px, -1px);
}
"##;

const BANNER_CSS: &str = r##"
@keyframes ae-slide-in {
  from { opacity: 0; transform: translateY(-6px); }
  to   { opacity: 1; transform: translateY(0); }
}
.ae-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
  padding: 10px 14px;
  border-radius: var(--radius);
  font-size: 14px;
  font-weight: 500;
  border: 1px solid var(--surface-border);
  background: var(--surface);
  animation: ae-slide-in 220ms cubic-bezier(0.22, 1, 0.36, 1);
}
.ae-banner-msg { flex: 1 1 200px; }
.ae-banner-actions { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.ae-banner-error, .ae-banner-danger { background: #FBE9E6; border-color: #E7B8B2; color: #8B302B; }
.ae-banner-warning { background: #FFF1D2; border-color: #E5C882; color: #6E4A0D; }
.ae-banner-info { background: #E0F2FE; border-color: #BAE6FD; color: #075985; }
.ae-banner-success { background: #E3F1EC; border-color: #B4D7CB; color: #14634C; }
:root[data-ae-scheme="dark"] .ae-banner-error, :root[data-ae-scheme="dark"] .ae-banner-danger { background: rgba(244, 63, 94, 0.16); border-color: rgba(244, 63, 94, 0.35); color: #fda4af; }
:root[data-ae-scheme="dark"] .ae-banner-warning { background: rgba(245, 158, 11, 0.16); border-color: rgba(245, 158, 11, 0.35); color: #fcd34d; }
:root[data-ae-scheme="dark"] .ae-banner-info { background: rgba(56, 189, 248, 0.16); border-color: rgba(56, 189, 248, 0.35); color: #7dd3fc; }
:root[data-ae-scheme="dark"] .ae-banner-success { background: rgba(16, 185, 129, 0.16); border-color: rgba(16, 185, 129, 0.35); color: #6ee7b7; }
"##;

const EMPTY_CSS: &str = r##"
.ae-empty {
  text-align: center;
  padding: 36px 20px;
  background: var(--surface);
  border: 1px solid var(--surface-border);
  border-radius: var(--radius);
}
.ae-empty-title { font-size: 16px; font-weight: 700; color: var(--text); }
.ae-empty-sub { font-size: 14px; color: var(--muted); margin-top: 4px; }
.ae-empty-actions { margin-top: 14px; display: flex; justify-content: center; gap: 8px; }
"##;

const UI_FX_CSS: &str = r##"
@keyframes ae-pop {
  0%   { transform: scale(1); }
  40%  { transform: scale(1.22); }
  75%  { transform: scale(0.95); }
  100% { transform: scale(1); }
}
@keyframes ae-float-up {
  0%   { opacity: 1; transform: translate(-50%, 0) scale(0.85); }
  30%  { opacity: 1; transform: translate(-50%, -18px) scale(1.12); }
  100% { opacity: 0; transform: translate(-50%, -52px) scale(0.95); }
}
@keyframes ae-toast-in {
  from { opacity: 0; transform: translateY(14px) scale(0.95); }
  to   { opacity: 1; transform: translateY(0) scale(1); }
}
@keyframes ae-toast-out {
  from { opacity: 1; transform: translateY(0) scale(1); }
  to   { opacity: 0; transform: translateY(8px) scale(0.96); }
}
.ae-pop-anim { animation: ae-pop 340ms cubic-bezier(0.22, 1, 0.36, 1); }
.ae-float-chip {
  position: fixed;
  z-index: 9999;
  pointer-events: none;
  background: var(--accent);
  color: #FFFFFF;
  font-size: 12px;
  font-weight: 700;
  padding: 3px 9px;
  border-radius: 999px;
  box-shadow: 0 6px 16px rgba(20, 99, 76, 0.35);
  animation: ae-float-up 680ms cubic-bezier(0.22, 1, 0.36, 1) forwards;
}
.ae-confetti-canvas { position: fixed; inset: 0; pointer-events: none; z-index: 9998; }
.ae-toast-host {
  position: fixed;
  right: 20px;
  bottom: 20px;
  z-index: 9999;
  display: flex;
  flex-direction: column;
  gap: 8px;
  pointer-events: none;
}
.ae-toast {
  display: inline-flex;
  align-items: center;
  gap: 9px;
  background: rgba(23, 39, 33, 0.94);
  color: #F5F6F1;
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border: 1px solid rgba(255, 255, 255, 0.12);
  border-radius: 12px;
  padding: 11px 16px;
  font-size: 14px;
  font-weight: 500;
  box-shadow: 0 14px 34px rgba(23, 39, 33, 0.28);
  animation: ae-toast-in 260ms cubic-bezier(0.22, 1, 0.36, 1) forwards;
}
.ae-toast-out { animation: ae-toast-out 240ms ease forwards; }
.ae-toast-dot {
  width: 8px;
  height: 8px;
  border-radius: 999px;
  background: #34D399;
  box-shadow: 0 0 10px rgba(52, 211, 153, 0.85);
}
"##;

const SPECROW_CSS: &str = r##"
.ae-spec-row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 14px;
  padding: 9px 0;
  border-bottom: 1px solid var(--surface-border);
  font-size: 14px;
}
.ae-spec-row:last-child { border-bottom: none; }
.ae-spec-label {
  color: var(--muted);
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.04em;
  text-transform: uppercase;
  flex-shrink: 0;
}
.ae-spec-value { color: var(--text); font-weight: 600; text-align: right; }
"##;

const LINK_CSS: &str = r##"
.ae-link {
  color: var(--accent);
  text-decoration: none;
  font-weight: 600;
  font-size: 14px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  transition: opacity 150ms ease, background-color 150ms ease, border-color 150ms ease;
}
.ae-link:hover { text-decoration: underline; }
.ae-link-muted { color: var(--muted); font-weight: 500; }
.ae-link-muted:hover { color: var(--text); }
.ae-link-button {
  padding: 8px 14px;
  border-radius: var(--control-radius, 10px);
  border: 1px solid var(--surface-border);
  background: var(--surface);
  color: var(--text);
}
.ae-link-button:hover {
  text-decoration: none;
  background: var(--surface-2);
  border-color: var(--accent);
}
"##;

const TEXTAREA_CSS: &str = r##"
.ae-textarea {
  width: 100%;
  box-sizing: border-box;
  border-radius: 11px;
  border: 1px solid var(--surface-border);
  background: var(--surface);
  color: var(--text);
  padding: 10px 13px;
  font: inherit;
  font-size: 14px;
  line-height: 1.5;
  resize: vertical;
  transition: border-color 150ms ease, box-shadow 150ms ease;
}
.ae-textarea:focus {
  outline: none;
  border-color: var(--accent);
  box-shadow: 0 0 0 3px var(--accent-soft);
}
.ae-textarea:disabled { opacity: 0.55; cursor: not-allowed; }
"##;

const SPINNER_CSS: &str = r##"
.ae-spinner {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  color: var(--muted);
  font-size: 14px;
  font-weight: 500;
}
.ae-spinner-ring {
  width: 18px;
  height: 18px;
  border-radius: 999px;
  border: 2.5px solid var(--surface-border);
  border-top-color: var(--accent);
  animation: ae-spin 700ms linear infinite;
}
.ae-spinner-sm .ae-spinner-ring { width: 14px; height: 14px; border-width: 2px; }
.ae-spinner-lg .ae-spinner-ring { width: 26px; height: 26px; border-width: 3px; }
@keyframes ae-spin { to { transform: rotate(360deg); } }
"##;

const TABS_CSS: &str = r##"
.ae-tabs {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 4px;
  border-radius: 12px;
  background: var(--surface-2);
  border: 1px solid var(--surface-border);
}
.ae-tab {
  border: 0;
  background: transparent;
  color: var(--muted);
  font: inherit;
  font-size: 13.5px;
  font-weight: 600;
  padding: 7px 14px;
  border-radius: 9px;
  cursor: pointer;
  transition: background-color 140ms ease, color 140ms ease, box-shadow 140ms ease;
}
.ae-tab:hover { color: var(--text); }
.ae-tab-active {
  background: var(--surface);
  color: var(--text);
  box-shadow: 0 1px 3px rgba(0, 0, 0, 0.12);
}
"##;

const AVATAR_CSS: &str = r##"
.ae-avatar {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 999px;
  overflow: hidden;
  flex-shrink: 0;
  font-weight: 700;
  letter-spacing: 0.02em;
  user-select: none;
  background: var(--accent-soft);
  color: var(--accent);
  border: 1px solid var(--surface-border);
}
.ae-avatar-sm { width: 30px; height: 30px; font-size: 11px; }
.ae-avatar-md { width: 40px; height: 40px; font-size: 14px; }
.ae-avatar-lg { width: 56px; height: 56px; font-size: 18px; }
.ae-avatar-neutral { background: var(--surface-2); color: var(--muted); }
.ae-avatar-accent { background: var(--accent-soft); color: var(--accent); }
.ae-avatar-success { background: rgba(16, 185, 129, 0.16); color: #10b981; }
.ae-avatar-warning { background: rgba(245, 158, 11, 0.16); color: #d97706; }
.ae-avatar-danger { background: rgba(244, 63, 94, 0.16); color: var(--danger); }
.ae-avatar-img { width: 100%; height: 100%; object-fit: cover; display: block; }
"##;

const TABLE_CSS: &str = r##"
.ae-table-wrap {
  width: 100%;
  overflow-x: auto;
  border: 1px solid var(--surface-border);
  border-radius: 12px;
  background: var(--surface);
}
.ae-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 14px;
  text-align: left;
}
.ae-table thead th {
  padding: 11px 14px;
  font-size: 12px;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--muted);
  background: var(--surface-2);
  border-bottom: 1px solid var(--surface-border);
}
.ae-table tbody td {
  padding: 11px 14px;
  color: var(--text);
  border-bottom: 1px solid var(--surface-border);
}
.ae-table tbody tr:last-child td { border-bottom: 0; }
.ae-table tbody tr:hover { background: var(--surface-2); }
.ae-table-empty-row td {
  text-align: center;
  color: var(--muted);
  padding: 24px 14px;
}
"##;

const SPLASH_CSS: &str = r##"
@keyframes ae-splash-bar {
  0%   { transform: translateX(-100%); }
  55%  { transform: translateX(0%); }
  100% { transform: translateX(100%); }
}
@keyframes ae-splash-pulse {
  0%, 100% { transform: scale(1); box-shadow: 0 0 0 0 rgba(52, 211, 153, 0.35), 0 12px 40px rgba(20, 99, 76, 0.45); }
  50%      { transform: scale(1.06); box-shadow: 0 0 0 16px rgba(52, 211, 153, 0), 0 16px 46px rgba(20, 99, 76, 0.65); }
}

.ae-splash {
  position: fixed;
  inset: 0;
  z-index: 9500;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
  background: #0D1915;
  background-image:
    radial-gradient(rgba(255, 255, 255, 0.06) 1px, transparent 1px);
  background-size: 28px 28px;
  color: #F5F6F1;
  overflow: hidden;
  opacity: 1;
  transform: scale(1);
  visibility: visible;
  transition: opacity 520ms cubic-bezier(0.22, 1, 0.36, 1),
              transform 520ms cubic-bezier(0.22, 1, 0.36, 1),
              visibility 520ms cubic-bezier(0.22, 1, 0.36, 1);
}
.ae-splash[data-visible="false"] {
  opacity: 0;
  transform: scale(1.04);
  visibility: hidden;
  pointer-events: none;
}
.ae-splash-orb {
  position: absolute;
  border-radius: 999px;
  filter: blur(72px);
  pointer-events: none;
  animation: ae-aurora 7s ease-in-out infinite;
}
.ae-splash-orb-a {
  width: 440px;
  height: 440px;
  top: -120px;
  left: -80px;
  background: rgba(20, 99, 76, 0.55);
}
.ae-splash-orb-b {
  width: 380px;
  height: 380px;
  bottom: -110px;
  right: -70px;
  background: rgba(217, 119, 6, 0.28);
  animation-delay: -3.2s;
}
.ae-splash-inner {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  max-width: 520px;
  gap: 14px;
  animation: ae-fade-up 460ms cubic-bezier(0.22, 1, 0.36, 1) both;
}
.ae-splash-mark {
  width: 68px;
  height: 68px;
  border-radius: 20px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 32px;
  color: #6EE7B7;
  background: linear-gradient(145deg, rgba(20, 99, 76, 0.65), rgba(13, 25, 21, 0.9));
  border: 1px solid rgba(110, 231, 183, 0.32);
  animation: ae-splash-pulse 2.2s ease-in-out infinite;
}
.ae-splash-badge {
  display: inline-flex;
  align-items: center;
  padding: 5px 12px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: #A7F3D0;
  background: rgba(20, 99, 76, 0.34);
  border: 1px solid rgba(110, 231, 183, 0.25);
}
.ae-splash-title {
  margin: 0;
  font-size: clamp(32px, 5vw, 46px);
  font-weight: 700;
  letter-spacing: -0.03em;
  line-height: 1.08;
  color: #F8FAF7;
}
.ae-splash-sub {
  margin: 0;
  font-size: 16px;
  line-height: 1.5;
  color: rgba(245, 246, 241, 0.72);
  max-width: 440px;
}
.ae-splash-bar {
  width: 220px;
  height: 4px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.12);
  overflow: hidden;
  margin-top: 6px;
}
.ae-splash-bar-fill {
  width: 65%;
  height: 100%;
  border-radius: 999px;
  background: linear-gradient(90deg, #10B981, #6EE7B7, #FBBF24);
  animation: ae-splash-bar 1.35s cubic-bezier(0.4, 0, 0.2, 1) infinite;
}
.ae-splash-actions {
  margin-top: 10px;
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
}
.ae-splash-actions .ae-btn-secondary {
  background: rgba(255, 255, 255, 0.10);
  border-color: rgba(255, 255, 255, 0.22);
  color: #F5F6F1;
}
.ae-splash-actions .ae-btn-secondary:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.18);
}
"##;

const MODAL_CSS: &str = r##"
@keyframes ae-modal-backdrop-in {
  from { opacity: 0; }
  to   { opacity: 1; }
}
@keyframes ae-modal-dialog-in {
  from { opacity: 0; transform: translateY(18px) scale(0.96); }
  to   { opacity: 1; transform: translateY(0) scale(1); }
}

.ae-modal-backdrop {
  position: fixed;
  inset: 0;
  z-index: 9000;
  background: rgba(13, 25, 21, 0.56);
  backdrop-filter: blur(8px);
  -webkit-backdrop-filter: blur(8px);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
  animation: ae-modal-backdrop-in 180ms ease both;
}
.ae-modal-dialog {
  width: 100%;
  max-width: 720px;
  max-height: 88vh;
  display: flex;
  flex-direction: column;
  background: var(--surface);
  color: var(--text);
  border: 1px solid var(--surface-border);
  border-radius: 18px;
  box-shadow: 0 24px 64px rgba(13, 25, 21, 0.32), 0 4px 14px rgba(13, 25, 21, 0.12);
  overflow: hidden;
  outline: none;
  animation: ae-modal-dialog-in 240ms cubic-bezier(0.22, 1, 0.36, 1) both;
}
.ae-modal-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 14px;
  padding: 18px 22px 14px;
  border-bottom: 1px solid var(--surface-border);
  background: var(--surface);
}
.ae-modal-titles {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.ae-modal-title {
  margin: 0;
  font-size: 20px;
  font-weight: 700;
  letter-spacing: -0.02em;
  color: var(--text);
}
.ae-modal-sub {
  margin: 0;
  font-size: 13px;
  color: var(--muted);
}
.ae-modal-close {
  width: 36px;
  height: 36px;
  min-width: 36px;
  border-radius: var(--control-radius, 10px);
  border: 1px solid var(--surface-border);
  background: var(--surface-2);
  color: var(--text);
  font-size: 15px;
  font-weight: 600;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: background-color 150ms ease, transform 150ms ease;
}
.ae-modal-close:hover {
  background: var(--surface-border);
  transform: scale(1.05);
}
.ae-modal-body {
  padding: 20px 22px 24px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 16px;
}
@media (max-width: 639px) {
  .ae-modal-backdrop { padding: 10px; align-items: flex-end; }
  .ae-modal-dialog { max-height: 92vh; border-radius: 18px 18px 12px 12px; }
  .ae-modal-header { padding: 14px 16px; }
  .ae-modal-body { padding: 16px; }
}
"##;

const CODEBLOCK_CSS: &str = r##"
/* ---- v0.9.1 CodeBlock Primitive ---- */
.ae-codeblock {
  width: 100%;
  border-radius: 12px;
  border: 1px solid var(--surface-border);
  background: #060912;
  overflow: hidden;
  box-shadow: 0 8px 28px rgba(0, 0, 0, 0.28);
}
.ae-codeblock-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 14px;
  background: rgba(15, 23, 42, 0.9);
  border-bottom: 1px solid rgba(148, 163, 184, 0.14);
}
.ae-codeblock-title {
  font-family: ui-monospace, "SF Mono", Menlo, Monaco, Consolas, monospace;
  font-size: 11.5px;
  font-weight: 600;
  color: #94a3b8;
}
.ae-codeblock-copy {
  background: rgba(148, 163, 184, 0.12);
  border: 1px solid rgba(148, 163, 184, 0.22);
  color: #e2e8f0;
  font-family: ui-monospace, "SF Mono", Menlo, monospace;
  font-size: 11px;
  font-weight: 600;
  padding: 3px 9px;
  border-radius: 6px;
  cursor: pointer;
  transition: background-color 140ms ease, border-color 140ms ease;
}
.ae-codeblock-copy:hover {
  background: rgba(99, 102, 241, 0.28);
  border-color: rgba(129, 140, 248, 0.5);
}
.ae-codeblock-pre {
  margin: 0;
  padding: 15px 17px;
  overflow-x: auto;
  font-family: ui-monospace, "SF Mono", Menlo, Monaco, Consolas, monospace;
  font-size: 13px;
  line-height: 1.6;
  color: #e2e8f0;
}
.ae-codeblock-code { font-family: inherit; }
.ae-tok-kw { color: #c084fc; font-weight: 600; }
.ae-tok-dec { color: #34d399; font-weight: 600; }
.ae-tok-ty { color: #38bdf8; }
.ae-tok-str { color: #fde68a; }
.ae-tok-num { color: #fb923c; }
.ae-tok-cm { color: #64748b; font-style: italic; }
"##;

const DOCS_THEME_CSS: &str = r##"
:root[data-ae-theme="docs"] {
  color-scheme: dark;
  --bg: #070910;
  --surface: rgba(14, 19, 34, 0.84);
  --surface-2: rgba(22, 31, 54, 0.72);
  --surface-border: rgba(148, 163, 184, 0.15);
  --surface-border-strong: rgba(129, 140, 248, 0.42);
  --text: #e2e8f0;
  --muted: #94a3b8;
  --accent: #6366f1;
  --accent-hover: #818cf8;
  --accent-soft: rgba(99, 102, 241, 0.16);
  --success: #34d399;
  --warning: #fbbf24;
  --danger: #f87171;
  --radius: 14px;
  --focus-ring: #818cf8;
}
:root[data-ae-theme="docs"] body {
  background:
    radial-gradient(960px 520px at 14% -8%, rgba(99, 102, 241, 0.19), transparent 62%),
    radial-gradient(780px 480px at 92% 6%, rgba(16, 185, 129, 0.12), transparent 60%),
    #070910;
}
.ae-page-docs {
  max-width: 1260px;
  padding: 26px 28px 64px;
}
.ae-page-docs .ae-split {
  grid-template-columns: 274px minmax(0, 1fr);
  align-items: start;
}
.ae-page-docs .ae-split > *,
.ae-page-docs .ae-col,
.ae-page-docs .ae-codeblock-title {
  min-width: 0;
  overflow-wrap: anywhere;
}
.ae-page-docs .ae-codeblock-pre { overflow-wrap: normal; }
.ae-page-docs .ae-codeblock-copy { min-height: 32px; }
.ae-page-docs :focus-visible { outline: 2px solid #a5b4fc; outline-offset: 2px; }
.ae-page-docs .ae-split > :first-child {
  position: sticky;
  top: 20px;
  max-height: calc(100vh - 40px);
  overflow-y: auto;
}
.ae-page-docs .ae-split > :last-child {
  position: static;
}
.ae-card-sidebar {
  background: rgba(10, 14, 26, 0.9);
  backdrop-filter: blur(16px);
  -webkit-backdrop-filter: blur(16px);
  border: 1px solid rgba(148, 163, 184, 0.15);
  border-radius: 16px;
}
.ae-btn-nav {
  width: 100%;
  justify-content: flex-start;
  text-align: left;
  background: transparent;
  color: var(--muted);
  border: 1px solid transparent;
  padding: 9px 12px;
  font-size: 13.5px;
  font-weight: 500;
  border-radius: 9px;
}
.ae-btn-nav:hover:not(:disabled) {
  background: rgba(148, 163, 184, 0.08);
  color: #f8fafc;
}
.ae-btn-nav.ae-btn-active {
  background: linear-gradient(90deg, rgba(99, 102, 241, 0.24), rgba(56, 189, 248, 0.1));
  border-color: rgba(129, 140, 248, 0.38);
  color: #f8fafc;
  font-weight: 600;
}
.ae-page-docs .ae-heading {
  scroll-margin-top: 20px;
  font-size: clamp(26px, 3.4vw, 36px);
  font-weight: 800;
  letter-spacing: -0.03em;
  background: linear-gradient(110deg, #f8fafc 0%, #c7d2fe 58%, #6ee7b7 100%);
  -webkit-background-clip: text;
  background-clip: text;
  color: transparent;
}
.ae-page-docs .ae-subheading {
  font-size: 15px;
  line-height: 1.6;
  color: #94a3b8;
}
.ae-page-docs .ae-card:hover {
  border-color: rgba(129, 140, 248, 0.34);
}
@media (max-width: 880px) {
  .ae-page-docs { padding: 16px 14px 48px; }
  .ae-page-docs .ae-split { grid-template-columns: 220px minmax(0, 1fr); }
  .ae-page-docs .ae-grid { grid-template-columns: minmax(0, 1fr); }
}
@media (max-width: 639px) {
  .ae-page-docs .ae-split { grid-template-columns: minmax(0, 1fr); }
  .ae-page-docs .ae-split > :first-child { position: static; max-height: none; }
}
"##;

const FILEUPLOAD_CSS: &str = r##"
.ae-fileupload {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 9px 14px;
  border-radius: var(--control-radius, 10px);
  border: 1.5px dashed rgba(99, 102, 241, 0.45);
  background: rgba(99, 102, 241, 0.08);
  color: inherit;
  font-size: 13.5px;
  font-weight: 600;
  cursor: pointer;
  transition: border-color 140ms ease, background-color 140ms ease;
}
.ae-fileupload:hover {
  border-color: rgba(99, 102, 241, 0.85);
  background: rgba(99, 102, 241, 0.16);
}
.ae-fileupload.is-disabled { opacity: 0.5; pointer-events: none; }
.ae-fileupload-input { display: none; }
"##;

const CHART_CSS: &str = r##"
.ae-chart {
  border-radius: 12px;
  border: 1px solid rgba(148, 163, 184, 0.2);
  padding: 14px 16px;
  background: rgba(15, 23, 42, 0.04);
}
.ae-chart-title {
  font-size: 13px;
  font-weight: 700;
  margin-bottom: 8px;
  opacity: 0.88;
}
.ae-chart-svg { width: 100%; height: auto; display: block; overflow: visible; }
"##;

const ACCORDION_CSS: &str = r##"
.ae-accordion {
  border-radius: var(--control-radius, 10px);
  border: 1px solid rgba(148, 163, 184, 0.22);
  overflow: hidden;
}
.ae-accordion-head {
  padding: 12px 15px;
  font-weight: 600;
  font-size: 14px;
  cursor: pointer;
  list-style: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.ae-accordion-head::after { content: "▾"; opacity: 0.65; transition: transform 140ms ease; }
.ae-accordion[open] > .ae-accordion-head::after { transform: rotate(180deg); }
.ae-accordion-body { padding: 0 15px 14px; display: flex; flex-direction: column; gap: 10px; }
"##;

const CHART_WEB_JS: &str = r##"
function __ae_renderChart(kind, title, labels, values, tone, height, key = null, cssClass) {
  const ls = Array.isArray(labels) ? labels.map(String) : [];
  const vs = Array.isArray(values) ? values.map((v) => Number(v) || 0) : [];
  const n = Math.max(ls.length, vs.length);
  const h = Math.max(110, Number(height) || 180);
  const w = 480;
  const padL = 28, padR = 16, padT = 18, padB = 30;
  const cw = w - padL - padR;
  const ch = h - padT - padB;
  const maxVal = Math.max(1, ...vs.map((v) => Math.abs(v)));
  const colors = { accent: "#6366f1", info: "#0284c7", success: "#10b981", warning: "#f59e0b", danger: "#ef4444", neutral: "#64748b" };
  const stroke = colors[String(tone || "accent")] || colors.accent;
  const svgKids = [
    __ae_h("line", { x1: padL, y1: padT + ch, x2: w - padR, y2: padT + ch, stroke: "rgba(148,163,184,0.28)", "stroke-width": "1" }, []),
    __ae_h("line", { x1: padL, y1: padT + ch / 2, x2: w - padR, y2: padT + ch / 2, stroke: "rgba(148,163,184,0.14)", "stroke-dasharray": "3 3", "stroke-width": "1" }, []),
  ];
  const k = String(kind || "bar").toLowerCase();
  if (n > 0) {
    if (k === "line" || k === "area") {
      const pts = [];
      for (let i = 0; i < n; i++) {
        const val = vs[i] || 0;
        const x = padL + (n === 1 ? cw / 2 : (i / (n - 1)) * cw);
        const y = padT + ch - (Math.max(0, val) / maxVal) * ch;
        pts.push([x, y, val, ls[i] || String(i + 1)]);
      }
      const ptStr = pts.map((p) => `${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(" ");
      if (k === "area") {
        const poly = `${padL},${padT + ch} ${ptStr} ${pts[pts.length - 1][0].toFixed(1)},${padT + ch}`;
        svgKids.push(__ae_h("polygon", { points: poly, fill: stroke, "fill-opacity": "0.18" }, []));
      }
      svgKids.push(__ae_h("polyline", { points: ptStr, fill: "none", stroke, "stroke-width": "2.6", "stroke-linecap": "round", "stroke-linejoin": "round" }, []));
      for (const [x, y, val, lbl] of pts) {
        svgKids.push(__ae_h("circle", { cx: x.toFixed(1), cy: y.toFixed(1), r: "4", fill: stroke }, [__ae_h("title", {}, [`${lbl}: ${val}`])]));
        svgKids.push(__ae_h("text", { x: x.toFixed(1), y: (h - 8).toFixed(1), "text-anchor": "middle", fill: "currentColor", opacity: "0.68", "font-size": "10.5" }, [lbl.slice(0, 10)]));
      }
    } else {
      const slot = cw / n;
      const bw = Math.max(10, Math.min(44, slot * 0.62));
      for (let i = 0; i < n; i++) {
        const val = vs[i] || 0;
        const lbl = ls[i] || String(i + 1);
        const bh = Math.max(2, (Math.max(0, val) / maxVal) * ch);
        const x = padL + i * slot + (slot - bw) / 2;
        const y = padT + ch - bh;
        svgKids.push(__ae_h("rect", { x: x.toFixed(1), y: y.toFixed(1), width: bw.toFixed(1), height: bh.toFixed(1), rx: "5", fill: stroke, opacity: "0.9" }, [__ae_h("title", {}, [`${lbl}: ${val}`])]));
        svgKids.push(__ae_h("text", { x: (x + bw / 2).toFixed(1), y: Math.max(11, y - 5).toFixed(1), "text-anchor": "middle", fill: "currentColor", opacity: "0.78", "font-size": "10" }, [String(val)]));
        svgKids.push(__ae_h("text", { x: (x + bw / 2).toFixed(1), y: (h - 8).toFixed(1), "text-anchor": "middle", fill: "currentColor", opacity: "0.68", "font-size": "10.5" }, [lbl.slice(0, 10)]));
      }
    }
  }
  const kids = [];
  if (title) kids.push(__ae_h("div", { className: "ae-chart-title" }, [String(title)]));
  kids.push(__ae_h("svg", { className: "ae-chart-svg", viewBox: `0 0 ${w} ${h}`, preserveAspectRatio: "xMidYMid meet" }, svgKids));
  return __ae_h("div", { className: "ae-chart" }, kids, key, cssClass);
}
"##;
