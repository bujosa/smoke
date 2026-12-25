//! Native macOS views. The checked tree is the only input to Swift emission.
//! Unsupported features fail here instead of shipping a hidden browser.
use super::{find_root_view, write_if_changed, BuildArtifact};
use crate::{ast::*, span::FileMap};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};
mod expr;
mod views;

type Code = Result<String, String>;
struct Emitter<'a> {
    program: &'a Program,
    actions: HashSet<String>,
    testing: bool,
}
pub(super) fn build(
    program: &Program,
    files: Option<&FileMap>,
    out: &Path,
) -> Result<Vec<BuildArtifact>, String> {
    let mut normalized = program.clone();
    crate::defaults::positional_calls(&mut normalized);
    let program = &normalized;
    let root = find_root_view(program)
        .filter(|v| v.params.is_empty())
        .ok_or("AppKit needs a root view without parameters.")?;
    if !program.stylesheets.is_empty() || !program.themes.is_empty() {
        return Err(
            "AppKit uses native controls. Remove CSS imports and web themes from the native entry."
                .into(),
        );
    }
    let declares = |key: &str| root.uses.iter().any(|e| e.name == key);
    let mut emitter = Emitter {
        program,
        actions: HashSet::new(),
        testing: false,
    };
    let mut sources = BTreeMap::new();
    let mut code = String::from("import SwiftUI\nimport AppKit\n");
    let mut tests = String::new();
    for item in &program.items {
        for effect in super::desktop::effects(item) {
            let key = effect.name.as_str();
            if !matches!(
                key,
                "ui" | "desktop.menubar" | "clipboard.read" | "clipboard.write" | "storage.local"
            ) && !key.starts_with("client.")
            {
                return Err(format!("AppKit cannot use '{key}'."));
            }
            if key != "ui" && !declares(key) {
                return Err(format!("Declare '{key}' on the AppKit root view."));
            }
        }
        match item {
            Item::Fn(f) => {
                if let Some(ext) = &f.extern_from {
                    let base = files
                        .and_then(|f| f.entries.first())
                        .and_then(|f| f.abs_path.as_ref())
                        .and_then(|p| p.parent());
                    let path = ext
                        .abs_path
                        .as_deref()
                        .ok_or("AppKit requires resolved local Swift bindings.")?;
                    if !ext.path.starts_with("./")
                        || !ext.path.ends_with(".swift")
                        || !base.is_some_and(|b| path.starts_with(b))
                        || !f.uses.iter().any(|u| u.name.starts_with("client."))
                    {
                        return Err(format!("AppKit extern '{}' needs a local .swift source inside the entry directory and a client.* capability.",f.name));
                    }
                    sources.insert(
                        path,
                        std::fs::read_to_string(path).map_err(|e| e.to_string())?,
                    );
                }
                code.push_str(&emitter.function(f, false)?);
            }
            Item::Model(_) | Item::Const(_) => code.push_str(&emitter.data(item)?),
            Item::View(v) => code.push_str(&emitter.view(v)?),
            Item::Import(_) => (),
            Item::Route(r) if r.path == "/" => (),
            Item::Test(t) => tests.push_str(&emitter.test(t)?),
            _ => return Err(
                "AppKit supports local views, plain models and functions with a single root route."
                    .into(),
            ),
        }
    }
    code.push_str(&format!("typealias OzRoot = oz_{}\n", root.name));
    code.push_str(&test_entry(&tests));
    let mut flags = Vec::new();
    let mut plist = String::new();
    if declares("desktop.menubar") {
        flags.push("-D SMOKE_MENUBAR");
        plist.push_str("<key>LSUIElement</key><true/>");
    }
    if declares("clipboard.read") {
        flags.push("-D SMOKE_CLIPBOARD_READ");
        plist.push_str("<key>NSPasteboardUsageDescription</key><string>This app can read clipboard text when requested.</string>");
    }
    if declares("clipboard.write") {
        flags.push("-D SMOKE_CLIPBOARD_WRITE");
    }
    if declares("storage.local") {
        flags.push("-D SMOKE_STORAGE");
    }
    let name: String = root
        .name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if name.is_empty() {
        return Err("Use an alphanumeric AppKit root name.".into());
    }
    let dir = out.join("appkit");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut artifacts = vec![];
    let mut write = |file: &str, text: &str| -> Result<(), String> {
        let path = dir.join(file);
        write_if_changed(&path, text)?;
        artifacts.push(BuildArtifact {
            target: "appkit".into(),
            path,
        });
        Ok(())
    };
    let mut modules = Vec::new();
    for (index, source) in sources.values().enumerate() {
        let file = format!("Binding{index}.swift");
        write(&file, source)?;
        modules.push(file);
    }
    write("Program.swift", &code)?;
    write("Runtime.swift", include_str!("Runtime.swift"))?;
    // Custom hosts already compile Controls.swift as a single runtime unit.
    write(
        "Controls.swift",
        concat!(
            include_str!("Controls.swift"),
            "\n",
            include_str!("Forms.swift")
        ),
    )?;
    write("Source.swift", include_str!("Source.swift"))?;
    write("Host.swift", include_str!("Host.swift"))?;
    write(
        "build.sh",
        &include_str!("build.sh")
            .replace("__APP__", &name)
            .replace("__PLIST__", &plist)
            .replace("__FLAGS__", &flags.join(" "))
            .replace("__MODULES__", &modules.join(" ")),
    )?;
    Ok(artifacts)
}

