//! Project workflows shared by both MCP command names.
use super::{bool_prop, req_str, str_prop, tool_schema};
use crate::brand::Brand;
use crate::checker::{ui_prop_allowed_values, ui_prop_type_name, UI_COMPONENTS};
use crate::generate::{generate, KINDS};
use crate::json::Json;
use crate::json_parse::JsonVal;
use crate::project::{build_target, discover, run_build_with_mode, Project};
use crate::scaffold::{
    localized_example, plan_project_for, templates_json, ProjectTemplate, STARTERS,
};
use std::path::{Component, Path, PathBuf};

fn choices(values: impl Iterator<Item = &'static str>) -> Json {
    Json::obj(vec![
        ("type", Json::s("string")),
        ("enum", Json::Arr(values.map(Json::s).collect())),
    ])
}

pub(super) fn templates() -> Json {
    choices(STARTERS.iter().map(|s| s.name))
}
pub(super) fn kinds() -> Json {
    choices(KINDS.iter().copied())
}

pub(super) fn build_schema(brand: Brand, verify: bool) -> Json {
    let (name, desc) = if verify {
        (
            "aether_verify",
            "Check and run tests before building. Libraries skip build unless target is explicit.",
        )
    } else {
        (
            "aether_build",
            "Compile the project using its manifest target by default. Choose either dir or file.",
        )
    };
    tool_schema(
        brand,
        name,
        desc,
        vec![
            ("dir", str_prop("Project directory, default .")),
            ("file", str_prop("Explicit .ae entry file instead of dir")),
            (
                "target",
                choices(
                    [
                        "auto", "all", "web", "server", "mobile", "edge", "console", "bin", "c",
                        "native", "zig", "wasm", "desktop", "html", "postgres", "mysql", "mariadb",
                        "mongo", "backend", "frontend",
                    ]
                    .into_iter(),
                ),
            ),
            (
                "out",
                str_prop("Output directory, default dist. Relative to dir when supplied."),
            ),
            ("minify", bool_prop("Minify generated code (default false)")),
        ],
        vec![],
    )
}

fn string<'a>(args: Option<&'a JsonVal>, key: &str) -> Result<Option<&'a str>, String> {
    args.and_then(|a| a.get(key))
        .map(|_| req_str(args, key))
        .transpose()
}

pub(super) fn flag(args: Option<&JsonVal>, key: &str) -> Result<bool, String> {
    match args.and_then(|a| a.get(key)) {
        None => Ok(false),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("'{key}' must be boolean.")),
    }
}

// New write tools take workspace-relative paths. Prevent existing symlinks in
// any parent from redirecting scaffolds or generated source outside the workspace.
pub(super) fn local_path(value: &str) -> Result<&Path, String> {
    let path = Path::new(value);
    let mut parent = PathBuf::new();
    for part in path.components() {
        if !matches!(part, Component::Normal(_) | Component::CurDir) {
            return Err("Use a workspace-relative path without '..'.".into());
        }
        parent.push(part);
        if parent.is_symlink() {
            return Err("Choose a directory without symbolic links.".into());
        }
    }
    Ok(path)
}

fn project(args: Option<&JsonVal>, brand: Brand, verify: bool) -> Result<String, String> {
    let file = string(args, "file")?;
    let dir = string(args, "dir")?;
    if file.is_some() && dir.is_some() {
        return Err("Choose either file or dir.".into());
    }
    let root = local_path(dir.unwrap_or("."))?;
    let project = if let Some(file) = file {
        let path = Path::new(file);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut entry = Project {
            file: path.to_owned(),
            target: None,
            package: false,
        };
        // Preserve explicit-file workflows outside a manifest and recognize a
        // project entry when a client still sends file instead of dir.
        if let Some(manifest) = crate::package::find_manifest_path(parent) {
            let project_dir = manifest.parent().unwrap_or(parent);
            if let Ok(p) = discover(project_dir, brand) {
                if p.file.canonicalize().ok() == path.canonicalize().ok() {
                    entry.target = p.target;
                    entry.package = p.package;
                }
            }
        }
        entry
    } else {
        discover(root, brand)?
    };
    let requested = string(args, "target")?;
    let target = if project.package && verify && requested.is_none() {
        None
    } else {
        Some(build_target(
            requested.or(project.target.as_deref()).unwrap_or("all"),
        )?)
    };
    let out = string(args, "out")?.unwrap_or("dist");
    let output = if dir.is_some() || verify {
        let dest = root.join(local_path(out)?);
        local_path(dest.to_str().ok_or("Invalid output path")?)?;
        dest
    } else {
        PathBuf::from(out)
    };
    run_build_with_mode(
        &project.file,
        target,
        &output,
        flag(args, "minify")?,
        verify,
        flag(args, "strict")?,
    )
}

