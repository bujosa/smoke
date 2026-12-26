use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ast::*;
use crate::codegen::js_expr::EmitCtx;
use crate::diagnostic::Diagnostic;
use crate::span::{SourceFile, Span};

pub(crate) const BUILTIN_TYPES: &[&str] = &[
    "String", "Int", "Float", "Bool", "Void", "List", "Option", "Result", "Map", "Id", "Action",
];

/// Built-in UI tags and the property names accepted by the checker.
pub const UI_COMPONENTS: &[(&str, &[&str])] = &[
    ("Page", &["title", "theme", "lang", "width", "class", "key"]),
    (
        "Column",
        &[
            "gap", "padding", "align", "justify", "width", "grow", "radius", "tone", "hide_on",
            "class", "key",
        ],
    ),
    (
        "Grid",
        &[
            "columns", "gap", "padding", "width", "hide_on", "class", "key",
        ],
    ),
    (
        "Split",
        &["gap", "padding", "width", "hide_on", "class", "key"],
    ),
    (
        "Motion",
        &[
            "effect", "duration", "delay", "amount", "paused", "class", "key",
        ],
    ),
    (
        "Solid",
        &[
            "kind",
            "speed",
            "particles",
            "paused",
            "alt",
            "class",
            "key",
        ],
    ),
    (
        "Landscape",
        &[
            "sky",
            "terrain",
            "wind",
            "intensity",
            "speed",
            "time",
            "seed",
            "village",
            "paused",
            "alt",
            "class",
            "key",
        ],
    ),
    (
        "Canvas",
        &[
            "width",
            "height",
            "duration",
            "fps",
            "time",
            "paused",
            "background",
            "alt",
            "class",
            "key",
        ],
    ),
    (
        "Circle",
        &[
            "x", "y", "radius", "fill", "end", "stroke", "weight", "opacity",
        ],
    ),
    (
        "Rect",
        &[
            "x", "y", "width", "height", "fill", "end", "stroke", "weight", "opacity",
        ],
    ),
    (
        "Line",
        &["x1", "y1", "x2", "y2", "stroke", "weight", "opacity"],
    ),
    (
        "Particles",
        &[
            "kind", "count", "seed", "wind", "gravity", "speed", "size", "color", "opacity",
        ],
    ),
    (
        "Shader",
        &["kind", "field", "color", "accent", "speed", "intensity"],
    ),
    ("Scene", &["width", "height", "alt", "class", "key"]),
    (
        "Shape",
        &[
            "path", "fill", "end", "opacity", "stroke", "weight", "class", "key",
        ],
    ),
    (
        "Image",
        &["src", "alt", "height", "on_click", "class", "key"],
    ),
    ("Price", &["cents", "size", "class", "key"]),
    ("SpecRow", &["label", "value", "class", "key"]),
    (
        "Splash",
        &["title", "subtitle", "badge", "visible", "class", "key"],
    ),
    (
        "Modal",
        &["open", "title", "subtitle", "on_close", "class", "key"],
    ),
    (
        "Row",
        &[
            "gap", "align", "justify", "compact", "width", "grow", "radius", "tone", "hide_on",
            "class", "key",
        ],
    ),
    (
        "Card",
        &[
            "padding", "variant", "width", "grow", "radius", "tone", "hide_on", "class", "key",
        ],
    ),
    ("Heading", &["text", "level", "control_id", "class", "key"]),
    ("Subheading", &["text", "class", "key"]),
    ("Text", &["text", "strike", "muted", "class", "key"]),
    ("Badge", &["text", "tone", "control_id", "class", "key"]),
    ("Stat", &["label", "value", "tone", "class", "key"]),
    ("ProgressBar", &["value", "max", "label", "class", "key"]),
    ("Banner", &["text", "tone", "class", "key"]),
    ("EmptyState", &["title", "subtitle", "class", "key"]),
    ("Divider", &["class", "key"]),
    ("Slot", &["key"]),
    (
        "Link",
        &[
            "to",
            "label",
            "variant",
            "current",
            "control_id",
            "class",
            "key",
        ],
    ),
    ("Spinner", &["label", "size", "class", "key"]),
    (
        "Tabs",
        &["items", "active", "on_change", "control_id", "class", "key"],
    ),
    ("Avatar", &["name", "src", "size", "tone", "class", "key"]),
    ("Table", &["columns", "rows", "empty_text", "class", "key"]),
    (
        "CodeBlock",
        &["code", "lang", "title", "copyable", "class", "key"],
    ),
    (
        "FileUpload",
        &[
            "label",
            "accept",
            "disabled",
            "control_id",
            "on_upload",
            "on_error",
            "class",
            "key",
        ],
    ),
    (
        "Chart",
        &[
            "kind", "title", "labels", "values", "tone", "height", "class", "key",
        ],
    ),
    ("Accordion", &["title", "open", "class", "key"]),
    (
        "Textarea",
        &[
            "value",
            "rows",
            "placeholder",
            "label",
            "disabled",
            "control_id",
            "max_length",
            "on_submit",
            "on_cancel",
            "class",
            "key",
        ],
    ),
    (
        "Input",
        &[
            "value",
            "placeholder",
            "label",
            "kind",
            "autocomplete",
            "disabled",
            "control_id",
            "grow",
            "on_change",
            "on_submit",
            "on_cancel",
            "class",
            "key",
        ],
    ),
    (
        "Select",
        &[
            "value",
            "options",
            "labels",
            "label",
            "disabled",
            "control_id",
            "on_change",
            "on_cancel",
            "class",
            "key",
        ],
    ),
    (
        "Button",
        &[
            "label",
            "variant",
            "size",
            "active",
            "disabled",
            "control_id",
            "on_click",
            "on_long_press",
            "accessibility_label",
            "on_cancel",
            "class",
            "key",
        ],
    ),
    (
        "Checkbox",
        &[
            "checked",
            "label",
            "disabled",
            "control_id",
            "on_change",
            "class",
            "key",
        ],
    ),
];

/// Allowed literal string tokens for UI component properties (single source of truth
/// shared by type checking, `help ui`, and MCP `ui`).
pub fn ui_prop_allowed_values(tag: &str, prop: &str) -> Option<&'static [&'static str]> {
    match (tag, prop) {
        ("Particles", "kind") => Some(&["snow", "rain", "sparks", "stars"]),
        ("Shader", "kind") => Some(&["aurora", "ocean", "plasma"]),
        ("Landscape", "sky") => Some(&["aurora", "dawn", "night"]),
        ("Landscape", "terrain") => Some(&["fjord", "islands", "open"]),
        ("Solid", "kind") => Some(&["crystal", "cube", "diamond", "torus"]),
        ("Motion", "effect") => Some(crate::theme::MOTION_EFFECTS),
        (_, "width") => Some(&["auto", "full", "sm", "md", "lg"]),
        (_, "radius") => Some(&["none", "sm", "md", "lg", "full"]),
        (_, "hide_on") => Some(&["mobile", "desktop"]),
        ("Column" | "Row" | "Card", "tone") => {
            Some(&["default", "muted", "accent", "success", "warning", "danger"])
        }
        ("Badge" | "Stat" | "Avatar" | "Chart", "tone") => {
            Some(&["neutral", "info", "accent", "success", "warning", "danger"])
        }
        ("Banner", "tone") => Some(&["info", "success", "warning", "error", "danger"]),
        ("Button", "variant") => Some(&["primary", "secondary", "ghost", "danger", "nav"]),
        ("Button", "size") => Some(&["sm", "md", "lg"]),
        ("Card", "variant") => Some(&["default", "elevated", "list", "item", "product", "sidebar"]),
        ("Link", "variant") => Some(&["default", "muted", "button"]),
        ("Spinner" | "Avatar" | "Price", "size") => Some(&["sm", "md", "lg"]),
        ("Row" | "Column", "align") => Some(&["start", "center", "end", "stretch", "baseline"]),
        ("Row" | "Column", "justify") => {
            Some(&["start", "center", "end", "between", "around", "evenly"])
        }
        ("Row", "compact") => Some(&["wrap", "stack", "keep"]),
        ("Input", "kind") => Some(&[
            "text", "password", "email", "number", "search", "tel", "url", "date",
        ]),
        ("Input", "autocomplete") => Some(&[
            "off",
            "name",
            "email",
            "username",
            "current-password",
            "new-password",
            "one-time-code",
            "tel",
            "organization",
        ]),
        ("Chart", "kind") => Some(&["bar", "line", "area"]),
        _ => None,
    }
}

/// Human/LLM-readable type label for a UI component property.
pub fn ui_prop_type_name(tag: &str, prop: &str) -> &'static str {
    match (tag, prop) {
        ("Checkbox", "on_change") => "Action<Bool>",
        ("Tabs" | "Select" | "Input", "on_change") | ("FileUpload", "on_upload" | "on_error") => {
            "Action<String>"
        }
        ("Button", "on_click" | "on_long_press" | "on_cancel")
        | ("Image", "on_click")
        | ("Modal", "on_close")
        | ("Input" | "Textarea", "on_submit" | "on_cancel")
        | ("Select", "on_cancel") => "Action",
        ("Tabs", "items")
        | ("Table", "columns")
        | ("Chart" | "Select", "labels")
        | ("Select", "options") => "List<String>",
        ("Chart", "values") => "List<Float>",
        ("Table", "rows") => "List<List<String>>",
        ("Motion" | "Solid" | "Landscape" | "Canvas", "paused")
        | ("Landscape", "village")
        | (
            _,
            "disabled" | "active" | "current" | "strike" | "muted" | "checked" | "grow" | "visible"
            | "open" | "copyable",
        ) => "Bool",
        (
            "Circle" | "Rect" | "Line",
            "x" | "y" | "x1" | "y1" | "x2" | "y2" | "radius" | "width" | "height" | "weight",
        )
        | ("Particles", "wind" | "gravity" | "speed" | "size")
        | ("Shader", "field" | "speed" | "intensity")
        | ("Solid", "speed")
        | ("Shape", "weight") => "Float",
        (
            _,
            "gap" | "padding" | "columns" | "height" | "width" | "cents" | "rows" | "max_length"
            | "duration" | "delay" | "amount" | "fps" | "time" | "seed" | "count" | "opacity"
            | "particles" | "wind" | "intensity" | "speed" | "level",
        )
        | ("ProgressBar", "value" | "max") => "Int",
        _ => "String",
    }
}

const KNOWN_EFFECTS: &[&str] = &[
    "db",
    "db.read",
    "db.write",
    "fs",
    "fs.read",
    "fs.write",
    "env",
    "secrets",
    "ai",
    "auth.user",
    "auth.admin",
    "net",
    "ui",
    "storage.local",
    "clipboard.read",
    "clipboard.write",
    "desktop.menubar",
    "time",
    "rand",
    "log",
    "device.camera",
    "device.gps",
    "device.haptics",
    "device.push",
    "device.biometrics",
];

pub(crate) const BUILTIN_GLOBALS: &[&str] = &[
    "ok",
    "err",
    "some",
    "none",
    "Ok",
    "Err",
    "Some",
    "None",
    "len",
    "uid",
    "now",
    "print",
    "floor",
    "ceil",
    "round",
    "min",
    "max",
    "abs",
    "db",
    "ui",
    "net",
    "fs",
    "env",
    "device",
    "auth",
    "time",
    "parallel",
    "rand",
    "log",
    "storage",
    "json",
    "http",
    "realtime",
    "ai",
    "queue",
    "email",
    "crypto",
    "math",
    "physics",
    "clipboard",
];

/// Built-in names that are only ever followed by a dot, as in `db.all("Task")`.
pub(crate) const BUILTIN_MODULES: &[&str] = &[
    "db",
    "ui",
    "net",
    "fs",
    "env",
    "device",
    "auth",
    "time",
    "parallel",
    "rand",
    "log",
    "storage",
    "json",
    "http",
    "realtime",
    "ai",
    "queue",
    "email",
    "crypto",
    "math",
    "physics",
    "clipboard",
];

const AI_COMPLETE_OPTIONS: &[&str] =
    &["system", "model", "temperature", "max_tokens", "timeout_ms"];
const AI_STREAM_OPTIONS: &[&str] = &[
    "channel",
    "on_token",
    "system",
    "model",
    "temperature",
    "max_tokens",
    "timeout_ms",
];
const AI_EMBED_OPTIONS: &[&str] = &["model", "timeout_ms"];
const EMAIL_SEND_OPTIONS: &[&str] = &["to", "subject", "body", "from", "html"];

/// Known `db.*` methods (anything else is rejected with `E0114`).
pub const DB_METHODS: &[&str] = &[
    "all",
    "find",
    "exists",
    "where",
    "first",
    "count",
    "search",
    "children",
    "parent",
    "insert",
    "upsert",
    "update",
    "patch",
    "delete",
    "delete_where",
    "sql",
    "exec",
    "transaction",
    "reset",
];

const NET_OPTIONS: &[&str] = &["timeout_ms", "headers", "auth", "content_type"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LambdaKind {
    /// UI event handler (`on_click: () => ...`): may contain awaited calls.
    Handler,
    /// Scoped parallel callbacks may await. The scheduler owns their Result boundary.
    Task,
    /// A non-escaping lambda with known, awaited call sites.
    Local,
    /// Any other lambda (`.map`, `.filter`, callbacks...): must stay synchronous.
    Plain,
    /// `db.transaction(() => { ... })` callback: synchronous, `?` bails to the transaction.
    Transaction,
}

/// Custom capability declared for `extern fn` host modules: `server.*`, `client.*`, `shared.*`.
pub fn is_custom_effect(eff: &str) -> bool {
    ["server.", "client.", "shared."].iter().any(|prefix| {
        eff.strip_prefix(prefix).is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        })
    })
}

/// Filter operators supported on `db.where` / `db.first` / `db.count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbFilterOp {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    Contains,
    In,
}

impl DbFilterOp {
    pub fn suffix(self) -> &'static str {
        match self {
            DbFilterOp::Eq => "",
            DbFilterOp::Ne => "_ne",
            DbFilterOp::Gt => "_gt",
            DbFilterOp::Gte => "_gte",
            DbFilterOp::Lt => "_lt",
            DbFilterOp::Lte => "_lte",
            DbFilterOp::Contains => "_contains",
            DbFilterOp::In => "_in",
        }
    }
}

/// Split a `db.where`/`db.first`/`db.count` named filter into `(field_name, op)`.
/// Exact model field names always take precedence over suffix operators.
pub fn parse_db_filter_key<'a>(key: &'a str, fields: &[ModelField]) -> (&'a str, DbFilterOp) {
    if fields.iter().any(|f| f.name == key) {
        return (key, DbFilterOp::Eq);
    }
    for (suffix, op) in [
        ("_contains", DbFilterOp::Contains),
        ("_gte", DbFilterOp::Gte),
        ("_lte", DbFilterOp::Lte),
        ("_gt", DbFilterOp::Gt),
        ("_lt", DbFilterOp::Lt),
        ("_ne", DbFilterOp::Ne),
        ("_in", DbFilterOp::In),
    ] {
        if let Some(stem) = key.strip_suffix(suffix) {
            if !stem.is_empty() {
                return (stem, op);
            }
        }
    }
    (key, DbFilterOp::Eq)
}

pub fn unwrap_option_type(ty: &TypeExpr) -> &TypeExpr {
    if ty.name == "Option" {
        ty.args.first().unwrap_or(ty)
    } else {
        ty
    }
}

/// Field types usable as `db.where` / `db.first` / `db.count` filters, indexes, and ordering.
fn is_scalar_filter_type(ty: &TypeExpr, enums: &HashMap<String, EnumDecl>) -> bool {
    let base = if ty.name == "Option" {
        match ty.args.first() {
            Some(inner) => inner,
            None => return false,
        }
    } else {
        ty
    };
    match base.name.as_str() {
        "String" | "Id" | "Int" | "Float" | "Bool" => true,
        name => enums
            .get(name)
            .is_some_and(|e| e.variants.iter().all(|v| v.payload.is_none())),
    }
}

const JS_RESERVED_WORDS: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "export",
    "extends",
    "finally",
    "import",
    "instanceof",
    "new",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "void",
    "while",
    "with",
    "yield",
    "implements",
    "interface",
    "package",
    "private",
    "protected",
    "public",
    "static",
    "arguments",
    "eval",
];

/// Host globals the generated runtime relies on. A top-level Aether declaration compiles to a
/// module-scope JS binding of the same name, so `service Math` or `fn process()` would shadow
/// the global for the whole runtime (`Math.max is not a function`, `process.env` undefined).
pub(crate) const JS_HOST_GLOBALS: &[&str] = &[
    "Math",
    "JSON",
    "Object",
    "Array",
    "Number",
    "String",
    "Boolean",
    "Date",
    "Error",
    "TypeError",
    "Promise",
    "Symbol",
    "Map",
    "Set",
    "WeakMap",
    "RegExp",
    "Reflect",
    "Proxy",
    "BigInt",
    "Infinity",
    "NaN",
    "undefined",
    "globalThis",
    "console",
    "process",
    "crypto",
    "fetch",
    "setTimeout",
    "clearTimeout",
    "setInterval",
    "clearInterval",
    "queueMicrotask",
    "structuredClone",
    "AbortController",
    "URL",
    "URLSearchParams",
    "Buffer",
    "Bun",
    "TextEncoder",
    "TextDecoder",
    "document",
    "window",
    "navigator",
    "localStorage",
    "location",
    "history",
    "React",
    "require",
    "module",
    "exports",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectRealm {
    ServerOnly,
    ClientOnly,
    MobileOnly,
    Universal,
}

pub fn effect_realm(eff: &str) -> EffectRealm {
    if eff == "db"
        || eff.starts_with("db.")
        || eff == "fs"
        || eff.starts_with("fs.")
        || eff == "env"
        || eff == "secrets"
        || eff == "ai"
        || eff.starts_with("auth.")
        || eff.starts_with("server.")
    {
        EffectRealm::ServerOnly
    } else if matches!(
        eff,
        "ui" | "clipboard.read" | "clipboard.write" | "desktop.menubar"
    ) || eff.starts_with("storage.")
        || eff.starts_with("client.")
    {
        EffectRealm::ClientOnly
    } else if eff.starts_with("device.") {
        EffectRealm::MobileOnly
    } else {
        EffectRealm::Universal
    }
}

/// Returns `true` when an `extern fn ... from "<spec>"` specifier targets a Node/Bun builtin
/// (`node:crypto`, `node:fs/promises`) or an npm package (`npm:stripe`, `stripe`, `@scope/pkg`).
pub fn extern_is_package_spec(path: &str) -> bool {
    if path.is_empty()
        || path.contains('\\')
        || path.contains('\0')
        || path.contains('?')
        || path.contains('#')
        || path.chars().any(char::is_whitespace)
    {
        return false;
    }
    if let Some(builtin) = path.strip_prefix("node:") {
        return !builtin.is_empty()
            && !builtin.starts_with('/')
            && !builtin.ends_with('/')
            && !builtin.contains(':')
            && builtin.split('/').all(|seg| {
                !seg.is_empty()
                    && seg != "."
                    && seg != ".."
                    && seg.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                    })
            });
    }
    let pkg = path.strip_prefix("npm:").unwrap_or(path);
    if pkg.is_empty()
        || pkg.starts_with('.')
        || pkg.starts_with('/')
        || pkg.ends_with('/')
        || pkg.contains(':')
    {
        return false;
    }
    let segs: Vec<&str> = pkg.split('/').collect();
    if segs.iter().any(|s| s.is_empty() || *s == "." || *s == "..") {
        return false;
    }
    let is_pkg_ident = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' || b == b'.'
            })
    };
    if let Some(scope) = segs[0].strip_prefix('@') {
        segs.len() >= 2 && is_pkg_ident(scope) && is_pkg_ident(segs[1])
    } else {
        is_pkg_ident(segs[0])
    }
}

/// `extern fn ... from "<path>"` must be either a safe project-relative module path (`./...`, no `..`)
/// or a safe package specifier (`node:<builtin>`, `npm:<pkg>`, or bare npm package like `@scope/pkg`).
pub fn extern_path_is_safe(path: &str) -> bool {
    if extern_is_package_spec(path) {
        return true;
    }
    if !path.starts_with("./") || path.contains('\\') || path.contains('\0') || path.contains(':') {
        return false;
    }
    let rest = &path[2..];
    if rest.is_empty() || rest.starts_with('/') {
        return false;
    }
    !rest
        .split('/')
        .any(|seg| seg == ".." || seg.is_empty() || seg == ".")
}

pub fn effect_satisfied(declared: &[String], needed: &str) -> bool {
    for d in declared {
        if d == needed {
            return true;
        }
        if d == "auth.admin" && needed == "auth.user" {
            return true;
        }
        if let Some(prefix) = needed.split('.').next() {
            if d == prefix {
                return true;
            }
        }
    }
    false
}

