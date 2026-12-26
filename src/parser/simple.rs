//! Compact declarations are lowered once per source module, before resolution.
//! Generated code is ordinary Smoke, including effects, routes and live hooks.
//! Keep user strings as literal tokens and diagnostics inside the declaring file.
use super::*;
use std::collections::HashSet;

type Name = (String, Span);

#[derive(Default)]
pub(super) struct Declarations {
    apis: Vec<Name>,
    pages: Vec<Page>,
}

struct Page {
    name: Name,
    class: Option<Name>,
    theme: Option<Name>,
    title: Name,
    input: Option<Name>,
    model: Name,
    checkbox: Option<Name>,
    text: Name,
}

fn error(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error("E0050", "syntax", message, span)
}

impl Parser {
    fn simple_word(&mut self, word: &str) -> Option<()> {
        if self.eat_contextual(word).is_some() {
            Some(())
        } else {
            self.diagnostics
                .push(error(self.peek().span, format!("Expected '{word}' here.")));
            None
        }
    }

    fn simple_label(&mut self) -> Option<Name> {
        match self.peek_kind().clone() {
            TokenKind::StringLit(s) | TokenKind::RawStringLit(s) if !s.trim().is_empty() => {
                Some((s, self.advance().span))
            }
            _ => {
                self.diagnostics.push(error(
                    self.peek().span,
                    "Expected a non-empty label in quotes.",
                ));
                None
            }
        }
    }

    fn simple_field(&mut self, row: &str) -> Option<Name> {
        self.simple_word(row)?;
        self.expect(&TokenKind::Dot, "'.' before field")?;
        let field = self.expect_ident("field name")?;
        self.eat(&TokenKind::Semi);
        Some(field)
    }

    fn simple_api(&mut self) -> Option<Name> {
        let model = self.expect_ident("model after api")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        self.simple_word("crud")?;
        self.eat(&TokenKind::Semi);
        self.expect(&TokenKind::RBrace, "'}' after crud")?;
        Some(model)
    }

    fn simple_page(&mut self) -> Option<Page> {
        let name = self.expect_ident("page name")?;
        let (mut class, mut theme) = (None, None);
        if self.eat(&TokenKind::LParen).is_some() {
            loop {
                let (prop, at) = self.expect_ident("class or theme")?;
                self.expect(&TokenKind::Colon, "':' after page option")?;
                let value = self.simple_label()?;
                match prop.as_str() {
                    "theme" if theme.is_none() => theme = Some(value),
                    "class" if class.is_none() => class = Some(value),
                    _ => self
                        .diagnostics
                        .push(error(at, "Use theme and class at most once on a page.")),
                }
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect(&TokenKind::RParen, "')' after page options")?;
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        self.simple_word("title")?;
        let title = self.simple_label()?;
        self.eat(&TokenKind::Semi);
        let mut target = None;
        let mut input = None;
        if self.eat_contextual("input").is_some() {
            input = Some(self.simple_label()?);
            self.expect(&TokenKind::Arrow, "'->' before Model.create")?;
            target = Some(self.expect_ident("model before .create")?);
            self.expect(&TokenKind::Dot, "'.' before create")?;
            self.simple_word("create")?;
            self.eat(&TokenKind::Semi);
        }
        self.expect(&TokenKind::For, "'for item in Model.all'")?;
        let (row, _) = self.expect_ident("name after for")?;
        self.expect(&TokenKind::In, "'in'")?;
        let model = self.expect_ident("model before .all")?;
        if let Some((other, span)) = target {
            if other != model.0 {
                self.diagnostics.push(error(
                    span,
                    format!("Use {}.create to add to this list.", model.0),
                ));
            }
        }
        self.expect(&TokenKind::Dot, "'.' before all")?;
        self.simple_word("all")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let checkbox = if self.eat_contextual("checkbox").is_some() {
            Some(self.simple_field(&row)?)
        } else {
            None
        };
        self.simple_word("text")?;
        let text = self.simple_field(&row)?;
        self.expect(&TokenKind::RBrace, "'}' after list row")?;
        self.expect(&TokenKind::RBrace, "'}' after page")?;
        Some(Page {
            name,
            class,
            theme,
            title,
            input,
            model,
            checkbox,
            text,
        })
    }
}

impl Declarations {
    pub(super) fn parse(&mut self, p: &mut Parser) {
        let start = p.pos;
        let keyword = p.advance();
        if matches!(keyword.kind, TokenKind::Ident(ref s) if s == "api") {
            if let Some(api) = p.simple_api() {
                self.apis.push(api);
                return;
            }
        } else if let Some(page) = p.simple_page() {
            self.pages.push(page);
            return;
        }
        // Skip the damaged block, leaving the next declaration available.
        let mut depth = 0;
        for tok in &p.tokens[start..p.pos] {
            match tok.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => depth -= 1,
                _ => {}
            }
        }
        while depth > 0 && !p.check(&TokenKind::Eof) {
            match p.advance().kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => depth -= 1,
                _ => {}
            }
        }
    }

