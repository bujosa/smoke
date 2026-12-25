//! Writes the Smoke source of a Smokestack application.
use super::words::{self, Lang};
use super::{App, Field, Kind, Resource};

const ACCOUNTS: &str = include_str!("accounts.smoke");
const RESOURCE: &str = include_str!("resource.smoke");

/// Whether the source of an app calls a function with this name, so that a
/// parameter or a state with the same name would hide it.
pub fn calls(name: &str) -> bool {
    name.starts_with("stack_")
        && (ACCOUNTS.contains(&format!("\nfn {name}("))
            || ["_page", "_label", "_tone"]
                .iter()
                .any(|end| name.ends_with(end)))
}
/// Most options a selector loads. Above this it also offers a search.
const OPTIONS: usize = 200;

/// Text between quotes. The lexer marks an escaped `{` with U+E000.
pub(super) fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '{' | '\u{E000}' => out.push_str("\\{"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The same, for a place that already has its quotes.
fn inner(text: &str) -> String {
    let quoted = quote(text);
    quoted[1..quoted.len() - 1].to_string()
}

/// Replaces `$name$` with a value of `values` or with a text of the app's language.
/// Values go in as they are, so their own `$` signs mean nothing. A line with only
/// an empty value disappears.
fn fill(template: &str, lang: Lang, app: &str, values: &[(&str, String)]) -> String {
    let is_empty = |line: &str| {
        let name = line
            .trim()
            .strip_prefix('$')
            .and_then(|l| l.strip_suffix('$'));
        name.is_some_and(|name| values.iter().any(|(k, v)| *k == name && v.is_empty()))
    };
    let template: String = template
        .split_inclusive('\n')
        .filter(|line| !is_empty(line))
        .collect();
    let mut out = String::with_capacity(template.len() * 2);
    let mut rest = template.as_str();
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let name = rest.split_once('$').map(|(name, _)| name).filter(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
        });
        let Some(name) = name else {
            out.push('$');
            continue;
        };
        rest = &rest[name.len() + 1..];
        if let Some((_, value)) = values.iter().find(|(key, _)| *key == name) {
            out.push_str(value);
        } else {
            out.push_str(&words::get(lang, name).replace("$app$", app));
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn app(app: &App) -> String {
    let nav: Vec<String> = app
        .nav
        .iter()
        .map(|(label, path)| {
            format!(
                "Link({}, to: {}, class: \"s-nav-link\", current: section == {})",
                quote(label),
                quote(path),
                quote(path)
            )
        })
        .collect();
    let mark = app
        .title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "•".into());
    let title = inner(&app.title);
    let mut out = fill(
        ACCOUNTS,
        app.lang,
        &title,
        &[
            ("app", title.clone()),
            ("mark", mark),
            ("nav", nav.join("\n")),
        ],
    );
    for index in 0..app.resources.len() {
        out.push_str(&resource(app, index));
    }
    out.push('\n');
    for (path, view) in routes(app) {
        out.push_str(&format!("route \"{path}\" -> {view}\n"));
    }
    out.push_str(&access_test(app));
    crate::fmt::format_source(&tidy(&out))
}

/// A route of the project replaces the one written here.
fn routes(app: &App) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> =
        vec![("/".into(), format!("{}List", app.resources[0].model))];
    for r in &app.resources {
        for (path, view) in [("", "List"), ("/new", "New"), ("/:id", "Form")] {
            all.push((format!("/{}{path}", r.slug), format!("{}{view}", r.model)));
        }
    }
    for (path, view) in [
        ("/sign-in", "StackSignIn"),
        ("/team", "StackTeam"),
        ("/team/new", "StackNewPerson"),
        ("/team/:id", "StackPerson"),
        ("/account", "StackMyAccount"),
    ] {
        all.push((path.into(), view.into()));
    }
    all.retain(|(path, _)| !app.own_routes.contains(&super::shape(path)));
    all
}

/// Empty placeholders leave blank lines behind: keep at most one, and none inside braces.
fn tidy(source: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in source.lines() {
        let line = line.trim();
        let after_open = lines
            .last()
            .is_some_and(|last| last.is_empty() || last.ends_with(['{', '(', '[']));
        if line.is_empty() && after_open {
            continue;
        }
        if line.starts_with('}') && lines.last().is_some_and(|last| last.is_empty()) {
            lines.pop();
        }
        lines.push(line);
    }
    lines.join("\n") + "\n"
}