impl Emitter<'_> {
    fn data(&self, item: &Item) -> Code {
        let mut code = String::new();
        match item {
            Item::Model(m) => {
                if !m.type_params.is_empty()
                    || m.fields
                        .iter()
                        .any(|f| f.constraint.is_some() || f.secret || f.default.is_some())
                {
                    return Err(format!(
                        "AppKit needs concrete plain data fields in {}.",
                        m.name
                    ));
                }
                code.push_str(&format!("struct oz_{}: Equatable {{\n", m.name));
                for field in &m.fields {
                    code.push_str(&format!("var oz_{}: {}\n", field.name, ty(&field.ty)?));
                }
                code.push_str("}\n");
            }
            Item::Const(c) => code.push_str(&format!(
                "let oz_{}{} = {}\n",
                c.name,
                annotation(c.ty.as_ref())?,
                self.expr(&c.value)?
            )),
            _ => unreachable!("expected a data declaration"),
        }
        Ok(code)
    }

    fn test(&self, t: &TestDecl) -> Code {
        let emitter = Emitter {
            program: self.program,
            actions: HashSet::new(),
            testing: true,
        };
        Ok(format!(
            "await suite.run({}) {{\n{}\n}}\n",
            literal(&t.name),
            emitter.block(&t.body, false)?
        ))
    }
}

fn test_entry(tests: &str) -> String {
    format!("#if SMOKE_TEST\n{}\n@MainActor func ozRunTests() async {{\nlet suite = OzTestSuite()\n{tests}suite.finish()\n}}\n#endif\n", include_str!("Tests.swift"))
}

/// The command-line harness omits the host and all externs. Testing the
/// domain must never start a clipboard listener or open a real library.
pub(super) fn test_source(program: &Program, filter: Option<&str>) -> Code {
    let mut normalized = program.clone();
    crate::defaults::positional_calls(&mut normalized);
    let emitter = Emitter {
        program: &normalized,
        actions: HashSet::new(),
        testing: false,
    };
    let mut code = String::from(include_str!("Runtime.swift"));
    let mut tests = String::new();
    let needle = filter.unwrap_or("").to_lowercase();
    for item in &normalized.items {
        match item {
            Item::Fn(f) if f.extern_from.is_none() => code.push_str(&emitter.function(f, false)?),
            Item::Model(_) | Item::Const(_) => code.push_str(&emitter.data(item)?),
            Item::Test(t) if t.name.to_lowercase().contains(&needle) => {
                tests.push_str(&emitter.test(t)?)
            }
            Item::View(_) | Item::Import(_) | Item::Route(_) | Item::Test(_) | Item::Fn(_) => (),
            _ => return Err("AppKit tests support pure functions and plain models.".into()),
        }
    }
    code.push_str(&test_entry(&tests));
    code.push_str(include_str!("Host.swift"));
    Ok(code)
}

fn ty(t: &TypeExpr) -> Code {
    let params = t
        .args
        .iter()
        .map(ty)
        .collect::<Result<Vec<_>, _>>()?
        .join(", ");
    Ok(match t.name.as_str() {
        "List" => format!("[{params}]"),
        "Option" => format!("Optional<{params}>"),
        "Result" => format!("OzResult<{params}>"),
        "Action" => format!("@MainActor ({params}) async -> Void"),
        "String" | "Int" | "Bool" | "Void" => t.name.clone(),
        "Float" => "Double".into(),
        "Id" => "String".into(),
        _ if t.args.is_empty() => format!("oz_{}", t.name),
        _ => return Err(format!("Unsupported AppKit type '{}'.", t.display())),
    })
}
fn annotation(t: Option<&TypeExpr>) -> Code {
    t.map(|t| ty(t).map(|name| format!(": {name}")))
        .unwrap_or_else(|| Ok(String::new()))
}
fn literal(value: &str) -> String {
    let mut text = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            c if c.is_control() => text.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => text.push(c),
        }
    }
    text.push('"');
    text
}