pub fn route_param_names(path: &str) -> Vec<String> {
    path.split('/')
        .filter_map(|seg| seg.strip_prefix(':'))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

fn view_has_slot(nodes: &[UiNode]) -> bool {
    for n in nodes {
        match n {
            UiNode::Element { tag, children, .. } => {
                if tag == "Slot" || view_has_slot(children) {
                    return true;
                }
            }
            UiNode::If {
                then_nodes,
                else_nodes,
                ..
            }
            | UiNode::IfLet {
                then_nodes,
                else_nodes,
                ..
            } => {
                if view_has_slot(then_nodes) || view_has_slot(else_nodes) {
                    return true;
                }
            }
            UiNode::Match { arms, .. } => {
                if arms.iter().any(|a| view_has_slot(&a.body)) {
                    return true;
                }
            }
            UiNode::For { body, .. } => {
                if view_has_slot(body) {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub diagnostics: Vec<Diagnostic>,
}

pub fn check(program: &Program, source: &SourceFile) -> CheckResult {
    check_with_callbacks(program, source, &program.callback_aliases)
}

pub(crate) fn check_with_callbacks(
    program: &Program,
    source: &SourceFile,
    callback_aliases: &HashMap<Span, String>,
) -> CheckResult {
    CheckResult {
        diagnostics: run_checker(program, source, callback_aliases).diagnostics,
    }
}

/// Effects the program entry point performs without declaring them. The entry
/// has no callers, so the compiler adds them to its signature instead of
/// asking for a `uses [...]` clause.
pub(crate) fn undeclared_entry_effects(
    program: &Program,
    source: &SourceFile,
) -> Vec<(String, Span)> {
    if crate::codegen::console::entry(program).is_none() {
        return Vec::new();
    }
    run_checker(program, source, &program.callback_aliases).entry_missing
}

fn run_checker<'a>(
    program: &'a Program,
    source: &'a SourceFile,
    callback_aliases: &'a HashMap<Span, String>,
) -> Checker<'a> {
    let mut themes: Vec<String> = crate::theme::BUILTINS
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut diagnostics = Vec::new();
    for theme in &program.themes {
        if themes.contains(&theme.name) {
            diagnostics.push(
                Diagnostic::error(
                    "E0052",
                    "theme",
                    format!("Theme '{}' is already defined", theme.name),
                    theme.span,
                )
                .with_hint("Choose a unique name across the application and built-in themes."),
            );
        } else {
            themes.push(theme.name.clone());
        }
    }
    let mut checker = Checker {
        source,
        callback_aliases,
        indirect_callbacks: &program.indirect_callbacks,
        themes,
        models: HashMap::new(),
        enums: HashMap::new(),
        services: HashMap::new(),
        views: HashMap::new(),
        functions: HashMap::new(),
        current_view_reactive: None,
        current_view_methods: HashSet::new(),
        sync_only_context: None,
        view_renders: HashMap::new(),
        current_fn_ret: None,
        current_fn_span: None,
        type_params: HashSet::new(),
        in_lambda: false,
        iife_depth: 0,
        async_info: EmitCtx::from_program(program),
        client_realm: false,
        lambda_stack: Vec::new(),
        pending_lambda_kind: None,
        tx_depth: 0,
        loop_depth: 0,
        seen_http_routes: HashSet::new(),
        worker_topics: HashMap::new(),
        consts: HashSet::new(),
        heads: HashSet::new(),
        script_locals: program
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Fn(f) if f.is_script() => Some(f),
                _ => None,
            })
            .flat_map(|f| &f.body.stmts)
            .filter_map(|stmt| match stmt {
                Stmt::Let { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect(),
        script_stmts: program
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Fn(f) if f.is_script() => Some(f),
                _ => None,
            })
            .flat_map(|f| &f.body.stmts)
            .map(crate::constants::stmt_span)
            .collect(),
        entry_span: crate::codegen::console::entry(program).map(|f| f.name_span),
        entry_missing: Vec::new(),
        diagnostics,
    };
    checker.run(program);
    checker
}

struct Checker<'a> {
    source: &'a SourceFile,
    callback_aliases: &'a HashMap<Span, String>,
    indirect_callbacks: &'a HashMap<Span, String>,
    themes: Vec<String>,
    models: HashMap<String, ModelDecl>,
    enums: HashMap<String, EnumDecl>,
    services: HashMap<String, ServiceDecl>,
    views: HashMap<String, ViewDecl>,
    functions: HashMap<String, FnDecl>,
    current_view_reactive: Option<(String, HashSet<String>)>,
    current_view_methods: HashSet<String>,
    sync_only_context: Option<&'static str>,
    view_renders: HashMap<String, Vec<(String, Span)>>,
    current_fn_ret: Option<String>,
    /// Name position of the function being checked.
    current_fn_span: Option<Span>,
    type_params: HashSet<String>,
    in_lambda: bool,
    iife_depth: usize,
    /// Call-graph async inference shared with the code generators.
    async_info: EmitCtx,
    /// True while checking code that is emitted for the client (service calls are awaited RPCs).
    client_realm: bool,
    lambda_stack: Vec<LambdaKind>,
    pending_lambda_kind: Option<LambdaKind>,
    tx_depth: usize,
    loop_depth: usize,
    seen_http_routes: HashSet<(String, String)>,
    worker_topics: HashMap<String, String>,
    /// Top-level `let` constants, visible in every function and file.
    consts: HashSet<String>,
    /// Names bound by top-level `let` statements of a script.
    script_locals: HashSet<String>,
    /// Names written before a dot or a call, such as `db` in `db.all(...)`.
    heads: HashSet<Span>,
    /// Where each top-level statement of a script is written.
    script_stmts: Vec<Span>,
    /// Name span of the console entry point, when the program has one.
    entry_span: Option<Span>,
    entry_missing: Vec<(String, Span)>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextKind {
    SharedFn,
    ServiceMethod,
    View,
    Test,
}

impl<'a> Checker<'a> {
    fn run(&mut self, program: &Program) {
        // Pass 1: Collect top-level declarations and detect duplicates
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    self.check_top_level_name("Model", &m.name, m.name_span);
                    if self.models.insert(m.name.clone(), m.clone()).is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate model declaration '{}'", m.name),
                            m.name_span,
                        ));
                    }
                }
                Item::Enum(e) => {
                    self.check_top_level_name("Enum", &e.name, e.name_span);
                    if self.enums.insert(e.name.clone(), e.clone()).is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate enum declaration '{}'", e.name),
                            e.name_span,
                        ));
                    }
                }
                Item::Service(s) => {
                    self.check_top_level_name("Service", &s.name, s.name_span);
                    if self.services.insert(s.name.clone(), s.clone()).is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate service declaration '{}'", s.name),
                            s.name_span,
                        ));
                    }
                }
                Item::View(v) => {
                    self.check_top_level_name("View", &v.name, v.name_span);
                    if self
                        .views
                        .insert(v.name.clone(), v.as_ref().clone())
                        .is_some()
                    {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate view declaration '{}'", v.name),
                            v.name_span,
                        ));
                    }
                }
                Item::Fn(f) => {
                    if f.impl_target.is_some() {
                        self.functions
                            .entry(f.name.clone())
                            .or_insert_with(|| f.as_ref().clone());
                    } else {
                        self.check_top_level_name("Function", &f.name, f.name_span);
                        if self
                            .functions
                            .insert(f.name.clone(), f.as_ref().clone())
                            .is_some()
                        {
                            self.diagnostics.push(Diagnostic::error(
                                "E0100",
                                "semantic",
                                format!("Duplicate function declaration '{}'", f.name),
                                f.name_span,
                            ));
                        }
                    }
                }
                Item::Const(c) => {
                    self.check_top_level_name("Variable", &c.name, c.name_span);
                    if !self.consts.insert(c.name.clone()) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0100",
                                "semantic",
                                format!("Variable '{}' is already declared", c.name),
                                c.name_span,
                            )
                            .with_hint(format!(
                                "A top-level 'let' with a fixed value is shared by every file. Rename one '{}'.",
                                c.name
                            )),
                        );
                    }
                }
                Item::Import(_)
                | Item::Route(_)
                | Item::Test(_)
                | Item::TypeAlias(_)
                | Item::Trait(_)
                | Item::TraitImpl(_) => {}
            }
        }
        // A constant lives in the same namespace as the other declarations.
        for item in &program.items {
            let Item::Const(c) = item else { continue };
            let kind = if self.functions.contains_key(&c.name) {
                "function"
            } else if self.models.contains_key(&c.name) {
                "model"
            } else if self.enums.contains_key(&c.name) {
                "enum"
            } else if self.services.contains_key(&c.name) {
                "service"
            } else if self.views.contains_key(&c.name) {
                "view"
            } else {
                continue;
            };
            self.diagnostics.push(
                Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!("'{}' is both a top-level variable and a {kind}", c.name),
                    c.name_span,
                )
                .with_hint(format!("Rename the variable or the {kind}.")),
            );
        }

        // The compact page owns the same route namespace as explicit views.
        let mut routes = HashSet::new();
        let mut seen_on_error: Option<Span> = None;
        // Pass 2: Validate every item
        for item in &program.items {
            match item {
                Item::Import(_) | Item::TypeAlias(_) | Item::Trait(_) | Item::TraitImpl(_) => {}
                Item::Model(m) => self.check_model(m),
                Item::Enum(e) => self.check_enum(e),
                Item::Service(s) => self.check_service(s),
                Item::View(v) => self.check_view(v),
                Item::Route(r) => {
                    if !routes.insert(normalize_route_path(&r.path)) {
                        self.diagnostics.push(Diagnostic::error(
                            "E0051",
                            "semantic",
                            format!(
                                "Duplicate route '{}'. Parameter names and trailing slashes do not distinguish views.",
                                r.path
                            ),
                            r.span,
                        ));
                    }
                    self.check_route(r);
                }
                Item::Fn(f) => {
                    self.check_fn(f, ContextKind::SharedFn, None, &HashSet::new());
                    if let Some(hook) = &f.http_hook {
                        self.check_http_hook(f, hook, &mut seen_on_error);
                    }
                }
                Item::Const(c) => {
                    if let Some(t) = &c.ty {
                        self.check_type(t);
                    }
                    self.check_expr(
                        &c.value,
                        &HashSet::new(),
                        ContextKind::SharedFn,
                        &HashSet::new(),
                        &mut BTreeMap::new(),
                    );
                }
                Item::Test(t) => self.check_test(t),
            }
        }

        // Pass 3: Detect indirect component render cycles (A -> B -> A)
        self.check_view_cycles();

        // Pass 4: Capability-gated package sandboxing (`E0309`)
        self.check_package_permissions(program);
    }

    fn check_package_permissions(&mut self, program: &Program) {
        if program.modules.is_empty() {
            return;
        }
        let find_pkg = |span: Span| -> Option<&PackageOrigin> {
            program
                .modules
                .iter()
                .find(|m| span.start >= m.span.start && span.start <= m.span.end)
                .and_then(|m| m.package.as_ref())
        };
        let mut verify_uses = |origin: &PackageOrigin, owner: &str, uses: &[EffectRef]| {
            let Some(allowed) = &origin.allowed_permissions else {
                return;
            };
            for eff in uses {
                if !allowed.iter().any(|p| p == &eff.name) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0309",
                            "security",
                            format!(
                                "Package '{}' ({}) uses capability '{}' which is not permitted by its manifest permissions [{}]",
                                origin.name,
                                owner,
                                eff.name,
                                allowed.join(", ")
                            ),
                            eff.span,
                        )
                        .with_hint(format!(
                            "Only grant '{}' in the project manifest \"permissions\" if you trust package '{}' with that capability.",
                            eff.name, origin.name
                        )),
                    );
                }
            }
        };

        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    if let Some(pkg) = find_pkg(f.span) {
                        verify_uses(pkg, &format!("fn {}", f.name), &f.uses);
                    }
                }
                Item::Service(s) => {
                    if let Some(pkg) = find_pkg(s.span) {
                        for m in &s.methods {
                            verify_uses(pkg, &format!("{}.{}", s.name, m.name), &m.uses);
                        }
                    }
                }
                Item::View(v) => {
                    if let Some(pkg) = find_pkg(v.span) {
                        verify_uses(pkg, &format!("view {}", v.name), &v.uses);
                        for m in &v.methods {
                            verify_uses(pkg, &format!("{}.{}", v.name, m.name), &m.uses);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn check_not_reserved(&mut self, name: &str, span: Span) {
        if matches!(name, "none" | "None") {
            let message = format!("'{name}' is the missing value and cannot be used as a name");
            let hint = format!("Rename '{name}' (for example 'nothing').");
            self.diagnostics
                .push(Diagnostic::error("E0036", "syntax", message, span).with_hint(hint));
        }
        if JS_RESERVED_WORDS.contains(&name) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0036",
                    "syntax",
                    format!(
                        "Identifier '{}' is a reserved keyword and cannot be used as a name",
                        name
                    ),
                    span,
                )
                .with_hint(format!(
                    "Rename '{}' (for example '{}_val') to avoid colliding with JavaScript target keywords.",
                    name, name
                )),
            );
        }
    }

    /// Top-level declarations become module-scope JS bindings: they must not shadow a host
    /// global used by the generated runtime.
    fn check_top_level_name(&mut self, kind: &str, name: &str, span: Span) {
        self.check_not_reserved(name, span);
        if BUILTIN_GLOBALS.contains(&name) && !JS_HOST_GLOBALS.contains(&name) {
            let suffix = if crate::numeric::NAMESPACES.contains(&name) {
                " namespace"
            } else {
                ""
            };
            self.diagnostics.push(
                Diagnostic::error(
                    "E0036",
                    "syntax",
                    format!(
                        "{kind} name '{name}' is taken by the built-in '{name}'{suffix} and cannot be used as a top-level name"
                    ),
                    span,
                )
                .with_hint(format!(
                    "Rename '{name}' (for example '{name}_{}') to avoid a duplicate declaration in the generated module.",
                    if kind == "Variable" { "value" } else { "fn" }
                )),
            );
        }
        if JS_HOST_GLOBALS.contains(&name) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0036",
                    "syntax",
                    format!(
                        "{} name '{}' shadows a JavaScript runtime global and cannot be used as a top-level name",
                        kind, name
                    ),
                    span,
                )
                .with_hint(format!(
                    "Rename '{}' (for example '{}') so generated code can still reach the host '{}'.",
                    name,
                    if name.chars().next().is_some_and(|c| c.is_uppercase()) {
                        format!("App{}", name)
                    } else {
                        format!("{}_fn", name)
                    },
                    name
                )),
            );
        }
    }

    fn check_view_cycles(&mut self) {
        let edges = self.view_renders.clone();
        let mut reported = HashSet::new();
        for start in edges.keys() {
            let mut stack: Vec<(String, Vec<String>, Span)> = Vec::new();
            if let Some(children) = edges.get(start) {
                for (child, span) in children {
                    if child != start {
                        stack.push((child.clone(), vec![start.clone(), child.clone()], *span));
                    }
                }
            }
            while let Some((curr, path, first_span)) = stack.pop() {
                if let Some(nexts) = edges.get(&curr) {
                    for (next, _) in nexts {
                        if next == start {
                            if reported.insert(start.clone()) {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0135",
                                        "component",
                                        format!(
                                            "Cyclic view rendering detected: {} -> {}",
                                            path.join(" -> "),
                                            start
                                        ),
                                        first_span,
                                    )
                                    .with_hint("Views cannot render each other recursively."),
                                );
                            }
                        } else if !path.contains(next) {
                            let mut next_path = path.clone();
                            next_path.push(next.clone());
                            stack.push((next.clone(), next_path, first_span));
                        }
                    }
                }
            }
        }
    }

    /// The only enum with a variant of this name.
    fn enum_with_variant(&self, name: &str) -> Option<String> {
        let mut owners = self
            .enums
            .values()
            .filter(|e| e.variants.iter().any(|v| v.name == name));
        let first = owners.next()?.name.clone();
        owners.next().is_none().then_some(first)
    }

    fn all_type_names(&self) -> Vec<String> {
        let mut names: Vec<String> = BUILTIN_TYPES.iter().map(|s| s.to_string()).collect();
        names.extend(self.models.keys().cloned());
        names.extend(self.enums.keys().cloned());
        names
    }

    fn check_type(&mut self, ty: &TypeExpr) {
        if ty.name == "$Channel" {
            if ty.args.len() != 1 {
                self.diagnostics.push(Diagnostic::error(
                    "E0101",
                    "type",
                    "A channel requires one message type, e.g. channel<String>(2)",
                    ty.span,
                ));
            }
            for arg in &ty.args {
                self.check_type(arg);
            }
            return;
        }
        if self.type_params.contains(&ty.name) {
            if !ty.args.is_empty() {
                self.diagnostics.push(Diagnostic::error(
                    "E0101",
                    "type",
                    format!("Type parameter '{}' takes no type arguments", ty.name),
                    ty.span,
                ));
            }
            return;
        }
        if let Some(model) = self.models.get(&ty.name) {
            if model.type_params.len() != ty.args.len() {
                self.diagnostics.push(Diagnostic::error(
                    "E0101",
                    "type",
                    format!(
                        "Model '{}' expects {} type arguments, got {}",
                        ty.name,
                        model.type_params.len(),
                        ty.args.len()
                    ),
                    ty.span,
                ));
            }
        }
        if let Some(en) = self.enums.get(&ty.name) {
            if en.type_params.len() != ty.args.len() {
                self.diagnostics.push(Diagnostic::error(
                    "E0101",
                    "type",
                    format!(
                        "Enum '{}' expects {} type arguments, got {}",
                        ty.name,
                        en.type_params.len(),
                        ty.args.len()
                    ),
                    ty.span,
                ));
            }
        }
        let valid = BUILTIN_TYPES.contains(&ty.name.as_str())
            || self.models.contains_key(&ty.name)
            || self.enums.contains_key(&ty.name);
        if !valid {
            let candidates = self.all_type_names();
            // The name alone: 'Array<Int>' keeps its '<Int>'.
            let name = Span::new(ty.span.start, ty.span.start + ty.name.len());
            let mut diag =
                Diagnostic::error("E0101", "type", format!("Unknown type '{}'", ty.name), name);
            if let Some(known) = crate::parser::foreign_type(&ty.name) {
                diag = diag
                    .with_hint(format!("The type is called '{known}' here."))
                    .with_fix(format!("Replace with '{known}'"), name, known);
            } else if let Some(hint) = crate::parser::foreign_type_hint(&ty.name) {
                diag = diag.with_hint(hint);
            } else if let Some(best) = closest_match(&ty.name, &candidates) {
                diag = diag
                    .with_hint(format!("Did you mean '{}'?", best))
                    .with_fix(format!("Replace with '{}'", best), name, best);
            } else {
                diag = diag.with_hint(format!(
                    "Declare it with 'model {0} {{ ... }}' or 'enum {0} {{ ... }}', or import the file that does.",
                    ty.name
                ));
            }
            self.diagnostics.push(diag);
        }
        for arg in &ty.args {
            self.check_type(arg);
        }
    }

    fn check_enum(&mut self, en: &EnumDecl) {
        let payload_tys: Vec<&TypeExpr> = en
            .variants
            .iter()
            .filter_map(|v| v.payload.as_ref())
            .collect();
        let outer_types = self.enter_generics(&en.name, &en.type_params, &payload_tys);
        let mut seen = HashSet::new();
        for variant in &en.variants {
            self.check_not_reserved(&variant.name, variant.name_span);
            if !seen.insert(variant.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!("Duplicate variant '{}' in enum '{}'", variant.name, en.name),
                    variant.name_span,
                ));
            }
            if let Some(payload) = &variant.payload {
                self.check_type(payload);
            }
        }
        self.type_params = outer_types;
    }

    fn enter_generics(
        &mut self,
        owner: &str,
        params: &[TypeParam],
        inputs: &[&TypeExpr],
    ) -> HashSet<String> {
        fn mentions(ty: &TypeExpr, param: &str) -> bool {
            ty.name == param || ty.args.iter().any(|a| mentions(a, param))
        }
        let outer_types = std::mem::take(&mut self.type_params);
        for param in params {
            let (name, span) = (&param.name, &param.span);
            if BUILTIN_TYPES.contains(&name.as_str())
                || self.models.contains_key(name)
                || self.enums.contains_key(name)
                || !self.type_params.insert(name.clone())
            {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "type",
                    format!("Type name '{}' is already in use", name),
                    *span,
                ));
            } else if !inputs.iter().any(|ty| mentions(ty, name)) {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0101",
                        "type",
                        format!("Cannot infer '{}' from the parameters of '{}'", name, owner),
                        *span,
                    )
                    .with_hint("Use this type in an input field or parameter."),
                );
            }
        }
        outer_types
    }

    fn check_model(&mut self, model: &ModelDecl) {
        let outer_types = self.enter_generics(
            &model.name,
            &model.type_params,
            &model.fields.iter().map(|f| &f.ty).collect::<Vec<_>>(),
        );
        // The SQLite runtime registers every persistent model, even without db.* calls.
        if model.has_db_id() {
            if let Some(f) = model
                .fields
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case("_seq"))
            {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0116",
                        "type",
                        format!("Model '{}' declares reserved field '_seq' (used internally for insertion order)", model.name),
                        f.name_span,
                    )
                    .with_hint("Rename the field (for example 'position')."),
                );
            }
        }
        let mut seen = HashSet::new();
        for field in &model.fields {
            self.check_not_reserved(&field.name, field.name_span);
            if !seen.insert(field.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!("Duplicate field '{}' in model '{}'", field.name, model.name),
                    field.name_span,
                ));
            }
            self.check_type(&field.ty);
            if (field.indexed || field.unique) && !is_scalar_filter_type(&field.ty, &self.enums) {
                let attr = if field.unique { "@unique" } else { "@index" };
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0118",
                        "type",
                        format!(
                            "Cannot apply '{}' to non-scalar field '{}.{}' of type '{}'",
                            attr,
                            model.name,
                            field.name,
                            field.ty.display()
                        ),
                        field.name_span,
                    )
                    .with_hint("Database indexes support String, Id, Int, Float, Bool, unit enums, and Option of those."),
                );
            }
            if let Some(fk) = &field.foreign_key {
                match self.models.get(&fk.target_model) {
                    None => {
                        let candidates: Vec<String> = self.models.keys().cloned().collect();
                        let mut diag = Diagnostic::error(
                            "E0116",
                            "type",
                            format!(
                                "Unknown referenced model '{}' in '@ref({})' on '{}.{}'",
                                fk.target_model, fk.target_model, model.name, field.name
                            ),
                            fk.target_span,
                        );
                        if let Some(best) = closest_match(&fk.target_model, &candidates) {
                            diag = diag
                                .with_hint(format!("Did you mean model '{}'?", best))
                                .with_fix(format!("Replace with '{}'", best), fk.target_span, best);
                        } else {
                            diag = diag.with_hint(
                                "Referenced model in '@ref(Model)' must be declared as a 'model'.",
                            );
                        }
                        self.diagnostics.push(diag);
                    }
                    Some(target) => {
                        let target_has_id = target.fields.iter().any(|f| {
                            f.name == "id" && matches!(f.ty.name.as_str(), "String" | "Id")
                        });
                        if !target_has_id {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0116",
                                    "type",
                                    format!(
                                        "Referenced model '{}' in '@ref({})' has no 'id: String' primary key",
                                        target.name, fk.target_model
                                    ),
                                    fk.target_span,
                                )
                                .with_hint(format!(
                                    "Add 'id: String' to model '{}' so foreign keys can reference it.",
                                    target.name
                                )),
                            );
                        }
                    }
                }
                let is_opt = field.ty.name == "Option";
                let inner = unwrap_option_type(&field.ty);
                if !matches!(inner.name.as_str(), "String" | "Id") {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0117",
                            "type",
                            format!(
                                "Foreign key field '{}.{}' with '@ref' must have type String, Id, Option<String>, or Option<Id>, got '{}'",
                                model.name,
                                field.name,
                                field.ty.display()
                            ),
                            field.ty.span,
                        ),
                    );
                }
                if fk.on_delete == OnDeletePolicy::SetNull && !is_opt {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0117",
                            "type",
                            format!(
                                "'@ref({}, set_null)' on '{}.{}' requires an Option<String> field",
                                fk.target_model, model.name, field.name
                            ),
                            fk.span,
                        )
                        .with_hint(format!(
                            "Change '{}: {}' to 'Option<String>' or use 'cascade' / 'restrict'.",
                            field.name,
                            field.ty.display()
                        )),
                    );
                }
            }
            if let Some(c) = &field.constraint {
                let mut scope = HashSet::new();
                scope.insert(field.name.clone());
                let mut effects = BTreeMap::new();
                let prev_sync = self.sync_only_context;
                let prev_realm = self.client_realm;
                self.sync_only_context = Some("model constraint");
                self.client_realm = true;
                self.check_expr(
                    c,
                    &scope,
                    ContextKind::SharedFn,
                    &HashSet::new(),
                    &mut effects,
                );
                self.sync_only_context = prev_sync;
                self.client_realm = prev_realm;
            }
            if let Some(d) = &field.default {
                let mut effects = BTreeMap::new();
                let prev_sync = self.sync_only_context;
                let prev_realm = self.client_realm;
                self.sync_only_context = Some("model field default");
                self.client_realm = true;
                self.check_expr(
                    d,
                    &HashSet::new(),
                    ContextKind::SharedFn,
                    &HashSet::new(),
                    &mut effects,
                );
                self.sync_only_context = prev_sync;
                self.client_realm = prev_realm;
            }
        }
        self.type_params = outer_types;
    }

    fn check_route(&mut self, route: &RouteDecl) {
        if let Some(reason) = invalid_route(&route.path) {
            self.diagnostics.push(
                Diagnostic::error("E0132", "component", reason, route.span).with_hint(
                    r#"Use a path such as "/items/:id" and declare id: String in the view."#,
                ),
            );
            return;
        }
        if let Some(view) = self.views.get(&route.view_name).cloned() {
            let route_params = route_param_names(&route.path);
            for param in &view.params {
                if !route_params.contains(&param.name) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0132",
                            "component",
                            format!(
                                "Route '{}' does not provide parameter '{}' required by view '{}'",
                                route.path, param.name, route.view_name
                            ),
                            route.view_span,
                        )
                        .with_hint(format!(
                            "Include ':{}' in the route path (e.g. '/{}/:{}') or target a view whose parameters match the route.",
                            param.name,
                            route.view_name.to_lowercase(),
                            param.name
                        )),
                    );
                } else if param.ty.name != "String" {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0132",
                            "component",
                            format!(
                                "Route parameter '{}' on view '{}' must have type 'String' (got '{}')",
                                param.name,
                                route.view_name,
                                param.ty.display()
                            ),
                            param.ty.span,
                        )
                        .with_hint("Dynamic URL route segments are extracted as Strings."),
                    );
                }
            }
            for rp in &route_params {
                if !view.params.iter().any(|p| p.name == *rp) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0132",
                            "component",
                            format!(
                                "Route '{}' defines parameter ':{}', but view '{}' does not declare '{}'",
                                route.path, rp, route.view_name, rp
                            ),
                            route.view_span,
                        )
                        .with_hint(format!(
                            "Declare 'view {}({}: String) ...' or remove ':{}' from the route.",
                            route.view_name, rp, rp
                        )),
                    );
                }
            }
        } else {
            let candidates: Vec<String> = self.views.keys().cloned().collect();
            let mut diag = Diagnostic::error(
                "E0104",
                "semantic",
                format!(
                    "Route '{}' targets unknown view '{}'",
                    route.path, route.view_name
                ),
                route.view_span,
            );
            if let Some(best) = closest_match(&route.view_name, &candidates) {
                diag = diag
                    .with_hint(format!("Did you mean view '{}'?", best))
                    .with_fix(format!("Use view '{}'", best), route.view_span, best);
            }
            self.diagnostics.push(diag);
        }
    }

    fn check_http_hook(
        &mut self,
        f: &FnDecl,
        hook: &HttpHookAttr,
        seen_on_error: &mut Option<Span>,
    ) {
        if !f.type_params.is_empty() {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0144",
                    "http",
                    format!("HTTP hook '{}' cannot declare generic type parameters", f.name),
                    hook.span,
                )
                .with_hint("Use concrete parameter and return types on @before, @after, @middleware, and @on_error functions."),
            );
        }
        if f.uses.iter().any(|u| {
            matches!(
                effect_realm(&u.name),
                EffectRealm::ClientOnly | EffectRealm::MobileOnly
            )
        }) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0301",
                    "boundary",
                    format!(
                        "Server HTTP hook '{}' cannot use client-only effects",
                        f.name
                    ),
                    hook.span,
                )
                .with_hint(
                    "Remove client/mobile effects like 'ui' or 'device.*' from server middleware.",
                ),
            );
        }
        match &hook.kind {
            HttpHookKind::Before(pat) => {
                if let Some(p) = pat {
                    if !p.starts_with('/') {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0144",
                                "http",
                                format!("@before path pattern '{}' must start with '/'", p),
                                hook.span,
                            )
                            .with_hint("Example: @before \"/api/*\""),
                        );
                    }
                }
                if !f.params.is_empty() {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0144",
                            "http",
                            format!("@before hook '{}' takes no parameters (found {})", f.name, f.params.len()),
                            hook.span,
                        )
                        .with_hint("Inspect request metadata via http.header(...), http.path(), http.method(), or http.ip()."),
                    );
                }
                if let Some(ret) = &f.return_type {
                    if ret.name != "Result" && ret.name != "Void" {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0144",
                                "http",
                                format!("@before hook '{}' must return Result<Bool, String> or Void, got '{}'", f.name, ret.name),
                                ret.span,
                            )
                            .with_hint("Return ok(true) to continue or err(\"401: Unauthorized\") to stop the request."),
                        );
                    }
                }
            }
            HttpHookKind::Middleware => {
                if !f.params.is_empty() {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0144",
                            "http",
                            format!("@middleware '{}' takes no parameters (found {})", f.name, f.params.len()),
                            hook.span,
                        )
                        .with_hint("Read request headers or context via http.header(...) and http.ctx(...)."),
                    );
                }
                if let Some(ret) = &f.return_type {
                    if ret.name != "Result" && ret.name != "Void" {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0144",
                                "http",
                                format!("@middleware '{}' must return Result<Bool, String> or Void, got '{}'", f.name, ret.name),
                                ret.span,
                            )
                            .with_hint("Return ok(true) to continue or err(\"403: Forbidden\") to reject the request."),
                        );
                    }
                }
            }
            HttpHookKind::After(pat) => {
                if let Some(p) = pat {
                    if !p.starts_with('/') {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0144",
                                "http",
                                format!("@after path pattern '{}' must start with '/'", p),
                                hook.span,
                            )
                            .with_hint("Example: @after \"/api/*\""),
                        );
                    }
                }
                let ok_params =
                    f.params.is_empty() || (f.params.len() == 1 && f.params[0].ty.name == "Int");
                if !ok_params {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0144",
                            "http",
                            format!("@after hook '{}' accepts either no parameters or a single (status: Int)", f.name),
                            hook.span,
                        )
                        .with_hint("Example: @after \"/api/*\" fn audit(status: Int) { ... }"),
                    );
                }
            }
            HttpHookKind::OnError => {
                if seen_on_error.is_some() {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0144",
                            "http",
                            "Duplicate @on_error global error handler",
                            hook.span,
                        )
                        .with_hint("Declare a single @on_error function per project."),
                    );
                } else {
                    *seen_on_error = Some(hook.span);
                }
                let ok_sig = (f.params.len() == 2
                    && f.params[0].ty.name == "Int"
                    && f.params[1].ty.name == "String")
                    || (f.params.len() == 3
                        && f.params[0].ty.name == "Int"
                        && f.params[1].ty.name == "String"
                        && f.params[2].ty.name == "String");
                if !ok_sig {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0144",
                            "http",
                            format!(
                                "@on_error handler '{}' must accept (status: Int, message: String) or (status: Int, message: String, path: String)",
                                f.name
                            ),
                            hook.span,
                        )
                        .with_hint("Example: @on_error fn handle_error(status: Int, message: String, path: String) -> ApiError { ... }"),
                    );
                }
            }
        }
    }

    fn check_use_middlewares(&mut self, middlewares: &[(String, Span)], target_label: &str) {
        let mut mw_names: Vec<String> = self
            .functions
            .values()
            .filter(|f| matches!(&f.http_hook, Some(h) if h.kind == HttpHookKind::Middleware))
            .map(|f| f.name.clone())
            .collect();
        mw_names.sort();
        for (mw_name, mw_span) in middlewares {
            match self.functions.get(mw_name) {
                Some(f) => {
                    if !matches!(&f.http_hook, Some(h) if h.kind == HttpHookKind::Middleware) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0144",
                                "http",
                                format!(
                                    "'{}' used in @use(...) on {} is not marked with @middleware",
                                    mw_name, target_label
                                ),
                                *mw_span,
                            )
                            .with_hint(format!(
                                "Add '@middleware' above 'fn {}()' so it can be attached with @use.",
                                mw_name
                            )),
                        );
                    }
                }
                None => {
                    let mut diag = Diagnostic::error(
                        "E0144",
                        "http",
                        format!(
                            "Unknown middleware '{}' in @use(...) on {}",
                            mw_name, target_label
                        ),
                        *mw_span,
                    );
                    if let Some(best) = closest_match(mw_name, &mw_names) {
                        diag = diag.with_hint(format!("Did you mean '{}'?", best));
                    } else {
                        diag = diag.with_hint(
                            "Declare a top-level '@middleware fn name() -> Result<Bool, String> { ... }' function.",
                        );
                    }
                    self.diagnostics.push(diag);
                }
            }
        }
    }

    fn check_service(&mut self, service: &ServiceDecl) {
        self.check_use_middlewares(&service.middlewares, &format!("service '{}'", service.name));
        let mut seen = HashSet::new();
        for method in &service.methods {
            if !method.middlewares.is_empty() {
                self.check_use_middlewares(
                    &method.middlewares,
                    &format!("'{}.{}'", service.name, method.name),
                );
            }
            if !seen.insert(method.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!(
                        "Duplicate method '{}' in service '{}'",
                        method.name, service.name
                    ),
                    method.name_span,
                ));
            }
            self.client_realm = false;
            self.check_fn(
                method,
                ContextKind::ServiceMethod,
                Some(&service.name),
                &HashSet::new(),
            );
            if let Some(route) = &method.http_route {
                self.check_http_route_attr(service, method, route);
            }
            self.check_worker(service, method);
            if let Some(sched) = &method.schedule {
                self.check_schedule_attr(service, method, sched);
            }
            if let Some((rpm, sp)) = method.rate_limit_rpm {
                if rpm <= 0 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0139",
                            "policy",
                            format!(
                                "@rate_limit must be a positive requests-per-minute value, got {}",
                                rpm
                            ),
                            sp,
                        )
                        .with_hint(
                            "Example: @rate_limit 60 (allows 60 requests per minute per IP).",
                        ),
                    );
                }
            }
            if let Some((ttl, sp)) = method.cache_ttl_secs {
                if ttl <= 0 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0139",
                            "policy",
                            format!("@cache TTL must be a positive number of seconds, got {}", ttl),
                            sp,
                        )
                        .with_hint("Example: @cache 30 (caches read responses for 30s, auto-invalidated on DB writes)."),
                    );
                }
                if let Some(hr) = &method.http_route {
                    if hr.method != "GET" {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0139",
                                "policy",
                                format!(
                                    "@cache can only be used on '@get' routes (found '@{}')",
                                    hr.method.to_lowercase()
                                ),
                                sp,
                            )
                            .with_hint("Remove '@cache' from mutating HTTP endpoints."),
                        );
                    }
                }
                if method.uses.iter().any(|u| u.name == "fs.write") {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0139",
                            "policy",
                            format!("@cache cannot be placed on '{}.{}' because it writes to the filesystem", service.name, method.name),
                            sp,
                        )
                        .with_hint("Use '@cache' only on read-oriented endpoints."),
                    );
                }
            }
        }
    }

    fn check_http_route_attr(
        &mut self,
        service: &ServiceDecl,
        method: &FnDecl,
        route: &HttpRouteAttr,
    ) {
        if !route.path.starts_with('/') {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0138",
                    "http",
                    format!(
                        "HTTP route path '{}' on '{}.{}' must start with '/'",
                        route.path, service.name, method.name
                    ),
                    route.path_span,
                )
                .with_hint(format!(
                    "Write: @{} \"/{}\"",
                    route.method.to_lowercase(),
                    route.path
                )),
            );
            return;
        }
        let reserved = ["/_smoke", "/_onza", "/_orkalio", "/_aether"]
            .into_iter()
            .find(|prefix| {
                route
                    .path
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            });
        if let Some(prefix) = reserved {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0138",
                    "http",
                    format!(
                        "HTTP route '{}' uses reserved '{prefix}/' prefix",
                        route.path
                    ),
                    route.path_span,
                )
                .with_hint("Use a non-reserved path such as '/api/...' or '/webhooks/...'."),
            );
            return;
        }
        if let Some(reason) = invalid_route(&route.path) {
            self.diagnostics
                .push(Diagnostic::error("E0138", "http", reason, route.path_span));
            return;
        }
        let norm_path = normalize_route_path(&route.path);
        if !self
            .seen_http_routes
            .insert((route.method.clone(), norm_path))
        {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0100",
                    "http",
                    format!(
                        "Duplicate HTTP route '{} {}' on '{}.{}'",
                        route.method, route.path, service.name, method.name
                    ),
                    route.span,
                )
                .with_hint("Each HTTP method + path pattern must be unique across all services."),
            );
        }

        let path_params = route_param_names(&route.path);
        let path_param_set: HashSet<_> = path_params.iter().collect();
        for pp in &path_params {
            match method.params.iter().find(|p| p.name == *pp) {
                None => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0132",
                            "http",
                            format!(
                                "HTTP route '{} {}' defines ':{}' but '{}.{}' has no parameter named '{}'",
                                route.method, route.path, pp, service.name, method.name, pp
                            ),
                            route.path_span,
                        )
                        .with_hint(format!(
                            "Add '{}: String' to the parameter list of '{}.{}'.",
                            pp, service.name, method.name
                        )),
                    );
                }
                Some(param) => {
                    if !matches!(
                        param.ty.name.as_str(),
                        "String" | "Id" | "Int" | "Float" | "Bool"
                    ) && !self.is_unit_enum(&param.ty.name)
                    {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0138",
                                "http",
                                format!(
                                    "Route parameter ':{}' on '{}.{}' must have a scalar or unit enum type, found '{}'",
                                    pp, service.name, method.name, param.ty.display()
                                ),
                                param.ty.span,
                            ),
                        );
                    }
                }
            }
        }

        if matches!(route.method.as_str(), "GET" | "DELETE") {
            for p in &method.params {
                if path_param_set.contains(&p.name) {
                    continue;
                }
                let inner = unwrap_option_type(&p.ty);
                if !matches!(
                    inner.name.as_str(),
                    "String" | "Id" | "Int" | "Float" | "Bool"
                ) && !self.is_unit_enum(&inner.name)
                {
                    let hint = if self.enums.contains_key(&inner.name) {
                        "Payload enums require a JSON body (@post, @put, or @patch), or accept Option<String> in query parameters."
                    } else {
                        "Use @post, @put, or @patch to accept JSON models or lists in the request body."
                    };
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0138",
                            "http",
                            format!(
                                "Query parameter '{}' on '{} {}' must be scalar, unit enum, or Option<...>, found '{}'",
                                p.name, route.method, route.path, p.ty.display()
                            ),
                            p.ty.span,
                        )
                        .with_hint(hint),
                    );
                }
            }
        }
    }

    fn is_unit_enum(&self, name: &str) -> bool {
        self.enums.get(name).is_some_and(|ed| {
            !ed.variants.is_empty() && ed.variants.iter().all(|v| v.payload.is_none())
        })
    }

    fn check_worker(&mut self, service: &ServiceDecl, method: &FnDecl) {
        if let Some((count, span)) = method.worker_retries {
            if method.worker_topic.is_none() || !(1..=9_007_199_254_740_991).contains(&count) {
                self.diagnostics.push(Diagnostic::error(
                    "E0139", "policy", "@retries requires a worker and a positive, safe integer", span,
                ).with_hint("Use @worker with @retries 3 for up to three attempts, including the first."));
            }
        }
        let Some((topic, span)) = &method.worker_topic else {
            return;
        };
        let name = format!("{}.{}", service.name, method.name);
        if topic.trim().is_empty() {
            self.diagnostics.push(
                Diagnostic::error("E0143", "worker", "A worker needs a non-empty topic", *span)
                    .with_hint("Use the same topic for @worker and queue.enqueue."),
            );
        } else if let Some(previous) = self.worker_topics.get(topic) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0144",
                    "worker",
                    format!("Topic '{topic}' already has a worker '{previous}'"),
                    *span,
                )
                .with_hint(format!(
                    "Choose a different topic for '{name}' or keep a single handler."
                )),
            );
        } else {
            self.worker_topics.insert(topic.clone(), name.clone());
        }
        if method.params.len() > 1
            || method
                .params
                .first()
                .is_some_and(|p| p.ty.name != "String" || !p.ty.args.is_empty())
        {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0143",
                    "worker",
                    format!("Worker '{name}' accepts at most one String payload"),
                    method.name_span,
                )
                .with_hint(
                    "Use one String parameter for the payload, or no parameters when it is unused.",
                ),
            );
        }
        for effect in &method.uses {
            if matches!(effect.name.as_str(), "auth.user" | "auth.admin") {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0301",
                        "boundary",
                        format!(
                            "Worker '{name}' has no caller session for '{}'",
                            effect.name
                        ),
                        effect.span,
                    )
                    .with_hint(
                        "Check permissions before enqueueing and pass a record ID to the worker.",
                    ),
                );
            }
        }
    }

    fn check_schedule_attr(
        &mut self,
        service: &ServiceDecl,
        method: &FnDecl,
        sched: &ScheduleAttr,
    ) {
        if !method.params.is_empty() {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0102",
                    "schedule",
                    format!(
                        "Scheduled job '{}.{}' must take 0 parameters, found {}",
                        service.name,
                        method.name,
                        method.params.len()
                    ),
                    method.name_span,
                )
                .with_hint("Background jobs run without caller arguments. Remove parameters from this method."),
            );
        }
        for eff in &method.uses {
            if eff.name == "auth.user" || eff.name == "auth.admin" {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0301",
                        "boundary",
                        format!(
                            "Scheduled job '{}.{}' cannot require '{}' (background jobs have no user session)",
                            service.name, method.name, eff.name
                        ),
                        eff.span,
                    )
                    .with_hint("Remove auth.user/auth.admin from scheduled background jobs."),
                );
            }
        }
        match &sched.kind {
            ScheduleKind::EverySeconds(secs) => {
                if *secs <= 0 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0139",
                            "schedule",
                            format!(
                                "@every interval must be a positive number of seconds, got {}",
                                secs
                            ),
                            sched.span,
                        )
                        .with_hint("Example: @every 60 (runs every 60 seconds)."),
                    );
                }
            }
            ScheduleKind::CronExpr(expr) => {
                if let Err(msg) = validate_cron_expr(expr) {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0139",
                            "schedule",
                            format!("Invalid @cron expression '{}': {}", expr, msg),
                            sched.span,
                        )
                        .with_hint("Use a standard 5-field cron expression: \"minute hour day month weekday\" (e.g. \"*/5 * * * *\")."),
                    );
                }
            }
        }
    }

    fn check_view(&mut self, view: &ViewDecl) {
        // Validate declared effects on view
        let declared_view_effects: Vec<String> = view.uses.iter().map(|e| e.name.clone()).collect();
        for eff in &view.uses {
            self.check_known_effect(eff);
            if effect_realm(&eff.name) == EffectRealm::ServerOnly {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0301",
                        "boundary",
                        format!(
                            "Server-only effect '{}' cannot be declared on client view '{}'",
                            eff.name, view.name
                        ),
                        eff.span,
                    )
                    .with_hint(
                        "Views run on Web/Mobile clients. Move database/server logic into a 'service' and call it over RPC with 'uses [ui, net]'.",
                    ),
                );
            }
        }

        // In v0.4+, any view (parameterized or not) may declare state, derived, on_mount, and fn methods.

        let prev_realm = self.client_realm;
        self.client_realm = true;
        let mut scope = HashSet::new();
        let mut state_names = HashSet::new();
        let mut reactive_names = HashSet::new();
        for s in &view.states {
            reactive_names.insert(s.name.clone());
        }
        for d in &view.deriveds {
            reactive_names.insert(d.name.clone());
        }
        let prev_reactive = self
            .current_view_reactive
            .replace((view.name.clone(), reactive_names));
        let view_method_names: HashSet<String> =
            view.methods.iter().map(|m| m.name.clone()).collect();
        let prev_view_methods =
            std::mem::replace(&mut self.current_view_methods, view_method_names);

        let mut seen_params = HashSet::new();
        for p in &view.params {
            self.check_not_reserved(&p.name, p.name_span);
            if !seen_params.insert(p.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!("Duplicate parameter '{}' in view '{}'", p.name, view.name),
                    p.name_span,
                ));
            }
            self.check_type(&p.ty);
            scope.insert(p.name.clone());
        }
        let mut seen_members = HashSet::new();
        for s in &view.states {
            self.check_not_reserved(&s.name, s.name_span);
            if !seen_members.insert(s.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!(
                        "Duplicate state/member '{}' in view '{}'",
                        s.name, view.name
                    ),
                    s.name_span,
                ));
            }
            if let Some(ty) = &s.ty {
                self.check_type(ty);
            }
            let mut init_effects = BTreeMap::new();
            let prev_state_sync = self.sync_only_context;
            self.sync_only_context = Some("state initializer");
            self.check_expr(
                &s.init,
                &scope,
                ContextKind::View,
                &state_names,
                &mut init_effects,
            );
            self.sync_only_context = prev_state_sync;
            scope.insert(s.name.clone());
            state_names.insert(s.name.clone());
        }
        let prev_sync = self.sync_only_context;
        self.sync_only_context = Some("derived");
        for d in &view.deriveds {
            self.check_not_reserved(&d.name, d.name_span);
            if !seen_members.insert(d.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!(
                        "Duplicate derived/member '{}' in view '{}'",
                        d.name, view.name
                    ),
                    d.name_span,
                ));
            }
            let mut d_effects = BTreeMap::new();
            self.check_expr(
                &d.expr,
                &scope,
                ContextKind::View,
                &state_names,
                &mut d_effects,
            );
            scope.insert(d.name.clone());
        }
        self.sync_only_context = prev_sync;
        for m in &view.methods {
            self.check_not_reserved(&m.name, m.name_span);
            scope.insert(m.name.clone());
        }

        let mut view_used_effects: BTreeMap<String, Span> = BTreeMap::new();

        if let Some(on_mount) = &view.on_mount {
            self.check_block(
                on_mount,
                &mut scope.clone(),
                ContextKind::View,
                &state_names,
                &mut view_used_effects,
            );
        }

        for hook in &view.on_live {
            if hook.models.is_empty() {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0022",
                        "syntax",
                        "'on_live' must subscribe to at least one model",
                        hook.span,
                    )
                    .with_hint("Write: on_live [ModelName] { ... }"),
                );
            }
            for (mname, mspan) in &hook.models {
                if !self.models.contains_key(mname) {
                    let candidates: Vec<String> = self.models.keys().cloned().collect();
                    let mut diag = Diagnostic::error(
                        "E0116",
                        "semantic",
                        format!("Unknown model '{}' in 'on_live'", mname),
                        *mspan,
                    );
                    if let Some(best) = closest_match(mname, &candidates) {
                        diag = diag
                            .with_hint(format!("Did you mean model '{}'?", best))
                            .with_fix(format!("Replace with '{}'", best), *mspan, best);
                    } else {
                        diag = diag.with_hint(
                            "Models listed in 'on_live [...]' must match a declared 'model'.",
                        );
                    }
                    self.diagnostics.push(diag);
                }
            }
            view_used_effects
                .entry("net".to_string())
                .or_insert(hook.span);
            self.check_block(
                &hook.body,
                &mut scope.clone(),
                ContextKind::View,
                &state_names,
                &mut view_used_effects,
            );
        }

        for ch in &view.on_channel {
            if ch.channel.trim().is_empty() {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0022",
                        "syntax",
                        "'on_channel' requires a non-empty channel name",
                        ch.channel_span,
                    )
                    .with_hint("Write: on_channel \"lobby\" (msg: String) { ... }"),
                );
            }
            view_used_effects
                .entry("net".to_string())
                .or_insert(ch.span);
            let mut ch_scope = scope.clone();
            ch_scope.insert(ch.param.clone());
            self.check_block(
                &ch.body,
                &mut ch_scope,
                ContextKind::View,
                &state_names,
                &mut view_used_effects,
            );
        }

        for m in &view.methods {
            self.check_fn(m, ContextKind::View, Some(&view.name), &scope);
            for eff in &m.uses {
                view_used_effects
                    .entry(eff.name.clone())
                    .or_insert(eff.span);
            }
        }

        let prev_sync_render = self.sync_only_context;
        self.sync_only_context = Some("render");
        for node in &view.render {
            self.check_ui_node(node, &scope, &state_names, &mut view_used_effects, false);
        }
        self.sync_only_context = prev_sync_render;

        self.current_view_reactive = prev_reactive;
        self.current_view_methods = prev_view_methods;
        self.client_realm = prev_realm;

        self.verify_effect_declarations(
            &format!("view '{}'", view.name),
            ContextKind::View,
            &declared_view_effects,
            view.uses_span,
            view.header_end_span,
            &view_used_effects,
        );
    }

    fn check_no_state_shadowing(&mut self, name: &str, span: Span) {
        if let Some((view_name, reactive)) = &self.current_view_reactive {
            if reactive.contains(name) {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0109",
                        "semantic",
                        format!(
                            "Binding '{}' shadows state/derived variable '{}' in view '{}'",
                            name, name, view_name
                        ),
                        span,
                    )
                    .with_hint(format!(
                        "Rename '{}' so it does not collide with reactive state/derived '{}' in view '{}'.",
                        name, name, view_name
                    )),
                );
            }
        }
    }

    // Check known branches without rejecting runtime values loaded from state.
    fn check_theme_reference(&mut self, value: &Expr) {
        match &value.kind {
            ExprKind::Str(name) if !self.themes.contains(name) => {
                let hint = closest_match(name, &self.themes)
                    .map(|t| format!("Did you mean theme: \"{t}\"?"))
                    .unwrap_or_else(|| {
                        format!(
                            "Declare or import the theme, or choose {}.",
                            self.themes.join(", ")
                        )
                    });
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0053",
                        "theme",
                        format!("Unknown theme '{name}'"),
                        value.span,
                    )
                    .with_hint(hint),
                );
            }
            ExprKind::If {
                then_block,
                else_block,
                ..
            } => {
                for block in std::iter::once(then_block).chain(else_block) {
                    self.check_theme_tail(block);
                }
            }
            ExprKind::Block(block) => self.check_theme_tail(block),
            ExprKind::Match { arms, .. } => {
                for arm in arms {
                    self.check_theme_reference(&arm.body);
                }
            }
            _ => {}
        }
    }

    fn check_theme_tail(&mut self, block: &Block) {
        if let Some(
            Stmt::Expr(expr)
            | Stmt::Return {
                value: Some(expr), ..
            },
        ) = block.stmts.last()
        {
            self.check_theme_reference(expr);
        }
    }

    fn check_ui_node(
        &mut self,
        node: &UiNode,
        scope: &HashSet<String>,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
        in_canvas: bool,
    ) {
        match node {
            UiNode::Element {
                tag,
                tag_span,
                props,
                children,
                span,
            } => {
                let layer = matches!(
                    tag.as_str(),
                    "Circle" | "Rect" | "Line" | "Shader" | "Particles"
                );
                if (layer && !in_canvas) || (in_canvas && !layer && tag != "Shape") {
                    let message = if in_canvas {
                        format!("'{tag}' cannot be drawn in Canvas. Use Circle, Rect, Line, Shape, Shader or Particles")
                    } else {
                        format!("'{tag}' must be inside a Canvas")
                    };
                    self.diagnostics
                        .push(Diagnostic::error("E0131", "ui", message, *tag_span));
                }
                if tag == "Canvas" && children.is_empty() {
                    self.diagnostics.push(Diagnostic::error(
                        "E0131",
                        "ui",
                        "Canvas needs at least one drawing layer",
                        *tag_span,
                    ));
                }
                let required: &[&str] = match tag.as_str() {
                    "Circle" => &["x", "y", "radius"],
                    "Rect" => &["width", "height"],
                    "Line" => &["x1", "y1", "x2", "y2"],
                    _ => &[],
                };
                for name in required {
                    if !props.iter().any(|p| p.name.as_deref() == Some(name)) {
                        self.diagnostics.push(Diagnostic::error(
                            "E0131",
                            "ui",
                            format!("{tag} needs '{name}'"),
                            *tag_span,
                        ));
                    }
                }
                // Validate UI tag and props (builtin UI -> custom view component -> E0130)
                if let Some((_, allowed_props)) =
                    UI_COMPONENTS.iter().find(|(t, _)| *t == tag.as_str())
                {
                    if tag == "Landscape" || tag == "Canvas" || in_canvas {
                        if tag != "Canvas" && !children.is_empty() {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0131",
                                    "ui",
                                    format!(
                                        "{tag} draws its own layers and cannot contain children"
                                    ),
                                    *tag_span,
                                )
                                .with_hint("Place controls alongside the drawing inside a Column."),
                            );
                        }
                        let mut names = HashSet::new();
                        for prop in props {
                            match prop.name.as_deref() {
                                None => self.diagnostics.push(Diagnostic::error(
                                    "E0131",
                                    "ui",
                                    format!("Use named properties on {tag}"),
                                    prop.value.span,
                                )),
                                Some("key" | "class") if in_canvas => {
                                    self.diagnostics.push(Diagnostic::error(
                                        "E0131",
                                        "ui",
                                        "Place key and class on Canvas, not a drawing layer",
                                        prop.span,
                                    ))
                                }
                                Some(key) if key != "class" && !names.insert(key) => {
                                    self.diagnostics.push(Diagnostic::error(
                                        "E0131",
                                        "ui",
                                        format!("Duplicate {tag} property '{key}'"),
                                        prop.name_span.unwrap_or(prop.span),
                                    ))
                                }
                                _ => {}
                            }
                        }
                    }
                    if *tag == "Shape" && !props.iter().any(|p| p.name.as_deref() == Some("path")) {
                        self.diagnostics.push(
                            Diagnostic::error("E0131", "ui", "Shape needs a path", *tag_span)
                                .with_hint(
                                    r##"Try Shape(path: "M0 0H100V100Z", fill: "#65F6D2")."##,
                                ),
                        );
                    }
                    let allowed_vec: Vec<String> =
                        allowed_props.iter().map(|s| s.to_string()).collect();
                    let mut has_class = false;
                    for prop in props {
                        if let Some(pname) = &prop.name {
                            if tag == "Page" && pname == "theme" {
                                self.check_theme_reference(&prop.value);
                            }
                            if tag == "Page" && pname == "width" {
                                if let ExprKind::Str(w) = &prop.value.kind {
                                    if !matches!(w.as_str(), "full" | "wide" | "lg" | "md" | "sm") {
                                        self.diagnostics.push(
                                            Diagnostic::error(
                                                "E0131",
                                                "ui",
                                                format!("Unknown Page width '{}'", w),
                                                prop.value.span,
                                            )
                                            .with_hint(
                                                r#"Use one of: "full", "wide", "lg", "md", or "sm"."#,
                                            ),
                                        );
                                    }
                                }
                            }
                            if pname == "class" && std::mem::replace(&mut has_class, true) {
                                self.diagnostics.push(Diagnostic::error(
                                    "E0131", "ui", "Duplicate class property",
                                    prop.name_span.unwrap_or(prop.span),
                                ).with_hint(r#"Use a single string, for example class: "card selected"."#));
                                continue;
                            }
                            if !allowed_props.contains(&pname.as_str()) {
                                let pspan = prop.name_span.unwrap_or(prop.span);
                                let mut diag = Diagnostic::error(
                                    "E0131",
                                    "ui",
                                    format!("UI component '{}' has no prop '{}'", tag, pname),
                                    pspan,
                                );
                                let common_alias = match pname.as_str() {
                                    "description" if allowed_props.contains(&"subtitle") => {
                                        Some("subtitle")
                                    }
                                    "message" if allowed_props.contains(&"text") => Some("text"),
                                    "text"
                                        if allowed_props.contains(&"label")
                                            && !allowed_props.contains(&"text") =>
                                    {
                                        Some("label")
                                    }
                                    "className" | "classname"
                                        if allowed_props.contains(&"class") =>
                                    {
                                        Some("class")
                                    }
                                    "onClick" if allowed_props.contains(&"on_click") => {
                                        Some("on_click")
                                    }
                                    "onChange" if allowed_props.contains(&"on_change") => {
                                        Some("on_change")
                                    }
                                    "onSubmit" if allowed_props.contains(&"on_submit") => {
                                        Some("on_submit")
                                    }
                                    "onClose" if allowed_props.contains(&"on_close") => {
                                        Some("on_close")
                                    }
                                    "href" if allowed_props.contains(&"to") => Some("to"),
                                    _ => None,
                                };
                                if pname == "style" && allowed_props.contains(&"class") {
                                    diag = diag.with_hint(r#"Use class: "hero" and define .hero in a local CSS file imported with import "./styles.css"."#);
                                } else if let Some(best) = common_alias
                                    .map(str::to_string)
                                    .or_else(|| closest_match(pname, &allowed_vec))
                                {
                                    diag = diag
                                        .with_hint(format!("Did you mean prop '{}'?", best))
                                        .with_fix(
                                            format!("Replace prop '{}' with '{}'", pname, best),
                                            pspan,
                                            best,
                                        );
                                } else {
                                    diag = diag.with_hint(format!(
                                        "Supported props for '{}': {}.",
                                        tag,
                                        allowed_props.join(", ")
                                    ));
                                }
                                self.diagnostics.push(diag);
                            }
                        }
                    }
                } else if let Some(comp) = self.views.get(tag).cloned() {
                    if let Some((cur_view, _)) = &self.current_view_reactive {
                        if cur_view == &comp.name {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0135",
                                    "component",
                                    format!("View '{}' cannot render itself recursively", comp.name),
                                    *tag_span,
                                )
                                .with_hint("Break the self-reference or render items iteratively with 'for'."),
                            );
                        } else {
                            self.view_renders
                                .entry(cur_view.clone())
                                .or_default()
                                .push((comp.name.clone(), *tag_span));
                        }
                    }
                    let mut allowed_vec: Vec<String> =
                        comp.params.iter().map(|p| p.name.clone()).collect();
                    allowed_vec.push("key".to_string());
                    let mut provided = HashSet::new();
                    for prop in props {
                        if let Some(pname) = &prop.name {
                            if pname == "key" {
                                continue;
                            }
                            if comp.params.iter().any(|p| p.name == *pname) {
                                provided.insert(pname.clone());
                            } else {
                                let pspan = prop.name_span.unwrap_or(prop.span);
                                let mut diag = Diagnostic::error(
                                    "E0131",
                                    "component",
                                    format!("Component view '{}' has no prop '{}'", tag, pname),
                                    pspan,
                                );
                                if let Some(best) = closest_match(pname, &allowed_vec) {
                                    diag = diag
                                        .with_hint(format!("Did you mean prop '{}'?", best))
                                        .with_fix(
                                            format!("Replace prop '{}' with '{}'", pname, best),
                                            pspan,
                                            best,
                                        );
                                } else {
                                    diag = diag.with_hint(format!(
                                        "Props for '{}': {}.",
                                        tag,
                                        allowed_vec.join(", ")
                                    ));
                                }
                                self.diagnostics.push(diag);
                            }
                        } else {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0131",
                                    "component",
                                    format!(
                                        "Component view '{}' requires named props (positional argument not allowed)",
                                        tag
                                    ),
                                    prop.span,
                                )
                                .with_hint(format!(
                                    "Pass props by name, e.g. {}({}: ...).",
                                    tag,
                                    comp.params
                                        .first()
                                        .map(|p| p.name.as_str())
                                        .unwrap_or("prop")
                                )),
                            );
                        }
                    }
                    for param in &comp.params {
                        if !provided.contains(&param.name) {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0136",
                                    "component",
                                    format!(
                                        "Missing required prop '{}' when rendering component '{}'",
                                        param.name, tag
                                    ),
                                    *span,
                                )
                                .with_hint(format!(
                                    "Pass '{}: <{}>' to {}().",
                                    param.name,
                                    param.ty.display(),
                                    tag
                                )),
                            );
                        }
                    }
                    if !children.is_empty() && !view_has_slot(&comp.render) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0134",
                                "component",
                                format!(
                                    "Component view '{}' does not declare Slot() and cannot accept a children block",
                                    tag
                                ),
                                *span,
                            )
                            .with_hint(format!(
                                "Add 'Slot()' inside '{}''s render block to render passed children, or pass data via named props.",
                                tag
                            )),
                        );
                    }
                    for eff in &comp.uses {
                        effects.entry(eff.name.clone()).or_insert(*tag_span);
                    }
                } else {
                    let mut candidates: Vec<String> =
                        UI_COMPONENTS.iter().map(|(t, _)| t.to_string()).collect();
                    candidates.extend(self.views.keys().cloned());
                    let mut diag = Diagnostic::error(
                        "E0130",
                        "ui",
                        format!("Unknown UI component '{}'", tag),
                        *tag_span,
                    );
                    if let Some((known, hint)) = crate::parser::foreign_component(tag) {
                        diag = diag.with_hint(hint).with_fix(
                            format!("Replace with '{known}'"),
                            *tag_span,
                            known,
                        );
                    } else if let Some(list) = tag.strip_suffix(".map") {
                        diag = diag.with_hint(format!(
                            "Draw one element for each value with a loop: 'for item in {list} {{ Text(item) }}'."
                        ));
                    } else if let Some(best) = closest_match(tag, &candidates) {
                        diag = diag
                            .with_hint(format!("Did you mean '{}'?", best))
                            .with_fix(format!("Replace with '{}'", best), *tag_span, best);
                    } else {
                        diag = diag.with_hint(
                            "Use a built-in UI primitive (Page, Column, Row, Card, Button, Text, ...) or a declared 'view'.",
                        );
                    }
                    self.diagnostics.push(diag);
                }

                for prop in props {
                    if matches!(prop.value.kind, ExprKind::Lambda { .. }) {
                        self.pending_lambda_kind = Some(LambdaKind::Handler);
                    }
                    // 'on_click: save()' calls it while drawing. typeck says so once.
                    let render = self.sync_only_context;
                    if prop.name.as_deref().is_some_and(|n| n.starts_with("on_"))
                        && matches!(prop.value.kind, ExprKind::Call { .. })
                    {
                        self.sync_only_context = None;
                    }
                    if tag == "Shader" && prop.name.as_deref() == Some("field") {
                        if props.iter().any(|p| {
                            matches!(p.name.as_deref(), Some("kind" | "speed" | "intensity"))
                        }) {
                            self.diagnostics.push(Diagnostic::error("E0137","ui","Use field with color and accent only. The kind, speed and intensity props are for presets.", prop.value.span));
                        }
                        if let Err(message) = crate::codegen::field::Field::compile(&prop.value) {
                            self.diagnostics.push(Diagnostic::error(
                                "E0137",
                                "ui",
                                message,
                                prop.value.span,
                            ));
                        }
                        let mut pixel = scope.clone();
                        pixel.extend(["u".to_string(), "v".to_string()]);
                        self.check_expr(
                            &prop.value,
                            &pixel,
                            ContextKind::View,
                            state_names,
                            effects,
                        );
                    } else {
                        self.check_expr(
                            &prop.value,
                            scope,
                            ContextKind::View,
                            state_names,
                            effects,
                        );
                    }
                    self.pending_lambda_kind = None;
                    self.sync_only_context = render;
                }
                if tag == "Canvas" {
                    let mut frame = scope.clone();
                    for name in ["frame_ms", "seconds", "progress"] {
                        if !frame.insert(name.into()) {
                            self.diagnostics.push(Diagnostic::error("E0131","ui",format!("Canvas binds '{name}' for each frame. Rename the outer binding"),*tag_span));
                        }
                    }
                    for child in children {
                        self.check_ui_node(child, &frame, state_names, effects, true);
                    }
                } else {
                    for child in children {
                        self.check_ui_node(child, scope, state_names, effects, in_canvas);
                    }
                }
            }
            UiNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.check_expr(cond, scope, ContextKind::View, state_names, effects);
                for n in then_nodes {
                    self.check_ui_node(n, scope, state_names, effects, in_canvas);
                }
                for n in else_nodes {
                    self.check_ui_node(n, scope, state_names, effects, in_canvas);
                }
            }
            UiNode::IfLet {
                pattern,
                expr,
                then_nodes,
                else_nodes,
                ..
            } => {
                self.check_expr(expr, scope, ContextKind::View, state_names, effects);
                let mut then_scope = scope.clone();
                let mut variant_to_enums: HashMap<String, Vec<String>> = HashMap::new();
                for (ename, ed) in &self.enums {
                    for v in &ed.variants {
                        variant_to_enums
                            .entry(v.name.clone())
                            .or_default()
                            .push(ename.clone());
                    }
                }
                self.validate_pattern_binding(pattern, &variant_to_enums, &mut then_scope);
                for n in then_nodes {
                    self.check_ui_node(n, &then_scope, state_names, effects, in_canvas);
                }
                for n in else_nodes {
                    self.check_ui_node(n, scope, state_names, effects, in_canvas);
                }
            }
            UiNode::Match {
                subject,
                arms,
                span,
            } => {
                self.check_expr(subject, scope, ContextKind::View, state_names, effects);
                let mut has_ok = false;
                let mut has_err = false;
                let mut has_some = false;
                let mut has_none = false;
                let mut has_wildcard = false;
                let mut has_literal = false;
                let mut has_true = false;
                let mut has_false = false;
                let mut covered_enums: BTreeMap<String, HashSet<String>> = BTreeMap::new();
                let mut variant_to_enums: HashMap<String, Vec<String>> = HashMap::new();
                for (ename, ed) in &self.enums {
                    for v in &ed.variants {
                        variant_to_enums
                            .entry(v.name.clone())
                            .or_default()
                            .push(ename.clone());
                    }
                }
                for arm in arms {
                    let mut arm_scope = scope.clone();
                    match &arm.pattern {
                        Pattern::Wildcard(_) => has_wildcard = true,
                        Pattern::None(_) => has_none = true,
                        Pattern::Variant { tag, .. } => {
                            if tag == "Ok" {
                                has_ok = true;
                            } else if tag == "Err" {
                                has_err = true;
                            } else if tag == "Some" {
                                has_some = true;
                            }
                        }
                        Pattern::EnumVariant {
                            enum_name, variant, ..
                        } => {
                            if self.enums.contains_key(enum_name) {
                                covered_enums
                                    .entry(enum_name.clone())
                                    .or_default()
                                    .insert(variant.clone());
                            }
                        }
                        Pattern::Ident(b, _) => {
                            if !variant_to_enums.contains_key(b) {
                                has_wildcard = true;
                            }
                        }
                        Pattern::Int(_, _) | Pattern::Str(_, _) => has_literal = true,
                        Pattern::Bool(v, _) => {
                            if *v {
                                has_true = true;
                            } else {
                                has_false = true;
                            }
                        }
                    }
                    self.validate_pattern_binding(&arm.pattern, &variant_to_enums, &mut arm_scope);
                    for n in &arm.body {
                        self.check_ui_node(n, &arm_scope, state_names, effects, in_canvas);
                    }
                }
                if !has_wildcard {
                    self.emit_exhaustiveness_errors(
                        *span,
                        &covered_enums,
                        has_ok,
                        has_err,
                        has_some,
                        has_none,
                        has_true,
                        has_false,
                        has_literal,
                    );
                }
            }
            UiNode::For {
                var,
                iter,
                body,
                span,
            } => {
                self.check_expr(iter, scope, ContextKind::View, state_names, effects);
                self.check_not_reserved(var, *span);
                self.check_no_state_shadowing(var, *span);
                let mut inner_scope = scope.clone();
                inner_scope.insert(var.clone());
                for n in body {
                    self.check_ui_node(n, &inner_scope, state_names, effects, in_canvas);
                }
            }
        }
    }

    fn check_fn(
        &mut self,
        f: &FnDecl,
        ctx: ContextKind,
        owner: Option<&str>,
        outer_scope: &HashSet<String>,
    ) {
        let declared: Vec<String> = f.uses.iter().map(|e| e.name.clone()).collect();
        if let Some(ext) = &f.extern_from {
            self.check_extern_fn(f, ext);
            return;
        }
        let outer_types = self.enter_generics(
            &f.name,
            &f.type_params,
            &f.params.iter().map(|p| &p.ty).collect::<Vec<_>>(),
        );
        let prev_realm = self.client_realm;
        if ctx == ContextKind::SharedFn {
            // Shared fns without server-only effects are also emitted into client bundles.
            // HTTP hooks (@before/@after/@middleware/@on_error) are strictly server-only.
            self.client_realm = f.http_hook.is_none()
                && !f
                    .uses
                    .iter()
                    .any(|e| effect_realm(&e.name) == EffectRealm::ServerOnly);
        }
        for eff in &f.uses {
            self.check_known_effect(eff);
            match (ctx, effect_realm(&eff.name)) {
                (ContextKind::ServiceMethod, EffectRealm::ClientOnly | EffectRealm::MobileOnly) => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0302",
                            "boundary",
                            format!(
                                "Client-only effect '{}' cannot be used inside backend service method '{}.{}'",
                                eff.name,
                                owner.unwrap_or("service"),
                                f.name
                            ),
                            eff.span,
                        )
                        .with_hint("Backend services cannot manipulate UI or device hardware directly."),
                    );
                }
                (ContextKind::View, EffectRealm::ServerOnly) => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0301",
                            "boundary",
                            format!(
                                "Server-only effect '{}' cannot be used inside client view method '{}.{}'",
                                eff.name,
                                owner.unwrap_or("view"),
                                f.name
                            ),
                            eff.span,
                        )
                        .with_hint(
                            "Move server operations into a 'service' and invoke them via RPC with 'uses [net]'.",
                        ),
                    );
                }
                _ => {}
            }
        }

        let mut scope = outer_scope.clone();
        let mut param_declared = HashSet::new();
        for p in &f.params {
            self.check_not_reserved(&p.name, p.name_span);
            if !param_declared.insert(p.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!("Duplicate parameter '{}' in function '{}'", p.name, f.name),
                    p.name_span,
                ));
            }
            self.check_type(&p.ty);
            self.check_no_state_shadowing(&p.name, p.name_span);
            scope.insert(p.name.clone());
        }
        if let Some(ret) = &f.return_type {
            self.check_type(ret);
        }

        let mut used_effects: BTreeMap<String, Span> = BTreeMap::new();
        for p in &f.params {
            if let Some(def) = &p.default {
                self.check_expr(def, outer_scope, ctx, &HashSet::new(), &mut used_effects);
            }
        }
        for req in &f.requires {
            self.check_expr(req, &scope, ctx, &HashSet::new(), &mut used_effects);
        }
        for ens in &f.ensures {
            let mut ens_scope = scope.clone();
            ens_scope.insert("result".to_string());
            self.check_expr(ens, &ens_scope, ctx, &HashSet::new(), &mut used_effects);
        }

        let prev_fn_ret = self.current_fn_ret.take();
        let prev_fn_span = self.current_fn_span.replace(f.name_span);
        let prev_in_lambda = self.in_lambda;
        let prev_iife_depth = self.iife_depth;
        self.current_fn_ret = f.return_type.as_ref().map(|t| t.name.clone());
        self.in_lambda = false;
        self.iife_depth = 0;

        self.check_block_with_declared(
            &f.body,
            &mut scope,
            param_declared,
            ctx,
            &HashSet::new(),
            &mut used_effects,
        );

        self.type_params = outer_types;
        self.current_fn_ret = prev_fn_ret;
        self.current_fn_span = prev_fn_span;
        self.in_lambda = prev_in_lambda;
        self.iife_depth = prev_iife_depth;
        self.client_realm = prev_realm;

        let label = match owner {
            Some(o) => format!("function '{}.{}'", o, f.name),
            None => format!("function '{}'", f.name),
        };
        if owner.is_none() && self.entry_span == Some(f.name_span) {
            self.entry_missing.extend(
                used_effects
                    .iter()
                    .filter(|(eff, _)| !effect_satisfied(&declared, eff))
                    .map(|(eff, span)| (eff.clone(), *span)),
            );
        }
        self.verify_effect_declarations(
            &label,
            ctx,
            &declared,
            f.uses_span,
            f.header_end_span,
            &used_effects,
        );
    }

    fn check_test(&mut self, t: &TestDecl) {
        let mut scope = HashSet::new();
        let mut effects = BTreeMap::new();
        let prev_realm = self.client_realm;
        self.client_realm = false;
        self.check_block(
            &t.body,
            &mut scope,
            ContextKind::Test,
            &HashSet::new(),
            &mut effects,
        );
        self.client_realm = prev_realm;
    }

    /// `extern fn name(...) -> T from "./mod.mjs" uses [...]`: signature-only declaration.
    fn check_extern_fn(&mut self, f: &FnDecl, ext: &ExternSource) {
        if !extern_path_is_safe(&ext.path) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0043",
                    "module",
                    format!(
                        "Unsafe extern module path '{}': must be a project-relative './' path, 'node:<builtin>', or npm package name",
                        ext.path
                    ),
                    ext.path_span,
                )
                .with_hint("Use a local module like \"./lib/payments.mjs\", a Node builtin like \"node:crypto\", or an npm package like \"stripe\" or \"@scope/pkg\"."),
            );
        }
        let mut seen = HashSet::new();
        for p in &f.params {
            self.check_not_reserved(&p.name, p.name_span);
            if !seen.insert(p.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0100",
                    "semantic",
                    format!("Duplicate parameter '{}' in extern fn '{}'", p.name, f.name),
                    p.name_span,
                ));
            }
            self.check_type(&p.ty);
        }
        if let Some(ret) = &f.return_type {
            self.check_type(ret);
        }
        let mut server: Option<&EffectRef> = None;
        let mut client: Option<&EffectRef> = None;
        for eff in &f.uses {
            self.check_known_effect(eff);
            match effect_realm(&eff.name) {
                EffectRealm::ServerOnly => server = server.or(Some(eff)),
                EffectRealm::ClientOnly | EffectRealm::MobileOnly => client = client.or(Some(eff)),
                EffectRealm::Universal => {}
            }
        }
        if ext.path.starts_with("node:") {
            if let Some(c) = client {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0308",
                        "boundary",
                        format!(
                            "extern fn '{}' imports server builtin '{}' with client-only effect '{}'",
                            f.name, ext.path, c.name
                        ),
                        c.span,
                    )
                    .with_hint("Node built-in modules ('node:*') only run on the server. Declare a 'server.*' effect instead."),
                );
            }
        }
        if let (Some(s), Some(c)) = (server, client) {
            let later = if s.span.start > c.span.start { s } else { c };
            self.diagnostics.push(
                Diagnostic::error(
                    "E0308",
                    "boundary",
                    format!(
                        "extern fn '{}' mixes server-only effect '{}' with client-only effect '{}'",
                        f.name, s.name, c.name
                    ),
                    later.span,
                )
                .with_hint("A host module runs in exactly one realm: use only 'server.*' effects, only 'client.*' effects, or 'shared.*' for modules that run everywhere."),
            );
        }
    }

    fn check_known_effect(&mut self, eff: &EffectRef) {
        if !KNOWN_EFFECTS.contains(&eff.name.as_str()) && !is_custom_effect(&eff.name) {
            let candidates: Vec<String> = KNOWN_EFFECTS.iter().map(|s| s.to_string()).collect();
            let mut diag = Diagnostic::error(
                "E0303",
                "effect",
                format!("Unknown capability/effect '{}'", eff.name),
                eff.span,
            );
            if let Some(best) = closest_match(&eff.name, &candidates) {
                diag = diag
                    .with_hint(format!("Did you mean '{}'?", best))
                    .with_fix(format!("Replace with '{}'", best), eff.span, best);
            }
            self.diagnostics.push(diag);
        }
    }

    fn verify_effect_declarations(
        &mut self,
        label: &str,
        ctx: ContextKind,
        declared: &[String],
        uses_span: Option<Span>,
        header_end_span: Span,
        used_effects: &BTreeMap<String, Span>,
    ) {
        if ctx == ContextKind::Test {
            return;
        }
        let mut missing_allowed: Vec<(String, Span)> = Vec::new();
        for (eff, span) in used_effects {
            // Check boundary first
            if ctx == ContextKind::View && effect_realm(eff) == EffectRealm::ServerOnly {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0301",
                        "boundary",
                        format!(
                            "Server-only effect '{}' used directly inside client {}",
                            eff, label
                        ),
                        *span,
                    )
                    .with_hint(
                        "Client views cannot access server capabilities like 'db' directly. Create a 'service' method and call it over RPC.",
                    ),
                );
                continue;
            }
            if ctx == ContextKind::ServiceMethod
                && matches!(
                    effect_realm(eff),
                    EffectRealm::ClientOnly | EffectRealm::MobileOnly
                )
            {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0302",
                        "boundary",
                        format!(
                            "Client-only effect '{}' used directly inside backend {}",
                            eff, label
                        ),
                        *span,
                    )
                    .with_hint("Move UI or device interactions into a 'view'."),
                );
                continue;
            }

            if !effect_satisfied(declared, eff) {
                missing_allowed.push((eff.clone(), *span));
            }
        }

        if !missing_allowed.is_empty() {
            let all_effects: BTreeSet<String> = declared
                .iter()
                .cloned()
                .chain(missing_allowed.iter().map(|(e, _)| e.clone()))
                .collect();
            let merged_uses = format!(
                "uses [{}]",
                all_effects.into_iter().collect::<Vec<_>>().join(", ")
            );

            for (eff, span) in missing_allowed {
                let mut diag = Diagnostic::error(
                    "E0201",
                    "effect",
                    format!(
                        "{} uses effect '{}' which is not declared in its 'uses [...]' clause",
                        capitalize(label),
                        eff
                    ),
                    span,
                )
                .with_hint(format!(
                    "Declare '{}' explicitly in the signature so agents and callers can reason locally about side effects.",
                    eff
                ));

                if let Some(uspan) = uses_span {
                    diag = diag.with_fix(
                        format!("Add '{}' to uses clause", eff),
                        uspan,
                        merged_uses.clone(),
                    );
                } else {
                    diag = diag.with_fix(
                        format!("Add '{}' clause", merged_uses),
                        header_end_span,
                        format!("{} ", merged_uses),
                    );
                }
                self.diagnostics.push(diag);
            }
        }
    }

    fn check_block(
        &mut self,
        block: &Block,
        scope: &mut HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        self.check_block_with_declared(block, scope, HashSet::new(), ctx, state_names, effects);
    }

    #[allow(clippy::too_many_arguments)]
    fn check_block_with_declared(
        &mut self,
        block: &Block,
        scope: &mut HashSet<String>,
        mut block_declared: HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        let mut local = scope.clone();
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let {
                    name,
                    name_span,
                    ty,
                    value,
                    ..
                } => {
                    if let Some(t) = ty {
                        self.check_type(t);
                    }
                    self.check_expr_lowered(value, &local, ctx, state_names, effects);
                    // `let _ = value` drops the value on purpose and binds nothing.
                    if name == "_" {
                        continue;
                    }
                    self.check_not_reserved(name, *name_span);
                    self.check_no_state_shadowing(name, *name_span);
                    if !block_declared.insert(name.clone()) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0100",
                                "semantic",
                                format!("Variable '{}' is already declared in this scope", name),
                                *name_span,
                            )
                            .with_hint(format!(
                                "Rename '{}' or declare the first binding with 'let mut' and reassign it.",
                                name
                            )),
                        );
                    }
                    local.insert(name.clone());
                }
                Stmt::Assign { target, value, .. } => {
                    let before = self.diagnostics.len();
                    self.check_expr(target, &local, ctx, state_names, effects);
                    // 'total = 1' for a name that nothing declares: it is a new variable,
                    // unless it looks like a known one.
                    if let (ExprKind::Ident(name), Some(diag)) =
                        (&target.kind, self.diagnostics.get_mut(before))
                    {
                        if diag.code == "E0105" && diag.suggested_fixes.is_empty() {
                            let at = Span::new(target.span.start, target.span.start);
                            diag.hint = Some(format!(
                                "A new variable starts with 'let': 'let {name} = ...'. Write 'let mut {name}' for one that changes later."
                            ));
                            *diag =
                                diag.clone()
                                    .with_fix(format!("Write 'let {name}'"), at, "let ");
                            local.insert(name.clone());
                        }
                    }
                    self.check_expr_lowered(value, &local, ctx, state_names, effects);
                }
                Stmt::Return { value, span } => {
                    if self.iife_depth > 0 {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0404",
                                "control-flow",
                                "Cannot use 'return' inside an expression-position 'if', 'match', or block",
                                *span,
                            )
                            .with_hint("Bind the 'if'/'match' with 'let' or write it as a statement before using 'return', or use '?' for early propagation."),
                        );
                    }
                    if let Some(v) = value {
                        self.check_expr_lowered(v, &local, ctx, state_names, effects);
                    }
                }
                Stmt::Assert { cond, message, .. } => {
                    self.check_expr(cond, &local, ctx, state_names, effects);
                    if let Some(m) = message {
                        self.check_expr(m, &local, ctx, state_names, effects);
                    }
                }
                Stmt::For {
                    var,
                    iter,
                    body,
                    span,
                } => {
                    self.check_expr(iter, &local, ctx, state_names, effects);
                    self.check_not_reserved(var, *span);
                    self.check_no_state_shadowing(var, *span);
                    let mut loop_scope = local.clone();
                    loop_scope.insert(var.clone());
                    let mut loop_declared = HashSet::new();
                    loop_declared.insert(var.clone());
                    self.loop_depth += 1;
                    self.check_block_with_declared(
                        body,
                        &mut loop_scope,
                        loop_declared,
                        ctx,
                        state_names,
                        effects,
                    );
                    self.loop_depth -= 1;
                }
                Stmt::While { cond, body, .. } => {
                    self.check_expr(cond, &local, ctx, state_names, effects);
                    self.loop_depth += 1;
                    self.check_block_with_declared(
                        body,
                        &mut local.clone(),
                        HashSet::new(),
                        ctx,
                        state_names,
                        effects,
                    );
                    self.loop_depth -= 1;
                }
                Stmt::Break(span) => {
                    if self.loop_depth == 0 {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0406",
                                "control-flow",
                                "'break' can only be used inside a 'for' or 'while' loop",
                                *span,
                            )
                            .with_hint(
                                "Use 'return' to exit a function, or place 'break' inside a loop.",
                            ),
                        );
                    }
                }
                Stmt::Continue(span) => {
                    if self.loop_depth == 0 {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0406",
                                "control-flow",
                                "'continue' can only be used inside a 'for' or 'while' loop",
                                *span,
                            )
                            .with_hint("Place 'continue' inside a 'for' or 'while' loop."),
                        );
                    }
                }
                Stmt::Expr(e) => {
                    self.check_expr_lowered(e, &local, ctx, state_names, effects);
                }
            }
        }
    }

    fn check_expr_lowered(
        &mut self,
        expr: &Expr,
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match &expr.kind {
            ExprKind::Block(blk) => {
                let mut inner = scope.clone();
                self.check_block(blk, &mut inner, ctx, state_names, effects);
            }
            ExprKind::Optimistic(blk) => {
                if ctx != ContextKind::View {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0310",
                            "boundary",
                            "'optimistic { ... }' can only be used inside a 'view'",
                            expr.span,
                        )
                        .with_hint("Move optimistic UI mutations into a 'view' method."),
                    );
                }
                let mut inner = scope.clone();
                self.check_block(blk, &mut inner, ctx, state_names, effects);
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.check_expr(cond, scope, ctx, state_names, effects);
                let mut s1 = scope.clone();
                self.check_block(then_block, &mut s1, ctx, state_names, effects);
                if let Some(eb) = else_block {
                    let mut s2 = scope.clone();
                    self.check_block(eb, &mut s2, ctx, state_names, effects);
                }
            }
            ExprKind::Match { subject, arms } => {
                self.check_match_arms(
                    expr.span,
                    subject,
                    arms,
                    scope,
                    ctx,
                    state_names,
                    effects,
                    true,
                );
            }
            _ => self.check_expr(expr, scope, ctx, state_names, effects),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_match_arms(
        &mut self,
        match_span: Span,
        subject: &Expr,
        arms: &[MatchArm],
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
        lowered: bool,
    ) {
        self.check_expr(subject, scope, ctx, state_names, effects);
        let mut has_ok = false;
        let mut has_err = false;
        let mut has_some = false;
        let mut has_none = false;
        let mut has_wildcard = false;
        let mut has_literal = false;
        let mut has_true = false;
        let mut has_false = false;
        let mut covered_enums: BTreeMap<String, HashSet<String>> = BTreeMap::new();

        // Build reverse map variant_name -> enum names to detect unqualified enum patterns
        let mut variant_to_enums: HashMap<String, Vec<String>> = HashMap::new();
        for (ename, ed) in &self.enums {
            for v in &ed.variants {
                variant_to_enums
                    .entry(v.name.clone())
                    .or_default()
                    .push(ename.clone());
            }
        }

        if !lowered {
            self.iife_depth += 1;
        }
        for arm in arms {
            let mut arm_scope = scope.clone();
            let mut arm_declared = HashSet::new();
            match &arm.pattern {
                Pattern::Wildcard(_) => has_wildcard = true,
                Pattern::None(_) => has_none = true,
                Pattern::Variant { tag, binding, span } => {
                    has_ok |= tag == "Ok";
                    has_err |= tag == "Err";
                    has_some |= tag == "Some";
                    self.check_variant(tag, binding.as_deref(), *span, &variant_to_enums);
                    if let Some(b) = binding {
                        self.check_not_reserved(b, *span);
                        self.check_no_state_shadowing(b, *span);
                        arm_scope.insert(b.clone());
                        arm_declared.insert(b.clone());
                    }
                }
                Pattern::EnumVariant {
                    enum_name,
                    variant,
                    binding,
                    has_parens,
                    span,
                } => {
                    if let Some(ed) = self.enums.get(enum_name).cloned() {
                        covered_enums
                            .entry(enum_name.clone())
                            .or_default()
                            .insert(variant.clone());
                        if let Some(ev) = ed.variants.iter().find(|v| v.name == *variant) {
                            if ev.payload.is_none() && *has_parens {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0122",
                                        "type",
                                        format!(
                                            "Unit variant '{}.{}' carries no payload and cannot be matched with '(...)'",
                                            enum_name, variant
                                        ),
                                        *span,
                                    )
                                    .with_hint(format!("Match '{}.{}' without parentheses.", enum_name, variant)),
                                );
                            } else if ev.payload.is_some() && !*has_parens {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0122",
                                        "type",
                                        format!(
                                            "Variant '{}.{}' carries a payload and must be matched with '(x)' or '(_)'",
                                            enum_name, variant
                                        ),
                                        *span,
                                    )
                                    .with_hint(format!(
                                        "Write '{}.{}(value)' or '{}.{}(_)'.",
                                        enum_name, variant, enum_name, variant
                                    )),
                                );
                            }
                        } else {
                            let vnames: Vec<String> =
                                ed.variants.iter().map(|v| v.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0121",
                                "semantic",
                                format!("Enum '{}' has no variant '{}'", enum_name, variant),
                                *span,
                            );
                            if let Some(best) = closest_match(variant, &vnames) {
                                let replacement = if *has_parens {
                                    match binding {
                                        Some(b) => format!("{}.{}({})", enum_name, best, b),
                                        None => format!("{}.{}(_)", enum_name, best),
                                    }
                                } else {
                                    format!("{}.{}", enum_name, best)
                                };
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", replacement))
                                    .with_fix(
                                        format!("Replace with '{}'", replacement),
                                        *span,
                                        replacement,
                                    );
                            } else {
                                diag = diag.with_hint(format!(
                                    "Valid variants for '{}' are: {}.",
                                    enum_name,
                                    vnames.join(", ")
                                ));
                            }
                            self.diagnostics.push(diag);
                        }
                    } else {
                        let enames: Vec<String> = self.enums.keys().cloned().collect();
                        let mut diag = Diagnostic::error(
                            "E0101",
                            "type",
                            format!("Unknown enum '{}' in match pattern", enum_name),
                            *span,
                        );
                        if let Some(best) = closest_match(enum_name, &enames) {
                            diag = diag.with_hint(format!("Did you mean enum '{}'?", best));
                        }
                        self.diagnostics.push(diag);
                    }
                    if let Some(b) = binding {
                        self.check_not_reserved(b, *span);
                        self.check_no_state_shadowing(b, *span);
                        arm_scope.insert(b.clone());
                        arm_declared.insert(b.clone());
                    }
                }
                Pattern::Ident(b, span) => {
                    if let Some(en_list) = variant_to_enums.get(b) {
                        let mut diag = Diagnostic::error(
                            "E0124",
                            "ai-habit",
                            format!(
                                "Unqualified pattern '{}' matches an enum variant — qualify with the enum name",
                                b
                            ),
                            *span,
                        );
                        if en_list.len() == 1 {
                            let qual = format!("{}.{}", en_list[0], b);
                            diag = diag
                                .with_hint(format!(
                                    "Write '{}' to match the enum variant, or use '_' for a catch-all.",
                                    qual
                                ))
                                .with_fix(format!("Qualify as '{}'", qual), *span, qual);
                        } else {
                            diag = diag.with_hint(format!(
                                "Qualify with the enum name, e.g. '{}.{}'.",
                                en_list[0], b
                            ));
                        }
                        self.diagnostics.push(diag);
                    } else {
                        has_wildcard = true;
                        self.check_not_reserved(b, *span);
                        self.check_no_state_shadowing(b, *span);
                        arm_declared.insert(b.clone());
                    }
                    arm_scope.insert(b.clone());
                }
                Pattern::Int(_, _) | Pattern::Str(_, _) => {
                    has_literal = true;
                }
                Pattern::Bool(v, _) => {
                    if *v {
                        has_true = true;
                    } else {
                        has_false = true;
                    }
                }
            }
            if let ExprKind::Block(blk) = &arm.body.kind {
                self.check_block_with_declared(
                    blk,
                    &mut arm_scope,
                    arm_declared,
                    ctx,
                    state_names,
                    effects,
                );
            } else if lowered {
                self.check_expr_lowered(&arm.body, &arm_scope, ctx, state_names, effects);
            } else {
                self.check_expr(&arm.body, &arm_scope, ctx, state_names, effects);
            }
        }
        if !lowered {
            self.iife_depth -= 1;
        }
        if !has_wildcard {
            self.emit_exhaustiveness_errors(
                match_span,
                &covered_enums,
                has_ok,
                has_err,
                has_some,
                has_none,
                has_true,
                has_false,
                has_literal,
            );
        }
    }

    fn check_variant(
        &mut self,
        tag: &str,
        binding: Option<&str>,
        span: Span,
        variant_to_enums: &HashMap<String, Vec<String>>,
    ) {
        if matches!(tag, "Ok" | "Err" | "Some") {
            return;
        }
        if let Some(en_list) = variant_to_enums.get(tag) {
            let mut diag = Diagnostic::error(
                "E0124",
                "ai-habit",
                format!(
                    "Unqualified enum pattern '{}' must be qualified with its enum name",
                    tag
                ),
                span,
            );
            if en_list.len() == 1 {
                let ename = &en_list[0];
                let qual = match binding {
                    Some(b) => format!("{}.{}({})", ename, tag, b),
                    None => format!("{}.{}(_)", ename, tag),
                };
                diag = diag
                    .with_hint(format!("Write '{}' instead of '{}'.", qual, tag))
                    .with_fix(format!("Qualify as '{}'", qual), span, qual);
            } else {
                diag = diag.with_hint(format!(
                    "Qualify with the enum name, e.g. '{}.{}'.",
                    en_list[0], tag
                ));
            }
            self.diagnostics.push(diag);
        } else {
            self.diagnostics.push(
                Diagnostic::error("E0124", "type", format!("Unknown pattern '{tag}'"), span)
                    .with_hint(
                        "Use Ok(value), Err(error), Some(value), None or a qualified enum variant.",
                    ),
            );
        }
    }

    fn validate_pattern_binding(
        &mut self,
        pattern: &Pattern,
        variant_to_enums: &HashMap<String, Vec<String>>,
        scope: &mut HashSet<String>,
    ) {
        match pattern {
            Pattern::Variant { tag, binding, span } => {
                self.check_variant(tag, binding.as_deref(), *span, variant_to_enums);
                if let Some(b) = binding {
                    self.check_not_reserved(b, *span);
                    self.check_no_state_shadowing(b, *span);
                    scope.insert(b.clone());
                }
            }
            Pattern::EnumVariant {
                enum_name,
                variant,
                binding,
                has_parens,
                span,
            } => {
                if let Some(ed) = self.enums.get(enum_name).cloned() {
                    if let Some(ev) = ed.variants.iter().find(|v| v.name == *variant) {
                        if ev.payload.is_none() && *has_parens {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0122",
                                    "type",
                                    format!(
                                        "Unit variant '{}.{}' carries no payload and cannot be matched with '(...)'",
                                        enum_name, variant
                                    ),
                                    *span,
                                )
                                .with_hint(format!(
                                    "Match '{}.{}' without parentheses.",
                                    enum_name, variant
                                )),
                            );
                        } else if ev.payload.is_some() && !*has_parens {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0122",
                                    "type",
                                    format!(
                                        "Variant '{}.{}' carries a payload and must be matched with '(x)' or '(_)'",
                                        enum_name, variant
                                    ),
                                    *span,
                                )
                                .with_hint(format!(
                                    "Write '{}.{}(value)' or '{}.{}(_)'.",
                                    enum_name, variant, enum_name, variant
                                )),
                            );
                        }
                    } else {
                        let vnames: Vec<String> =
                            ed.variants.iter().map(|v| v.name.clone()).collect();
                        let mut diag = Diagnostic::error(
                            "E0121",
                            "semantic",
                            format!("Enum '{}' has no variant '{}'", enum_name, variant),
                            *span,
                        );
                        if let Some(best) = closest_match(variant, &vnames) {
                            let replacement = if *has_parens {
                                match binding {
                                    Some(b) => format!("{}.{}({})", enum_name, best, b),
                                    None => format!("{}.{}(_)", enum_name, best),
                                }
                            } else {
                                format!("{}.{}", enum_name, best)
                            };
                            diag = diag
                                .with_hint(format!("Did you mean '{}'?", replacement))
                                .with_fix(
                                    format!("Replace with '{}'", replacement),
                                    *span,
                                    replacement,
                                );
                        }
                        self.diagnostics.push(diag);
                    }
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        "E0101",
                        "type",
                        format!("Unknown enum '{}' in match pattern", enum_name),
                        *span,
                    ));
                }
                if let Some(b) = binding {
                    self.check_not_reserved(b, *span);
                    self.check_no_state_shadowing(b, *span);
                    scope.insert(b.clone());
                }
            }
            Pattern::Ident(b, span) => {
                if let Some(en_list) = variant_to_enums.get(b) {
                    let mut diag = Diagnostic::error(
                        "E0124",
                        "ai-habit",
                        format!(
                            "Unqualified pattern '{}' matches an enum variant — qualify with the enum name",
                            b
                        ),
                        *span,
                    );
                    if en_list.len() == 1 {
                        let qual = format!("{}.{}", en_list[0], b);
                        diag = diag
                            .with_hint(format!("Write '{}' instead of '{}'.", qual, b))
                            .with_fix(format!("Qualify as '{}'", qual), *span, qual);
                    }
                    self.diagnostics.push(diag);
                } else {
                    self.check_not_reserved(b, *span);
                    self.check_no_state_shadowing(b, *span);
                }
                scope.insert(b.clone());
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_exhaustiveness_errors(
        &mut self,
        match_span: Span,
        covered_enums: &BTreeMap<String, HashSet<String>>,
        has_ok: bool,
        has_err: bool,
        has_some: bool,
        has_none: bool,
        has_true: bool,
        has_false: bool,
        has_literal: bool,
    ) {
        for (ename, covered) in covered_enums {
            if let Some(ed) = self.enums.get(ename) {
                let missing: Vec<String> = ed
                    .variants
                    .iter()
                    .filter(|v| !covered.contains(&v.name))
                    .map(|v| {
                        if v.payload.is_some() {
                            format!("{}.{}(_)", ename, v.name)
                        } else {
                            format!("{}.{}", ename, v.name)
                        }
                    })
                    .collect();
                if !missing.is_empty() {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0120",
                            "exhaustiveness",
                            format!(
                                "Non-exhaustive match on enum '{}': missing variant(s) {}",
                                ename,
                                missing.join(", ")
                            ),
                            match_span,
                        )
                        .with_hint(format!(
                            "Add the missing arm(s): {} (or a '_ => ...' catch-all).",
                            missing.join(", ")
                        )),
                    );
                }
            }
        }
        if has_ok && !has_err {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0120",
                    "exhaustiveness",
                    "Non-exhaustive match on Result: missing 'Err(_)' arm",
                    match_span,
                )
                .with_hint("Add an 'Err(e) => ...' arm so errors are handled explicitly."),
            );
        }
        if has_err && !has_ok {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0120",
                    "exhaustiveness",
                    "Non-exhaustive match on Result: missing 'Ok(_)' arm",
                    match_span,
                )
                .with_hint("Add an 'Ok(v) => ...' arm."),
            );
        }
        if has_some && !has_none {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0120",
                    "exhaustiveness",
                    "Non-exhaustive match on Option: missing 'None' arm",
                    match_span,
                )
                .with_hint("Add a 'None => ...' arm to handle empty Option values safely."),
            );
        }
        if has_none && !has_some {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0120",
                    "exhaustiveness",
                    "Non-exhaustive match on Option: missing 'Some(_)' arm",
                    match_span,
                )
                .with_hint("Add a 'Some(v) => ...' arm."),
            );
        }
        if has_true && !has_false {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0120",
                    "exhaustiveness",
                    "Non-exhaustive match on Bool: missing 'false' arm",
                    match_span,
                )
                .with_hint("Add a 'false => ...' arm."),
            );
        }
        if has_false && !has_true {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0120",
                    "exhaustiveness",
                    "Non-exhaustive match on Bool: missing 'true' arm",
                    match_span,
                )
                .with_hint("Add a 'true => ...' arm."),
            );
        }
        if has_literal {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0120",
                    "exhaustiveness",
                    "Non-exhaustive match on literal patterns: missing wildcard '_' arm",
                    match_span,
                )
                .with_hint("Add a '_ => ...' catch-all arm to handle all other values."),
            );
        }
    }

    fn check_expr(
        &mut self,
        expr: &Expr,
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        if let ExprKind::Field { object: head, .. } | ExprKind::Call { callee: head, .. } =
            &expr.kind
        {
            if matches!(head.kind, ExprKind::Ident(_)) {
                self.heads.insert(head.span);
            }
        }
        match &expr.kind {
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(_) => {}
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        let diag_start = self.diagnostics.len();
                        self.check_expr(e, scope, ctx, state_names, effects);
                        // When a string literal contained escapes, interpolation sub-spans
                        // fell back to the whole string span; strip fixes to avoid corruption.
                        if e.span == expr.span {
                            for d in &mut self.diagnostics[diag_start..] {
                                d.suggested_fixes.clear();
                            }
                        }
                    }
                }
            }
            ExprKind::Ident(name) => {
                self.check_indirect_callback(expr, effects);
                let known = scope.contains(name)
                    || BUILTIN_GLOBALS.contains(&name.as_str())
                    || self.models.contains_key(name)
                    || self.enums.contains_key(name)
                    || self.services.contains_key(name)
                    || self.views.contains_key(name)
                    || self.functions.contains_key(name)
                    || self.consts.contains(name);
                // A built-in read as a plain value. Its name may also belong to a top-level
                // variable of the script, which only the top-level statements can see.
                let local = scope.contains(name) || state_names.contains(name);
                let hidden = self.script_locals.contains(name);
                let module = BUILTIN_MODULES.contains(&name.as_str());
                if !local
                    && !self.heads.contains(&expr.span)
                    && (module || (hidden && BUILTIN_GLOBALS.contains(&name.as_str())))
                {
                    let kind = if module { "module" } else { "function" };
                    let hint = if hidden {
                        format!(
                            "The top-level 'let {name}' shares its name with the built-in, so a function reads the built-in instead. Rename the variable, for example '{name}_value'."
                        )
                    } else {
                        format!(
                            "Call one of its functions with a dot, as in '{name}.name(...)'. To hold a value choose another name."
                        )
                    };
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0105",
                            "semantic",
                            format!("'{name}' is a built-in {kind} here, not a value"),
                            expr.span,
                        )
                        .with_hint(hint),
                    );
                }
                if !known {
                    let mut candidates: Vec<String> = scope.iter().cloned().collect();
                    candidates.extend(self.consts.iter().cloned());
                    candidates.extend(self.models.keys().cloned());
                    candidates.extend(self.enums.keys().cloned());
                    candidates.extend(self.services.keys().cloned());
                    candidates.extend(self.functions.keys().cloned());
                    candidates.extend(BUILTIN_GLOBALS.iter().map(|s| s.to_string()));
                    let mut diag = Diagnostic::error(
                        "E0105",
                        "semantic",
                        format!("Undefined identifier '{}'", name),
                        expr.span,
                    );
                    let at_top_level = self
                        .script_stmts
                        .iter()
                        .any(|s| s.start <= expr.span.start && expr.span.start < s.end);
                    if self.script_locals.contains(name) && at_top_level {
                        diag = diag.with_hint(format!(
                            "'{name}' is declared further down. Move its 'let' above this line."
                        ));
                    } else if self.script_locals.contains(name) {
                        diag = diag.with_hint(format!(
                            "'{name}' changes or is computed at the top level, so only the top-level statements can see it. Add a parameter to the function and pass '{name}' in the call. A top-level 'let' with a fixed value, such as 'let rate = 0.21', is visible everywhere."
                        ));
                    } else if let Some(owner) = self.enum_with_variant(name) {
                        let full = format!("{owner}.{name}");
                        diag = diag
                            .with_hint(format!(
                                "'{name}' is an option of '{owner}'. Write it as '{full}'."
                            ))
                            .with_fix(format!("Replace with '{full}'"), expr.span, full);
                    } else if let Some(state) = name.strip_prefix("set").and_then(|rest| {
                        let rest = rest.trim_start_matches('_');
                        state_names
                            .iter()
                            .find(|s| s.replace('_', "").eq_ignore_ascii_case(rest))
                    }) {
                        diag = diag.with_hint(format!(
                            "Change the state by writing to it, between braces: () => {{ {state} = ... }}."
                        ));
                    } else if let Some(hint) = foreign_name_hint(name) {
                        diag = diag.with_hint(hint);
                        let same = match name.as_str() {
                            "True" => Some("true"),
                            "False" => Some("false"),
                            "println" | "puts" | "echo" => Some("print"),
                            "this" if scope.contains("self") => Some("self"),
                            _ => None,
                        };
                        if let Some(known) = same {
                            diag =
                                diag.with_fix(format!("Replace with '{known}'"), expr.span, known);
                        }
                    } else if let Some(owner) = self.service_with_method(name) {
                        let call = format!("{owner}.{name}");
                        diag = diag
                            .with_hint(format!(
                                "'{name}' belongs to service '{owner}'. Call it as '{call}(...)'."
                            ))
                            .with_fix(format!("Replace with '{call}'"), expr.span, call);
                    } else if let Some(best) = closest_match(name, &candidates) {
                        diag = diag
                            .with_hint(format!("Did you mean '{}'?", best))
                            .with_fix(format!("Replace with '{}'", best), expr.span, best);
                    }
                    self.diagnostics.push(diag);
                }
            }
            ExprKind::Bind(name) => {
                if !state_names.contains(name) {
                    let candidates: Vec<String> = state_names.iter().cloned().collect();
                    let mut diag = Diagnostic::error(
                        "E0108",
                        "semantic",
                        format!(
                            "'bind {}' must reference a declared 'state' variable in this view",
                            name
                        ),
                        expr.span,
                    );
                    if let Some(best) = closest_match(name, &candidates) {
                        diag = diag
                            .with_hint(format!("Did you mean 'bind {}'?", best))
                            .with_fix(
                                format!("Replace with 'bind {}'", best),
                                expr.span,
                                format!("bind {}", best),
                            );
                    }
                    self.diagnostics.push(diag);
                }
            }
            ExprKind::List(items) => {
                for item in items {
                    self.check_expr(item, scope, ctx, state_names, effects);
                }
            }
            ExprKind::Map(entries) => {
                for (k, v) in entries {
                    self.check_expr(k, scope, ctx, state_names, effects);
                    self.check_expr(v, scope, ctx, state_names, effects);
                }
            }
            ExprKind::Unary { expr: inner, .. } => {
                self.check_expr(inner, scope, ctx, state_names, effects);
            }
            ExprKind::Binary { left, right, .. } => {
                self.check_expr(left, scope, ctx, state_names, effects);
                self.check_expr(right, scope, ctx, state_names, effects);
            }
            ExprKind::Field { object, field } => {
                self.check_expr(object, scope, ctx, state_names, effects);
                if matches!(&object.kind, ExprKind::Ident(n) if n == "clipboard" && !scope.contains(n) && !state_names.contains(n))
                {
                    self.diagnostics.push(
                        Diagnostic::error("E0105", "semantic", "Clipboard operations must be called directly", expr.span)
                            .with_hint("Use clipboard.read_text(), clipboard.next_text() or clipboard.write_text(value) inside an action."),
                    );
                }
                // Check enum variant access: Enum.Variant
                let locals = self.async_info.local_receivers.clone();
                if let Some(root) = object.module_name(&locals) {
                    if let Some(ed) = self.enums.get(root).cloned() {
                        if let Some(ev) = ed.variants.iter().find(|v| v.name == *field) {
                            if let Some(payload) = &ev.payload {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0122",
                                        "type",
                                        format!(
                                            "Enum variant '{}.{}' requires a payload argument of type '{}'",
                                            ed.name, ev.name, payload.display()
                                        ),
                                        expr.span,
                                    )
                                    .with_hint(format!(
                                        "Construct it with a payload: '{}.{}(...)'.",
                                        ed.name, ev.name
                                    )),
                                );
                            }
                        } else {
                            let vnames: Vec<String> =
                                ed.variants.iter().map(|v| v.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0121",
                                "semantic",
                                format!("Enum '{}' has no variant '{}'", ed.name, field),
                                expr.span,
                            );
                            if let Some(best) = closest_match(field, &vnames) {
                                let replacement = format!("{}.{}", ed.name, best);
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", replacement))
                                    .with_fix(
                                        format!("Replace with '{}'", replacement),
                                        expr.span,
                                        replacement,
                                    );
                            } else {
                                diag = diag.with_hint(format!(
                                    "Valid variants for '{}' are: {}.",
                                    ed.name,
                                    vnames.join(", ")
                                ));
                            }
                            self.diagnostics.push(diag);
                        }
                        return;
                    }
                    if let Some(functions) =
                        crate::numeric::namespace(root).filter(|_| !scope.contains(root))
                    {
                        self.check_numeric_member(root, field, functions, expr);
                    }
                    // Clipboard has its own rule: its methods are only ever called directly.
                    if root != "clipboard"
                        && !crate::symbols::builtin_members(root).is_empty()
                        && !scope.contains(root)
                        && !state_names.contains(root)
                        && !self.check_builtin_member(root, field, expr, None)
                    {
                        return;
                    }
                    // Check capability access like auth.user or device.camera
                    if root == "auth" && (field == "user" || field == "admin") {
                        effects
                            .entry(format!("auth.{}", field))
                            .or_insert(expr.span);
                    } else if root == "env" {
                        effects.entry("env".to_string()).or_insert(expr.span);
                    }
                }
            }
            ExprKind::Index { object, index } => {
                self.check_expr(object, scope, ctx, state_names, effects);
                self.check_expr(index, scope, ctx, state_names, effects);
            }
            ExprKind::Try(inner) => {
                // typeck joins local failures into the inferred lambda return type.
                let local = self.lambda_stack.last() == Some(&LambdaKind::Local);
                if self.in_lambda && !local {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0402",
                            "control-flow",
                            "Cannot use '?' operator inside a lambda",
                            expr.span,
                        )
                        .with_hint("Handle the Result/Option explicitly with 'match' inside the lambda, or use a 'for' loop in the enclosing function."),
                    );
                } else if !local
                    && !matches!(
                        self.current_fn_ret.as_deref(),
                        Some("Result") | Some("Option")
                    )
                    // In the starting point a failed '?' stops the program.
                    && (self.entry_span.is_none() || self.current_fn_span != self.entry_span)
                {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0401",
                            "control-flow",
                            "Cannot use '?' operator in a function that does not return Result or Option",
                            expr.span,
                        )
                        .with_hint("'?' passes the error on, so the function has to return Result<T, String> or Option<T>. To stay here, give a default with value.unwrap_or(other), or use 'match'."),
                    );
                }
                self.check_expr(inner, scope, ctx, state_names, effects);
            }
            ExprKind::Lambda { params, body } => {
                let mut inner_scope = scope.clone();
                let mut seen_lp = HashSet::new();
                for p in params {
                    self.check_not_reserved(p, expr.span);
                    if !seen_lp.insert(p.clone()) {
                        self.diagnostics.push(Diagnostic::error(
                            "E0100",
                            "semantic",
                            format!("Duplicate lambda parameter '{}'", p),
                            expr.span,
                        ));
                    }
                    self.check_no_state_shadowing(p, expr.span);
                    inner_scope.insert(p.clone());
                }
                let kind = self.pending_lambda_kind.take().unwrap_or_else(|| {
                    if self.async_info.local_calls.contains_key(&expr.span) {
                        LambdaKind::Local
                    } else {
                        LambdaKind::Plain
                    }
                });
                self.check_lambda_body(kind, body, &inner_scope, ctx, state_names, effects);
            }
            ExprKind::Block(blk) => {
                self.iife_depth += 1;
                let mut inner = scope.clone();
                self.check_block(blk, &mut inner, ctx, state_names, effects);
                self.iife_depth -= 1;
            }
            ExprKind::Optimistic(blk) => {
                if ctx != ContextKind::View {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0310",
                            "boundary",
                            "'optimistic { ... }' can only be used inside a 'view'",
                            expr.span,
                        )
                        .with_hint("Move optimistic UI mutations into a 'view' method."),
                    );
                }
                self.iife_depth += 1;
                let mut inner = scope.clone();
                self.check_block(blk, &mut inner, ctx, state_names, effects);
                self.iife_depth -= 1;
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.check_expr(cond, scope, ctx, state_names, effects);
                self.iife_depth += 1;
                let mut s1 = scope.clone();
                self.check_block(then_block, &mut s1, ctx, state_names, effects);
                if let Some(eb) = else_block {
                    let mut s2 = scope.clone();
                    self.check_block(eb, &mut s2, ctx, state_names, effects);
                }
                self.iife_depth -= 1;
            }
            ExprKind::Match { subject, arms } => {
                self.check_match_arms(
                    expr.span,
                    subject,
                    arms,
                    scope,
                    ctx,
                    state_names,
                    effects,
                    false,
                );
            }
            ExprKind::Call { callee, args } => {
                if let Some(op) = self.async_info.task_ops.get(&callee.span).copied() {
                    effects.entry("server.tasks".into()).or_insert(expr.span);
                    self.check_async_call_site(callee, expr.span);
                    if op == TaskOp::Select {
                        self.check_parallel(
                            "select",
                            callee,
                            args,
                            expr.span,
                            scope,
                            ctx,
                            state_names,
                            effects,
                        );
                        return;
                    }
                    if let ExprKind::Field { object, .. } = &callee.kind {
                        self.check_expr(object, scope, ctx, state_names, effects);
                    }
                    if op == TaskOp::Spawn {
                        self.pending_lambda_kind = Some(LambdaKind::Task);
                    }
                    for arg in args {
                        self.check_expr(&arg.value, scope, ctx, state_names, effects);
                    }
                    return;
                }
                // Only the direct task callback gets an async Result boundary.
                // Nested ordinary list callbacks remain synchronous.
                if let ExprKind::Field { object, field } = &callee.kind {
                    if matches!(&object.kind, ExprKind::Ident(n) if n == "parallel" && !scope.contains(n))
                    {
                        self.check_async_call_site(callee, expr.span);
                        self.check_parallel(
                            field,
                            callee,
                            args,
                            expr.span,
                            scope,
                            ctx,
                            state_names,
                            effects,
                        );
                        return;
                    }
                }
                // Named callbacks obey the same synchronous contract as inline lambdas.
                if let ExprKind::Field { object, field } = &callee.kind {
                    let callback = match field.as_str() {
                        "reduce" => args.get(1),
                        "map" | "filter" | "find" | "findIndex" | "flatMap" | "flat_map"
                        | "any" | "all" | "some" | "every" | "sorted" | "forEach" => args.first(),
                        _ => None,
                    };
                    if let Some(arg) = callback {
                        let namespace = matches!(&object.kind, ExprKind::Ident(n) if self.services.contains_key(n) || n == "db");
                        if !namespace {
                            self.check_named_callback(&arg.value, scope, effects, false);
                        }
                    }
                }
                let is_tx = matches!(
                    &callee.kind,
                    ExprKind::Field { object, field }
                        if field == "transaction"
                            && matches!(&object.kind, ExprKind::Ident(r) if r == "db")
                            && !scope.contains("db")
                );
                for (idx, arg) in args.iter().enumerate() {
                    if is_tx && idx == 0 && matches!(arg.value.kind, ExprKind::Lambda { .. }) {
                        self.pending_lambda_kind = Some(LambdaKind::Transaction);
                    }
                    self.check_expr(&arg.value, scope, ctx, state_names, effects);
                    self.pending_lambda_kind = None;
                }
                self.check_async_call_site(callee, expr.span);
                self.check_call(callee, args, expr.span, scope, ctx, state_names, effects);
            }
        }
    }

    fn check_lambda_body(
        &mut self,
        kind: LambdaKind,
        body: &Expr,
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        let prev_in_lambda = self.in_lambda;
        let prev_iife = self.iife_depth;
        let prev_loop = self.loop_depth;
        let prev_sync = self.sync_only_context;
        let prev_fn_ret = self.current_fn_ret.clone();
        self.loop_depth = 0;
        self.lambda_stack.push(kind);
        if matches!(kind, LambdaKind::Transaction | LambdaKind::Task) {
            self.in_lambda = false;
            self.current_fn_ret = Some("Result".to_string());
            if kind == LambdaKind::Transaction {
                self.tx_depth += 1;
            }
        } else {
            self.in_lambda = true;
        }
        self.iife_depth = 0;
        self.sync_only_context = None;
        if matches!(body.kind, ExprKind::Block(_)) {
            self.check_expr_lowered(body, scope, ctx, state_names, effects);
        } else {
            self.check_expr(body, scope, ctx, state_names, effects);
        }
        if kind == LambdaKind::Transaction {
            self.tx_depth -= 1;
        }
        self.lambda_stack.pop();
        self.current_fn_ret = prev_fn_ret;
        self.in_lambda = prev_in_lambda;
        self.iife_depth = prev_iife;
        self.loop_depth = prev_loop;
        self.sync_only_context = prev_sync;
    }

    /// The only service that declares a method with this name.
    fn service_with_method(&self, method: &str) -> Option<String> {
        let mut owners = self
            .services
            .values()
            .filter(|service| service.methods.iter().any(|m| m.name == method))
            .map(|service| service.name.clone());
        let owner = owners.next()?;
        owners.next().is_none().then_some(owner)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_parallel(
        &mut self,
        field: &str,
        callee: &Expr,
        args: &[CallArg],
        span: Span,
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        use crate::tasks::{pool, MAX_ACTIVE, METHODS};
        if !METHODS.contains(&field) {
            self.unknown_capability_method("parallel", field, METHODS, &[], callee);
            return;
        }
        effects.entry("server.tasks".into()).or_insert(span);
        let pooled = pool(field);
        let shape = crate::tasks::shape(field, args.len());
        if shape.is_none() {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0102",
                    "type",
                    format!(
                        "'parallel.{field}' expects {} argument(s), got {}",
                        crate::tasks::arity(field),
                        args.len()
                    ),
                    span,
                )
                .with_hint(crate::tasks::signature(field)),
            );
        }
        let callback = shape.and_then(|s| s.callback);
        if args.iter().any(|a| a.name.is_some()) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0102",
                    "type",
                    "Parallel operations take positional arguments",
                    span,
                )
                .with_hint(crate::tasks::signature(field)),
            );
        }
        for (idx, arg) in args.iter().enumerate() {
            if !pooled && field != "select" && idx == 0 {
                if let ExprKind::List(children) = &arg.value.kind {
                    if (1..=MAX_ACTIVE).contains(&children.len())
                        && children.iter().all(|c| {
                            matches!(
                                c.kind,
                                ExprKind::Call { .. }
                                    | ExprKind::Lambda { .. }
                                    | ExprKind::Ident(_)
                            )
                        })
                    {
                        for child in children {
                            if matches!(child.kind, ExprKind::Call { .. }) {
                                self.check_lambda_body(
                                    LambdaKind::Task,
                                    child,
                                    scope,
                                    ctx,
                                    state_names,
                                    effects,
                                );
                                continue;
                            }
                            if matches!(child.kind, ExprKind::Lambda { .. }) {
                                self.pending_lambda_kind = Some(LambdaKind::Task);
                            } else if matches!(child.kind, ExprKind::Ident(_)) {
                                self.check_named_callback(child, scope, effects, true);
                            }
                            self.check_expr(child, scope, ctx, state_names, effects);
                        }
                        continue;
                    }
                }
                self.diagnostics.push(Diagnostic::error("E0111","type",format!("parallel.{field} expects a literal list of 1 to {MAX_ACTIVE} calls or zero-argument functions"),arg.value.span).with_hint("For a dynamic list use parallel.map(items, (item) => process(item))."));
            }
            if pooled && callback == Some(idx) {
                if matches!(arg.value.kind, ExprKind::Lambda { .. }) {
                    self.pending_lambda_kind = Some(LambdaKind::Task);
                } else {
                    self.check_named_callback(&arg.value, scope, effects, true);
                }
            }
            self.check_expr(&arg.value, scope, ctx, state_names, effects);
        }
    }

    fn check_indirect_callback(&mut self, value: &Expr, effects: &mut BTreeMap<String, Span>) {
        let Some(original) = self.indirect_callbacks.get(&value.span) else {
            return;
        };
        if let Some(function) = self.functions.get(original) {
            for effect in &function.uses {
                effects.entry(effect.name.clone()).or_insert(value.span);
            }
        }
        let reference = Expr {
            kind: ExprKind::Ident(original.clone()),
            span: value.span,
        };
        if self.async_call_label(&reference).is_some() {
            self.diagnostics.push(Diagnostic::error(
                "E0305", "boundary",
                format!("Cannot preserve the asynchronous call to '{original}' through this function value"), value.span,
            ).with_hint("Use a direct call, an immutable 'let' alias, or pass the function directly to parallel.map."));
        }
    }

    fn check_named_callback(
        &mut self,
        expr: &Expr,
        scope: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
        task: bool,
    ) {
        let ExprKind::Ident(name) = &expr.kind else {
            return;
        };
        // Apply the original function's effects and async restrictions at the alias use site.
        let resolved = self.callback_aliases.get(&expr.span);
        let name = resolved.unwrap_or(name);
        if !self.current_view_methods.contains(name) {
            if resolved.is_none() && scope.contains(name) {
                return;
            }
            if let Some(callback) = self.functions.get(name) {
                for requirement in &callback.uses {
                    effects.entry(requirement.name.clone()).or_insert(expr.span);
                }
            }
        }
        if task {
            return;
        }
        self.lambda_stack.push(LambdaKind::Plain);
        let callee = Expr {
            kind: ExprKind::Ident(name.clone()),
            span: expr.span,
        };
        self.check_async_call_site(&callee, expr.span);
        self.lambda_stack.pop();
    }

    #[allow(clippy::too_many_arguments)]
    fn check_call(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        scope: &HashSet<String>,
        ctx: ContextKind,
        state_names: &HashSet<String>,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match &callee.kind {
            ExprKind::Ident(name) => {
                if self.async_info.binding_calls.contains(&callee.span) {
                    return;
                }
                let name = self.callback_aliases.get(&callee.span).unwrap_or(name);
                // Model constructor check
                if let Some(model) = self.models.get(name).cloned() {
                    self.check_model_constructor(&model, args, call_span);
                    return;
                }
                // View-local method call (shadows top-level fns of the same name)
                if !scope_shadows_fn(scope, name, &self.current_view_methods)
                    && self.current_view_methods.contains(name)
                {
                    if let Some(method) = self
                        .current_view_reactive
                        .as_ref()
                        .and_then(|(vn, _)| self.views.get(vn))
                        .and_then(|v| v.methods.iter().find(|m| m.name == *name))
                        .cloned()
                    {
                        self.check_call_arity_and_names(
                            &format!("View method '{}'", name),
                            &method.params,
                            args,
                            call_span,
                        );
                    }
                } else
                // Top-level function call
                if let Some(func) = self.functions.get(name).cloned() {
                    self.check_call_arity_and_names(
                        &format!("Function '{}'", name),
                        &func.params,
                        args,
                        call_span,
                    );
                    for eff in &func.uses {
                        effects.entry(eff.name.clone()).or_insert(call_span);
                    }
                    return;
                }
                // Calling a view method directly inside synchronous 'derived' or 'render' emits invalid `await`
                if let Some(sync_ctx) = self.sync_only_context {
                    if self.current_view_methods.contains(name) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0304",
                                "boundary",
                                format!(
                                    "Cannot call view action '{}' directly inside '{}' (view methods are async)",
                                    name, sync_ctx
                                ),
                                call_span,
                            )
                            .with_hint("Use a pure top-level 'fn' for computations, or invoke view methods inside 'on_mount' or an event handler like 'on_click: () => ...'."),
                        );
                    }
                }
                // Otherwise validate identifier exists (e.g. view method, builtin, lambda)
                self.check_expr(callee, scope, ctx, state_names, effects);
            }
            ExprKind::Field { object, field } => {
                if let Some((mangled, has_self)) =
                    self.async_info.impl_calls.get(&callee.span).cloned()
                {
                    if has_self {
                        self.check_expr(object, scope, ctx, state_names, effects);
                    }
                    if let Some(func) = self.functions.get(&mangled).cloned() {
                        let expected_params = if has_self && !func.params.is_empty() {
                            &func.params[1..]
                        } else {
                            &func.params[..]
                        };
                        let label = func.display_name();
                        self.check_call_arity_and_names(
                            &format!("Method '{label}'"),
                            expected_params,
                            args,
                            call_span,
                        );
                        for eff in &func.uses {
                            effects.entry(eff.name.clone()).or_insert(call_span);
                        }
                    }
                    return;
                }
                let locals = self.async_info.local_receivers.clone();
                if let Some(root) = object.module_name(&locals) {
                    // Capability calls: db.*, ui.*, net.*, fs.*, device.*, etc.
                    if root == "db" {
                        self.check_db_call(field, callee, args, call_span, ctx, effects);
                        return;
                    }
                    if root == "env" {
                        self.check_env_call(field, callee, args, call_span, ctx, effects);
                        return;
                    }
                    if root == "json" {
                        self.check_json_call(field, callee, args, call_span);
                        return;
                    }
                    if matches!(root.as_str(), "auth" | "ui" | "storage" | "device")
                        && !self.check_builtin_member(root, field, callee, Some(call_span))
                    {
                        return;
                    }
                    if root == "ui" {
                        effects.entry("ui".to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "clipboard" {
                        let (effect, count) = match field.as_str() {
                            "read_text" | "next_text" => ("clipboard.read", 0),
                            "write_text" => ("clipboard.write", 1),
                            _ => {
                                self.unknown_capability_method(
                                    root,
                                    field,
                                    &["read_text", "next_text", "write_text"],
                                    &[("read", "read_text"), ("write", "write_text")],
                                    callee,
                                );
                                return;
                            }
                        };
                        self.expect_arg_count(
                            &format!("clipboard.{field}"),
                            count,
                            args,
                            call_span,
                        );
                        if let [arg] = args {
                            if count == 1 && arg.name.as_deref().is_some_and(|n| n != "text") {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0102",
                                        "type",
                                        "Expected argument 'text' for clipboard.write_text",
                                        arg.span,
                                    )
                                    .with_hint("Use clipboard.write_text(text: value)."),
                                );
                            }
                        }
                        effects.entry(effect.to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "storage" {
                        effects
                            .entry("storage.local".to_string())
                            .or_insert(call_span);
                        return;
                    }
                    if root == "net" {
                        self.check_net_call(field, callee, args, call_span, ctx, effects);
                        return;
                    }
                    if root == "ai" {
                        self.check_ai_call(field, callee, args, call_span, ctx, effects);
                        return;
                    }
                    if root == "queue" {
                        self.check_queue_call(field, callee, args, call_span, effects);
                        return;
                    }
                    if root == "email" {
                        self.check_email_call(field, callee, args, call_span, ctx, effects);
                        return;
                    }
                    if root == "crypto" {
                        self.check_crypto_call(field, callee, args, call_span, effects);
                        return;
                    }
                    if let Some(functions) = crate::numeric::namespace(root) {
                        if !scope.contains(root) {
                            self.check_numeric_call(
                                root, field, functions, callee, args, call_span,
                            );
                            return;
                        }
                        // The method is a local function in generated code, so the
                        // namespace of the same name cannot be reached from this view.
                        if self.current_view_methods.contains(root)
                            && functions.iter().any(|f| f.name == *field)
                        {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0036",
                                    "syntax",
                                    format!(
                                        "View method '{root}' hides the built-in '{root}' namespace, so '{root}.{field}' cannot be called here"
                                    ),
                                    object.span,
                                )
                                .with_hint(format!(
                                    "Rename the view method (for example '{root}_step') to keep '{root}.*' available in this view."
                                )),
                            );
                            return;
                        }
                    }
                    if root == "fs" {
                        let valid_fs = &["read_text", "write_text", "exists", "delete"];
                        if !valid_fs.contains(&field.as_str()) {
                            self.unknown_capability_method(
                                "fs",
                                field,
                                valid_fs,
                                &[
                                    ("read", "read_text"),
                                    ("readFile", "read_text"),
                                    ("write", "write_text"),
                                    ("writeFile", "write_text"),
                                    ("remove", "delete"),
                                    ("unlink", "delete"),
                                ],
                                callee,
                            );
                            return;
                        }
                        let eff = if field == "read_text" || field == "exists" {
                            "fs.read"
                        } else {
                            "fs.write"
                        };
                        effects.entry(eff.to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "device" {
                        effects
                            .entry(format!("device.{}", field))
                            .or_insert(call_span);
                        return;
                    }
                    if root == "log" {
                        let valid_log = &["info", "warn", "error"];
                        if !valid_log.contains(&field.as_str()) {
                            self.unknown_capability_method(
                                "log",
                                field,
                                valid_log,
                                &[("debug", "info"), ("warning", "warn"), ("err", "error")],
                                callee,
                            );
                            return;
                        }
                        effects.entry("log".to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "rand" {
                        let valid_rand = &["int", "float", "bool", "uuid", "pick"];
                        if !valid_rand.contains(&field.as_str()) {
                            self.unknown_capability_method(
                                "rand",
                                field,
                                valid_rand,
                                &[("random", "float"), ("choice", "pick"), ("sample", "pick")],
                                callee,
                            );
                            return;
                        }
                        effects.entry("rand".to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "realtime" {
                        let valid_rt = &["publish", "presence"];
                        if !valid_rt.contains(&field.as_str()) {
                            self.unknown_capability_method(
                                "realtime",
                                field,
                                valid_rt,
                                &[
                                    ("send", "publish"),
                                    ("broadcast", "publish"),
                                    ("count", "presence"),
                                ],
                                callee,
                            );
                            return;
                        }
                        let expected = if field == "publish" { 2 } else { 1 };
                        self.expect_arg_count(
                            &format!("realtime.{}", field),
                            expected,
                            args,
                            call_span,
                        );
                        effects.entry("net".to_string()).or_insert(call_span);
                        return;
                    }
                    if root == "http" {
                        if self.client_realm {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0301",
                                    "boundary",
                                    format!("Server-only 'http.{}' cannot be used inside a client view", field),
                                    call_span,
                                )
                                .with_hint("Use 'http.*' inside a 'service', '@middleware', '@before', '@after', or '@on_error' handler."),
                            );
                            return;
                        }
                        let valid_http = &[
                            "header",
                            "cookie",
                            "method",
                            "path",
                            "ip",
                            "ctx",
                            "set_ctx",
                            "set_response_header",
                            "set_cookie",
                            "mock_header",
                            "mock_clear",
                            "set_header",
                            "clear",
                        ];
                        if !valid_http.contains(&field.as_str()) {
                            self.unknown_capability_method(
                                "http",
                                field,
                                valid_http,
                                &[
                                    ("get_header", "header"),
                                    ("headers", "header"),
                                    ("get_ctx", "ctx"),
                                    ("response_header", "set_response_header"),
                                ],
                                callee,
                            );
                            return;
                        }
                        if matches!(
                            field.as_str(),
                            "set_header" | "clear" | "mock_header" | "mock_clear"
                        ) && ctx != ContextKind::Test
                        {
                            let hint = if field == "set_header" {
                                "To set an outgoing HTTP response header in middleware or services, use 'http.set_response_header(name, value)'. Use 'http.mock_header' / 'http.set_header' inside inline tests to mock incoming request headers."
                            } else {
                                "Use 'http.mock_header' / 'http.mock_clear' inside inline tests to mock incoming request headers."
                            };
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0114",
                                    "semantic",
                                    format!(
                                        "'http.{}' is only allowed inside 'test' blocks",
                                        field
                                    ),
                                    call_span,
                                )
                                .with_hint(hint),
                            );
                        }
                        return;
                    }
                    if root == "auth" {
                        match field.as_str() {
                            "issue_token" | "verify_token" | "hash_password"
                            | "verify_password" | "hmac_sha256" | "timing_safe_eq" => {
                                effects.entry("secrets".to_string()).or_insert(call_span);
                            }
                            "act_as" | "clear" => {
                                if ctx != ContextKind::Test {
                                    effects.entry("secrets".to_string()).or_insert(call_span);
                                }
                            }
                            _ => {
                                effects.entry("auth.user".to_string()).or_insert(call_span);
                            }
                        }
                        return;
                    }
                    if root == "time" {
                        let valid_time = &["wait", "now", "iso"];
                        if !valid_time.contains(&field.as_str()) {
                            self.unknown_capability_method(
                                "time",
                                field,
                                valid_time,
                                &[("sleep", "wait"), ("delay", "wait")],
                                callee,
                            );
                            return;
                        }
                        if field == "wait" {
                            if let Some(sync_ctx) = self.sync_only_context {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0304",
                                        "boundary",
                                        format!("Cannot call async 'time.{}' directly inside '{}'", field, sync_ctx),
                                        call_span,
                                    )
                                    .with_hint("Use 'time.wait(ms)' inside 'on_mount', a view method ('fn'), or an event handler lambda."),
                                );
                            }
                        }
                        effects.entry("time".to_string()).or_insert(call_span);
                        return;
                    }

                    // Enum variant constructor, Enum.values(), or Enum.parse(text)
                    if let Some(ed) = self.enums.get(root).cloned() {
                        if field == "values" {
                            if !args.is_empty() {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0102",
                                        "type",
                                        format!(
                                            "'{}.values()' expects 0 arguments, got {}",
                                            ed.name,
                                            args.len()
                                        ),
                                        call_span,
                                    )
                                    .with_hint(format!(
                                        "Call '{}.values()' with no arguments.",
                                        ed.name
                                    )),
                                );
                            }
                            return;
                        }
                        if field == "parse" {
                            for arg in args {
                                self.check_expr(&arg.value, scope, ctx, state_names, effects);
                            }
                            if ed.variants.iter().any(|v| v.payload.is_some()) {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0122",
                                        "type",
                                        format!(
                                            "'{}.parse()' is only available on unit enums (without payload variants)",
                                            ed.name
                                        ),
                                        call_span,
                                    )
                                    .with_hint("Use json.decode or a match block for enums that carry payloads."),
                                );
                            } else if args.len() != 1 {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0102",
                                        "type",
                                        format!(
                                            "'{}.parse()' expects 1 argument (String), got {}",
                                            ed.name,
                                            args.len()
                                        ),
                                        call_span,
                                    )
                                    .with_hint(format!(
                                        "Call '{}.parse(text)' with a String value.",
                                        ed.name
                                    )),
                                );
                            }
                            return;
                        }
                        if let Some(ev) = ed.variants.iter().find(|v| v.name == *field) {
                            if ev.payload.is_none() {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0122",
                                        "type",
                                        format!(
                                            "Unit enum variant '{}.{}' takes no payload arguments",
                                            ed.name, ev.name
                                        ),
                                        call_span,
                                    )
                                    .with_hint(format!(
                                        "Use '{}.{}' without parentheses.",
                                        ed.name, ev.name
                                    )),
                                );
                            } else if args.len() != 1 {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0122",
                                        "type",
                                        format!(
                                            "Enum variant '{}.{}' expects 1 payload argument, got {}",
                                            ed.name,
                                            ev.name,
                                            args.len()
                                        ),
                                        call_span,
                                    )
                                    .with_hint(format!(
                                        "Pass exactly 1 value: '{}.{}(value)'.",
                                        ed.name, ev.name
                                    )),
                                );
                            }
                        } else {
                            let vnames: Vec<String> =
                                ed.variants.iter().map(|v| v.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0121",
                                "semantic",
                                format!("Enum '{}' has no variant '{}'", ed.name, field),
                                callee.span,
                            );
                            if let Some(best) = closest_match(field, &vnames) {
                                let replacement = format!("{}.{}", ed.name, best);
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", replacement))
                                    .with_fix(
                                        format!("Replace with '{}'", replacement),
                                        callee.span,
                                        replacement,
                                    );
                            } else {
                                diag = diag.with_hint(format!(
                                    "Valid variants for '{}' are: {}.",
                                    ed.name,
                                    vnames.join(", ")
                                ));
                            }
                            self.diagnostics.push(diag);
                        }
                        return;
                    }

                    // Service RPC call: Tasks.create(...)
                    if let Some(service) = self.services.get(root).cloned() {
                        if let Some(sync_ctx) = self.sync_only_context {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0304",
                                    "boundary",
                                    format!(
                                        "Cannot call backend service '{}.{}' directly inside '{}'",
                                        service.name, field, sync_ctx
                                    ),
                                    call_span,
                                )
                                .with_hint("RPC service calls are asynchronous; call them in 'on_mount', a view method ('fn'), or an event handler lambda like 'on_click: () => ...'."),
                            );
                        }
                        if let Some(method) = service.methods.iter().find(|m| m.name == *field) {
                            self.check_call_arity_and_names(
                                &format!("Service method '{}.{}'", service.name, method.name),
                                &method.params,
                                args,
                                call_span,
                            );
                            // Calling a backend service from a view crosses the network boundary => requires 'net'
                            if ctx == ContextKind::View {
                                effects.entry("net".to_string()).or_insert(call_span);
                            } else if ctx == ContextKind::ServiceMethod {
                                // Direct server-to-server call propagates callee effects
                                for eff in &method.uses {
                                    effects.entry(eff.name.clone()).or_insert(call_span);
                                }
                            }
                        } else {
                            let method_names: Vec<String> =
                                service.methods.iter().map(|m| m.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0103",
                                "semantic",
                                format!("Service '{}' has no method '{}'", service.name, field),
                                callee.span,
                            );
                            if let Some(best) = closest_match(field, &method_names) {
                                let replacement = format!("{}.{}", service.name, best);
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", replacement))
                                    .with_fix(
                                        format!("Replace with '{}'", replacement),
                                        callee.span,
                                        replacement,
                                    );
                            }
                            self.diagnostics.push(diag);
                        }
                        return;
                    }
                }
                // Check nested device.<cap>.<method>()
                if let ExprKind::Field {
                    object: inner_obj,
                    field: cap,
                } = &object.kind
                {
                    if let Some(root) = inner_obj.module_name(&locals) {
                        if root == "device" {
                            let valid_methods: Option<&[&str]> = match cap.as_str() {
                                "haptics" => Some(&["impact"]),
                                "camera" => Some(&["capture"]),
                                "gps" => Some(&["current"]),
                                "biometrics" => Some(&["authenticate"]),
                                "push" => Some(&["request_permission"]),
                                _ => None,
                            };
                            if let Some(methods) = valid_methods {
                                if !methods.contains(&field.as_str()) {
                                    self.unknown_capability_method(
                                        &format!("device.{}", cap),
                                        field,
                                        methods,
                                        &[
                                            ("vibrate", "impact"),
                                            ("take_photo", "capture"),
                                            ("photo", "capture"),
                                            ("location", "current"),
                                            ("get", "current"),
                                            ("auth", "authenticate"),
                                            ("verify", "authenticate"),
                                            ("permission", "request_permission"),
                                            ("register", "request_permission"),
                                        ],
                                        callee,
                                    );
                                    return;
                                }
                                let is_async_dev = cap != "haptics";
                                if is_async_dev {
                                    if let Some(sync_ctx) = self.sync_only_context {
                                        self.diagnostics.push(
                                            Diagnostic::error(
                                                "E0304",
                                                "boundary",
                                                format!(
                                                    "Cannot call async 'device.{}.{}' directly inside '{}'",
                                                    cap, field, sync_ctx
                                                ),
                                                call_span,
                                            )
                                            .with_hint("Call async device APIs inside 'on_mount', a view method ('fn'), or an event handler lambda."),
                                        );
                                    }
                                }
                            } else {
                                let valid_caps =
                                    &["haptics", "camera", "gps", "biometrics", "push"];
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0114",
                                        "semantic",
                                        format!("Unknown device capability 'device.{}'", cap),
                                        call_span,
                                    )
                                    .with_hint(format!(
                                        "Valid device capabilities: {}.",
                                        valid_caps.join(", ")
                                    )),
                                );
                                return;
                            }
                            effects
                                .entry(format!("device.{}", cap))
                                .or_insert(call_span);
                            return;
                        }
                    }
                }
                self.check_expr(object, scope, ctx, state_names, effects);
            }
            _ => {
                self.check_expr(callee, scope, ctx, state_names, effects);
            }
        }
        let _ = self.source;
    }

    /// Named arguments must name declared parameters exactly once (`E0102`).
    fn check_call_arity_and_names(
        &mut self,
        label: &str,
        params: &[Param],
        args: &[CallArg],
        call_span: Span,
    ) {
        let named_ok = self.check_named_args(label, params, args);
        let min_arity = params.iter().filter(|p| p.default.is_none()).count();
        let max_arity = params.len();
        let signature = if params.is_empty() {
            "It takes no values: call it with ().".to_owned()
        } else {
            let list: Vec<String> = params
                .iter()
                .map(|p| {
                    let optional = if p.default.is_some() {
                        " (optional)"
                    } else {
                        ""
                    };
                    format!("{}: {}{optional}", p.name, p.ty.display())
                })
                .collect();
            format!("It takes {}.", list.join(", "))
        };
        let has_named = args.iter().any(|a| a.name.is_some());
        if has_named {
            if !named_ok {
                return;
            }
            if args.len() > max_arity {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0102",
                        "type",
                        if min_arity == max_arity {
                            format!(
                                "{} expects {} argument(s), got {}",
                                label,
                                max_arity,
                                args.len()
                            )
                        } else {
                            format!(
                                "{} expects {}..={} argument(s), got {}",
                                label,
                                min_arity,
                                max_arity,
                                args.len()
                            )
                        },
                        call_span,
                    )
                    .with_hint(signature.clone()),
                );
                return;
            }
            let mut provided = HashSet::new();
            for (idx, arg) in args.iter().enumerate() {
                if let Some(n) = &arg.name {
                    provided.insert(n.as_str());
                } else if let Some(p) = params.get(idx) {
                    provided.insert(p.name.as_str());
                }
            }
            let missing_req: Vec<&str> = params
                .iter()
                .filter(|p| p.default.is_none() && !provided.contains(p.name.as_str()))
                .map(|p| p.name.as_str())
                .collect();
            if !missing_req.is_empty() {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0102",
                        "type",
                        format!(
                            "{} is missing required argument(s): {}",
                            label,
                            missing_req.join(", ")
                        ),
                        call_span,
                    )
                    .with_hint(format!("Provide {}.", missing_req.join(", "))),
                );
            }
        } else if args.len() < min_arity || args.len() > max_arity {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0102",
                    "type",
                    if min_arity == max_arity {
                        format!(
                            "{} expects {} argument(s), got {}",
                            label,
                            max_arity,
                            args.len()
                        )
                    } else {
                        format!(
                            "{} expects {}..={} argument(s), got {}",
                            label,
                            min_arity,
                            max_arity,
                            args.len()
                        )
                    },
                    call_span,
                )
                .with_hint(signature),
            );
        }
    }

    fn check_named_args(&mut self, label: &str, params: &[Param], args: &[CallArg]) -> bool {
        let pnames: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
        let mut filled: HashSet<String> = HashSet::new();
        let has_named = args.iter().any(|a| a.name.is_some());
        if !has_named {
            return true;
        }
        let mut ok = true;
        for (idx, arg) in args.iter().enumerate() {
            let target = match &arg.name {
                Some(n) => {
                    if !pnames.contains(n) {
                        ok = false;
                        let nspan = arg.name_span.unwrap_or(arg.span);
                        let mut diag = Diagnostic::error(
                            "E0102",
                            "type",
                            format!("{} has no parameter '{}'", label, n),
                            nspan,
                        );
                        if let Some(best) = closest_match(n, &pnames) {
                            diag = diag
                                .with_hint(format!("Did you mean '{}'?", best))
                                .with_fix(format!("Replace with '{}'", best), nspan, best);
                        } else {
                            diag = diag.with_hint(format!("Parameters: {}.", pnames.join(", ")));
                        }
                        self.diagnostics.push(diag);
                        continue;
                    }
                    n.clone()
                }
                None => match pnames.get(idx) {
                    Some(p) => p.clone(),
                    None => continue,
                },
            };
            if !filled.insert(target.clone()) {
                ok = false;
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0102",
                        "type",
                        format!("{} receives argument '{}' more than once", label, target),
                        arg.name_span.unwrap_or(arg.span),
                    )
                    .with_hint("Pass each parameter exactly once (positionally or by name)."),
                );
            }
        }
        ok
    }

    /// Reports awaited calls in places that must stay synchronous:
    /// `db.transaction` callbacks (`E0306`), non-handler lambdas (`E0305`) and sync-only
    /// contexts such as `derived`, `render`, state initializers and model defaults (`E0304`).
    fn check_async_call_site(&mut self, callee: &Expr, call_span: Span) {
        let Some((label, already_reported_in_sync_ctx)) = self.async_call_label(callee) else {
            return;
        };
        if self.tx_depth > 0 {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0306",
                    "boundary",
                    format!("Cannot call async '{}' inside a 'db.transaction' callback", label),
                    call_span,
                )
                .with_hint("Transactions must be synchronous to stay ACID: do 'time.wait', 'net.*', extern and other async calls before or after 'db.transaction', then pass the results in."),
            );
            return;
        }
        if self.lambda_stack.last() == Some(&LambdaKind::Plain) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0305",
                    "boundary",
                    format!("Cannot call async '{}' inside a non-handler lambda", label),
                    call_span,
                )
                .with_hint("List callbacks are synchronous. Use a 'for' loop for sequential work or parallel.map(items, (item) => process(item)) on the server or console."),
            );
            return;
        }
        if let Some(sync_ctx) = self.sync_only_context {
            if !already_reported_in_sync_ctx {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0304",
                        "boundary",
                        format!("Cannot call async '{}' directly inside '{}'", label, sync_ctx),
                        call_span,
                    )
                    .with_hint("Call it inside 'on_mount', a view method ('fn'), or an event handler lambda like 'on_click: () => ...', and store the result in 'state'."),
                );
            }
        }
    }

    /// Returns `(label, has_dedicated_E0304)` when `callee(...)` is awaited in generated code.
    fn async_call_label(&self, callee: &Expr) -> Option<(String, bool)> {
        if self
            .async_info
            .task_ops
            .get(&callee.span)
            .is_some_and(|x| x.is_async())
        {
            return Some(("concurrent operation".into(), false));
        }
        if self
            .async_info
            .local_is_async(callee.span, self.client_realm)
        {
            return Some(("local lambda".into(), false));
        }
        if self.async_info.binding_calls.contains(&callee.span) {
            return None;
        }
        if let Some((mangled, _)) = self.async_info.impl_calls.get(&callee.span) {
            let func = self.functions.get(mangled)?;
            if self.async_info.async_fns.contains(mangled)
                || (self.client_realm && self.async_info.client_async_fns.contains(mangled))
            {
                return Some((func.display_name(), false));
            }
            return None;
        }
        match &callee.kind {
            ExprKind::Field { object, field } => {
                let root = object.module_name(&self.async_info.local_receivers)?;
                if root == "parallel" && self.async_info.task_calls.contains(&callee.span) {
                    return Some((format!("parallel.{field}"), false));
                }
                if self.async_info.clipboard_calls.contains(&callee.span) {
                    return Some((format!("clipboard.{field}"), false));
                }
                if root == "time" && field == "wait" {
                    return Some(("time.wait".to_string(), true));
                }
                if root == "net" && (field == "get" || field == "post" || field == "dns") {
                    return Some((format!("net.{}", field), false));
                }
                if root == "realtime" && (field == "publish" || field == "presence") {
                    return Some((format!("realtime.{}", field), false));
                }
                if root == "ai"
                    && matches!(field.as_str(), "complete" | "stream" | "extract" | "embed")
                {
                    return Some((format!("ai.{}", field), false));
                }
                if root == "queue" && field == "drain" {
                    return Some(("queue.drain".to_string(), false));
                }
                if root == "email" && field == "send" {
                    return Some(("email.send".to_string(), false));
                }
                if self.services.contains_key(root) {
                    let key = format!("{}.{}", root, field);
                    if self.client_realm || self.async_info.async_methods.contains(&key) {
                        return Some((key, true));
                    }
                }
                None
            }
            ExprKind::Ident(name) => {
                let name = self.callback_aliases.get(&callee.span).unwrap_or(name);
                if self.models.contains_key(name) {
                    return None;
                }
                if self.current_view_methods.contains(name) {
                    return Some((name.clone(), true));
                }
                let func = self.functions.get(name)?;
                if func.extern_from.is_some() {
                    return Some((format!("extern fn {}", name), false));
                }
                if self.async_info.async_fns.contains(name)
                    || (self.client_realm && self.async_info.client_async_fns.contains(name))
                {
                    return Some((name.clone(), false));
                }
                None
            }
            _ => None,
        }
    }

    fn test_only(&mut self, api: &str, ctx: ContextKind, span: Span) {
        if ctx != ContextKind::Test {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0307",
                    "boundary",
                    format!("'{}' is test-only and can only be called inside a 'test' block", api),
                    span,
                )
                .with_hint("Move this call into a 'test \"...\" { ... }' block; production code cannot fake the environment."),
            );
        }
    }

    /// Check `module.member` against the members of a built-in module. `call` is the span of the
    /// whole call when the member is called.
    fn check_builtin_member(
        &mut self,
        module: &str,
        member: &str,
        expr: &Expr,
        call: Option<Span>,
    ) -> bool {
        let members = crate::symbols::builtin_members(module);
        let Some((_, kind, detail)) = members.iter().find(|(name, ..)| *name == member) else {
            let names: Vec<&str> = members.iter().map(|(name, ..)| *name).collect();
            let aliases: &[(&str, &str)] = match module {
                "auth" => &[
                    ("sign_token", "issue_token"),
                    ("compare", "timing_safe_eq"),
                    ("current_user", "user"),
                    ("is_admin", "admin"),
                ],
                "ui" => &[
                    ("alert", "toast"),
                    ("notify", "toast"),
                    ("go", "navigate"),
                    ("redirect", "navigate"),
                ],
                "storage" => &[("delete", "remove"), ("put", "set")],
                _ => &[],
            };
            self.unknown_capability_method(module, member, &names, aliases, expr);
            return false;
        };
        let Some(call) = call else { return true };
        let value = format!("{module}.{member}");
        match *kind {
            "property" => self.diagnostics.push(
                Diagnostic::error(
                    "E0114",
                    "type",
                    format!("'{value}' is a value, not a function"),
                    call,
                )
                .with_hint(format!("Write '{value}' without parentheses."))
                .with_fix(format!("Replace with '{value}'"), call, value),
            ),
            "module" => self.diagnostics.push(
                Diagnostic::error(
                    "E0114",
                    "type",
                    format!("'{value}' is not a function"),
                    call,
                )
                .with_hint(format!("Call its method: {detail}.")),
            ),
            _ => return true,
        }
        false
    }

    fn unknown_capability_method(
        &mut self,
        ns: &str,
        method: &str,
        valid: &[&str],
        aliases: &[(&str, &str)],
        callee: &Expr,
    ) {
        let mspan = Span::new(
            callee
                .span
                .end
                .saturating_sub(method.len())
                .max(callee.span.start),
            callee.span.end,
        );
        let mut diag = Diagnostic::error(
            "E0114",
            "type",
            format!("Unknown method '{}.{}'", ns, method),
            mspan,
        );
        let candidates: Vec<String> = valid.iter().map(|s| s.to_string()).collect();
        let best = aliases
            .iter()
            .find(|(from, _)| *from == method)
            .map(|(_, to)| to.to_string())
            .or_else(|| closest_match(method, &candidates));
        if let Some(best) = best {
            diag = diag
                .with_hint(format!("Did you mean '{}.{}'?", ns, best))
                .with_fix(format!("Replace with '{}'", best), mspan, best);
        } else {
            diag = diag.with_hint(format!("Available '{}' methods: {}.", ns, valid.join(", ")));
        }
        self.diagnostics.push(diag);
    }

    fn expect_arg_count(
        &mut self,
        api: &str,
        expected: usize,
        args: &[CallArg],
        span: Span,
    ) -> bool {
        if args.len() != expected {
            self.diagnostics.push(Diagnostic::error(
                "E0102",
                "type",
                format!(
                    "'{}' expects {} argument(s), got {}",
                    api,
                    expected,
                    args.len()
                ),
                span,
            ));
            return false;
        }
        true
    }

    /// Validates the literal projection/model argument of `db.sql` (`E0119`) without
    /// requiring a primary-key `id: String` field, so read-only analytics/aggregate DTOs work cleanly.
    fn check_db_sql_model(&mut self, api: &str, args: &[CallArg]) -> Option<ModelDecl> {
        let arg0 = args.first()?;
        let ExprKind::Str(table) = &arg0.value.kind else {
            let mut diag = Diagnostic::error(
                    "E0119",
                    "type",
                    format!("'{}' requires a string literal model name as its first argument", api),
                    arg0.value.span,
                )
                .with_hint("Write the model name inline, e.g. db.sql(\"Summary\", \"SELECT ...\"); projections are checked at compile time.");
            // db.all(Task): the name of a model, without its quotes.
            if let ExprKind::Ident(name) = &arg0.value.kind {
                if self.models.contains_key(name) {
                    let quoted = format!("\"{name}\"");
                    diag = diag.with_fix(format!("Write {quoted}"), arg0.value.span, quoted);
                }
            }
            self.diagnostics.push(diag);
            return None;
        };
        if let Some(model) = self.models.get(table).cloned() {
            return Some(model);
        }
        let candidates: Vec<String> = self.models.keys().cloned().collect();
        let mut diag = Diagnostic::error(
            "E0116",
            "type",
            format!("Unknown model '{}' passed to '{}'", table, api),
            arg0.value.span,
        );
        if let Some(best) = closest_match(table, &candidates) {
            diag = diag
                .with_hint(format!("Did you mean '{}'?", best))
                .with_fix(
                    format!("Replace with '{}'", best),
                    arg0.value.span,
                    format!("\"{}\"", best),
                );
        } else {
            diag = diag.with_hint(format!(
                "Declare `model {table} {{ ... }}` for this projection."
            ));
        }
        self.diagnostics.push(diag);
        None
    }

    /// Validates the literal table/model argument of `db.*` (`E0119`) and that the model is
    /// database-backed (`E0116`). Returns the model when it is known.
    fn check_db_table(&mut self, api: &str, args: &[CallArg]) -> Option<ModelDecl> {
        let arg0 = args.first()?;
        let ExprKind::Str(table) = &arg0.value.kind else {
            let mut diag = Diagnostic::error(
                    "E0119",
                    "type",
                    format!("'{}' requires a string literal model name as its first argument", api),
                    arg0.value.span,
                )
                .with_hint("Write the model name inline, e.g. db.all(\"Task\"); tables are resolved at compile time.");
            // db.all(Task): the name of a model, without its quotes.
            if let ExprKind::Ident(name) = &arg0.value.kind {
                if self.models.contains_key(name) {
                    let quoted = format!("\"{name}\"");
                    diag = diag.with_fix(format!("Write {quoted}"), arg0.value.span, quoted);
                }
            }
            self.diagnostics.push(diag);
            return None;
        };
        let model = self.models.get(table).cloned()?;
        let id_field = model.fields.iter().find(|f| f.name == "id");
        let valid_id = id_field.is_some_and(|f| matches!(f.ty.name.as_str(), "String" | "Id"));
        if !valid_id {
            let mut diag = Diagnostic::error(
                "E0116",
                "type",
                match id_field {
                    Some(f) => format!(
                        "Model '{}' is used with '{}' but its 'id' field has type '{}' (expected 'String')",
                        model.name,
                        api,
                        f.ty.display()
                    ),
                    None => format!(
                        "Model '{}' is used with '{}' but does not declare an 'id' field",
                        model.name, api
                    ),
                },
                arg0.value.span,
            )
            .with_hint(format!(
                "Database-backed models need a primary key: add 'id: String' to model '{}'.",
                model.name
            ));
            if id_field.is_none() {
                if let Some(first) = model.fields.first() {
                    diag = diag.with_fix(
                        "Add 'id: String' field",
                        Span::new(first.span.start, first.span.start),
                        "id: String\n  ",
                    );
                }
            }
            self.diagnostics.push(diag);
        }
        Some(model)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_db_call(
        &mut self,
        method: &str,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        ctx: ContextKind,
        effects: &mut BTreeMap<String, Span>,
    ) {
        if !DB_METHODS.contains(&method) {
            self.unknown_capability_method(
                "db",
                method,
                &DB_METHODS[..DB_METHODS.len() - 1],
                &[
                    ("get", "find"),
                    ("query", "where"),
                    ("filter", "where"),
                    ("select", "where"),
                    ("one", "first"),
                    ("save", "upsert"),
                    ("put", "upsert"),
                    ("set", "upsert"),
                    ("create", "insert"),
                    ("add", "insert"),
                    ("remove", "delete"),
                    ("list", "all"),
                    ("tx", "transaction"),
                ],
                callee,
            );
            return;
        }
        let eff = match method {
            "all" | "find" | "exists" | "where" | "first" | "count" | "search" | "children"
            | "parent" | "sql" => "db.read",
            _ => "db.write",
        };
        effects.entry(eff.to_string()).or_insert(call_span);
        let api = format!("db.{}", method);
        match method {
            "sql" => {
                if args.len() < 2 || args.len() > 3 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0102",
                            "type",
                            format!(
                                "'db.sql' expects 2 or 3 arguments (model, sql, params?), got {}",
                                args.len()
                            ),
                            call_span,
                        )
                        .with_hint("Write: db.sql(\"Model\", \"SELECT * FROM \\\"Model\\\" WHERE score > ?\", [10])"),
                    );
                    return;
                }
                self.check_db_sql_model(&api, args);
                if let ExprKind::Str(raw_sql) = &args[1].value.kind {
                    let first_kw = raw_sql
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_ascii_uppercase();
                    if matches!(
                        first_kw.as_str(),
                        "INSERT" | "UPDATE" | "DELETE" | "DROP" | "ALTER" | "TRUNCATE" | "CREATE"
                    ) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0305",
                                "capability",
                                format!(
                                    "'db.sql' is read-only and cannot run '{}' statements",
                                    first_kw
                                ),
                                args[1].value.span,
                            )
                            .with_hint("Use 'db.exec(sql, params)' with 'uses [db.write]' for mutating SQL statements."),
                        );
                    }
                }
            }
            "exec" => {
                if args.is_empty() || args.len() > 2 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0102",
                            "type",
                            format!(
                                "'db.exec' expects 1 or 2 arguments (sql, params?), got {}",
                                args.len()
                            ),
                            call_span,
                        )
                        .with_hint("Write: db.exec(\"UPDATE \\\"Model\\\" SET views = views + 1 WHERE id = ?\", [id])"),
                    );
                }
            }
            "reset" => {
                self.test_only("db.reset", ctx, call_span);
                self.expect_arg_count(&api, 0, args, call_span);
            }
            "transaction" => {
                let ok = args.len() == 1
                    && matches!(&args[0].value.kind, ExprKind::Lambda { params, .. } if params.is_empty());
                if !ok {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0405",
                            "control-flow",
                            "'db.transaction' expects exactly one zero-argument lambda returning Result",
                            call_span,
                        )
                        .with_hint("Write: db.transaction(() => { ...; ok(value) }) — return 'err(...)' or use '?' to roll back."),
                    );
                }
            }
            "where" | "first" | "count" | "delete_where" => {
                if args.is_empty() {
                    self.expect_arg_count(&api, 1, args, call_span);
                    return;
                }
                let model = self.check_db_table(&api, args);
                let mut seen: HashSet<String> = HashSet::new();
                for arg in &args[1..] {
                    let Some(fname) = &arg.name else {
                        self.diagnostics.push(
                            Diagnostic::error(
                                "E0102",
                                "type",
                                format!("'{}' filters must be named arguments", api),
                                arg.span,
                            )
                            .with_hint(format!(
                                "Write equality filters as 'field: value', e.g. {}(\"Model\", status: \"open\").",
                                api
                            )),
                        );
                        continue;
                    };
                    let fspan = arg.name_span.unwrap_or(arg.span);
                    if !seen.insert(fname.clone()) {
                        self.diagnostics.push(Diagnostic::error(
                            "E0102",
                            "type",
                            format!("'{}' option '{}' is given more than once", api, fname),
                            fspan,
                        ));
                    }
                    let Some(model) = &model else { continue };
                    // Query modifiers: order_by, limit, offset
                    if matches!(fname.as_str(), "order_by" | "limit" | "offset")
                        && !model.fields.iter().any(|f| f.name == *fname)
                    {
                        if method == "count" || method == "delete_where" {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0102",
                                    "type",
                                    format!("'{}' does not support query option '{}'", api, fname),
                                    fspan,
                                )
                                .with_hint("Use 'order_by', 'limit', and 'offset' with 'db.where' (or 'order_by' with 'db.first')."),
                            );
                            continue;
                        }
                        if method == "first" && matches!(fname.as_str(), "limit" | "offset") {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0102",
                                    "type",
                                    format!("'db.first' does not support '{}' (it always returns at most 1 row)", fname),
                                    fspan,
                                )
                                .with_hint("Use 'db.where' with 'limit' / 'offset' for paginated lists."),
                            );
                            continue;
                        }
                        if fname == "order_by" {
                            if let ExprKind::Str(raw_ord) = &arg.value.kind {
                                let col = raw_ord.strip_prefix('-').unwrap_or(raw_ord);
                                match model.fields.iter().find(|f| f.name == col) {
                                    None => {
                                        let names: Vec<String> =
                                            model.fields.iter().map(|f| f.name.clone()).collect();
                                        let mut diag = Diagnostic::error(
                                            "E0117",
                                            "type",
                                            format!(
                                                "Model '{}' has no field '{}' for 'order_by'",
                                                model.name, col
                                            ),
                                            arg.value.span,
                                        );
                                        if let Some(best) = closest_match(col, &names) {
                                            let prefix =
                                                if raw_ord.starts_with('-') { "-" } else { "" };
                                            let repl = format!("\"{}{}\"", prefix, best);
                                            diag = diag
                                                .with_hint(format!(
                                                    "Did you mean 'order_by: {}'?",
                                                    repl
                                                ))
                                                .with_fix(
                                                    format!("Replace with {}", repl),
                                                    arg.value.span,
                                                    repl,
                                                );
                                        } else {
                                            diag = diag.with_hint(format!(
                                                "Fields on '{}': {} (prefix with '-' for descending).",
                                                model.name,
                                                names.join(", ")
                                            ));
                                        }
                                        self.diagnostics.push(diag);
                                    }
                                    Some(f) if !is_scalar_filter_type(&f.ty, &self.enums) => {
                                        self.diagnostics.push(
                                            Diagnostic::error(
                                                "E0118",
                                                "type",
                                                format!(
                                                    "Cannot order by non-scalar field '{}.{}' of type '{}'",
                                                    model.name,
                                                    col,
                                                    f.ty.display()
                                                ),
                                                arg.value.span,
                                            )
                                            .with_hint("order_by supports String, Id, Int, Float, Bool, unit enums, and Option of those."),
                                        );
                                    }
                                    Some(_) => {}
                                }
                            }
                        }
                        continue;
                    }

                    let (base_field, op) = parse_db_filter_key(fname, &model.fields);
                    match model.fields.iter().find(|f| f.name == base_field) {
                        None => {
                            let names: Vec<String> =
                                model.fields.iter().map(|f| f.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0117",
                                "type",
                                format!(
                                    "Model '{}' has no field '{}' to filter on",
                                    model.name, base_field
                                ),
                                fspan,
                            );
                            if let Some(best) = closest_match(base_field, &names) {
                                let repl = format!("{}{}", best, op.suffix());
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", repl))
                                    .with_fix(format!("Replace with '{}'", repl), fspan, repl);
                            } else {
                                diag = diag.with_hint(format!(
                                    "Fields on '{}': {}. Supported suffixes: _gt, _gte, _lt, _lte, _ne, _contains, _in.",
                                    model.name,
                                    names.join(", ")
                                ));
                            }
                            self.diagnostics.push(diag);
                        }
                        Some(f) => {
                            if !is_scalar_filter_type(&f.ty, &self.enums) {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        "E0118",
                                        "type",
                                        format!(
                                            "Cannot filter on non-scalar field '{}.{}' of type '{}'",
                                            model.name,
                                            base_field,
                                            f.ty.display()
                                        ),
                                        fspan,
                                    )
                                    .with_hint("Filters support String, Id, Int, Float, Bool, unit enums and Option of those. Load with 'db.all' and '.filter(...)' for complex fields."),
                                );
                            } else {
                                let base_ty = unwrap_option_type(&f.ty);
                                match op {
                                    DbFilterOp::Contains => {
                                        if !matches!(base_ty.name.as_str(), "String" | "Id") {
                                            self.diagnostics.push(
                                                Diagnostic::error(
                                                    "E0118",
                                                    "type",
                                                    format!(
                                                        "Operator '_contains' on '{}.{}' requires a String field, got '{}'",
                                                        model.name,
                                                        base_field,
                                                        f.ty.display()
                                                    ),
                                                    fspan,
                                                )
                                                .with_hint("Use '_contains' only on String or Option<String> fields."),
                                            );
                                        }
                                    }
                                    DbFilterOp::Gt
                                    | DbFilterOp::Gte
                                    | DbFilterOp::Lt
                                    | DbFilterOp::Lte
                                        if base_ty.name == "Bool" =>
                                    {
                                        self.diagnostics.push(
                                                Diagnostic::error(
                                                    "E0118",
                                                    "type",
                                                    format!(
                                                        "Ordered comparison '{}' cannot be used on Bool field '{}.{}'",
                                                        op.suffix(),
                                                        model.name,
                                                        base_field
                                                    ),
                                                    fspan,
                                                )
                                                .with_hint("Ordered comparisons (_gt, _gte, _lt, _lte) require Int, Float, or String fields."),
                                            );
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            "search" => {
                let positional = args.iter().filter(|a| a.name.is_none()).count();
                if positional != 2 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0102",
                            "type",
                            format!("'db.search' expects 2 positional arguments (table, query), got {}", positional),
                            call_span,
                        )
                        .with_hint("Write: db.search(\"Model\", query) or db.search(\"Model\", query, limit: 20, offset: 0)."),
                    );
                } else {
                    self.check_db_table(&api, args);
                }
                for arg in args {
                    if let Some(n) = &arg.name {
                        if !matches!(n.as_str(), "limit" | "offset") {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0102",
                                    "type",
                                    format!("'db.search' has no option '{}'", n),
                                    arg.name_span.unwrap_or(arg.span),
                                )
                                .with_hint("Supported options for 'db.search': limit, offset."),
                            );
                        }
                    }
                }
            }
            "patch" => {
                if args.len() < 3 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0102",
                            "type",
                            format!(
                                "'db.patch' expects table name, id, and at least one named field update (got {} args)",
                                args.len()
                            ),
                            call_span,
                        )
                        .with_hint("Write: db.patch(\"Model\", id, field: new_value)"),
                    );
                    return;
                }
                let model = self.check_db_table(&api, args);
                let mut seen = HashSet::new();
                for arg in &args[2..] {
                    let Some(fname) = &arg.name else {
                        self.diagnostics.push(Diagnostic::error(
                            "E0102",
                            "type",
                            "'db.patch' field updates must be named arguments (field: value)",
                            arg.span,
                        ));
                        continue;
                    };
                    let fspan = arg.name_span.unwrap_or(arg.span);
                    if fname == "id" {
                        self.diagnostics.push(Diagnostic::error(
                            "E0117",
                            "type",
                            "'db.patch' cannot modify primary key field 'id'",
                            fspan,
                        ));
                        continue;
                    }
                    if !seen.insert(fname.clone()) {
                        self.diagnostics.push(Diagnostic::error(
                            "E0102",
                            "type",
                            format!("'db.patch' field '{}' is given more than once", fname),
                            fspan,
                        ));
                    }
                    if let Some(m) = &model {
                        if !m.fields.iter().any(|f| f.name == *fname) {
                            let names: Vec<String> =
                                m.fields.iter().map(|f| f.name.clone()).collect();
                            let mut diag = Diagnostic::error(
                                "E0117",
                                "type",
                                format!("Model '{}' has no field '{}' to patch", m.name, fname),
                                fspan,
                            );
                            if let Some(best) = closest_match(fname, &names) {
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", best))
                                    .with_fix(format!("Replace with '{}'", best), fspan, best);
                            }
                            self.diagnostics.push(diag);
                        }
                    }
                }
            }
            _ => {
                let expected = match method {
                    "all" => 1,
                    "update" | "children" => 3,
                    _ => 2, // find, exists, parent, insert, upsert, delete
                };
                if self.expect_arg_count(&api, expected, args, call_span) {
                    self.check_db_table(&api, args);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_net_call(
        &mut self,
        method: &str,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        ctx: ContextKind,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match method {
            "get" | "post" => {
                effects.entry("net".to_string()).or_insert(call_span);
                let api = format!("net.{}", method);
                let positional = args.iter().filter(|a| a.name.is_none()).count();
                let expected = if method == "get" { 1 } else { 2 };
                if positional != expected {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0102",
                            "type",
                            format!(
                                "'{}' expects {} positional argument(s), got {}",
                                api, expected, positional
                            ),
                            call_span,
                        )
                        .with_hint(if method == "get" {
                            "Write: net.get(url) or net.get(url, timeout_ms: 5000)."
                        } else {
                            "Write: net.post(url, body) or net.post(url, body, timeout_ms: 5000)."
                        }),
                    );
                }
                let valid: Vec<String> = NET_OPTIONS.iter().map(|s| s.to_string()).collect();
                for arg in args {
                    if let Some(n) = &arg.name {
                        if !NET_OPTIONS.contains(&n.as_str()) {
                            let nspan = arg.name_span.unwrap_or(arg.span);
                            let mut diag = Diagnostic::error(
                                "E0102",
                                "type",
                                format!("'{}' has no option '{}'", api, n),
                                nspan,
                            );
                            if let Some(best) = closest_match(n, &valid) {
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", best))
                                    .with_fix(format!("Replace with '{}'", best), nspan, best);
                            } else {
                                diag = diag
                                    .with_hint(format!("Supported options: {}.", valid.join(", ")));
                            }
                            self.diagnostics.push(diag);
                        }
                    }
                }
            }
            "dns" => {
                effects.entry("net".to_string()).or_insert(call_span);
                self.expect_arg_count("net.dns", 1, args, call_span);
            }
            "mock" => {
                self.test_only("net.mock", ctx, call_span);
                self.expect_arg_count("net.mock", 3, args, call_span);
            }
            other => {
                effects.entry("net".to_string()).or_insert(call_span);
                self.unknown_capability_method(
                    "net",
                    other,
                    &["get", "post", "dns", "mock"],
                    &[
                        ("fetch", "get"),
                        ("request", "get"),
                        ("put", "post"),
                        ("send", "post"),
                        ("resolve", "dns"),
                        ("lookup", "dns"),
                    ],
                    callee,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_env_call(
        &mut self,
        method: &str,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        ctx: ContextKind,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match method {
            "get" | "require" => {
                effects.entry("env".to_string()).or_insert(call_span);
                self.expect_arg_count(&format!("env.{}", method), 1, args, call_span);
            }
            "set" => {
                self.test_only("env.set", ctx, call_span);
                self.expect_arg_count("env.set", 2, args, call_span);
            }
            other => {
                effects.entry("env".to_string()).or_insert(call_span);
                self.unknown_capability_method(
                    "env",
                    other,
                    &["get", "require", "set"],
                    &[
                        ("read", "get"),
                        ("var", "get"),
                        ("must", "require"),
                        ("expect", "require"),
                    ],
                    callee,
                );
            }
        }
    }

    fn check_ai_call(
        &mut self,
        method: &str,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        ctx: ContextKind,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match method {
            "complete" | "stream" | "extract" | "embed" => {
                effects.entry("ai".to_string()).or_insert(call_span);
                let api = format!("ai.{}", method);
                let positional: Vec<&CallArg> = args.iter().filter(|a| a.name.is_none()).collect();
                let expected = if method == "extract" { 2 } else { 1 };
                if positional.len() != expected {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0102",
                            "type",
                            format!(
                                "'{}' expects {} positional argument(s), got {}",
                                api,
                                expected,
                                positional.len()
                            ),
                            call_span,
                        )
                        .with_hint(match method {
                            "extract" => "Write: ai.extract(\"ModelName\", prompt) or ai.extract(\"ModelName\", prompt, model: \"gpt-4o-mini\").",
                            "stream" => "Write: ai.stream(prompt, channel: \"room\") or ai.stream(prompt, on_token: (tok) => ...).",
                            "embed" => "Write: ai.embed(text) or ai.embed(text, model: \"text-embedding-3-small\").",
                            _ => "Write: ai.complete(prompt) or ai.complete(prompt, system: \"...\", model: \"...\").",
                        }),
                    );
                }
                if method == "extract" {
                    if let Some(first) = positional.first() {
                        if !matches!(first.value.kind, ExprKind::Str(_)) {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0119",
                                    "type",
                                    "'ai.extract' requires a string literal model name as its first argument",
                                    first.value.span,
                                )
                                .with_hint("Write: ai.extract(\"Model\", prompt) — the target model schema is validated at compile time."),
                            );
                        }
                    }
                }
                let allowed_opts = match method {
                    "embed" => AI_EMBED_OPTIONS,
                    "stream" => AI_STREAM_OPTIONS,
                    _ => AI_COMPLETE_OPTIONS,
                };
                let valid: Vec<String> = allowed_opts.iter().map(|s| s.to_string()).collect();
                for arg in args {
                    if let Some(n) = &arg.name {
                        if !allowed_opts.contains(&n.as_str()) {
                            let nspan = arg.name_span.unwrap_or(arg.span);
                            let mut diag = Diagnostic::error(
                                "E0102",
                                "type",
                                format!("'{}' has no option '{}'", api, n),
                                nspan,
                            );
                            if let Some(best) = closest_match(n, &valid) {
                                diag = diag
                                    .with_hint(format!("Did you mean '{}'?", best))
                                    .with_fix(format!("Replace with '{}'", best), nspan, best);
                            } else {
                                diag = diag
                                    .with_hint(format!("Supported options: {}.", valid.join(", ")));
                            }
                            self.diagnostics.push(diag);
                        }
                    }
                }
            }
            "cosine" => {
                // Pure vector similarity math — no capability effect needed
                self.expect_arg_count("ai.cosine", 2, args, call_span);
            }
            "mock" => {
                self.test_only("ai.mock", ctx, call_span);
                self.expect_arg_count("ai.mock", 2, args, call_span);
            }
            other => {
                effects.entry("ai".to_string()).or_insert(call_span);
                self.unknown_capability_method(
                    "ai",
                    other,
                    &["complete", "stream", "extract", "embed", "cosine", "mock"],
                    &[
                        ("chat", "complete"),
                        ("generate", "complete"),
                        ("prompt", "complete"),
                        ("ask", "complete"),
                        ("parse", "extract"),
                        ("structured", "extract"),
                        ("embedding", "embed"),
                        ("similarity", "cosine"),
                    ],
                    callee,
                );
            }
        }
    }

    fn check_queue_call(
        &mut self,
        method: &str,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match method {
            "enqueue" => {
                effects.entry("db.write".to_string()).or_insert(call_span);
                self.expect_arg_count("queue.enqueue", 2, args, call_span);
            }
            "retry" => {
                effects.entry("db.write".to_string()).or_insert(call_span);
                self.expect_arg_count("queue.retry", 1, args, call_span);
            }
            "pending" | "dead_letters" => {
                effects.entry("db.read".to_string()).or_insert(call_span);
                self.expect_arg_count(&format!("queue.{}", method), 1, args, call_span);
            }
            "drain" => {
                effects.entry("db.write".to_string()).or_insert(call_span);
                self.expect_arg_count("queue.drain", 0, args, call_span);
            }
            other => {
                effects.entry("db.write".to_string()).or_insert(call_span);
                self.unknown_capability_method(
                    "queue",
                    other,
                    &["enqueue", "pending", "dead_letters", "retry", "drain"],
                    &[
                        ("push", "enqueue"),
                        ("add", "enqueue"),
                        ("dispatch", "enqueue"),
                        ("flush", "drain"),
                    ],
                    callee,
                );
            }
        }
    }

    fn check_email_call(
        &mut self,
        method: &str,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        ctx: ContextKind,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match method {
            "send" => {
                effects.entry("net".to_string()).or_insert(call_span);
                let mut seen = HashSet::new();
                for arg in args {
                    if let Some(n) = &arg.name {
                        if !EMAIL_SEND_OPTIONS.contains(&n.as_str()) {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0102",
                                    "type",
                                    format!("'email.send' has no option '{}'", n),
                                    arg.name_span.unwrap_or(arg.span),
                                )
                                .with_hint("Write: email.send(to: \"...\", subject: \"...\", body: \"...\", html?: \"...\", from?: \"...\")."),
                            );
                        } else {
                            seen.insert(n.as_str());
                        }
                    }
                }
                let pos_count = args.iter().filter(|a| a.name.is_none()).count();
                if pos_count == 0 {
                    for req in ["to", "subject", "body"] {
                        if !seen.contains(req) {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E0102",
                                    "type",
                                    format!("'email.send' requires named argument '{}:'", req),
                                    call_span,
                                )
                                .with_hint("Write: email.send(to: \"user@example.com\", subject: \"Hello\", body: \"...\")."),
                            );
                        }
                    }
                } else if pos_count != 3 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0102",
                            "type",
                            format!("'email.send' expects 3 positional args (to, subject, body) or named args, got {}", pos_count),
                            call_span,
                        ),
                    );
                }
            }
            "sent" | "last_to" | "last_subject" => {
                self.test_only(&format!("email.{}", method), ctx, call_span);
                self.expect_arg_count(&format!("email.{}", method), 0, args, call_span);
            }
            other => {
                effects.entry("net".to_string()).or_insert(call_span);
                self.unknown_capability_method(
                    "email",
                    other,
                    &["send", "sent", "last_to", "last_subject"],
                    &[("deliver", "send"), ("mail", "send"), ("count", "sent")],
                    callee,
                );
            }
        }
    }

    fn check_crypto_call(
        &mut self,
        method: &str,
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
        effects: &mut BTreeMap<String, Span>,
    ) {
        match method {
            "sha256" | "base64_encode" | "base64_decode" => {
                self.expect_arg_count(&format!("crypto.{}", method), 1, args, call_span);
            }
            "uuid" => {
                self.expect_arg_count("crypto.uuid", 0, args, call_span);
            }
            "encrypt" | "decrypt" => {
                effects.entry("secrets".to_string()).or_insert(call_span);
                self.expect_arg_count(&format!("crypto.{}", method), 1, args, call_span);
            }
            other => {
                self.unknown_capability_method(
                    "crypto",
                    other,
                    &[
                        "sha256",
                        "base64_encode",
                        "base64_decode",
                        "uuid",
                        "encrypt",
                        "decrypt",
                    ],
                    &[
                        ("hash", "sha256"),
                        ("b64", "base64_encode"),
                        ("encode_base64", "base64_encode"),
                        ("decode_base64", "base64_decode"),
                    ],
                    callee,
                );
            }
        }
    }

    /// `math.*` and `physics.*` are pure: they need no effect on any target.
    fn check_numeric_call(
        &mut self,
        namespace: &str,
        method: &str,
        functions: &[crate::numeric::NumericFn],
        callee: &Expr,
        args: &[CallArg],
        call_span: Span,
    ) {
        let Some(function) = functions.iter().find(|f| f.name == method) else {
            let valid: Vec<&str> = functions.iter().map(|f| f.name).collect();
            self.unknown_capability_method(
                namespace,
                method,
                &valid,
                crate::numeric::aliases(namespace),
                callee,
            );
            return;
        };
        let signature = function.signature(namespace);
        // Generated code passes arguments in source order, so a name cannot reorder them.
        if let Some(named) = args.iter().find(|a| a.name.is_some()) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0102",
                    "type",
                    format!("'{namespace}.{method}' takes its arguments by position"),
                    named.name_span.unwrap_or(named.span),
                )
                .with_hint(format!(
                    "Remove the argument names and keep this order: {signature}."
                )),
            );
        }
        if args.len() != function.params.len() {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0102",
                    "type",
                    format!(
                        "'{namespace}.{method}' expects {} argument(s), got {}",
                        function.params.len(),
                        args.len()
                    ),
                    call_span,
                )
                .with_hint(format!("Signature: {signature}.")),
            );
        }
    }

    /// `math.PI` or `math.pi` without parentheses: both namespaces hold functions only.
    fn check_numeric_member(
        &mut self,
        namespace: &str,
        member: &str,
        functions: &[crate::numeric::NumericFn],
        expr: &Expr,
    ) {
        let mspan = Span::new(
            expr.span
                .end
                .saturating_sub(member.len())
                .max(expr.span.start),
            expr.span.end,
        );
        let call = |f: &crate::numeric::NumericFn| format!("{}({})", f.name, f.params.join(", "));
        if let Some(function) = functions.iter().find(|f| f.name == member) {
            // A function with parameters may be passed along as a callback.
            if function.params.is_empty() {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0114",
                        "type",
                        format!(
                            "'{namespace}.{member}' is a function: call it as '{namespace}.{member}()'"
                        ),
                        mspan,
                    )
                    .with_fix(
                        format!("Replace with '{member}()'"),
                        mspan,
                        format!("{member}()"),
                    ),
                );
            }
            return;
        }
        let names: Vec<String> = functions.iter().map(|f| f.name.to_string()).collect();
        let best = crate::numeric::aliases(namespace)
            .iter()
            .find(|(from, _)| *from == member)
            .map(|(_, to)| to.to_string())
            .or_else(|| closest_match(member, &names))
            .and_then(|name| functions.iter().find(|f| f.name == name));
        let mut diag = Diagnostic::error(
            "E0114",
            "type",
            format!("Unknown member '{namespace}.{member}'"),
            mspan,
        );
        diag = match best {
            Some(function) if function.params.is_empty() => diag
                .with_hint(format!("Did you mean '{namespace}.{}'?", call(function)))
                .with_fix(
                    format!("Replace with '{}'", call(function)),
                    mspan,
                    call(function),
                ),
            Some(function) => {
                diag.with_hint(format!("Did you mean '{namespace}.{}'?", call(function)))
            }
            None => diag.with_hint(format!(
                "Available '{namespace}' functions: {}.",
                names.join(", ")
            )),
        };
        self.diagnostics.push(diag);
    }

    fn check_json_call(&mut self, method: &str, callee: &Expr, args: &[CallArg], call_span: Span) {
        match method {
            "encode" => {
                self.expect_arg_count("json.encode", 1, args, call_span);
            }
            "decode" => {
                if self.expect_arg_count("json.decode", 2, args, call_span)
                    && !matches!(args[0].value.kind, ExprKind::Str(_))
                {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "E0119",
                            "type",
                            "'json.decode' requires a string literal model name as its first argument",
                            args[0].value.span,
                        )
                        .with_hint("Write: json.decode(\"Model\", text) — the target model is resolved at compile time."),
                    );
                }
            }
            other => {
                self.unknown_capability_method(
                    "json",
                    other,
                    &["encode", "decode"],
                    &[
                        ("stringify", "encode"),
                        ("dumps", "encode"),
                        ("to_string", "encode"),
                        ("parse", "decode"),
                        ("loads", "decode"),
                    ],
                    callee,
                );
            }
        }
    }

    fn check_model_constructor(&mut self, model: &ModelDecl, args: &[CallArg], call_span: Span) {
        let mut provided = HashSet::new();
        let field_names: Vec<String> = model.fields.iter().map(|f| f.name.clone()).collect();

        for (index, arg) in args.iter().enumerate() {
            let name = arg.name.as_ref().or_else(|| field_names.get(index));
            if let Some(name) = name {
                if !model.fields.iter().any(|f| f.name == *name) {
                    let fspan = arg.name_span.unwrap_or(arg.span);
                    let mut diag = Diagnostic::error(
                        "E0107",
                        "type",
                        format!("Model '{}' has no field '{}'", model.name, name),
                        fspan,
                    );
                    if let Some(best) = closest_match(name, &field_names) {
                        diag = diag
                            .with_hint(format!("Did you mean field '{}'?", best))
                            .with_fix(format!("Replace with '{}'", best), fspan, best);
                    }
                    self.diagnostics.push(diag);
                } else if !provided.insert(name.clone()) {
                    self.diagnostics.push(Diagnostic::error(
                        "E0102",
                        "type",
                        format!("Field '{name}' provided twice for '{}'", model.name),
                        arg.span,
                    ));
                }
            } else {
                self.diagnostics.push(Diagnostic::error(
                    "E0102",
                    "type",
                    format!(
                        "Too many positional arguments for '{}', which has {} fields",
                        model.name,
                        field_names.len()
                    ),
                    arg.span,
                ));
            }
        }

        for field in &model.fields {
            if field.default.is_none() && !provided.contains(&field.name) {
                self.diagnostics.push(
                    Diagnostic::error(
                        "E0106",
                        "type",
                        format!(
                            "Missing required field '{}' when constructing model '{}'",
                            field.name, model.name
                        ),
                        call_span,
                    )
                    .with_hint(format!(
                        "Pass '{}: <{}>' to {}().",
                        field.name,
                        field.ty.display(),
                        model.name
                    )),
                );
            }
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

/// The spelling the author most likely meant, or nothing when no candidate is
/// close. A suggestion can be applied by `fix`, so a loose guess such as
/// `range` -> `rand` would silently change what a program does.
pub fn closest_match(target: &str, candidates: &[String]) -> Option<String> {
    let len = target.chars().count();
    let threshold = match len {
        0..=3 => 0,
        4..=5 => 1,
        6..=9 => 2,
        _ => 3,
    };
    let lower = target.to_lowercase();
    let mut best: Option<(usize, &String)> = None;
    for cand in candidates {
        if cand == target {
            continue;
        }
        let cand_lower = cand.to_lowercase();
        let dist = if cand_lower == lower {
            0
        } else if len >= 4 && (cand_lower.starts_with(&lower) || lower.starts_with(&cand_lower)) {
            // `timeout` for `timeout_ms`: a truncated or extended name.
            1
        } else {
            typo_distance(&lower, &cand_lower)
        };
        // A changed letter in a very short name gives a different name: `map` is
        // not `max`. A dropped letter is still a typo: `txt` for `text`.
        let dropped_letter = len == 3 && dist == 1 && cand_lower.chars().count() == 4;
        if (dist <= threshold || dropped_letter) && best.map_or(true, |(d, _)| dist < d) {
            best = Some((dist, cand));
        }
    }
    best.map(|(_, s)| s.clone())
}

/// Edit distance in which swapping two neighbouring letters counts once.
fn typo_distance(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let mut rows = vec![vec![0usize; bv.len() + 1]; av.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=av.len() {
        for j in 1..=bv.len() {
            let cost = usize::from(av[i - 1] != bv[j - 1]);
            let mut d = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && av[i - 1] == bv[j - 2] && av[i - 2] == bv[j - 1] {
                d = d.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = d;
        }
    }
    rows[av.len()][bv.len()]
}

/// Names carried over from other languages, with the Smoke way to write them.
fn foreign_name_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "range" => "Write a range: 'for i in 0..n { ... }'. Use 0..=n to include n.",
        "println" | "printf" | "echo" | "puts" | "console" | "System" | "fmt" => {
            "Use print(value). Several values: print(a, b)."
        }
        "str" | "String" | "toString" => {
            "Use value.to_string(), or interpolate it: \"total: {value}\"."
        }
        "int" | "Int" | "parseInt" | "Number" => {
            "Use text.parse_int(), which returns Option<Int>. Example: text.parse_int().unwrap_or(0)."
        }
        "float" | "Float" | "parseFloat" => {
            "Use text.parse_float(), which returns Option<Float>."
        }
        "Map" | "dict" | "HashMap" | "Object" | "map" => {
            "Write a map literal: {\"key\": value}. The empty map is {}."
        }
        "List" | "list" | "Array" | "array" | "Vec" | "vec" => {
            "Write a list literal: [a, b]. The empty list is []."
        }
        "True" | "False" => "Booleans are lowercase: true and false.",
        "self" => {
            "Only a method of an 'impl' has it, when 'self' is its first parameter: 'fn total(self) -> Int { self.price }'."
        }
        "this" => {
            "Inside an 'impl' write 'self', with 'self' as the first parameter. In a view use the name of the state directly."
        }
        "sleep" | "setTimeout" | "delay" => "Use time.wait(milliseconds).",
        "fetch" | "requests" | "axios" => {
            "Use net.get(url) or net.post(url, body). Both return Result<String, String>."
        }
        "JSON" => "Use json.encode(value) and json.decode(\"Model\", text).",
        "Math" => {
            "Use floor, ceil, round, min, max and abs directly, or math.sqrt, math.sin, math.pi()."
        }
        "go" | "goroutine" | "thread" | "Thread" => {
            "Start a routine with 'spawn { ... }' and wait for it with handle.join()."
        }
        "chan" | "Channel" | "make" => {
            "Create a channel with 'let c = channel<Int>()', then c.send(value) and c.receive()."
        }
        "elif" | "elsif" | "elseif" => "Write 'else if'.",
 "and" | "or" | "not" => "Use &&, || and ! for boolean logic.",
        "expect" | "assert_eq" | "assertEquals" | "assertEqual" => {
            "Write 'assert add(1, 2) == 3'."
        }
        "describe" | "it" | "beforeEach" => {
            "Write each case as 'test \"adds two numbers\" { assert add(1, 2) == 3 }'."
        }
        "useState" | "ref" | "signal" => {
            "Declare the state of a view with 'state count: Int = 0' and change it with 'count = 1'."
        }
        "useEffect" => "Run code when the view opens with 'on_mount { ... }'.",
        "document" | "window" | "localStorage" => {
            "A view has no direct access to the page. Keep values in 'state' and use the 'ui' and 'storage' modules."
        }
        "process" | "os" => "Read a setting with env.get(\"NAME\"), which returns Option<String>.",
        "input" | "readline" | "readLine" | "scanf" => {
            "A program does not read from the keyboard. Pass it a value with env.get(\"NAME\"), or ask for it in a view with Input."
        }
        "alert" | "confirm" => "Show a short message with ui.toast(\"Saved\").",
        "require" => "Bring in another file with 'import \"./prices\"'.",
        "nil" | "null" | "undefined" => "Use none for a missing value.",
        _ => return None,
    })
}

/// A local binding named like a view method shadows it at call sites.
fn scope_shadows_fn(
    _scope: &HashSet<String>,
    _name: &str,
    _view_methods: &HashSet<String>,
) -> bool {
    // View methods are themselves inserted into the view scope, so plain scope membership cannot
    // distinguish a shadowing local; state/derived shadowing is already rejected by E0109.
    false
}

fn invalid_route(path: &str) -> Option<String> {
    if !path.starts_with('/') || path.contains(['?', '#']) {
        return Some(format!(
            "Route '{path}' must start with '/' and contain no query or fragment"
        ));
    }
    let mut seen = HashSet::new();
    for segment in path.trim_end_matches('/').split('/').skip(1) {
        if matches!(segment, "" | "." | "..") {
            return Some(format!(
                "Route '{path}' contains an empty or relative segment"
            ));
        }
        if let Some(name) = segment.strip_prefix(':') {
            if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            {
                return Some(format!("Invalid route parameter '{segment}' in '{path}'"));
            }
            if !seen.insert(name) {
                return Some(format!("Duplicate route parameter ':{name}' in '{path}'"));
            }
        }
    }
    None
}

fn normalize_route_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    let segs: Vec<&str> = trimmed
        .split('/')
        .map(|s| if s.starts_with(':') { ":" } else { s })
        .collect();
    segs.join("/")
}