/// Nobody without a session gets past any endpoint, whatever the arguments.
fn access_test(app: &App) -> String {
    let refused = quote(&format!("401: {}", words::get(app.lang, "signed_out")));
    let mut calls = vec![
        "StackAccounts.me()".to_string(),
        "StackAccounts.people()".into(),
    ];
    for resource in &app.resources {
        let api = format!("{}Api", resource.model);
        let sample = |field: &&Field| match &field.kind {
            _ if field.optional => "None".to_string(),
            Kind::Text { .. } | Kind::Link { .. } => "\"x\"".into(),
            Kind::Int => "1".into(),
            Kind::Float => "1.0".into(),
            Kind::Bool => "true".into(),
            Kind::Choice { name, variants, .. } => format!("{name}.{}", variants[0].0),
        };
        let create: Vec<_> = ordered(&resource.fields).iter().map(sample).collect();
        let update: Vec<_> = changeable(resource).iter().map(sample).collect();
        calls.push(format!("{api}.list()"));
        calls.push(format!("{api}.by_id(\"x\")"));
        calls.push(format!("{api}.create({})", create.join(", ")));
        calls.push(format!("{api}.update(\"x\", {})", update.join(", ")));
        calls.push(format!("{api}.remove(\"x\")"));
        for (field, _, _) in links(&resource.fields) {
            calls.push(format!("{api}.{}_options()", field.name));
            calls.push(format!("{api}.by_{}(\"x\")", field.name));
        }
    }
    let checks: Vec<String> = calls
        .iter()
        .map(|call| {
            format!("match {call} {{ Err(reason) => {{ assert reason == {refused} }} Ok(_) => {{ assert false }} }}")
        })
        .collect();
    format!(
        "\ntest {} {{\nauth.act_as(\"nobody\", \"session\")\n{}\n}}\n",
        quote(&format!(
            "{}: every page and record needs a session",
            app.name
        )),
        checks.join("\n")
    )
}

fn links(fields: &[Field]) -> Vec<(&Field, &str, &str)> {
    fields
        .iter()
        .filter_map(|f| match &f.kind {
            Kind::Link { model, named_by } => Some((f, model.as_str(), named_by.as_str())),
            _ => None,
        })
        .collect()
}

/// Parameters without a default come first.
fn ordered(fields: &[Field]) -> Vec<&Field> {
    let (required, with_default): (Vec<_>, Vec<_>) =
        fields.iter().partition(|f| f.default.is_none());
    required.into_iter().chain(with_default).collect()
}

fn changeable(resource: &Resource) -> Vec<&Field> {
    resource.fields.iter().filter(|f| !f.immutable).collect()
}

fn type_of(field: &Field) -> String {
    let name = match &field.kind {
        Kind::Text { .. } | Kind::Link { .. } => "String",
        Kind::Int => "Int",
        Kind::Float => "Float",
        Kind::Bool => "Bool",
        Kind::Choice { name, .. } => name,
    };
    if field.optional {
        format!("Option<{name}>")
    } else {
        name.to_string()
    }
}

/// What the service stores for a parameter.
fn stored(field: &Field) -> String {
    match field.kind {
        Kind::Text { .. } if !field.optional => format!("{}: {}.trim()", field.name, field.name),
        _ => format!("{}: {}", field.name, field.name),
    }
}

fn join(lines: impl IntoIterator<Item = String>) -> String {
    lines.into_iter().collect::<Vec<_>>().join("\n")
}

fn label_fn(resource: &Resource, field: &Field) -> String {
    format!("stack_{}_{}_label", resource.snake, field.name)
}

fn tone_fn(resource: &Resource, field: &Field) -> String {
    format!("stack_{}_{}_tone", resource.snake, field.name)
}

