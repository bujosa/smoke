use crate::span::Span;

pub type MonoCallsMap = std::collections::HashMap<Span, (String, Vec<(String, String)>)>;

#[derive(Debug, Clone, Default)]
pub struct Program {
    pub items: Vec<Item>,
    /// Constrained model constructors resolved for typed .with(...) expressions.
    pub model_updates: std::sync::Arc<std::collections::HashMap<Span, String>>,
    /// Values written inside "{...}" that are lists, maps, records, options, results or
    /// enum values. A text shows them as `print` does.
    pub shown_parts: std::sync::Arc<std::collections::HashSet<Span>>,
    /// Non-escaping local lambdas indexed by declaration and direct call sites.
    pub local_calls: std::sync::Arc<std::collections::HashMap<Span, std::sync::Arc<Expr>>>,
    /// Original function names at immutable alias use sites, including direct calls.
    pub callback_aliases: std::sync::Arc<std::collections::HashMap<Span, String>>,
    /// Function values whose identity is lost in data or an untyped Action.
    pub indirect_callbacks: std::sync::Arc<std::collections::HashMap<Span, String>>,
    /// Calls to local bindings take precedence over same-named module functions.
    pub binding_calls: std::sync::Arc<std::collections::HashSet<Span>>,
    /// Local bindings before a dot that are called like a service or a built-in module.
    pub local_receivers: std::sync::Arc<LocalReceivers>,
    /// Concurrent operations resolved at each call site. User methods with
    /// the same names still follow the normal code generation path.
    pub task_ops: std::sync::Arc<std::collections::HashMap<Span, TaskOp>>,
    /// Resolved clipboard operations. A user binding named `clipboard` has no native access.
    pub clipboard_calls: std::sync::Arc<std::collections::HashSet<Span>>,
    /// Resolved task builtins. A local called "parallel" can still be an ordinary list.
    pub task_calls: std::sync::Arc<std::collections::HashSet<Span>>,
    /// Calls resolved to `impl TypeName { fn method(...) }` functions, keyed by `callee.span`.
    /// Maps `callee.span -> (mangled_fn_name, has_self)`.
    pub impl_calls: std::sync::Arc<std::collections::HashMap<Span, (String, bool)>>,
    /// Method calls on a trait-bounded generic type parameter `T` (or `Self` inside a trait default method).
    /// Maps `callee.span -> (type_param_name, method_name, has_self)`.
    pub trait_method_calls: std::sync::Arc<std::collections::HashMap<Span, (String, String, bool)>>,
    /// Call sites of generic functions with trait bounds, keyed by `callee.span`.
    /// Maps `callee.span -> (generic_fn_name, vec![(type_param_name, concrete_type_name)])`.
    pub mono_calls: std::sync::Arc<MonoCallsMap>,
    /// Concrete scalar substitutions for native code generation only.
    pub native_calls: std::sync::Arc<MonoCallsMap>,
    /// `Result<T, E>` of each `db.transaction` callback, keyed by the callback's span.
    pub transactions: std::sync::Arc<std::collections::HashMap<Span, String>>,
    /// Inferred types of unannotated `let` / `const` / `state` bindings (`name_span -> type`),
    /// consumed by LSP inlay hints and receiver dot-completion.
    pub inferred_lets: std::sync::Arc<std::collections::HashMap<Span, String>>,
    /// One entry per loaded source file (multi-file projects). Empty for single-source `analyze`.
    /// Consumed by `resolve` to validate `import ... as` / `import { ... } from` and rewrite
    /// qualified names to canonical symbols.
    pub modules: Vec<ModuleInfo>,
    /// Local CSS, in first-import order. Kept out of the source map used for
    /// Smoke diagnostics, formatting and fixes.
    pub stylesheets: Vec<Stylesheet>,
    /// Application-wide named themes, collected across source modules.
    pub themes: Vec<crate::theme::Theme>,
    /// Smokestack applications, expanded into ordinary declarations before resolution.
    pub apps: Vec<AppDecl>,
    /// The parser skipped source text it could not understand, so declarations
    /// may be missing. Later stages would only report the consequences.
    pub unparsed: bool,
}