    pub(super) fn lower(self, items: &mut Vec<Item>, diagnostics: &mut Vec<Diagnostic>) {
        if self.apis.is_empty() && self.pages.is_empty() {
            return;
        }
        let mut apis = HashSet::new();
        for (name, span) in self.apis {
            if !apis.insert(name.clone()) {
                diagnostics.push(error(span, format!("Duplicate api for {name}.")));
                continue;
            }
            let Some(model) = items.iter_mut().find_map(|item| match item {
                Item::Model(m) if m.name == name => Some(m),
                _ => None,
            }) else {
                diagnostics.push(error(
                    span,
                    format!("Declare model {name} in the same file as its api."),
                ));
                continue;
            };
            match api_source(model, span) {
                Ok(source) => lower(&source, span, &[], items, diagnostics),
                Err(d) => diagnostics.push(*d),
            }
        }
        for page in self.pages {
            let (name, span) = &page.model;
            if !apis.contains(name) {
                diagnostics.push(error(
                    *span,
                    format!("Add api {name} {{ crud }} in this file to use {name}.all."),
                ));
                continue;
            }
            let Some(Item::Model(model)) = items
                .iter()
                .find(|i| matches!(i, Item::Model(m) if &m.name == name))
            else {
                continue;
            };
            if let Err(d) = page.validate(model) {
                diagnostics.push(*d);
                continue;
            }
            let mut labels = vec![("PAGE_TITLE", &page.title)];
            if let Some(theme) = &page.theme {
                labels.push(("PAGE_THEME", theme));
            }
            if let Some(class) = &page.class {
                labels.push(("PAGE_CLASS", class));
            }
            if let Some(input) = &page.input {
                labels.push(("INPUT_LABEL", input));
            }
            lower(&page.source(), page.name.1, &labels, items, diagnostics);
        }
    }
}

fn lower(
    source: &str,
    span: Span,
    labels: &[(&str, &Name)],
    items: &mut Vec<Item>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let (mut tokens, mut errors) = Lexer::new(source).tokenize();
    for token in &mut tokens {
        token.span = span;
        if let TokenKind::StringLit(s) = &token.kind {
            if let Some((_, (value, location))) = labels.iter().find(|(key, _)| s == key) {
                token.kind = TokenKind::RawStringLit(value.clone());
                token.span = *location;
            }
        }
    }
    let mut parser = Parser {
        superseded: Vec::new(),
        derived: Vec::new(),
        tokens,
        pos: 0,
        diagnostics: Vec::new(),
        skipped: false,
        source: String::new(),
        base_offset: 0,
    };
    let mut expanded = parser.parse_program();
    for item in &mut expanded.items {
        if let Item::Service(service) = item {
            for method in &mut service.methods {
                if let Some(route) = &mut method.http_route {
                    route.json_object = true;
                }
            }
        }
    }
    errors.extend(parser.diagnostics);
    for mut d in errors {
        d.span = span;
        diagnostics.push(d);
    }
    items.extend(expanded.items);
}