/// The checks a service makes before it writes.
fn checks(app: &App, resource: &Resource, fields: &[&Field], updating: bool) -> String {
    let say = |key: &str, f: &Field| quote(&words::get(app.lang, key).replace("{}", &f.label));
    let mut out = Vec::new();
    for f in fields {
        let name = &f.name;
        if matches!(f.kind, Kind::Text { .. }) && !f.optional && f.default.is_none() {
            out.push(format!(
                "if {name}.trim().is_empty() {{ return err({}) }}",
                say("field_missing", f)
            ));
        }
        if let Some(rule) = &f.rule {
            out.push(format!(
                "if !{rule} {{ return err({}) }}",
                say("field_rule", f)
            ));
        }
        if let Kind::Link { model, .. } = &f.kind {
            let missing = format!(
                "if !db.exists({}, {}) {{ return err({}) }}",
                quote(model),
                if f.optional { "_linked" } else { name },
                say("field_choose", f)
            );
            out.push(if f.optional {
                format!("if let Some(_linked) = {name} {{ {missing} }}")
            } else {
                missing
            });
        }
        if f.unique {
            let other = if updating { ", id_ne: id" } else { "" };
            let taken = |value: &str| {
                format!(
                    "if db.count({}, {name}: {value}{other}) > 0 {{ return err({}) }}",
                    quote(&resource.model),
                    quote(&format!(
                        "409: {}",
                        words::get(app.lang, "field_taken").replace("{}", &f.label)
                    ))
                )
            };
            out.push(if f.optional {
                format!("if let Some(_value) = {name} {{ {} }}", taken("_value"))
            } else if matches!(f.kind, Kind::Text { .. }) {
                taken(&format!("{name}.trim()"))
            } else {
                taken(name)
            });
        }
    }
    join(out)
}

/// A row of a list. `from` is where the names of linked records live.
fn cells(app: &App, resource: &Resource, columns: &[&Field], from: &str) -> String {
    let mut badge = false;
    join(columns.iter().enumerate().map(|(i, f)| {
        let value = format!("item.{}", f.name);
        if i == 0 {
            return format!("Text({value}, class: \"s-cell s-first\")");
        }
        let one = |value: &str| match &f.kind {
            Kind::Text { .. } => format!("Text({value})"),
            Kind::Int | Kind::Float => format!("Text({value}.to_string())"),
            Kind::Bool => format!(
                "Text(if {value} {{ {} }} else {{ {} }})",
                quote(words::get(app.lang, "yes")),
                quote(words::get(app.lang, "no"))
            ),
            Kind::Choice { .. } => format!(
                "Badge(text: {}({value}), tone: {}({value}))",
                label_fn(resource, f),
                tone_fn(resource, f)
            ),
            Kind::Link { .. } => {
                format!("Text({from}{}_names.get({value}).unwrap_or(\"—\"))", f.name)
            }
        };
        let shown = if f.optional {
            format!(
                "if let Some(value) = {value} {{ {} }} else {{ Text(\"—\") }}",
                one("value")
            )
        } else if matches!(f.kind, Kind::Text { .. }) {
            format!("Text(if {value} == \"\" {{ \"—\" }} else {{ {value} }})")
        } else {
            one(&value)
        };
        let class = match f.kind {
            Kind::Int | Kind::Float => "s-cell s-num",
            Kind::Choice { .. } if !badge => {
                badge = true;
                "s-cell s-state"
            }
            _ => "s-cell",
        };
        format!(
            "Row(class: \"{class}\") {{\nText({}, class: \"s-tag\")\n{shown}\n}}",
            quote(&f.label)
        )
    }))
}

fn headers(columns: &[&Field]) -> String {
    join(columns.iter().map(|f| {
        let class = if matches!(f.kind, Kind::Int | Kind::Float) {
            "s-cell s-num"
        } else {
            "s-cell"
        };
        format!("Text({}, class: \"{class}\")", quote(&f.label))
    }))
}

