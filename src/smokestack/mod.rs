//! Smokestack, the application framework of Smoke.
//!
//! An `app` block names some models and gets a complete application: accounts,
//! an HTTP API, lists and forms. It becomes ordinary Smoke source before the
//! program is checked, so every target compiles it, every error points at real
//! text and `smoke eject` can hand that text over.
mod source;
mod words;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::ast::*;
use crate::checker::closest_match;
use crate::diagnostic::Diagnostic;
use crate::span::{FileEntry, FileMap, SourceFile, Span};
use words::Lang;

/// Start of the name of the file that holds the source of an app.
pub const FILE_PREFIX: &str = "smokestack:";
const STYLES: &str = include_str!("smokestack.css");
/// Paths Smokestack uses for itself.
const TAKEN: &[&str] = &["team", "account", "sign-in", "api", "stack"];
const MOST_COLUMNS: usize = 6;

struct App {
    name: String,
    title: String,
    lang: Lang,
    accent: Option<String>,
    /// Label and path, in the order they were written.
    nav: Vec<(String, String)>,
    /// Shapes of the routes the project declares itself.
    own_routes: HashSet<String>,
    resources: Vec<Resource>,
}

struct Resource {
    model: String,
    snake: String,
    /// Path of its pages and API.
    slug: String,
    many: String,
    one: String,
    order: String,
    admin_writes: bool,
    /// Fields a person can edit.
    fields: Vec<Field>,
    /// Index of the field that names a record.
    named_by: usize,
    /// Indexes of the fields in the list. The first one names the record.
    columns: Vec<usize>,
    /// Model, field and title of the records that keep this one from being deleted.
    used_by: Vec<(String, String, String)>,
}

impl Resource {
    fn add(&self, lang: Lang) -> String {
        words::get(lang, "add").replace("{}", &words::lower_first(&self.one))
    }
}

struct Field {
    name: String,
    label: String,
    kind: Kind,
    optional: bool,
    unique: bool,
    immutable: bool,
    /// Default value, as Smoke source.
    default: Option<String>,
    /// First value of the form's state, as Smoke source.
    start: String,
    /// The `where` clause of the model, as Smoke source.
    rule: Option<String>,
}

enum Kind {
    Text {
        input: &'static str,
        long: bool,
    },
    Int,
    Float,
    Bool,
    /// An enum without payloads: variant and the text shown for it.
    Choice {
        name: String,
        variants: Vec<(String, String)>,
    },
    /// The id of another record, and the field that names it.
    Link {
        model: String,
        named_by: String,
    },
}

/// Replaces `app` blocks with the declarations they stand for.
pub fn expand(program: &mut Program, files: &mut FileMap) -> Vec<Diagnostic> {
    let apps = std::mem::take(&mut program.apps);
    let Some(decl) = apps.first() else {
        return Vec::new();
    };
    let mut diagnostics: Vec<Diagnostic> = apps[1..]
        .iter()
        .map(|other| {
            error("A project has one 'app' block.", other.name.1)
                .with_hint(format!("Add the resources to 'app {}'.", decl.name.0))
        })
        .collect();
    // With text missing, a model that "does not exist" may be the one that failed to parse.
    if program.unparsed {
        return diagnostics;
    }
    let app = Builder {
        program,
        diagnostics: &mut diagnostics,
    }
    .app(decl);
    let Some(app) = app.filter(|_| diagnostics.is_empty()) else {
        // Views may use names this block would have declared: report the cause only.
        program.unparsed = true;
        return diagnostics;
    };

    let source = source::app(&app);
    let base = files
        .entries
        .iter()
        .map(|e| e.base_offset + e.file.source.len() + 2)
        .max()
        .unwrap_or(0);
    let (generated, problems) = crate::parser::parse_with_offset(&source, base);
    if report_repeated_names(program, &generated, &app.name, &mut diagnostics) {
        program.unparsed = true;
        return diagnostics;
    }
    diagnostics.extend(problems);
    program.unparsed |= generated.unparsed;
    program.items.extend(generated.items);
    program.stylesheets.insert(
        0,
        Stylesheet {
            path: "smokestack.css".into(),
            source: styles(&app),
        },
    );
    let name = format!("{FILE_PREFIX}{}", app.name);
    if !program.modules.is_empty() {
        program.modules.push(ModuleInfo {
            name: name.clone(),
            span: Span::new(base, base + source.len()),
            imports: Vec::new(),
            package: None,
        });
    }
    files.entries.push(FileEntry {
        base_offset: base,
        abs_path: None,
        file: SourceFile::new(name, source),
    });
    diagnostics
}