pub(super) fn run(tool: &str, args: Option<&JsonVal>, brand: Brand) -> Result<String, String> {
    if args.is_some_and(|a| a.as_obj().is_none()) {
        return Err("Expected an object of arguments.".into());
    }
    let allowed: &[&str] = match tool {
        "aether_build" | "aether_verify" => &["file", "dir", "out", "minify", "target", "strict"],
        "aether_examples" => &["template", "es"],
        "aether_ui" => &["component"],
        "aether_plan" => &["template", "name", "kind", "dir", "es"],
        "aether_new" => &["template", "name", "dry_run", "es"],
        "aether_generate" => &["kind", "name", "dry_run", "dir"],
        _ => return Err(format!("Unknown workflow '{tool}'")),
    };
    for (key, _) in args.and_then(|a| a.as_obj()).unwrap_or_default() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("Unknown argument '{key}'."));
        }
    }
    let result = match tool {
        "aether_build" | "aether_verify" => return project(args, brand, tool == "aether_verify"),
        "aether_examples" => {
            if let Some(template) = string(args, "template")? {
                let spanish = flag(args, "es")?;
                localized_example(
                    ProjectTemplate::parse_localized(template, spanish)?,
                    brand,
                    spanish,
                )
            } else {
                Json::obj(vec![(
                    "templates",
                    templates_json(usize::from(flag(args, "es")?), brand),
                )])
            }
        }
        "aether_ui" => {
            let query = string(args, "component")?;
            let components: Vec<_> = UI_COMPONENTS
                .iter()
                .filter(|(tag, _)| query.map_or(true, |q| tag.eq_ignore_ascii_case(q)))
                .map(|(tag, props)| {
                    let details: Vec<(String, Json)> = props
                        .iter()
                        .map(|p| {
                            let mut fields =
                                vec![("type".to_string(), Json::s(ui_prop_type_name(tag, p)))];
                            if let Some(vals) = ui_prop_allowed_values(tag, p) {
                                fields.push((
                                    "values".to_string(),
                                    Json::Arr(vals.iter().map(|v| Json::s(*v)).collect()),
                                ));
                            }
                            ((*p).to_string(), Json::Obj(fields))
                        })
                        .collect();
                    Json::obj(vec![
                        ("name", Json::s(*tag)),
                        (
                            "props",
                            Json::Arr(props.iter().map(|p| Json::s(*p)).collect()),
                        ),
                        ("prop_details", Json::Obj(details)),
                    ])
                })
                .collect();
            if components.is_empty() {
                return Err("Unknown component. Omit component to see all options.".into());
            }
            Json::obj(vec![("components", Json::Arr(components))])
        }
        _ => {
            let name = req_str(args, "name")?;
            let preview = tool == "aether_plan" || flag(args, "dry_run")?;
            if tool == "aether_generate" || string(args, "kind")?.is_some() {
                if flag(args, "es")? {
                    return Err("Use es for starter projects only.".into());
                }
                if string(args, "template")?.is_some() {
                    return Err("Choose either kind or template.".into());
                }
                let dir = local_path(string(args, "dir")?.unwrap_or("."))?;
                let project = discover(dir, brand)?;
                generate(&project.file, req_str(args, "kind")?, name, preview)?
            } else {
                if string(args, "dir")?.is_some() {
                    return Err("For a new project put the directory in name.".into());
                }
                let dir = local_path(name)?;
                let label = dir
                    .file_name()
                    .and_then(|f| f.to_str())
                    .ok_or("Choose a new project folder.")?;
                let spanish = flag(args, "es")?;
                let template = ProjectTemplate::parse_localized(
                    string(args, "template")?.unwrap_or("fullstack"),
                    spanish,
                )?;
                let plan = plan_project_for(dir, label, template, spanish, brand)?;
                if !preview {
                    plan.write()?;
                }
                plan.report(preview)
            }
        }
    };
    Ok(result.to_pretty())
}