pub fn validate_cron_expr(expr: &str) -> Result<(), String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!(
            "expected 5 space-separated fields, got {}",
            fields.len()
        ));
    }
    let bounds: [(u32, u32, &str); 5] = [
        (0, 59, "minute"),
        (0, 23, "hour"),
        (1, 31, "day-of-month"),
        (1, 12, "month"),
        (0, 7, "day-of-week"),
    ];
    for (field, (min, max, label)) in fields.iter().zip(bounds.iter()) {
        for part in field.split(',') {
            if part.is_empty() {
                return Err(format!("empty segment in {} field", label));
            }
            let (base, step_opt) = match part.split_once('/') {
                Some((b, s)) => (b, Some(s)),
                None => (part, None),
            };
            if let Some(step_str) = step_opt {
                let step: u32 = step_str
                    .parse()
                    .map_err(|_| format!("invalid step '{}' in {} field", step_str, label))?;
                if step == 0 || step > *max + 1 {
                    return Err(format!("step '{}' out of range in {} field", step, label));
                }
            }
            if base == "*" {
                continue;
            }
            if let Some((start_s, end_s)) = base.split_once('-') {
                let a: u32 = start_s
                    .parse()
                    .map_err(|_| format!("invalid range start '{}' in {} field", start_s, label))?;
                let b: u32 = end_s
                    .parse()
                    .map_err(|_| format!("invalid range end '{}' in {} field", end_s, label))?;
                if a < *min || b > *max || a > b {
                    return Err(format!(
                        "range '{}-{}' out of bounds ({}..={}) in {} field",
                        a, b, min, max, label
                    ));
                }
            } else {
                let n: u32 = base
                    .parse()
                    .map_err(|_| format!("invalid value '{}' in {} field", base, label))?;
                if n < *min || n > *max {
                    return Err(format!(
                        "value '{}' out of bounds ({}..={}) in {} field",
                        n, min, max, label
                    ));
                }
            }
        }
    }
    Ok(())
}