fn error(message: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::error("E0054", "framework", message, span)
}

fn declared(item: &Item) -> Option<(&str, Span)> {
    match item {
        Item::Model(d) => Some((&d.name, d.name_span)),
        Item::Enum(d) => Some((&d.name, d.name_span)),
        Item::TypeAlias(d) => Some((&d.name, d.name_span)),
        Item::Trait(d) => Some((&d.name, d.name_span)),
        Item::Service(d) => Some((&d.name, d.name_span)),
        Item::View(d) => Some((&d.name, d.name_span)),
        Item::Fn(d) => Some((&d.name, d.name_span)),
        Item::Const(d) => Some((&d.name, d.name_span)),
        _ => None,
    }
}

/// `/jobs/:id` and `/jobs/:job` are the same route.
fn shape(path: &str) -> String {
    path.split('/')
        .map(|part| if part.starts_with(':') { ":" } else { part })
        .collect::<Vec<_>>()
        .join("/")
}

fn report_repeated_names(
    program: &Program,
    generated: &Program,
    app: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    let before = diagnostics.len();
    let names: HashSet<&str> = generated
        .items
        .iter()
        .filter_map(|item| declared(item).map(|(name, _)| name))
        .collect();
    for (name, span) in program.items.iter().filter_map(declared) {
        if names.contains(name) {
            diagnostics.push(
                error(format!("'app {app}' already declares '{name}'."), span).with_hint(
                    "Choose another name. To replace a page, point its route at your own view.",
                ),
            );
        }
    }
    diagnostics.len() > before
}

/// The application as source a person can edit.
pub struct Ejected {
    /// The declarations that replace the `app` block.
    pub source: String,
    pub css: String,
    /// The file with the `app` block, and its whole new text.
    pub file: PathBuf,
    pub text: String,
}

const CSS_FILE: &str = "smokestack.css";

pub fn eject(entry: &Path) -> Result<Ejected, String> {
    let (program, files, _) = crate::loader::load_project(entry)?;
    let app = program
        .apps
        .first()
        .ok_or("This project has no 'app' block to eject.")?;
    let (place, span) = files.resolve_entry(app.span);
    let file = place
        .abs_path
        .clone()
        .ok_or("The 'app' block has no file.")?;

    let ready = crate::analyze_file(entry)?;
    if ready.has_errors() {
        return Err("Fix the errors that 'smoke check' reports first.".into());
    }
    let source = ready
        .files
        .entries
        .iter()
        .find(|e| e.abs_path.is_none() && e.file.name.starts_with(FILE_PREFIX))
        .map(|e| e.file.source.clone())
        .ok_or("The 'app' block was not expanded.")?;
    let css = ready.program.stylesheets[0].source.clone();

    let old = &place.file.source;
    let rest = old[span.end..].trim_start_matches([' ', '\t']);
    let line = if rest.starts_with('\n') { "" } else { "\n" };
    let text = format!(
        "import \"./{CSS_FILE}\"\n{}{}{line}{rest}",
        &old[..span.start],
        source.trim_end(),
    );
    Ok(Ejected {
        source,
        css,
        file,
        text,
    })
}

