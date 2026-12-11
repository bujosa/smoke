//! Project scaffolder (`aether new <name> [--template fullstack|api|minimal|package]`).

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTemplate {
    Fullstack,
    Api,
    Minimal,
    Package,
}

impl ProjectTemplate {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "fullstack" => Ok(Self::Fullstack),
            "api" => Ok(Self::Api),
            "minimal" => Ok(Self::Minimal),
            "package" => Ok(Self::Package),
            other => Err(format!(
                "Unknown template '{}'. Expected 'fullstack', 'api', 'minimal', or 'package'.",
                other
            )),
        }
    }
}

pub fn scaffold_project(
    target_dir: &Path,
    project_name: &str,
    template: ProjectTemplate,
) -> Result<Vec<PathBuf>, String> {
    if target_dir.exists() {
        let mut entries = fs::read_dir(target_dir)
            .map_err(|e| format!("Cannot inspect '{}': {}", target_dir.display(), e))?;
        if entries.next().is_some() {
            return Err(format!(
                "Target directory '{}' is not empty. Choose a new directory name.",
                target_dir.display()
            ));
        }
    }

    fs::create_dir_all(target_dir)
        .map_err(|e| format!("Failed creating '{}': {}", target_dir.display(), e))?;

    let mut files: Vec<(&str, String)> = Vec::new();
    let title = project_name.replace(['-', '_'], " ");

    match template {
        ProjectTemplate::Fullstack => {
            files.push((
                "aether.json",
                include_str!("../templates/fullstack/aether.json")
                    .replace("{{NAME}}", project_name),
            ));
            files.push((
                "app.ae",
                include_str!("../templates/fullstack/app.ae")
                    .replace("{{TITLE}}", &title),
            ));
            files.push((
                "src/models.ae",
                include_str!("../templates/fullstack/src/models.ae").to_string(),
            ));
            files.push((
                "src/services.ae",
                include_str!("../templates/fullstack/src/services.ae").to_string(),
            ));
            files.push((
                "src/views.ae",
                include_str!("../templates/fullstack/src/views.ae")
                    .replace("{{TITLE}}", &title),
            ));
            files.push((
                ".env.example",
                include_str!("../templates/shared/env.example").to_string(),
            ));
            files.push((
                ".gitignore",
                include_str!("../templates/shared/gitignore").to_string(),
            ));
            files.push((
                "AGENTS.md",
                include_str!("../templates/shared/AGENTS.md")
                    .replace("{{NAME}}", project_name),
            ));
        }
        ProjectTemplate::Api => {
            files.push((
                "aether.json",
                include_str!("../templates/api/aether.json")
                    .replace("{{NAME}}", project_name),
            ));
            files.push((
                "app.ae",
                include_str!("../templates/api/app.ae").to_string(),
            ));
            files.push((
                "src/models.ae",
                include_str!("../templates/api/src/models.ae").to_string(),
            ));
            files.push((
                "src/services.ae",
                include_str!("../templates/api/src/services.ae").to_string(),
            ));
            files.push((
                ".env.example",
                include_str!("../templates/shared/env.example").to_string(),
            ));
            files.push((
                ".gitignore",
                include_str!("../templates/shared/gitignore").to_string(),
            ));
            files.push((
                "AGENTS.md",
                include_str!("../templates/shared/AGENTS.md")
                    .replace("{{NAME}}", project_name),
            ));
        }
        ProjectTemplate::Minimal => {
            files.push((
                "aether.json",
                include_str!("../templates/minimal/aether.json")
                    .replace("{{NAME}}", project_name),
            ));
            files.push((
                "app.ae",
                include_str!("../templates/minimal/app.ae")
                    .replace("{{TITLE}}", &title),
            ));
            files.push((
                ".gitignore",
                include_str!("../templates/shared/gitignore").to_string(),
            ));
            files.push((
                "AGENTS.md",
                include_str!("../templates/shared/AGENTS.md")
                    .replace("{{NAME}}", project_name),
            ));
        }
        ProjectTemplate::Package => {
            files.push((
                "aether.json",
                include_str!("../templates/package/aether.json")
                    .replace("{{NAME}}", project_name),
            ));
            files.push((
                "src/lib.ae",
                include_str!("../templates/package/src/lib.ae")
                    .replace("{{NAME}}", project_name),
            ));
            files.push((
                "README.md",
                include_str!("../templates/package/README.md")
                    .replace("{{NAME}}", project_name),
            ));
            files.push((
                ".gitignore",
                include_str!("../templates/shared/gitignore").to_string(),
            ));
            files.push((
                "AGENTS.md",
                include_str!("../templates/shared/AGENTS.md")
                    .replace("{{NAME}}", project_name),
            ));
        }
    }

    let mut written = Vec::new();
    for (rel, content) in files {
        let full = target_dir.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating '{}': {}", parent.display(), e))?;
        }
        fs::write(&full, content)
            .map_err(|e| format!("Failed writing '{}': {}", full.display(), e))?;
        written.push(full);
    }

    Ok(written)
}