/// Text or a name written in an `app` block, with its place in the source.
pub type Written = (String, Span);

/// `app Name { ... }`: a complete application over existing models.
#[derive(Debug, Clone)]
pub struct AppDecl {
    pub name: Written,
    pub title: Option<Written>,
    pub lang: Option<Written>,
    pub accent: Option<Written>,
    pub resources: Vec<ResourceDecl>,
    /// Extra navigation entries: label and path.
    pub links: Vec<(Written, Written)>,
    pub span: Span,
}

/// `resource Model { ... }` inside an `app` block.
#[derive(Debug, Clone)]
pub struct ResourceDecl {
    pub model: Written,
    /// Plural name shown in the navigation.
    pub title: Option<Written>,
    /// Singular name shown on buttons.
    pub one: Option<Written>,
    /// Field that names a record.
    pub named_by: Option<Written>,
    pub columns: Vec<Written>,
    /// Field or enum variant, and the text shown for it.
    pub labels: Vec<(Written, Written)>,
    /// Who may change records: "members" or "admin".
    pub write: Option<Written>,
}

#[derive(Debug, Clone)]
pub struct Stylesheet {
    pub path: std::path::PathBuf,
    pub source: String,
}

/// Capability & provenance metadata when a module was loaded from an external Aether package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageOrigin {
    pub name: String,
    pub version: String,
    /// If `Some`, the compiler statically enforces (`E0309`) that no item in this package
    /// uses any effect outside this allowlist.
    pub allowed_permissions: Option<Vec<String>>,
}

/// Per-file module metadata recorded by the loader.
#[derive(Debug, Clone)]
pub struct ModuleInfo {
    /// Display path of the file (as shown in diagnostics).
    pub name: String,
    /// Virtual byte range covered by this file inside the merged `FileMap`.
    pub span: Span,
    pub imports: Vec<ModuleImport>,
    /// Populated when this module belongs to an imported dependency package.
    pub package: Option<PackageOrigin>,
}