impl Ejected {
    /// Replaces the `app` block and saves the stylesheet beside it. Nothing
    /// is written unless the result still passes every check.
    pub fn write(&self, entry: &Path) -> Result<PathBuf, String> {
        let css = self.file.with_file_name(CSS_FILE);
        if css.exists() && std::fs::read_to_string(&css).ok().as_deref() != Some(&self.css) {
            return Err(format!(
                "'{}' already exists with other rules. Move it first.",
                css.display()
            ));
        }
        let overlay = HashMap::from([
            (self.file.clone(), self.text.clone()),
            (css.clone(), self.css.clone()),
        ]);
        let after = crate::analyze_file_with_overlay(entry, &overlay)?;
        if let Some(problem) = after
            .diagnostics
            .iter()
            .find(|d| d.severity == crate::diagnostic::Severity::Error)
        {
            return Err(format!(
                "The ejected source does not pass its checks, so no file changed. {}: {}",
                problem.code, problem.message
            ));
        }
        std::fs::write(&css, &self.css)
            .map_err(|e| format!("Could not write '{}': {e}", css.display()))?;
        std::fs::write(&self.file, &self.text)
            .map_err(|e| format!("Could not write '{}': {e}", self.file.display()))?;
        Ok(css)
    }
}

struct Builder<'a> {
    program: &'a Program,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Builder<'_> {
    fn fail(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }

    fn model(&self, name: &str) -> Option<&ModelDecl> {
        self.program.items.iter().find_map(|item| match item {
            Item::Model(m) if m.name == name => Some(m),
            _ => None,
        })
    }

    fn app(&mut self, decl: &AppDecl) -> Option<App> {
        let lang = match &decl.lang {
            None => Lang::En,
            Some((text, _)) if text == "en" => Lang::En,
            Some((text, _)) if text == "es" => Lang::Es,
            Some((text, span)) => {
                self.fail(
                    error(format!("Smokestack has no texts for '{text}'."), *span)
                        .with_hint("Use lang \"en\" or lang \"es\"."),
                );
                Lang::En
            }
        };
        if let Some((color, span)) = &decl.accent {
            if color.len() != 7
                || !color.starts_with('#')
                || !color[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                self.fail(
                    error(format!("'{color}' is not a color."), *span)
                        .with_hint("Use six hexadecimal digits, such as \"#0F766E\"."),
                );
            }
        }
        if decl.resources.is_empty() {
            self.fail(
                error("An app needs at least one resource.", decl.name.1)
                    .with_hint("Add 'resource' and the name of a model."),
            );
            return None;
        }
        let mut resources: Vec<Resource> = Vec::new();
        for resource in &decl.resources {
            if resources.iter().any(|r| r.model == resource.model.0) {
                self.fail(error(
                    format!("'{}' is already a resource of this app.", resource.model.0),
                    resource.model.1,
                ));
                continue;
            }
            let Some(built) = self.resource(resource, lang) else {
                continue;
            };
            let at = resource.title.as_ref().unwrap_or(&resource.model).1;
            if TAKEN.contains(&built.slug.as_str()) {
                self.fail(
                    error(
                        format!("Smokestack already uses the address '/{}'.", built.slug),
                        at,
                    )
                    .with_hint("Choose another title: the address comes from it."),
                );
            }
            if let Some(other) = resources.iter().find(|r| r.slug == built.slug) {
                self.fail(
                    error(
                        format!(
                            "'{}' and '{}' would share the address '/{}'.",
                            other.model, built.model, built.slug
                        ),
                        at,
                    )
                    .with_hint("Give one of them another title: the address comes from it."),
                );
            }
            resources.push(built);
        }
        // Name records in use with the title the app gives them.
        let titles: Vec<(String, String)> = resources
            .iter()
            .map(|r| (r.model.clone(), r.many.clone()))
            .collect();
        for (child, _, title) in resources.iter_mut().flat_map(|r| &mut r.used_by) {
            if let Some((_, many)) = titles.iter().find(|(model, _)| model == child) {
                title.clone_from(many);
            }
        }
        let mut nav: Vec<(usize, String, String)> = Vec::new();
        for resource in &resources {
            let at = decl
                .resources
                .iter()
                .find(|r| r.model.0 == resource.model)
                .map_or(0, |r| r.model.1.start);
            nav.push((at, resource.many.clone(), format!("/{}", resource.slug)));
        }
        for ((label, at), (path, span)) in &decl.links {
            if !path.starts_with('/') || path.contains(char::is_whitespace) {
                self.fail(
                    error(format!("'{path}' is not a path of this app."), *span)
                        .with_hint("Start it with '/', as in link \"Reports\" -> \"/reports\"."),
                );
            }
            nav.push((at.start, label.clone(), path.clone()));
        }
        nav.sort_by_key(|(at, _, _)| *at);
        let title = match &decl.title {
            Some((title, _)) => title.clone(),
            None => words::human(&decl.name.0),
        };
        Some(App {
            name: decl.name.0.clone(),
            title,
            lang,
            accent: decl.accent.as_ref().map(|(color, _)| color.clone()),
            nav: nav
                .into_iter()
                .map(|(_, label, path)| (label, path))
                .collect(),
            own_routes: self
                .program
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Route(route) => Some(shape(&route.path)),
                    _ => None,
                })
                .collect(),
            resources,
        })
    }

    fn resource(&mut self, decl: &ResourceDecl, lang: Lang) -> Option<Resource> {
        let (name, at) = &decl.model;
        let Some(model) = self.model(name).cloned() else {
            let models: Vec<String> = self
                .program
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Model(m) => Some(m.name.clone()),
                    _ => None,
                })
                .collect();
            let diagnostic = error(format!("There is no model '{name}'."), *at);
            self.fail(match closest_match(name, &models) {
                Some(best) => diagnostic.with_hint(format!("Did you mean '{best}'?")),
                None => diagnostic.with_hint(format!(
                    "Declare it: model {name} {{ id: String name: String }}"
                )),
            });
            return None;
        };
        if !model.has_db_id() {
            self.fail(
                error(format!("Records of '{name}' cannot be stored."), *at).with_hint(format!(
                    "Add 'id: String' to model {name}, without type parameters."
                )),
            );
            return None;
        }

        let before = self.diagnostics.len();
        let label = |field: &str| {
            decl.labels
                .iter()
                .find(|(key, _)| key.0 == field)
                .map(|(_, text)| text.0.clone())
                .unwrap_or_else(|| words::human(field))
        };
        let fields: Vec<Field> = model
            .fields
            .iter()
            .filter(|f| f.name != "id" && !f.synthetic)
            .filter_map(|f| self.field(name, f, &label))
            .collect();
        if self.diagnostics.len() > before {
            return None;
        }

        let find = |field: &str| fields.iter().position(|f| f.name == field);
        let names: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
        let unknown = |field: &Written| {
            let diagnostic = error(
                format!(
                    "'{}' is not a field of '{name}' that a form can edit.",
                    field.0
                ),
                field.1,
            );
            match closest_match(&field.0, &names) {
                Some(best) => diagnostic.with_hint(format!("Did you mean '{best}'?")),
                None => diagnostic.with_hint(format!("Fields: {}.", names.join(", "))),
            }
        };

        let names_a_record = |f: &Field| matches!(f.kind, Kind::Text { .. }) && !f.optional;
        let named_by = match &decl.named_by {
            Some(field) => match find(&field.0) {
                None => {
                    self.fail(unknown(field));
                    return None;
                }
                Some(i) if !names_a_record(&fields[i]) => {
                    self.fail(
                        error(format!("'{}' cannot name a record.", field.0), field.1)
                            .with_hint("Use a String field that is not optional and has no @ref."),
                    );
                    return None;
                }
                Some(i) => i,
            },
            None => match naming_field(&model).and_then(find) {
                Some(i) => i,
                None => {
                    self.fail(
                        error(format!("'{name}' has no text that names a record."), *at)
                            .with_hint("Add a String field to the model, such as 'name: String'."),
                    );
                    return None;
                }
            },
        };
        if fields.iter().all(|f| f.immutable) {
            self.fail(error(
                format!("Every field of '{name}' is @immutable, so there is nothing to edit."),
                *at,
            ));
            return None;
        }

        let mut columns = vec![named_by];
        for column in &decl.columns {
            match find(&column.0) {
                None => self.fail(unknown(column)),
                Some(i) if i == named_by || !columns.contains(&i) => {
                    if i != named_by {
                        columns.push(i);
                    }
                }
                Some(_) => self.fail(error(
                    format!("The column '{}' appears twice.", column.0),
                    column.1,
                )),
            }
        }
        if columns.len() > MOST_COLUMNS {
            self.fail(
                error(
                    format!("A list shows at most {MOST_COLUMNS} columns."),
                    decl.columns[0].1,
                )
                .with_hint("The page of a record shows every field."),
            );
        }
        if decl.columns.is_empty() {
            let short = |f: &Field| !matches!(f.kind, Kind::Text { long: true, .. });
            columns.extend(
                (0..fields.len())
                    .filter(|i| *i != named_by && short(&fields[*i]))
                    .take(4),
            );
        }
        for (key, _) in &decl.labels {
            let known = find(&key.0).is_some()
                || fields.iter().any(|f| {
                    matches!(&f.kind, Kind::Choice { variants, .. } if variants.iter().any(|v| v.0 == key.0))
                });
            if !known {
                self.fail(unknown(key));
            }
        }
        let admin_writes = match &decl.write {
            None => false,
            Some((who, _)) if who == "members" => false,
            Some((who, _)) if who == "admin" => true,
            Some((who, span)) => {
                self.fail(
                    error(format!("'{who}' cannot be given write access."), *span)
                        .with_hint("Use write \"members\" or write \"admin\"."),
                );
                false
            }
        };

        let many = match &decl.title {
            Some((title, _)) => title.clone(),
            None => words::human(&words::plural(lang, name)),
        };
        let slug = Some(slug(&many))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| slug(&words::human(name)));
        let used_by = self
            .program
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Model(m) if m.has_db_id() => Some(m),
                _ => None,
            })
            .flat_map(|child| child.fields.iter().map(move |f| (child, f)))
            .filter(|(_, f)| {
                f.foreign_key.as_ref().is_some_and(|link| {
                    link.target_model == *name && link.on_delete == OnDeletePolicy::Restrict
                })
            })
            .map(|(child, f)| {
                let title = words::human(&words::plural(lang, &child.name));
                (child.name.clone(), f.name.clone(), title)
            })
            .collect();
        Some(Resource {
            model: name.clone(),
            snake: snake(name),
            slug,
            many,
            one: match &decl.one {
                Some((one, _)) => one.clone(),
                None => words::human(name),
            },
            order: if model.timestamps {
                "-created_at".into()
            } else {
                fields[named_by].name.clone()
            },
            admin_writes,
            fields,
            named_by,
            columns,
            used_by,
        })
    }

    /// `None` for a field the form leaves alone, and after an error.
    fn field(
        &mut self,
        model: &str,
        f: &ModelField,
        label: &dyn Fn(&str) -> String,
    ) -> Option<Field> {
        let (ty, optional) = match (f.ty.name.as_str(), f.ty.args.as_slice()) {
            ("Option", [inner]) => (inner, true),
            _ => (&f.ty, false),
        };
        let default = f.default.as_ref().map(plain);
        // `now()`, `uid()` and the like: the program fills this in, not a person.
        let computed = matches!(default, Some(None));
        if computed || (f.secret && f.default.is_some()) {
            return None;
        }
        let fail = |builder: &mut Self, why: String| {
            builder.fail(error(why, f.name_span).with_hint(format!(
                "Give '{}' a default value and the form leaves it alone.",
                f.name
            )));
            None
        };
        if f.secret {
            return fail(
                self,
                format!("A form cannot show '{model}.{}', which is @secret.", f.name),
            );
        }
        let kind = if let Some(link) = &f.foreign_key {
            let target = &link.target_model;
            let named_by = if target == "StackAccount" {
                Some("name".to_string())
            } else {
                self.model(target)
                    .and_then(|m| naming_field(m).map(str::to_string))
            };
            Kind::Link {
                model: target.clone(),
                named_by: named_by.unwrap_or_else(|| "id".into()),
            }
        } else {
            let choice = self.program.items.iter().find_map(|item| match item {
                Item::Enum(e)
                    if e.name == ty.name
                        && !e.variants.is_empty()
                        && e.variants.iter().all(|v| v.payload.is_none()) =>
                {
                    Some(e)
                }
                _ => None,
            });
            match (ty.name.as_str(), choice) {
                ("String", _) => text_kind(&f.name),
                ("Int", _) => Kind::Int,
                ("Float", _) => Kind::Float,
                ("Bool", _) if !optional => Kind::Bool,
                (_, Some(choice)) => Kind::Choice {
                    name: choice.name.clone(),
                    variants: choice
                        .variants
                        .iter()
                        .map(|v| (v.name.clone(), label(&v.name)))
                        .collect(),
                },
                _ if f.default.is_some() => return None,
                _ => {
                    return fail(
                        self,
                        format!(
                            "A form cannot edit '{model}.{}', of type {}.",
                            f.name,
                            f.ty.display()
                        ),
                    )
                }
            }
        };
        if f.name.starts_with('_') || source::calls(&f.name) || RESERVED.contains(&&*f.name) {
            self.fail(
                error(
                    format!("Smokestack needs the name '{}' for itself.", f.name),
                    f.name_span,
                )
                .with_hint("Rename the field."),
            );
            return None;
        }
        let default = default.flatten();
        // An empty link points nowhere: a person has to choose.
        let default = default.filter(|_| optional || !matches!(kind, Kind::Link { .. }));
        Some(Field {
            label: label(&f.name),
            start: start(&kind, optional, f.default.as_ref()),
            // A comparison already has its parentheses.
            rule: f.constraint.as_ref().and_then(|rule| {
                let text = plain(rule)?;
                Some(match rule.kind {
                    ExprKind::Binary { .. } => text,
                    _ => format!("({text})"),
                })
            }),
            name: f.name.clone(),
            kind,
            optional,
            unique: f.unique,
            immutable: f.immutable,
            default,
        })
    }
}