/// The control of a field in the form.
fn control(app: &App, f: &Field, blocked: &str) -> String {
    let label = quote(&f.label);
    let state = format!("field_{}", f.name);
    let blocked = if f.immutable {
        format!("{blocked} || id != \"\"")
    } else {
        blocked.to_string()
    };
    let word = |key: &str| words::get(app.lang, key);
    let control = match &f.kind {
        Kind::Bool => {
            return format!(
                "Row(class: \"s-check\") {{\nCheckbox(checked: bind {state}, label: {label}, disabled: {blocked})\nText({label}, class: \"s-label\")\n}}"
            )
        }
        Kind::Text { long: true, .. } => {
            format!("Textarea(value: bind {state}, label: {label}, rows: 5, disabled: {blocked})")
        }
        Kind::Text { input: "text", .. } => {
            format!("Input(value: bind {state}, label: {label}, disabled: {blocked}, on_submit: save)")
        }
        Kind::Text { input, .. } => format!(
            "Input(value: bind {state}, label: {label}, kind: \"{input}\", disabled: {blocked}, on_submit: save)"
        ),
        Kind::Int | Kind::Float => format!(
            "Input(value: bind {state}, label: {label}, kind: \"number\", disabled: {blocked}, on_submit: save)"
        ),
        Kind::Choice { variants, .. } => {
            let empty = f.optional || f.default.is_none();
            let first = quote(word(if f.optional { "none" } else { "choose" }));
            let (mut options, mut labels) = if empty {
                (vec!["\"\"".to_string()], vec![first])
            } else {
                (Vec::new(), Vec::new())
            };
            options.extend(variants.iter().map(|(name, _)| quote(name)));
            labels.extend(variants.iter().map(|(_, text)| quote(text)));
            format!(
                "Select(value: bind {state}, options: [{}], labels: [{}], label: {label}, disabled: {blocked})",
                options.join(", "),
                labels.join(", ")
            )
        }
        Kind::Link { model, .. } => {
            let name = &f.name;
            let first = quote(word(if f.optional { "none" } else { "choose" }));
            let find = quote(&word("find_option").replace("{}", &words::lower_first(&f.label)));
            let mut out = format!(
                "if many_{name} {{ Input(value: bind find_{name}, kind: \"search\", label: {find}, placeholder: {find}, disabled: {blocked}, on_change: (_) => load_{name}()) }}\nSelect(value: bind {state}, options: [\"\"].concat(choices_{name}.map((o) => o.id)), labels: [{first}].concat(choices_{name}.map((o) => o.label)), label: {label}, disabled: {blocked})"
            );
            // A form that needs a client is a dead end while there are none.
            if let Some(target) = app
                .resources
                .iter()
                .find(|r| r.model == *model && !r.admin_writes)
            {
                out.push_str(&format!(
                    "\nif !loading && !many_{name} && choices_{name}.is_empty() {{ Link({}, to: \"/{}/new\", class: \"s-hint\") }}",
                    quote(&target.add(app.lang)),
                    target.slug
                ));
            }
            out
        }
    };
    format!("Column(class: \"s-field\") {{\nText({label}, class: \"s-label\")\n{control}\n}}")
}

/// Text built from the enum field a list can be filtered by: the field, its
/// type and the variants with their labels.
type FilterText<'a> = &'a dyn Fn(&Field, &str, &[(String, String)]) -> String;