#[derive(Debug, Clone)]
pub struct ModuleImport {
    pub decl: ImportDecl,
    /// Index into `Program::modules` of the imported file (None when unresolved).
    pub target: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum Item {
    Import(ImportDecl),
    Model(ModelDecl),
    Enum(EnumDecl),
    TypeAlias(TypeAliasDecl),
    Trait(TraitDecl),
    TraitImpl(TraitImplDecl),
    Service(ServiceDecl),
    View(Box<ViewDecl>),
    Route(RouteDecl),
    Fn(Box<FnDecl>),
    Test(TestDecl),
    /// A top-level `let` with a fixed value, visible in every function and file.
    Const(ConstDecl),
}

#[derive(Debug, Clone)]
pub struct TypeAliasDecl {
    pub name: String,
    pub name_span: Span,
    pub type_params: Vec<TypeParam>,
    pub target: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TraitDecl {
    pub name: String,
    pub name_span: Span,
    pub methods: Vec<TraitMethod>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TraitMethod {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub has_self: bool,
    pub return_type: Option<TypeExpr>,
    pub uses: Vec<EffectRef>,
    pub uses_span: Option<Span>,
    pub default_body: Option<Block>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TraitImplDecl {
    pub trait_name: String,
    pub trait_span: Span,
    pub target_name: String,
    pub target_span: Span,
    pub provided_methods: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ConstDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: Option<TypeExpr>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub path: String,
    pub path_span: Span,
    /// `import "./m.ae" as m` — module alias for qualified access (`m.Product`).
    pub alias: Option<ImportAlias>,
    /// `import { Product, Cart as C } from "./m.ae"` — selective imports (None for bare/alias form).
    pub names: Option<Vec<ImportName>>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ImportAlias {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ImportName {
    pub name: String,
    pub name_span: Span,
    pub alias: Option<ImportAlias>,
}

/// `extern fn name(...) -> T from "./mod.mjs" uses [...]` — host-module binding.
#[derive(Debug, Clone)]
pub struct ExternSource {
    /// Path exactly as written after `from`.
    pub path: String,
    pub path_span: Span,
    /// Span of the `extern` keyword.
    pub keyword_span: Span,
    /// Absolute path of the module on disk (filled by the loader; None for in-memory sources).
    pub abs_path: Option<std::path::PathBuf>,
    /// Path of the module relative to the project root, used for emitted imports (`./extern/<out_rel>`).
    pub out_rel: String,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub type_params: Vec<TypeParam>,
    pub name: String,
    pub name_span: Span,
    pub variants: Vec<EnumVariant>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumVariant {
    pub name: String,
    pub name_span: Span,
    pub payload: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TypeParam {
    pub name: String,
    pub span: Span,
    pub numeric: bool,
    pub bounds: Vec<(String, Span)>,
}

#[derive(Debug, Clone)]
pub struct ModelDecl {
    pub type_params: Vec<TypeParam>,
    pub name: String,
    pub name_span: Span,
    pub fields: Vec<ModelField>,
    /// Optional `@db("name")` store/database binding for polyglot multi-database apps.
    pub db: Option<String>,
    /// Optional `@table("physical_name")` table / collection name override.
    pub table: Option<String>,
    /// `@timestamps` automatically adds and maintains `created_at` and `updated_at`.
    pub timestamps: bool,
    /// `@soft_delete` automatically adds `deleted_at: Option<Int>` and soft-deletes records.
    pub soft_delete: bool,
    pub span: Span,
}

impl ModelDecl {
    pub fn has_db_id(&self) -> bool {
        self.type_params.is_empty()
            && self
                .fields
                .iter()
                .any(|f| f.name == "id" && matches!(f.ty.name.as_str(), "String" | "Id"))
    }

    pub fn table_name(&self) -> &str {
        self.table.as_deref().unwrap_or(self.name.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDeletePolicy {
    Restrict,
    Cascade,
    SetNull,
}

impl OnDeletePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            OnDeletePolicy::Restrict => "restrict",
            OnDeletePolicy::Cascade => "cascade",
            OnDeletePolicy::SetNull => "set_null",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ForeignKeyRef {
    pub target_model: String,
    pub target_span: Span,
    pub on_delete: OnDeletePolicy,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ModelField {
    pub name: String,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub constraint: Option<Expr>,
    pub default: Option<Expr>,
    pub indexed: bool,
    pub unique: bool,
    pub secret: bool,
    pub immutable: bool,
    pub synthetic: bool,
    pub foreign_key: Option<ForeignKeyRef>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ServiceDecl {
    pub name: String,
    pub name_span: Span,
    /// Optional route prefix attached via `@prefix "/api/..."` on this service.
    pub prefix: Option<(String, Span)>,
    /// Optional reusable middlewares attached via `@use(fn_a, fn_b)` on this service.
    pub middlewares: Vec<(String, Span)>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LiveHook {
    pub models: Vec<(String, Span)>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ChannelHook {
    pub channel: String,
    pub channel_span: Span,
    pub param: String,
    pub param_span: Span,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ViewDecl {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub uses: Vec<EffectRef>,
    pub uses_span: Option<Span>,
    pub header_end_span: Span,
    pub states: Vec<StateDecl>,
    pub deriveds: Vec<DerivedDecl>,
    pub on_mount: Option<Block>,
    pub on_live: Vec<LiveHook>,
    pub on_channel: Vec<ChannelHook>,
    pub methods: Vec<FnDecl>,
    pub render: Vec<UiNode>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct StateDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: Option<TypeExpr>,
    pub init: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct DerivedDecl {
    pub name: String,
    pub name_span: Span,
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct RouteDecl {
    pub path: String,
    pub view_name: String,
    pub view_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct HttpRouteAttr {
    /// Generated CRUD always binds a JSON object, even for a single field named body.
    pub json_object: bool,
    pub method: String,
    pub path: String,
    pub path_span: Span,
    pub span: Span,
}

impl HttpRouteAttr {
    pub fn takes_raw_body(&self, non_path: &[&Param]) -> bool {
        !self.json_object
            && matches!(self.method.as_str(), "POST" | "PUT" | "PATCH")
            && matches!(non_path, [p] if p.name == "body" && p.ty.name == "String")
    }
}

#[derive(Debug, Clone)]
pub enum ScheduleKind {
    EverySeconds(i64),
    CronExpr(String),
}

#[derive(Debug, Clone)]
pub struct ScheduleAttr {
    pub kind: ScheduleKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpHookKind {
    /// `@before` or `@before "/api/*"` — global or prefix-matched pre-request filter.
    Before(Option<String>),
    /// `@after` or `@after "/api/*"` — global or prefix-matched post-response hook.
    After(Option<String>),
    /// `@middleware` — named reusable guard attached via `@use(name)`.
    Middleware,
    /// `@on_error` — global error interceptor / response formatter.
    OnError,
}

#[derive(Debug, Clone)]
pub struct HttpHookAttr {
    pub kind: HttpHookKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub type_params: Vec<TypeParam>,
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub uses: Vec<EffectRef>,
    pub uses_span: Option<Span>,
    pub header_end_span: Span,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Block,
    /// Some(..) when declared with `extern fn ... from "./mod.mjs"` (body is empty).
    pub extern_from: Option<ExternSource>,
    /// Optional declarative HTTP/REST/Webhook endpoint (`@get "/api/..."`, `@post "/webhooks/..."`, etc.).
    pub http_route: Option<HttpRouteAttr>,
    /// Optional HTTP request/response/error pipeline hook (`@before`, `@after`, `@middleware`, `@on_error`).
    pub http_hook: Option<HttpHookAttr>,
    /// Optional reusable middlewares attached via `@use(fn_a, fn_b)` on a service method.
    pub middlewares: Vec<(String, Span)>,
    /// Optional declarative background schedule (`@every 60` or `@cron "*/5 * * * *"`).
    pub schedule: Option<ScheduleAttr>,
    /// Optional per-IP rate limit in requests per minute (`@rate_limit 60`).
    pub rate_limit_rpm: Option<(i64, Span)>,
    /// Optional auto-invalidating read cache TTL in seconds (`@cache 30`).
    pub cache_ttl_secs: Option<(i64, Span)>,
    /// Optional durable background queue worker (`@worker "emails"`).
    pub worker_topic: Option<(String, Span)>,
    /// Optional total attempt limit for `@worker` handlers (`@retries 3`).
    pub worker_retries: Option<(i64, Span)>,
    /// If declared inside `impl TypeName { ... }` or `impl Trait for TypeName { ... }`, stores `(TypeName, target_span)`.
    pub impl_target: Option<(String, Span)>,
    /// If declared inside `impl Trait for TypeName { ... }`, stores `(TraitName, trait_span)`.
    pub impl_trait: Option<(String, Span)>,
    /// User-facing method name inside `impl TypeName { ... }` (while `name` is mangled `__impl_{Type}__{method}`).
    pub impl_method: Option<String>,
    /// True when parameter 0 of an `impl` method is `self` (instance method, called as `x.method(...)`).
    pub has_self: bool,
    pub span: Span,
}

impl FnDecl {
    /// The implicit entry point built from top-level statements. The parser gives
    /// it the span of the first statement as both name and header end.
    pub fn is_script(&self) -> bool {
        self.name == "main" && self.name_span == self.header_end_span
    }

    /// Human-readable function name (`Type.method` for `impl` methods, `name` otherwise).
    pub fn display_name(&self) -> String {
        if let (Some((target, _)), Some(method)) = (&self.impl_target, &self.impl_method) {
            format!("{target}.{method}")
        } else {
            self.name.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub struct TestDecl {
    pub name: String,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EffectRef {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeExpr {
    pub name: String,
    pub args: Vec<TypeExpr>,
    pub span: Span,
}

impl TypeExpr {
    pub fn display(&self) -> String {
        if self.args.is_empty() {
            self.name.clone()
        } else {
            let inner: Vec<String> = self.args.iter().map(|a| a.display()).collect();
            format!("{}<{}>", self.name, inner.join(", "))
        }
    }
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let {
        mutable: bool,
        name: String,
        name_span: Span,
        ty: Option<TypeExpr>,
        value: Expr,
        span: Span,
    },
    Assign {
        target: Expr,
        value: Expr,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Assert {
        cond: Expr,
        message: Option<Expr>,
        /// The condition as written, for the failure message.
        text: String,
        span: Span,
    },
    For {
        var: String,
        iter: Expr,
        body: Block,
        span: Span,
    },
    While {
        cond: Expr,
        body: Block,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    /// The name before the dot in `math.sqrt(2)`, unless it is one of the local bindings.
    pub fn module_name(&self, locals: &LocalReceivers) -> Option<&String> {
        match &self.kind {
            ExprKind::Ident(name) if !locals.contains(&(self.span, name.clone())) => Some(name),
            _ => None,
        }
    }
}

/// With the name, because all of a generated function has the place of its one word.
pub type LocalReceivers = std::collections::HashSet<(Span, String)>;

#[derive(Debug, Clone)]
pub enum TemplatePart {
    Literal(String),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct CallArg {
    pub name: Option<String>,
    pub name_span: Option<Span>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Wildcard(Span),
    None(Span),
    Variant {
        tag: String,
        binding: Option<String>,
        span: Span,
    },
    EnumVariant {
        enum_name: String,
        variant: String,
        binding: Option<String>,
        has_parens: bool,
        span: Span,
    },
    Ident(String, Span),
    Int(i64, Span),
    Bool(bool, Span),
    Str(String, Span),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Neq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    And,
    Or,
    Range,
    RangeInclusive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Template(Vec<TemplatePart>),
    Ident(String),
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Bind(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    Field {
        object: Box<Expr>,
        field: String,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    Try(Box<Expr>),
    Lambda {
        params: Vec<String>,
        body: Box<Expr>,
    },
    Block(Block),
    Optimistic(Block),
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_block: Option<Block>,
    },
    Match {
        subject: Box<Expr>,
        arms: Vec<MatchArm>,
    },
}

#[derive(Debug, Clone)]
pub struct UiMatchArm {
    pub pattern: Pattern,
    pub body: Vec<UiNode>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum UiNode {
    Element {
        tag: String,
        tag_span: Span,
        props: Vec<UiProp>,
        children: Vec<UiNode>,
        span: Span,
    },
    If {
        cond: Expr,
        then_nodes: Vec<UiNode>,
        else_nodes: Vec<UiNode>,
        span: Span,
    },
    IfLet {
        pattern: Pattern,
        expr: Expr,
        then_nodes: Vec<UiNode>,
        else_nodes: Vec<UiNode>,
        span: Span,
    },
    Match {
        subject: Expr,
        arms: Vec<UiMatchArm>,
        span: Span,
    },
    For {
        var: String,
        iter: Expr,
        body: Vec<UiNode>,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub struct UiProp {
    pub name: Option<String>,
    pub name_span: Option<Span>,
    pub value: Expr,
    pub span: Span,
}

/// A routine owns a lexical lifetime. Its handle never becomes a public model type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskOp {
    Spawn,
    Channel,
    Send,
    Receive,
    Close,
    Join,
    Cancel,
    Select,
}

impl TaskOp {
    pub fn is_async(self) -> bool {
        // A spawn starts immediately, but leaving its block awaits cleanup.
        matches!(
            self,
            Self::Spawn | Self::Send | Self::Receive | Self::Join | Self::Select
        )
    }
}