/// Names the generated services and views use beside a parameter of the same name.
const RESERVED: &[&str] = &[
    "q", "page", "db", "auth", "ui", "storage", "ok", "err", "some", "none", "uid", "now", "max",
    "min", "item", "found",
];

/// The field that says which record this is.
fn naming_field(model: &ModelDecl) -> Option<&str> {
    let texts = || {
        model.fields.iter().filter(|f| {
            f.ty.name == "String"
                && f.name != "id"
                && !f.secret
                && !f.synthetic
                && f.foreign_key.is_none()
        })
    };
    let usual = [
        "name", "title", "label", "subject", "nombre", "titulo", "asunto", "email", "code",
    ];
    usual
        .iter()
        .find_map(|name| texts().find(|f| f.name == *name))
        .or_else(|| texts().next())
        .map(|f| f.name.as_str())
}

fn text_kind(field: &str) -> Kind {
    let name = field.to_lowercase();
    let parts: Vec<&str> = name.split('_').collect();
    let has = |words: &[&str]| parts.iter().any(|part| words.contains(part));
    let long = has(&[
        "notes",
        "note",
        "description",
        "body",
        "content",
        "details",
        "comment",
        "comments",
        "message",
        "bio",
        "summary",
        "notas",
        "nota",
        "descripcion",
        "contenido",
        "detalle",
        "detalles",
        "comentario",
        "comentarios",
        "mensaje",
        "observaciones",
        "resumen",
    ]);
    let input = if has(&["email", "correo"]) {
        "email"
    } else if has(&["phone", "tel", "mobile", "telefono", "movil", "celular"]) {
        "tel"
    } else if has(&["url", "website", "web"]) {
        "url"
    } else if has(&["date", "due", "deadline", "birthday", "fecha", "vence"]) {
        "date"
    } else {
        "text"
    };
    Kind::Text { input, long }
}