fn problem(span: Span, message: impl Into<String>) -> Box<Diagnostic> {
    Box::new(Diagnostic::error("E0051", "semantic", message, span))
}

fn api_source(model: &mut ModelDecl, span: Span) -> Result<String, Box<Diagnostic>> {
    let name = &model.name;
    let slug = crate::generate::snake_case(name).map_err(|message| problem(span, message))?;
    if !model.type_params.is_empty() {
        return Err(problem(span, "A CRUD api needs a concrete model."));
    }
    if !model.fields.iter().any(|f| f.name == "id") {
        model.fields.insert(
            0,
            ModelField {
                name: "id".into(),
                name_span: span,
                ty: TypeExpr {
                    name: "String".into(),
                    args: vec![],
                    span,
                },
                constraint: None,
                default: None,
                indexed: false,
                unique: false,
                secret: false,
                immutable: true,
                synthetic: false,
                foreign_key: None,
                span,
            },
        );
    }
    for f in &model.fields {
        if f.name.starts_with('_')
            || matches!(
                f.name.as_str(),
                "ok" | "err" | "uid" | "db" | "constructor" | "prototype"
            )
            || f.name == *name
        {
            return Err(problem(
                f.name_span,
                format!(
                    "Rename '{}' to avoid shadowing generated CRUD bindings.",
                    f.name
                ),
            ));
        }
        if f.name == "id" {
            if f.ty.name != "String"
                || f.default.is_some()
                || f.constraint.is_some()
                || f.foreign_key.is_some()
            {
                return Err(problem(
                    f.span,
                    "The api assigns its own id. Omit id or declare id: String.",
                ));
            }
        } else if !matches!(f.ty.name.as_str(), "String" | "Int" | "Float" | "Bool")
            || !f.ty.args.is_empty()
        {
            return Err(problem(
                f.ty.span,
                "CRUD supports String, Bool, Int and Float. Use a service for complex fields.",
            ));
        }
    }
    let fields: Vec<_> = model.fields.iter().filter(|f| f.name != "id").collect();
    if fields.is_empty() {
        return Err(problem(
            span,
            "Add a field besides id to the model before generating CRUD.",
        ));
    }
    let required: Vec<_> = fields
        .iter()
        .copied()
        .filter(|f| f.default.is_none())
        .collect();
    let (params, args, check) = parameters(&required);
    let route = format!("/api/{slug}s");
    let mut source = format!(
        r#"
service {name}Api {{
  @get "{route}"
  fn list() -> Result<List<{name}>, String> uses [db.read] {{
    ok(db.all("{name}"))
  }}
  @get "{route}/:id"
  fn by_id(id: String) -> Result<{name}, String> uses [db.read] {{
    db.find("{name}", id).ok_or("{name} not found")
  }}
  @post "{route}"
  fn create({params}) -> Result<{name}, String> uses [db.write] {{
    {check}
    let _created = {name}(id: uid(){args})
    db.insert("{name}", _created)
    ok(_created)
  }}
  @delete "{route}/:id"
  fn remove(id: String) -> Result<Bool, String> uses [db.write] {{
    if !db.delete("{name}", id) {{ return err("{name} not found") }}
    ok(true)
  }}
"#
    );
    // A checkbox sets the requested value. Retrying it must not toggle twice
    // or overwrite edits to unrelated fields made by another client.
    let mut update = |verb: &str, suffix: &str, method: &str, selected: &[&ModelField]| {
        let (params, args, check) = parameters(selected);
        // Construct a model so updates enforce the same constraints as creates.
        let mut changes = args;
        for field in &fields {
            if !selected.iter().any(|s| s.name == field.name) {
                changes.push_str(&format!(", {0}: _old.{0}", field.name));
            }
        }
        source.push_str(&format!(
            r#"
  @{verb} "{route}/:id{suffix}"
  fn {method}(id: String, {params}) -> Result<{name}, String> uses [db.read, db.write] {{
    {check}
    db.transaction(() => {{
      let _old = db.find("{name}", id).ok_or("{name} not found")?
      let _updated = {name}(id: _old.id{changes})
      db.update("{name}", id, _updated)
      ok(_updated)
    }})
  }}
"#
        ));
    };
    update("put", "", "update", &fields);
    for f in fields.iter().filter(|f| f.ty.name == "Bool") {
        update(
            "patch",
            &format!("/{}", f.name),
            &format!("set_{}", f.name),
            &[f],
        );
    }
    source.push_str("}\n");
    // Only synthesize a fixture for plain text lists with literal flag defaults.
    // Never guess data for relationships, constraints or computed defaults.
    if required.len() == 1
        && required[0].ty.name == "String"
        && fields.iter().all(|f| {
            f.constraint.is_none()
                && f.foreign_key.is_none()
                && (f.default.is_none()
                    || matches!(f.default.as_ref().map(|d| &d.kind), Some(ExprKind::Bool(_))))
        })
    {
        let field = &required[0].name;
        let mut mark = String::new();
        for f in &fields {
            if let Some(Expr {
                kind: ExprKind::Bool(initial),
                ..
            }) = &f.default
            {
                let key = &f.name;
                mark.push_str(&format!("  assert saved.{key} == {initial}\n  assert {name}Api.set_{key}(saved.id, {0}).unwrap().{key} == {0}\n", !initial));
            }
        }
        source.push_str(&format!(
            r#"
test "{name}Api lifecycle" {{
  assert {name}Api.create("  ").is_err()
  let saved = {name}Api.create("  sample  ").unwrap()
  assert {name}Api.by_id(saved.id).unwrap().{field} == "sample"
{mark}  assert {name}Api.remove(saved.id).unwrap()
  assert {name}Api.by_id(saved.id).is_err()
}}
"#
        ));
    }
    Ok(source)
}

fn parameters(fields: &[&ModelField]) -> (String, String, String) {
    let mut params = Vec::new();
    let mut args = String::new();
    let mut checks = String::new();
    for field in fields {
        let key = &field.name;
        params.push(format!("{key}: {}", field.ty.name));
        args.push_str(&format!(", {key}: {key}"));
        if field.ty.name == "String" && field.default.is_none() {
            checks.push_str(&format!(
                "if {key}.trim().is_empty() {{ return err(\"{key} cannot be blank\") }}\n"
            ));
            args.push_str(".trim()");
        }
    }
    (params.join(", "), args, checks)
}

impl Page {
    fn validate(&self, model: &ModelDecl) -> Result<(), Box<Diagnostic>> {
        let field = |(name, span): &Name, ty: &str| {
            if !model
                .fields
                .iter()
                .any(|f| &f.name == name && f.ty.name == ty)
            {
                return Err(problem(
                    *span,
                    format!("{}.{} must be a {ty} field.", model.name, name),
                ));
            }
            Ok(())
        };
        field(&self.text, "String")?;
        if let Some(checkbox) = &self.checkbox {
            field(checkbox, "Bool")?;
        }
        if let Some((_, span)) = self.input {
            let mut required = model
                .fields
                .iter()
                .filter(|f| f.name != "id" && f.default.is_none());
            if !matches!(required.next(), Some(f) if f.ty.name == "String")
                || required.next().is_some()
            {
                return Err(problem(span, format!("{}.create needs exactly one required String for input. Give other fields defaults or use a view.",model.name)));
            }
        }
        Ok(())
    }

    fn source(&self) -> String {
        let model = &self.model.0;
        let page = &self.name.0;
        let theme = if self.theme.is_some() {
            "PAGE_THEME"
        } else {
            "focus"
        };
        let gap = if self.theme.is_some() {
            ""
        } else {
            ", gap: 16"
        };
        let class = if self.class.is_some() {
            r#", class: "PAGE_CLASS""#
        } else {
            ""
        };
        let text = &self.text.0;
        let mut actions = String::new();
        let mut form = "";
        let mut progress = String::new();
        let mut row = format!("Text(record.{text})");
        if self.input.is_some() {
            actions.push_str(&format!(
                r#"
  state draft: String = ""
  fn add() uses [ui, net] {{
    if busy || draft.trim().is_empty() {{ return }}
    busy = true
    message = ""
    let sent = draft
    match {model}Api.create(sent) {{
      Ok(_) => {{
        if draft == sent {{ draft = "" }}
        refresh()
      }}
      Err(reason) => {{ message = reason }}
    }}
    busy = false
  }}
"#
            ));
            form = r#"Row(gap: 10, compact: "keep", align: "center") {
            Input(value: bind draft, label: "INPUT_LABEL", placeholder: "INPUT_LABEL", grow: true, on_submit: add)
            Button(label: "+", accessibility_label: "INPUT_LABEL", disabled: busy || draft.trim().is_empty(), on_click: add)
          }"#;
        }
        if let Some((flag, _)) = &self.checkbox {
            actions.push_str(&format!(
                r#"
  fn mark(id: String, value: Bool) uses [ui, net] {{
    if busy {{ return }}
    busy = true
    message = ""
    match {model}Api.set_{flag}(id, value) {{
      Ok(_) => {{ refresh() }}
      Err(reason) => {{ message = reason }}
    }}
    busy = false
  }}
"#
            ));
            progress = format!(
                r#"ProgressBar(value: len(records.filter((item) => item.{flag})), max: len(records), label: len(records.filter((item) => item.{flag})).to_string() + " / " + len(records).to_string())"#
            );
            row = format!(
                r#"
              Checkbox(checked: record.{flag}, label: record.{text}, disabled: busy, on_change: (value) => mark(record.id, value))
              Text(record.{text}, strike: record.{flag})"#
            );
        }
        format!(
            r#"
view {page}() uses [ui, net] {{
  state records: List<{model}> = []
  state loading: Bool = true
  state busy: Bool = false
  state reading: Bool = false
  state pending: Bool = false
  state message: String = ""
  state offline: String = ""
  on_mount {{ refresh() }}
  on_live [{model}] {{ refresh() }}
  fn refresh() uses [net] {{
    pending = true
    if reading {{ return }}
    reading = true
    while pending {{
      pending = false
      match {model}Api.list() {{
        Ok(data) => {{ records = data; offline = "" }}
        Err(reason) => {{ offline = reason }}
      }}
      loading = false
    }}
    reading = false
  }}
  {actions}
  render {{
    Page(title: "PAGE_TITLE", theme: "{theme}"{class}) {{
      Column(width: "md"{gap}) {{
        Row(align: "center", justify: "between", compact: "keep") {{
          Heading("PAGE_TITLE")
          Badge(text: len(records).to_string(), tone: "neutral")
        }}
        {form}
        if message != "" {{ Banner(text: message, tone: "error") }}
        if offline != "" {{
          Banner(text: offline, tone: "error")
          Button(label: "↻", on_click: refresh, disabled: reading, variant: "secondary")
        }}
        if loading {{ Spinner(label: "…", size: "md") }}
        if len(records) > 0 {{
          {progress}
          Card(padding: 0, variant: "list") {{
            for record in records {{
              Card(padding: 14, variant: "item", key: record.id) {{
                Row(gap: 12, align: "center", compact: "keep") {{ {row} }}
              }}
            }}
          }}
        }}
      }}
    }}
  }}
}}
route "/" -> {page}
"#
        )
    }
}