fn resource(app: &App, index: usize) -> String {
    let r = &app.resources[index];
    let lang = app.lang;
    let word = |key: &str| words::get(lang, key);
    let model = &r.model;
    let links_here = links(&r.fields);
    let choices: Vec<_> = r
        .fields
        .iter()
        .filter_map(|f| match &f.kind {
            Kind::Choice { name, variants } => Some((f, name, variants)),
            _ => None,
        })
        .collect();
    let columns: Vec<&Field> = r.columns.iter().map(|i| &r.fields[*i]).collect();
    // `q` and `page` are the other parameters of the list.
    let filter = choices
        .iter()
        .find(|(f, _, _)| !f.optional && !matches!(f.name.as_str(), "q" | "page"));
    let create = ordered(&r.fields);
    let update = changeable(r);

    let mut helpers = Vec::new();
    for (f, name, variants) in &choices {
        let arms = |value: &dyn Fn(&(String, String)) -> String| {
            join(
                variants
                    .iter()
                    .map(|v| format!("{name}.{} => {}", v.0, value(v))),
            )
        };
        helpers.push(format!(
            "fn {}(value: {name}) -> String {{\nmatch value {{\n{}\n}}\n}}",
            label_fn(r, f),
            arms(&|v| quote(&v.1))
        ));
        if r.columns.iter().any(|i| r.fields[*i].name == f.name) {
            helpers.push(format!(
                "fn {}(value: {name}) -> String {{\nmatch value {{\n{}\n}}\n}}",
                tone_fn(r, f),
                arms(&|v| quote(tone(&v.0)))
            ));
        }
    }
    if !links_here.is_empty() {
        let loads = links_here.iter().map(|(f, target, named_by)| {
            let id = if f.optional {
                format!("item.{}.unwrap_or(\"\")", f.name)
            } else {
                format!("item.{}", f.name)
            };
            format!(
                "let mut {0}_names: Map<String> = {{:}}\nfor linked in db.where({1}, id_in: items.map((item) => {id}), limit: 100) {{ {0}_names.set(linked.id, linked.{named_by}) }}",
                f.name,
                quote(target)
            )
        });
        let names: Vec<_> = links_here
            .iter()
            .map(|(f, _, _)| format!("{0}_names: {0}_names", f.name))
            .collect();
        helpers.push(format!(
            "// Adds the names of linked records, with one query for each kind.\nfn stack_{}_page(items: List<{model}>, total: Int) -> {model}Page uses [db.read] {{\n{}\n{model}Page(items: items, total: total, {})\n}}",
            r.snake,
            join(loads),
            names.join(", ")
        ));
    }
    let page_of = |count: &str| {
        if links_here.is_empty() {
            format!("{model}Page(items: items, total: {count})")
        } else {
            format!("stack_{}_page(items, {count})", r.snake)
        }
    };

    let mut lookups = Vec::new();
    for (f, target, named_by) in &links_here {
        let name = &f.name;
        let target = quote(target);
        lookups.push(format!(
            "// Options for a selector. `keep` stays in the list even when it does not match.\n@get \"/options/{name}\"\nfn {name}_options(q: String = \"\", keep: String = \"\") -> Result<List<StackOption>, String> uses [auth.user, db.read] {{\nlet _ = stack_member()?\nlet found = db.where({target}, {named_by}_contains: q.trim(), order_by: \"{named_by}\", limit: {OPTIONS}).map((item) => StackOption(id: item.id, label: item.{named_by}))\nif keep == \"\" || found.any((item) => item.id == keep) {{ return ok(found) }}\nmatch db.find({target}, keep) {{\nSome(item) => ok([StackOption(id: item.id, label: item.{named_by})].concat(found))\nNone => ok(found)\n}}\n}}\n"
        ));
        lookups.push(format!(
            "@get \"/by/{name}/:id\"\nfn by_{name}(id: String) -> Result<{model}Page, String> uses [auth.user, db.read] {{\nlet _ = stack_member()?\nlet items = db.where(\"{model}\", {name}: id, order_by: \"{}\", limit: 10)\nok({})\n}}\n",
            r.order,
            page_of(&format!("db.count(\"{model}\", {name}: id)"))
        ));
    }

    // Lists of other resources that point at this one.
    let related: Vec<(&Resource, &Field)> = app
        .resources
        .iter()
        .flat_map(|other| {
            links(&other.fields)
                .into_iter()
                .filter(|(_, target, _)| *target == r.model)
                .map(move |(f, _, _)| (other, f))
        })
        .collect();
    let related_state = |other: &Resource, f: &Field| format!("related_{}_{}", other.snake, f.name);

    let blocked = if r.admin_writes {
        "loading || !may_write"
    } else {
        "loading"
    };
    let form_states = join(r.fields.iter().flat_map(|f| {
        let mut out = vec![match f.kind {
            Kind::Bool => format!("state field_{}: Bool = {}", f.name, f.start),
            _ => format!("state field_{}: String = {}", f.name, f.start),
        }];
        if matches!(f.kind, Kind::Link { .. }) {
            out.push(format!("state choices_{}: List<StackOption> = []", f.name));
            out.push(format!("state many_{}: Bool = false", f.name));
            out.push(format!("state find_{}: String = \"\"", f.name));
        }
        out
    }));
    let related_states = join(related.iter().map(|(other, f)| {
        let names = links(&other.fields)
            .iter()
            .fold(String::new(), |names, (f, _, _)| {
                names + ", " + &f.name + "_names: {:}"
            });
        format!(
            "state {}: {1}Page = {1}Page(items: [], total: 0{names})",
            related_state(other, f),
            other.model
        )
    }));
    let form_loads = join(r.fields.iter().map(|f| {
        let (name, value) = (&f.name, format!("found.{}", f.name));
        let text = |value: &str| match f.kind {
            Kind::Text { .. } | Kind::Link { .. } | Kind::Bool => value.to_string(),
            _ => format!("{value}.to_string()"),
        };
        if f.optional {
            format!(
                "field_{name} = match {value} {{ Some(value) => {} None => \"\" }}",
                text("value")
            )
        } else {
            format!("field_{name} = {}", text(&value))
        }
    }));
    let form_checks = join(r.fields.iter().filter_map(|f| {
        let name = &f.name;
        let say = |key: &str| quote(&word(key).replace("{}", &f.label));
        let (parsed, message) = match &f.kind {
            Kind::Int => (
                format!("field_{name}.trim().parse_int()"),
                say("field_integer"),
            ),
            Kind::Float => (
                format!("field_{name}.trim().parse_float()"),
                say("field_number"),
            ),
            Kind::Choice { name: kind, .. } => {
                (format!("{kind}.parse(field_{name})"), say("field_choose"))
            }
            _ => return None,
        };
        let given = if f.optional {
            format!("field_{name}.trim() != \"\" && ")
        } else {
            String::new()
        };
        Some(format!(
            "let value_{name} = {parsed}\nif {given}value_{name}.is_none() {{\nproblem = {message}\nreturn\n}}"
        ))
    }));
    let argument = |f: &&Field| {
        let name = &f.name;
        match &f.kind {
            Kind::Text { .. } | Kind::Link { .. } if f.optional => {
                format!("stack_optional(field_{name})")
            }
            Kind::Text { .. } | Kind::Link { .. } | Kind::Bool => format!("field_{name}"),
            _ if f.optional => format!("value_{name}"),
            Kind::Int => format!("value_{name}.unwrap_or(0)"),
            Kind::Float => format!("value_{name}.unwrap_or(0.0)"),
            Kind::Choice {
                name: kind,
                variants,
            } => format!("value_{name}.unwrap_or({kind}.{})", variants[0].0),
        }
    };
    let arguments = |fields: &[&Field]| fields.iter().map(argument).collect::<Vec<_>>().join(", ");
    let params = |fields: &[&Field], defaults: bool| {
        fields
            .iter()
            .map(|f| match &f.default {
                Some(value) if defaults => format!("{}: {} = {value}", f.name, type_of(f)),
                _ => format!("{}: {}", f.name, type_of(f)),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let values = |fields: &[&Field]| {
        fields
            .iter()
            .map(|f| stored(f))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let related_sections = join(related.iter().map(|(other, f)| {
        let state = related_state(other, f);
        let shown: Vec<&Field> = other
            .columns
            .iter()
            .map(|i| &other.fields[*i])
            .filter(|column| column.name != f.name)
            .take(3)
            .collect();
        // Two fields may point at the same model: say which one this is.
        let many_ways = related.iter().filter(|(o, _)| o.model == other.model).count() > 1;
        let title = if many_ways {
            format!("{} · {}", other.many, f.label)
        } else {
            other.many.clone()
        };
        format!(
            "if {state}.total > 0 {{\nColumn(class: \"s-related\") {{\nHeading({}, level: 2, class: \"s-section\")\nColumn(class: \"s-table s-cols-{}\") {{\nRow(class: \"s-row s-head\") {{\n{}\n}}\nfor item in {state}.items {{\nLink(to: \"/{}/{{item.id}}\", class: \"s-row s-item\", key: item.id) {{\n{}\n}}\n}}\n}}\nif {state}.total > 10 {{ Text({}, class: \"s-hint\") }}\n}}\n}}",
            quote(&title),
            shown.len(),
            headers(&shown),
            other.slug,
            cells(app, other, &shown, &format!("{state}.")),
            quote(word("latest"))
        )
    }));
    let related_action = if related.is_empty() {
        String::new()
    } else {
        let loads = join(related.iter().map(|(other, f)| {
            format!(
                "if let Ok(found) = {}Api.by_{}(id) {{ {} = found }}",
                other.model,
                f.name,
                related_state(other, f)
            )
        }));
        format!("fn load_related() uses [ui, net] {{\n{loads}\n}}")
    };
    let mut watched: Vec<&str> = vec![model];
    for (_, target, _) in &links_here {
        if !watched.contains(target) {
            watched.push(target);
        }
    }
    let mut related_models: Vec<&str> = Vec::new();
    for (other, _) in &related {
        if !related_models.contains(&other.model.as_str()) {
            related_models.push(&other.model);
        }
    }
    let only = |yes: bool, text: &str| if yes { text.to_string() } else { String::new() };
    let filter_text = |build: FilterText| {
        filter
            .map(|(f, name, variants)| build(f, name, variants))
            .unwrap_or_default()
    };
    let filter_where = filter_text(&|f, _, _| format!(", {}_in: _choices", f.name));
    let empty = word("empty").replace("{}", &words::lower_first(&r.many));
    let search = word("search").replace("{}", &words::lower_first(&r.fields[r.named_by].label));
    fill(
        RESOURCE,
        lang,
        &inner(&app.title),
        &[
            ("Model", model.clone()),
            ("slug", r.slug.clone()),
            ("many_note", r.many.replace(['\n', '\r'], " ")),
            ("many", inner(&r.many)),
            ("one", inner(&r.one)),
            ("add", inner(&r.add(lang))),
            ("search", inner(&search)),
            ("empty", inner(&empty)),
            ("named_by", r.fields[r.named_by].name.clone()),
            ("order", r.order.clone()),
            (
                "page_result",
                page_of(&format!(
                    "db.count(\"{model}\", {}_contains: q.trim(){filter_where})",
                    r.fields[r.named_by].name
                )),
            ),
            (
                "writer",
                if r.admin_writes {
                    "stack_admin"
                } else {
                    "stack_member"
                }
                .into(),
            ),
            (
                "helpers",
                helpers
                    .iter()
                    .fold(String::new(), |all, text| all + text + "\n\n"),
            ),
            ("lookups", lookups.join("\n")),
            (
                "page_fields",
                join(
                    links_here
                        .iter()
                        .map(|(f, _, _)| format!("{}_names: Map<String>", f.name)),
                ),
            ),
            (
                "filter_param",
                filter_text(&|f, name, _| format!(", {}: Option<{name}> = None", f.name)),
            ),
            (
                "filter_values",
                filter_text(&|f, name, _| {
                    format!(
                        "let _choices = match {} {{\nSome(one) => [one]\nNone => {name}.values()\n}}",
                        f.name
                    )
                }),
            ),
            ("filter_where", filter_where.clone()),
            (
                "filter_state",
                only(filter.is_some(), "state filter: String = \"\""),
            ),
            (
                "filter_argument",
                filter_text(&|_, name, _| format!(", {name}.parse(filter)")),
            ),
            (
                "filter_used",
                only(filter.is_some(), " || filter != \"\""),
            ),
            (
                "filter_action",
                only(
                    filter.is_some(),
                    "fn show(value: String) uses [ui, net] {\nfilter = value\npage = 1\nreload()\n}",
                ),
            ),
            (
                "filter_buttons",
                filter_text(&|f, name, _| {
                    format!(
                        "Row(class: \"s-filters\") {{\nButton(label: {}, variant: \"ghost\", size: \"sm\", active: filter == \"\", on_click: () => show(\"\"))\nfor value in {name}.values() {{\nButton(label: {}(value), variant: \"ghost\", size: \"sm\", key: value.to_string(), active: filter == value.to_string(), on_click: () => show(value.to_string()))\n}}\n}}",
                        quote(word("all")),
                        label_fn(r, f)
                    )
                }),
            ),
            ("create_params", params(&create, true)),
            ("create_values", values(&r.fields.iter().collect::<Vec<_>>())),
            (
                "create_checks",
                checks(app, r, &r.fields.iter().collect::<Vec<_>>(), false),
            ),
            ("create_arguments", arguments(&create)),
            ("update_params", params(&update, false)),
            ("update_values", values(&update)),
            ("update_checks", checks(app, r, &update, true)),
            ("update_arguments", arguments(&update)),
            (
                "remove_checks",
                join(r.used_by.iter().map(|(child, field, title)| {
                    format!(
                        "if db.count({}, {field}: id) > 0 {{ return err({}) }}",
                        quote(child),
                        quote(&format!("409: {}", word("in_use").replace("{}", title)))
                    )
                })),
            ),
            (
                "name_states",
                join(
                    links_here
                        .iter()
                        .map(|(f, _, _)| format!("state {}_names: Map<String> = {{:}}", f.name)),
                ),
            ),
            (
                "name_loads",
                join(
                    links_here
                        .iter()
                        .map(|(f, _, _)| format!("{0}_names = found.{0}_names", f.name)),
                ),
            ),
            (
                "write_state",
                only(r.admin_writes, "state may_write: Bool = false"),
            ),
            (
                "write_mount",
                only(
                    r.admin_writes,
                    "may_write = storage.get(\"smokestack.admin\") == \"true\"",
                ),
            ),
            ("if_write", only(r.admin_writes, "if may_write { ")),
            ("end_write", only(r.admin_writes, " }")),
            ("watched", watched.join(", ")),
            ("column_count", columns.len().to_string()),
            ("headers", headers(&columns)),
            ("cells", cells(app, r, &columns, "")),
            (
                "form_states",
                [form_states, related_states]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            ("form_loads", form_loads),
            ("form_checks", form_checks),
            (
                "controls",
                join(r.fields.iter().map(|f| control(app, f, blocked))),
            ),
            (
                "choice_loads",
                join(links_here.iter().map(|(f, _, _)| {
                    format!(
                        "load_{0}()\nmany_{0} = choices_{0}.len() >= {OPTIONS}",
                        f.name
                    )
                })),
            ),
            (
                "choice_actions",
                join(links_here.iter().map(|(f, _, _)| {
                    format!(
                        "fn load_{0}() uses [ui, net] {{\nlet asked = find_{0}\nmatch {model}Api.{0}_options(asked, field_{0}) {{\nOk(found) => {{ if asked == find_{0} {{ choices_{0} = found }} }}\nErr(reason) => {{ problem = stack_failed(reason) }}\n}}\n}}",
                        f.name
                    )
                })),
            ),
            (
                "related_live",
                only(
                    !related.is_empty(),
                    &format!(
                        "on_live [{}] {{ if ui.get_token() != \"\" && id != \"\" {{ load_related() }} }}",
                        related_models.join(", ")
                    ),
                ),
            ),
            (
                "related_load",
                only(!related.is_empty(), "if id != \"\" { load_related() }"),
            ),
            ("related_action", related_action),
            ("related_sections", related_sections),
        ],
    )
}

/// The color of a state, from the usual names for one in English and Spanish.
fn tone(variant: &str) -> &'static str {
    let name = variant.to_lowercase().replace('_', "");
    let is = |words: &[&str]| words.contains(&name.as_str());
    if is(&[
        "done",
        "paid",
        "active",
        "won",
        "completed",
        "complete",
        "approved",
        "resolved",
        "delivered",
        "confirmed",
        "ready",
        "available",
        "published",
        "hecho",
        "hecha",
        "pagado",
        "pagada",
        "activo",
        "activa",
        "ganado",
        "ganada",
        "completado",
        "completada",
        "aprobado",
        "aprobada",
        "resuelto",
        "resuelta",
        "entregado",
        "entregada",
        "confirmado",
        "confirmada",
        "listo",
        "lista",
        "disponible",
        "publicado",
        "publicada",
    ]) {
        "success"
    } else if is(&[
        "pending",
        "waiting",
        "blocked",
        "onhold",
        "paused",
        "low",
        "pendiente",
        "enespera",
        "espera",
        "bloqueado",
        "bloqueada",
        "pausado",
        "pausada",
    ]) {
        "warning"
    } else if is(&[
        "lost",
        "failed",
        "rejected",
        "cancelled",
        "canceled",
        "overdue",
        "expired",
        "urgent",
        "perdido",
        "perdida",
        "fallido",
        "fallida",
        "rechazado",
        "rechazada",
        "cancelado",
        "cancelada",
        "vencido",
        "vencida",
        "urgente",
    ]) {
        "danger"
    } else if is(&[
        "inprogress",
        "progress",
        "started",
        "sent",
        "scheduled",
        "review",
        "inreview",
        "encurso",
        "enproceso",
        "enviado",
        "enviada",
        "programado",
        "programada",
        "enrevision",
        "revision",
    ]) {
        "info"
    } else {
        "neutral"
    }
}