/// A simple expression as source. `None` when it computes something new.
fn plain(expr: &Expr) -> Option<String> {
    Some(match &expr.kind {
        ExprKind::Int(v) => v.to_string(),
        ExprKind::Float(v) => format!("{v:?}"),
        ExprKind::Bool(v) => v.to_string(),
        ExprKind::Str(text) => source::quote(text),
        ExprKind::Ident(name) => name.clone(),
        ExprKind::Field { object, field } => format!("{}.{field}", plain(object)?),
        ExprKind::Unary { op, expr } => {
            let sign = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
            };
            format!("{sign}{}", plain(expr)?)
        }
        ExprKind::Binary { left, op, right } => {
            let op = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Neq => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::LtEq => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::GtEq => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::Range | BinaryOp::RangeInclusive => return None,
            };
            format!("({} {op} {})", plain(left)?, plain(right)?)
        }
        // `text.len()`, `text.contains("@")`: a method of the value itself.
        ExprKind::Call { callee, args } if matches!(callee.kind, ExprKind::Field { .. }) => {
            let args: Option<Vec<String>> = args.iter().map(|a| plain(&a.value)).collect();
            format!("{}({})", plain(callee)?, args?.join(", "))
        }
        _ => return None,
    })
}

/// What a form shows before anybody types.
fn start(kind: &Kind, optional: bool, default: Option<&Expr>) -> String {
    let empty = || match kind {
        Kind::Bool => "false".to_string(),
        _ => "\"\"".to_string(),
    };
    let Some(default) = default.filter(|_| !optional && !matches!(kind, Kind::Link { .. })) else {
        return empty();
    };
    match (kind, &default.kind) {
        (Kind::Text { .. } | Kind::Bool, _) => plain(default).unwrap_or_else(empty),
        (_, ExprKind::Int(v)) => format!("\"{v}\""),
        (_, ExprKind::Float(v)) => format!("\"{v}\""),
        (Kind::Choice { .. }, ExprKind::Field { field, .. }) => format!("\"{field}\""),
        _ => match plain(default) {
            Some(text) => format!("({text}).to_string()"),
            None => empty(),
        },
    }
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut lower_before = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && lower_before {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
        lower_before = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    out
}

/// `Órdenes de trabajo` becomes `ordenes-de-trabajo`.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The stylesheet, with the accent of the app in both color schemes.
fn styles(app: &App) -> String {
    let Some(accent) = &app.accent else {
        return STYLES.to_string();
    };
    let on = |color: &str| {
        if contrast(color, "#ffffff") >= contrast(color, "#0b0c0d") {
            "#ffffff"
        } else {
            "#0b0c0d"
        }
    };
    // Lighten a dark accent until it stands out from the dark surface.
    let dark = (0..=10)
        .map(|step| lighten(accent, step as f64 / 10.0))
        .find(|color| contrast(color, "#131517") >= 4.5)
        .unwrap_or_else(|| "#ffffff".into());
    let light = accent.to_lowercase();
    format!(
        "{STYLES}\n/* Accent of this app */\n.smokestack {{ --stack-accent: {light}; --stack-on-accent: {}; --stack-focus: {light}; }}\n@media (prefers-color-scheme: dark) {{\n  .smokestack {{ --stack-accent: {dark}; --stack-on-accent: {}; --stack-focus: {dark}; }}\n}}\n",
        on(&light),
        on(&dark)
    )
}

fn channels(hex: &str) -> [f64; 3] {
    [1, 3, 5].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0) as f64)
}

fn lighten(hex: &str, amount: f64) -> String {
    let [r, g, b] = channels(hex).map(|v| (v + (255.0 - v) * amount).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Contrast ratio of WCAG 2.
fn contrast(a: &str, b: &str) -> f64 {
    let luminance = |hex: &str| {
        let [r, g, b] = channels(hex).map(|v| {
            let v = v / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
