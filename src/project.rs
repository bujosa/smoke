//! Shared project selection, build targets and the check → test → build sequence.
use crate::brand::Brand;
use crate::codegen::{build_program_with_options, test_runner, BuildOptions, BuildTarget};
use crate::diagnostic::diagnostics_to_json_with_map;
use crate::json::Json;
use crate::package::{load_manifest, manifest_path};
use std::path::{Path, PathBuf};

pub struct Project {
    pub file: PathBuf,
    pub target: Option<String>,
    pub package: bool,
}

pub fn discover(dir: &Path, brand: Brand) -> Result<Project, String> {
    let manifest = manifest_path(dir);
    let (entry, target, package) = if manifest.try_exists().map_err(|e| e.to_string())? {
        let project = load_manifest(&manifest)?;
        (project.entry, project.target, project.kind == "package")
    } else {
        let entry = brand.candidates().map(|b| b.entry(false)).find(|name| dir.join(name).is_file())
            .ok_or_else(|| format!("No project in this folder. Pass a file explicitly or create one with '{} new hello'.", brand.binary()))?;
        (entry, None, false)
    };
    let root = dir.canonicalize().map_err(|e| e.to_string())?;
    let file = if dir == Path::new(".") {
        PathBuf::from(&entry)
    } else {
        dir.join(&entry)
    };
    if !file.is_file() {
        return Err(format!(
            "Cannot find '{entry}'. Check the entry in '{}'.",
            manifest.display()
        ));
    }
    if !file
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(root)
    {
        return Err(format!(
            "'{entry}' is outside this project. Pass the file explicitly."
        ));
    }
    Ok(Project {
        file,
        target,
        package,
    })
}

pub fn build_target(value: &str) -> Result<BuildTarget, String> {
    match value {
        "all" => Ok(BuildTarget::All),
        "server" | "backend" => Ok(BuildTarget::Server),
        "web" | "frontend" => Ok(BuildTarget::Web),
        "mobile" => Ok(BuildTarget::Mobile),
        "edge" => Ok(BuildTarget::Edge),
        "console" => Ok(BuildTarget::Console),
        "native" => Ok(BuildTarget::Native),
        "c" => Ok(BuildTarget::C),
        "zig" => Ok(BuildTarget::Zig),
        "wasm" => Ok(BuildTarget::Wasm),
        "bin" => Ok(BuildTarget::Bin),
        "auto" => Ok(BuildTarget::Auto),
        "appkit" => Ok(BuildTarget::AppKit),
        "desktop" => Ok(BuildTarget::Desktop),
        "html" => Ok(BuildTarget::Html),
        "postgres" | "postgresql" | "pg" => Ok(BuildTarget::Postgres),
        "mysql" | "mariadb" | "maria" => Ok(BuildTarget::Mysql),
        "mongo" | "mongodb" => Ok(BuildTarget::Mongo),
        other => {
            let options = [
                "all", "auto", "server", "web", "mobile", "edge", "console", "native", "c", "zig",
                "wasm", "bin", "desktop", "appkit", "html", "postgres", "mysql", "mariadb",
                "mongo",
            ]
            .map(str::to_string);
            let hint = crate::checker::closest_match(other, &options)
                .map(|s| format!(" Did you mean '{s}'?"))
                .unwrap_or_default();
            Err(format!(
                "Unknown target '{other}'.{hint} Choose {}.",
                options.join(", ")
            ))
        }
    }
}

/// Both transports return the diagnostics or failed test report without producing a build.
pub fn run_build(
    file: &Path,
    target: Option<BuildTarget>,
    out: &Path,
    minify: bool,
    verify: bool,
) -> Result<String, String> {
    run_build_with_mode(file, target, out, minify, verify, false)
}

pub fn run_build_with_mode(
    file: &Path,
    target: Option<BuildTarget>,
    out: &Path,
    minify: bool,
    verify: bool,
    strict: bool,
) -> Result<String, String> {
    let res = crate::analyze_file_with_mode(file, strict)?;
    if res.has_errors() {
        return Err(diagnostics_to_json_with_map(&res.files, &res.diagnostics));
    }
    let mut fields = vec![("ok", Json::Bool(true))];
    if verify {
        let (ok, tests) = test_runner::run_for_target(&res.program, &res.files, target, None)?;
        if !ok {
            return Err(tests);
        }
        let report = crate::json_parse::parse_json(&tests)?;
        let passed = report
            .get("passed")
            .and_then(|v| v.as_u32())
            .ok_or("Missing test count")?;
        fields.push(("tests_passed", Json::n(passed as usize)));
    }
    let artifacts = if let Some(target) = target {
        build_program_with_options(
            &res.program,
            Some(&res.files),
            target,
            out,
            BuildOptions { minify },
        )?
    } else {
        Vec::new()
    };
    fields.push((
        "artifacts",
        Json::Arr(
            artifacts
                .iter()
                .map(|a| {
                    Json::obj(vec![
                        ("target", Json::s(&a.target)),
                        ("path", Json::s(a.path.display().to_string())),
                    ])
                })
                .collect(),
        ),
    ));
    Ok(Json::obj(fields).to_pretty())
}
