//! Generate a small, importable module. Check the prospective project before writing.
use crate::{analyze_file_with_overlay, diagnostic::diagnostics_to_json_with_map, json::Json};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

pub const KINDS: &[&str] = &["model", "service", "view", "crud"];

pub(crate) fn snake_case(name: &str) -> Result<String, String> {
    if name.len() > 64
        || !name.starts_with(|c: char| c.is_ascii_uppercase())
        || !name.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err("Use a PascalCase name such as Product or SalesReport.".into());
    }
    let mut slug = String::new();
    for (i, c) in name.chars().enumerate() {
        if i != 0 && c.is_ascii_uppercase() {
            slug.push('_');
        }
        slug.push(c.to_ascii_lowercase());
    }
    Ok(slug)
}

fn render(kind: &str, name: &str, slug: &str) -> Result<String, String> {
    let model = include_str!("../templates/api/src/models.ae").replace("Item", name);
    match kind {
        "model" => Ok(model),
        "service" => Ok(format!(
            r#"service {name} {{
  @get "/api/{slug}"
  fn status() -> Result<String, String> {{
    ok("ready")
  }}
}}

test "{name} responds" {{
  assert {name}.status().unwrap() == "ready"
}}
"#
        )),
        "view" => Ok(format!(
            r#"view {name}() uses [ui] {{
  render {{
    Page(title: "{name}", theme: "focus") {{
      Heading("{name}")
      Link(to: "/", label: "Home")
    }}
  }}
}}

route "/{slug}" -> {name}
"#
        )),
        "crud" => {
            // Keep routes, constraints and inline tests consistent with the API starter.
            let source = include_str!("../templates/api/src/services.ae");
            let (_, methods) = source.split_once("\n\n").ok_or("Invalid CRUD template")?;
            let methods = methods
                .replace("/api/items", &format!("/api/{slug}s"))
                .replace("item-", &format!("{slug}-"))
                .replace("Item", name);
            Ok(format!("{model}\n{methods}"))
        }
        _ => Err(format!(
            "Unknown generator '{kind}'. Choose {}.",
            KINDS.join(", ")
        )),
    }
}

pub fn generate(file: &Path, kind: &str, name: &str, preview: bool) -> Result<Json, String> {
    let slug = snake_case(name)?;
    let source = render(kind, name, &slug)?;
    if file.is_symlink() || !file.is_file() {
        return Err("Choose an existing project entry, not a symbolic link.".into());
    }
    let entry = file.canonicalize().map_err(|e| e.to_string())?;
    let parent = entry.parent().ok_or("Missing project folder")?;
    let ext = crate::brand::Brand::from_source(&entry)
        .ok_or("Expected a .smoke, .oz, .oki, .toco or .ae source file")?
        .extension();
    let dir = if parent.ends_with("src") { "" } else { "src/" };
    let rel = format!("{dir}{slug}.{ext}");
    let module = parent.join(&rel);
    let dest = module.parent().ok_or("Missing module folder")?;
    if dest.is_symlink() || module.is_symlink() || module.try_exists().map_err(|e| e.to_string())? {
        return Err(format!(
            "Cannot create '{rel}'. Choose a new module name and a regular directory."
        ));
    }
    let original = fs::read_to_string(&entry).map_err(|e| e.to_string())?;
    let specifier = rel
        .strip_suffix(".smoke")
        .or_else(|| rel.strip_suffix(".smoke"))
        .or_else(|| rel.strip_suffix(".oki"))
        .unwrap_or(&rel);
    let import = format!("import \"./{specifier}\"");
    let change = format!(
        "{}{import}\n",
        if original.ends_with('\n') { "" } else { "\n" }
    );
    let overlay = HashMap::from([
        (entry.clone(), format!("{original}{change}")),
        (module.clone(), source.clone()),
    ]);
    let checked = analyze_file_with_overlay(&entry, &overlay)?;
    if checked.has_errors() {
        return Err(diagnostics_to_json_with_map(
            &checked.files,
            &checked.diagnostics,
        ));
    }
    let mut result = vec![
        ("ok", Json::Bool(true)),
        ("dry_run", Json::Bool(preview)),
        ("kind", Json::s(kind)),
        ("name", Json::s(name)),
        ("entry", Json::s(file.display().to_string())),
        ("module", Json::s(&rel)),
        ("import", Json::s(&import)),
    ];
    if preview {
        result.push(("source", Json::s(source)));
    } else {
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let mut root = OpenOptions::new()
            .append(true)
            .open(&entry)
            .map_err(|e| e.to_string())?;
        if fs::read_to_string(&entry).map_err(|e| e.to_string())? != original {
            return Err("Entry changed during generation. Retry with a fresh plan.".into());
        }
        let mut new_file = File::create_new(&module).map_err(|e| e.to_string())?;
        if let Err(error) = new_file
            .write_all(source.as_bytes())
            .and_then(|_| root.write_all(change.as_bytes()))
        {
            // Only remove the file we just created, never an existing module.
            let _ = fs::remove_file(&module);
            return Err(format!("Failed writing generated module: {error}"));
        }
    }
    Ok(Json::obj(result))
}
