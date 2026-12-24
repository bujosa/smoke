//! Aether Zero-Dependency Package System (`aether.json`, `aether.lock`, `aether add/install/pkg`).
//!
//! Designed for AI agents and supply-chain safety:
//! - Capability-gated packages: every package declares `permissions` (e.g. `[]` for 100% pure,
//!   or `["ui"]`, `["db.read", "net"]`) enforced statically at compile time (`E0309`).
//! - Zero postinstall scripts: installing a package never executes arbitrary shell code.
//! - Deterministic `aether.lock` with pure-Rust FIPS 180-4 SHA-256 content digests.
//! - Supports local `path` dependencies and `git` dependencies (pinned to commit SHA).

pub mod registry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::ast::{Item, PackageOrigin};
use crate::json::Json;
use crate::json_parse::{parse_json, JsonVal};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepSource {
    Path(String),
    Git {
        url: String,
        rev: Option<String>,
        tag: Option<String>,
        branch: Option<String>,
    },
    /// An exact version that a registry serves over HTTP.
    Registry {
        url: String,
        version: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepSpec {
    pub source: DepSource,
    /// Optional consumer-side capability cap (overrides / narrows package manifest permissions).
    pub permissions: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct PackageManifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub kind: String,
    pub entry: String,
    pub target: Option<String>,
    pub license: String,
    pub permissions: Option<Vec<String>>,
    pub dependencies: BTreeMap<String, DepSpec>,
    pub dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ResolvedPackageFile {
    pub file_path: PathBuf,
    pub pkg_dir: PathBuf,
    pub origin: PackageOrigin,
}

#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub name: String,
    pub version: String,
    pub source: String,
    pub integrity: String,
    pub declared_permissions: Option<Vec<String>>,
    pub actual_effects: Vec<String>,
    pub extern_fns: Vec<String>,
    pub violations: Vec<String>,
}

pub fn is_valid_package_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    let bytes = name.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
}

use crate::brand::Brand;

pub fn manifest_path(dir: &Path) -> PathBuf {
    for format in Brand::CURRENT.into_iter().chain([Brand::OrcaPreview]) {
        let path = dir.join(format.manifest());
        if path.is_file() {
            return path;
        }
    }
    let format = Brand::CURRENT
        .into_iter()
        .find(|b| {
            b.extensions().iter().any(|ext| {
                dir.join(format!("app.{ext}")).is_file()
                    || dir.join(format!("src/lib.{ext}")).is_file()
            })
        })
        .unwrap_or(Brand::Aether);
    dir.join(format.manifest())
}

pub fn module_candidates(name: &str, importer: &Path) -> Vec<String> {
    let trimmed = name.trim_end_matches('/');
    if Brand::from_source(Path::new(trimmed)).is_some() {
        return vec![trimmed.to_owned()];
    }
    let brand = Brand::from_source(importer).unwrap_or_default();
    let mut out: Vec<String> = brand
        .candidates()
        .flat_map(|b| {
            b.extensions()
                .iter()
                .map(move |ext| format!("{trimmed}.{ext}"))
        })
        .collect();
    for barrel in ["index", "mod", "lib"] {
        for b in brand.candidates() {
            for ext in b.extensions() {
                out.push(format!("{trimmed}/{barrel}.{ext}"));
            }
        }
    }
    out
}

fn library_entry(dir: &Path) -> String {
    Brand::from_manifest(&manifest_path(dir))
        .unwrap_or_default()
        .entry(true)
}

/// Walk up from `start_dir` to locate the nearest `aether.json`.
pub fn find_manifest_path(start_dir: &Path) -> Option<PathBuf> {
    let mut cur = fs::canonicalize(start_dir).unwrap_or_else(|_| start_dir.to_path_buf());
    if cur.is_file() {
        cur = cur.parent()?.to_path_buf();
    }
    loop {
        let candidate = manifest_path(&cur);
        if candidate.is_file() {
            return Some(candidate);
        }
        if !cur.pop() {
            return None;
        }
    }
}

pub fn load_manifest(path: &Path) -> Result<PackageManifest, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading '{}': {}", path.display(), e))?;
    let val =
        parse_json(&raw).map_err(|e| format!("Invalid JSON in '{}': {}", path.display(), e))?;
    if val.as_obj().is_none() {
        return Err(format!("Expected a JSON object in '{}'.", path.display()));
    }
    let dir = path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let kind = val
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("app")
        .to_string();
    let default_entry = Brand::from_manifest(path)
        .unwrap_or_default()
        .entry(kind == "package");
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| {
            dir.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("aether-project")
        })
        .to_string();
    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("0.1.0")
        .to_string();
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let entry = match val.get("entry") {
        None => &default_entry,
        Some(value) => value
            .as_str()
            .filter(|entry| !entry.trim().is_empty())
            .ok_or_else(|| format!("Expected a file name for 'entry' in '{}'.", path.display()))?,
    }
    .to_string();
    let target = match val.get("target") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .ok_or_else(|| format!("Expected a build target name in '{}'.", path.display()))?
                .to_string(),
        ),
    };
    let license = val
        .get("license")
        .and_then(|v| v.as_str())
        .unwrap_or("MIT")
        .to_string();

    let permissions = parse_string_list(val.get("permissions"));

    let mut dependencies = BTreeMap::new();
    if let Some(deps_obj) = val.get("dependencies").and_then(|v| v.as_obj()) {
        for (dep_name, dep_val) in deps_obj {
            let spec = parse_dep_spec(dep_name, dep_val)?;
            dependencies.insert(dep_name.clone(), spec);
        }
    }

    Ok(PackageManifest {
        name,
        version,
        description,
        kind,
        entry,
        target,
        license,
        permissions,
        dependencies,
        dir,
    })
}

fn parse_string_list(val: Option<&JsonVal>) -> Option<Vec<String>> {
    let arr = val?.as_arr()?;
    Some(
        arr.iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
    )
}

fn parse_dep_spec(name: &str, val: &JsonVal) -> Result<DepSpec, String> {
    if let Some(s) = val.as_str() {
        if s.starts_with("git+") || s.ends_with(".git") || s.starts_with("https://") {
            let url = s.strip_prefix("git+").unwrap_or(s).to_string();
            return Ok(DepSpec {
                source: DepSource::Git {
                    url,
                    rev: None,
                    tag: None,
                    branch: None,
                },
                permissions: None,
            });
        }
        return Ok(DepSpec {
            source: DepSource::Path(s.to_string()),
            permissions: None,
        });
    }
    let permissions = parse_string_list(val.get("permissions"));
    if let Some(p) = val.get("path").and_then(|v| v.as_str()) {
        return Ok(DepSpec {
            source: DepSource::Path(p.to_string()),
            permissions,
        });
    }
    if let Some(url) = val.get("git").and_then(|v| v.as_str()) {
        return Ok(DepSpec {
            source: DepSource::Git {
                url: url.to_string(),
                rev: val
                    .get("rev")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                tag: val
                    .get("tag")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                branch: val
                    .get("branch")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
            },
            permissions,
        });
    }
    if let Some(url) = val.get("registry").and_then(|v| v.as_str()) {
        let version = val.get("version").and_then(|v| v.as_str()).unwrap_or("");
        return Ok(DepSpec {
            source: registry::remote(url, name, version)?,
            permissions,
        });
    }
    Err(format!(
        "Invalid dependency '{}' in project manifest: expected {{ \"path\": \"...\" }}, {{ \"git\": \"...\" }} or {{ \"registry\": \"...\", \"version\": \"...\" }}",
        name
    ))
}

/// Exact version and content digest that a published library records for each
/// dependency. The record lives in the library manifest, so the library's own
/// digest (and any signature over it) covers its whole dependency closure.
pub(crate) type DependencyPins = BTreeMap<String, (String, String)>;

/// Read the pins a published library carries for its dependencies.
pub(crate) fn dependency_pins(dir: &Path) -> DependencyPins {
    let mut pins = DependencyPins::new();
    let Some(manifest) = fs::read_to_string(manifest_path(dir))
        .ok()
        .and_then(|raw| parse_json(&raw).ok())
    else {
        return pins;
    };
    if let Some(deps) = manifest.get("dependencies").and_then(|v| v.as_obj()) {
        for (name, dep) in deps {
            let field = |key| dep.get(key).and_then(|v| v.as_str());
            if let (Some(version), Some(integrity)) = (field("version"), field("integrity")) {
                pins.insert(name.clone(), (version.to_owned(), integrity.to_owned()));
            }
        }
    }
    pins
}

/// Registry-relative location of a published dependency. Snapshots sit at
/// `<registry>/<name>/<version>`, so this stays valid when a registry moves.
pub(crate) fn pinned_path(name: &str, version: &str) -> String {
    format!("../../{name}/{version}")
}

pub fn save_manifest(manifest: &PackageManifest) -> Result<(), String> {
    write_manifest(manifest, &DependencyPins::new())
}

pub(crate) fn write_manifest(
    manifest: &PackageManifest,
    pins: &DependencyPins,
) -> Result<(), String> {
    let mut fields: Vec<(&str, Json)> = vec![
        ("name", Json::s(&manifest.name)),
        ("version", Json::s(&manifest.version)),
    ];
    if !manifest.description.is_empty() {
        fields.push(("description", Json::s(&manifest.description)));
    }
    if manifest.kind != "app" {
        fields.push(("kind", Json::s(&manifest.kind)));
    }
    fields.push(("entry", Json::s(&manifest.entry)));
    if let Some(target) = &manifest.target {
        fields.push(("target", Json::s(target)));
    }
    if !manifest.license.is_empty() && manifest.kind == "package" {
        fields.push(("license", Json::s(&manifest.license)));
    }
    if let Some(perms) = &manifest.permissions {
        fields.push((
            "permissions",
            Json::Arr(perms.iter().map(Json::s).collect()),
        ));
    }
    if !manifest.dependencies.is_empty() {
        let mut dep_entries: Vec<(String, Json)> = Vec::new();
        for (name, spec) in &manifest.dependencies {
            let mut df: Vec<(&str, Json)> = Vec::new();
            match &spec.source {
                _ if pins.contains_key(name) => {
                    let (version, integrity) = &pins[name];
                    df.push(("path", Json::s(pinned_path(name, version))));
                    df.push(("version", Json::s(version)));
                    df.push(("integrity", Json::s(integrity)));
                }
                DepSource::Path(p) => df.push(("path", Json::s(p))),
                DepSource::Git {
                    url,
                    rev,
                    tag,
                    branch,
                } => {
                    df.push(("git", Json::s(url)));
                    if let Some(r) = rev {
                        df.push(("rev", Json::s(r)));
                    }
                    if let Some(t) = tag {
                        df.push(("tag", Json::s(t)));
                    }
                    if let Some(b) = branch {
                        df.push(("branch", Json::s(b)));
                    }
                }
                DepSource::Registry { url, version } => {
                    df.push(("registry", Json::s(url)));
                    df.push(("version", Json::s(version)));
                }
            }
            if let Some(perms) = &spec.permissions {
                df.push((
                    "permissions",
                    Json::Arr(perms.iter().map(Json::s).collect()),
                ));
            }
            dep_entries.push((name.clone(), Json::obj(df)));
        }
        fields.push(("dependencies", Json::Obj(dep_entries)));
    }
    let path = manifest_path(&manifest.dir);
    let mut content = Json::obj(fields).to_pretty();
    content.push('\n');
    fs::write(&path, content).map_err(|e| format!("Failed writing '{}': {}", path.display(), e))
}

/// Resolve a dependency root directory for `(pkg_name, DepSpec)` relative to `manifest_dir`.
pub fn resolve_dep_dir(manifest_dir: &Path, pkg_name: &str, spec: &DepSpec) -> PathBuf {
    match &spec.source {
        DepSource::Path(p) => manifest_dir.join(p),
        DepSource::Git { .. } => manifest_dir.join(".aether/packages").join(pkg_name),
        DepSource::Registry { url, version } => {
            registry::cache_dir(url).join(pkg_name).join(version)
        }
    }
}

/// Resolve a bare package import such as `"aether-kit"` or `"aether-kit/ui"` from `importer_dir`.
pub fn resolve_package_import(
    import_spec: &str,
    importer_dir: &Path,
) -> Result<ResolvedPackageFile, String> {
    let (pkg_name, subpath) = match import_spec.split_once('/') {
        Some((p, rest)) => (p, Some(rest)),
        None => (import_spec, None),
    };
    if !is_valid_package_name(pkg_name) {
        return Err(format!("Invalid package name '{}'", pkg_name));
    }

    let manifest_path = find_manifest_path(importer_dir).ok_or_else(|| {
        format!(
            "Package '{}' requires a project manifest in '{}' or a parent directory",
            pkg_name,
            importer_dir.display()
        )
    })?;
    let manifest = load_manifest(&manifest_path)?;
    let dep_spec = manifest.dependencies.get(pkg_name).ok_or_else(|| {
        format!(
            "Package '{}' is not declared in '{}'",
            pkg_name,
            manifest_path.display()
        )
    })?;

    let dep_dir = resolve_dep_dir(&manifest.dir, pkg_name, dep_spec);
    if !dep_dir.is_dir() {
        let cli = Brand::from_manifest(&manifest_path)
            .unwrap_or(Brand::Smoke)
            .binary();
        return Err(format!(
            "Package '{}' is not installed at '{}'. Run '{} install' first.",
            pkg_name,
            dep_dir.display(),
            cli
        ));
    }

    let dep_manifest_path = self::manifest_path(&dep_dir);
    let (pkg_version, pkg_entry, pkg_manifest_perms) = if dep_manifest_path.is_file() {
        let dm = load_manifest(&dep_manifest_path)?;
        (dm.version, dm.entry, dm.permissions)
    } else {
        ("0.0.0".to_string(), library_entry(&dep_dir), None)
    };

    // Least-privilege effective permissions:
    // - If consumer specifies `permissions` in `dependencies[pkg]`, intersect with package's own
    //   `permissions` (if any) so a consumer can only narrow, or explicitly cap an unannotated package.
    let allowed_permissions = match (&dep_spec.permissions, &pkg_manifest_perms) {
        (Some(cap), Some(pkg_p)) => {
            Some(pkg_p.iter().filter(|p| cap.contains(p)).cloned().collect())
        }
        (Some(cap), None) => Some(cap.clone()),
        (None, Some(pkg_p)) => Some(pkg_p.clone()),
        (None, None) => None,
    };

    let target_file = if let Some(sub) = subpath {
        if sub.contains("..") {
            return Err(format!("Unsafe package subpath '{}'", import_spec));
        }
        let names = module_candidates(sub, Path::new(&pkg_entry));
        names
            .iter()
            .flat_map(|name| [dep_dir.join("src").join(name), dep_dir.join(name)])
            .find(|path| path.is_file())
            .unwrap_or_else(|| dep_dir.join(&names[0]))
    } else {
        let primary = dep_dir.join(&pkg_entry);
        let fallback = ["src/lib", "lib"]
            .into_iter()
            .flat_map(|stem| module_candidates(stem, Path::new(&pkg_entry)))
            .map(|name| dep_dir.join(name));
        std::iter::once(primary.clone())
            .chain(fallback)
            .find(|path| path.is_file())
            .unwrap_or(primary)
    };

    if !target_file.is_file() {
        return Err(format!(
            "Package '{}' entry file '{}' not found",
            pkg_name,
            target_file.display()
        ));
    }

    Ok(ResolvedPackageFile {
        file_path: fs::canonicalize(&target_file).unwrap_or(target_file),
        pkg_dir: fs::canonicalize(&dep_dir).unwrap_or(dep_dir),
        origin: PackageOrigin {
            name: pkg_name.to_string(),
            version: pkg_version,
            allowed_permissions,
        },
    })
}

/// Add a dependency to `aether.json`, install it, and refresh `aether.lock`.
pub fn add_dependency(
    project_dir: &Path,
    pkg_name: &str,
    spec: DepSpec,
) -> Result<(PackageManifest, String), String> {
    if !is_valid_package_name(pkg_name) {
        return Err(format!(
            "Invalid package name '{}'. Use lowercase letters, digits, '-' or '_'.",
            pkg_name
        ));
    }
    let manifest_path =
        find_manifest_path(project_dir).unwrap_or_else(|| manifest_path(project_dir));
    let mut manifest = if manifest_path.is_file() {
        load_manifest(&manifest_path)?
    } else {
        PackageManifest {
            name: project_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("aether-app")
                .to_string(),
            version: "0.1.0".to_string(),
            description: String::new(),
            kind: "app".to_string(),
            entry: Brand::from_manifest(&manifest_path)
                .unwrap_or_default()
                .entry(false),
            target: None,
            license: "MIT".to_string(),
            permissions: None,
            dependencies: BTreeMap::new(),
            dir: project_dir.to_path_buf(),
        }
    };

    // Materialize git or verify path before mutating aether.json
    let resolved_rev = materialize_dep(&manifest.dir, pkg_name, &spec)?;
    let dep_dir = resolve_dep_dir(&manifest.dir, pkg_name, &spec);
    if !dep_dir.is_dir() {
        return Err(format!(
            "Dependency directory '{}' does not exist",
            dep_dir.display()
        ));
    }
    let integrity = hash_package_dir(&dep_dir)?;

    manifest.dependencies.insert(pkg_name.to_string(), spec);
    save_manifest(&manifest)?;
    write_lockfile(&manifest)?;

    let origin = match (&manifest.dependencies[pkg_name].source, resolved_rev) {
        (DepSource::Registry { url, version }, _) => format!("{version} from {url}"),
        (_, Some(sha)) => format!("git {}", &sha[..sha.len().min(10)]),
        (_, None) => "local path".to_string(),
    };
    let note = format!("{} ({}, {})", pkg_name, origin, &integrity[..19]);
    Ok((manifest, note))
}

/// Install all dependencies declared in `aether.json` and update `aether.lock`.
pub fn install_dependencies(project_dir: &Path) -> Result<Vec<String>, String> {
    let manifest_path = find_manifest_path(project_dir).ok_or_else(|| {
        format!(
            "No package manifest found in '{}' or parent directories.",
            project_dir.display()
        )
    })?;
    let manifest = load_manifest(&manifest_path)?;
    let mut summary = Vec::new();
    for (name, spec) in &manifest.dependencies {
        let rev = materialize_dep(&manifest.dir, name, spec)?;
        let dep_dir = resolve_dep_dir(&manifest.dir, name, spec);
        let digest = hash_package_dir(&dep_dir)?;
        let mut src = source_label(&spec.source);
        if let Some(sha) = rev {
            src += &format!("@{}", &sha[..sha.len().min(10)]);
        }
        summary.push(format!("{} ({}, {})", name, src, &digest[..19]));
    }
    write_lockfile(&manifest)?;
    Ok(summary)
}

/// How the lockfile, `install` and the audit name the origin of a package.
fn source_label(source: &DepSource) -> String {
    match source {
        DepSource::Path(p) => format!("path:{p}"),
        DepSource::Git { url, .. } => format!("git:{url}"),
        DepSource::Registry { url, .. } => format!("registry:{url}"),
    }
}

/// The content the lockfile holds for a version of a registry. A published
/// version does not change, so what is downloaded again must be the same.
fn locked_integrity(manifest_dir: &Path, name: &str, source: &DepSource) -> Option<String> {
    let DepSource::Registry { version, .. } = source else {
        return None;
    };
    let raw = fs::read_to_string(manifest_path(manifest_dir).with_extension("lock")).ok()?;
    let lock = parse_json(&raw).ok()?;
    let entry = lock.get("packages")?.get(name)?;
    let field = |key| entry.get(key).and_then(JsonVal::as_str);
    (field("source") == Some(&source_label(source)) && field("version") == Some(version))
        .then(|| field("integrity").map(str::to_owned))?
}

fn materialize_dep(
    manifest_dir: &Path,
    pkg_name: &str,
    spec: &DepSpec,
) -> Result<Option<String>, String> {
    match &spec.source {
        DepSource::Path(p) => {
            let full = manifest_dir.join(p);
            if !full.is_dir() {
                return Err(format!(
                    "Path dependency '{}' not found at '{}'",
                    pkg_name,
                    full.display()
                ));
            }
            Ok(None)
        }
        DepSource::Git {
            url,
            rev,
            tag,
            branch,
        } => {
            let dest = manifest_dir.join(".aether/packages").join(pkg_name);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating '{}': {}", parent.display(), e))?;
            }
            if !dest.join(".git").exists() {
                let mut cmd = Command::new("git");
                cmd.arg("clone");
                if rev.is_none() {
                    cmd.args(["--depth", "1"]);
                }
                if let Some(b) = branch.as_deref().or(tag.as_deref()) {
                    cmd.args(["--branch", b]);
                }
                cmd.arg(url).arg(&dest);
                let out = cmd
                    .output()
                    .map_err(|e| format!("Failed invoking git for '{}': {}", pkg_name, e))?;
                if !out.status.success() {
                    return Err(format!(
                        "git clone failed for '{}': {}",
                        pkg_name,
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
            }
            if let Some(r) = rev {
                let out = Command::new("git")
                    .current_dir(&dest)
                    .args(["checkout", r])
                    .output()
                    .map_err(|e| format!("Failed git checkout for '{}': {}", pkg_name, e))?;
                if !out.status.success() {
                    return Err(format!(
                        "git checkout '{}' failed for '{}': {}",
                        r,
                        pkg_name,
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
            }
            let rev_out = Command::new("git")
                .current_dir(&dest)
                .args(["rev-parse", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            Ok(rev_out)
        }
        DepSource::Registry { url, version } => {
            let locked = locked_integrity(manifest_dir, pkg_name, &spec.source);
            registry::fetch(url, pkg_name, version, locked.as_deref())?;
            Ok(None)
        }
    }
}

fn lock_entry(
    spec: &DepSpec,
    dep_dir: &Path,
    version: &str,
    integrity: &str,
    perms: Option<&[String]>,
) -> Json {
    let mut fields: Vec<(&str, Json)> = vec![
        ("version", Json::s(version)),
        ("integrity", Json::s(integrity)),
    ];
    fields.push(("source", Json::s(source_label(&spec.source))));
    if let DepSource::Git { .. } = &spec.source {
        let sha = Command::new("git")
            .current_dir(dep_dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        if let Some(s) = sha {
            fields.push(("rev", Json::s(s)));
        }
    }
    if let Some(ps) = perms {
        fields.push(("permissions", Json::Arr(ps.iter().map(Json::s).collect())));
    }
    Json::obj(fields)
}

pub fn write_lockfile(manifest: &PackageManifest) -> Result<PathBuf, String> {
    let mut pkg_entries: Vec<(String, Json)> = Vec::new();
    for (name, spec) in &manifest.dependencies {
        let dep_dir = resolve_dep_dir(&manifest.dir, name, spec);
        let integrity = if dep_dir.is_dir() {
            hash_package_dir(&dep_dir)?
        } else {
            "missing".to_string()
        };
        let dep_manifest = self::manifest_path(&dep_dir);
        let (version, perms) = if dep_manifest.is_file() {
            let dm = load_manifest(&dep_manifest)?;
            (dm.version, spec.permissions.clone().or(dm.permissions))
        } else {
            ("0.0.0".to_string(), spec.permissions.clone())
        };
        let entry = lock_entry(spec, &dep_dir, &version, &integrity, perms.as_deref());
        pkg_entries.push((name.clone(), entry));
    }
    let lock_json = Json::obj(vec![
        ("lockfile_version", Json::Num(1)),
        ("package", Json::s(&manifest.name)),
        ("packages", Json::Obj(pkg_entries)),
    ]);
    let path = manifest_path(&manifest.dir).with_extension("lock");
    let mut text = lock_json.to_pretty();
    text.push('\n');
    fs::write(&path, text).map_err(|e| format!("Failed writing '{}': {}", path.display(), e))?;
    Ok(path)
}

/// Audit all dependencies of a project: inspect declared permissions, actual effects used,
/// extern FFI bindings, and any `E0309` capability violations.
pub fn audit_project(project_dir: &Path) -> Result<(PackageManifest, Vec<AuditEntry>), String> {
    audit_project_with_lock(project_dir, false)
}

/// Version 1 lockfiles describe direct dependencies. Indirect dependencies of a
/// registry library are held by the pins in its manifest, which the direct
/// digest covers. A locked audit only reads the installed tree. It must never
/// install, fetch or update a lockfile.
fn read_lock(manifest: &PackageManifest) -> Result<JsonVal, String> {
    let path = manifest_path(&manifest.dir).with_extension("lock");
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read lockfile '{}': {e}", path.display()))?;
    let lock =
        parse_json(&raw).map_err(|e| format!("Invalid lockfile '{}': {e}", path.display()))?;
    if lock.get("lockfile_version") != Some(&JsonVal::Num(1.0))
        || lock.get("package").and_then(JsonVal::as_str) != Some(&manifest.name)
        || lock.as_obj().map(|fields| fields.len()) != Some(3)
    {
        return Err(format!(
            "Unexpected lockfile version or project in '{}'.",
            path.display()
        ));
    }
    let packages = lock.get("packages").ok_or("Missing lockfile packages.")?;
    if packages.as_obj().map(|entries| entries.len()) != Some(manifest.dependencies.len())
        || manifest
            .dependencies
            .keys()
            .any(|name| packages.get(name).is_none())
    {
        return Err("Direct dependencies differ from the lockfile. Review the manifest.".into());
    }
    Ok(lock)
}

fn check_lock_entry(actual: &JsonVal, expected: Json) -> Result<(), String> {
    // The generated fields are scalar values and ordered lists of permissions.
    // Object key order and pretty-printing have no bearing on a lockfile.
    let expected = parse_json(&expected.to_compact())?;
    let fields = expected.as_obj().ok_or("Invalid dependency record.")?;
    for (name, value) in fields {
        if actual.get(name) != Some(value) {
            return Err(format!("Lockfile mismatch for '{name}'. Review the dependency before refreshing the lockfile."));
        }
    }
    if actual.as_obj().map(|fields| fields.len()) != Some(fields.len()) {
        return Err("Unexpected fields in lockfile dependency.".into());
    }
    Ok(())
}

pub fn audit_project_with_lock(
    project_dir: &Path,
    locked: bool,
) -> Result<(PackageManifest, Vec<AuditEntry>), String> {
    let manifest_path = find_manifest_path(project_dir).ok_or_else(|| {
        format!(
            "No package manifest found in '{}' or parent directories.",
            project_dir.display()
        )
    })?;
    let manifest = load_manifest(&manifest_path)?;
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    let lock = locked.then(|| read_lock(&manifest)).transpose()?;
    let packages = lock.as_ref().and_then(|value| value.get("packages"));
    let pins = dependency_pins(&manifest.dir);
    collect_audit_entries(&manifest, &mut seen, &mut entries, packages, &pins)?;
    Ok((manifest, entries))
}

type AuditedDependency = (PathBuf, String);

fn collect_audit_entries(
    manifest: &PackageManifest,
    seen: &mut BTreeSet<AuditedDependency>,
    out: &mut Vec<AuditEntry>,
    locked: Option<&JsonVal>,
    pins: &DependencyPins,
) -> Result<(), String> {
    let origin = fs::canonicalize(&manifest.dir).unwrap_or_else(|_| manifest.dir.clone());
    for (name, spec) in &manifest.dependencies {
        let dep_dir = resolve_dep_dir(&manifest.dir, name, spec);
        // An indirect dependency with the same name can be a different copy.
        if !seen.insert((origin.clone(), name.clone())) {
            continue;
        }
        let source = source_label(&spec.source);
        if !dep_dir.is_dir() {
            out.push(AuditEntry {
                name: name.clone(),
                version: "?".to_string(),
                source,
                integrity: "not-installed".to_string(),
                declared_permissions: spec.permissions.clone(),
                actual_effects: Vec::new(),
                extern_fns: Vec::new(),
                violations: vec![
                    "Package directory not installed (run `aether install`)".to_string()
                ],
            });
            continue;
        }
        let integrity = hash_package_dir(&dep_dir)?;
        let dep_manifest_path = self::manifest_path(&dep_dir);
        let (dep_manifest_opt, version, entry_rel, pkg_perms) = if dep_manifest_path.is_file() {
            let dm = load_manifest(&dep_manifest_path)?;
            let v = dm.version.clone();
            let e = dm.entry.clone();
            let p = dm.permissions.clone();
            (Some(dm), v, e, p)
        } else {
            (None, "0.0.0".to_string(), library_entry(&dep_dir), None)
        };
        let declared = match (&spec.permissions, &pkg_perms) {
            (Some(cap), Some(pp)) => Some(pp.iter().filter(|x| cap.contains(x)).cloned().collect()),
            (Some(cap), None) => Some(cap.clone()),
            (None, Some(pp)) => Some(pp.clone()),
            (None, None) => None,
        };

        let mut violations = Vec::new();
        if let Some(record) = locked.and_then(|packages| packages.get(name)) {
            let permissions = spec.permissions.as_deref().or(pkg_perms.as_deref());
            let expected = lock_entry(spec, &dep_dir, &version, &integrity, permissions);
            if let Err(message) = check_lock_entry(record, expected) {
                violations.push(message);
            }
        }
        // A published library pins each dependency. The pin is part of the
        // library's digest, so one changed file anywhere in the closure shows.
        if let Some((pinned_version, pinned_integrity)) = pins.get(name) {
            if pinned_version != &version || pinned_integrity != &integrity {
                violations.push(format!(
                    "Dependency '{name}' differs from the version and integrity pinned by '{}'.",
                    manifest.name
                ));
            }
        }
        let entry_path = dep_dir.join(&entry_rel);
        let mut actual_set = BTreeSet::new();
        let mut extern_fns = Vec::new();
        match crate::analyze_file(&entry_path) {
            Err(_) => violations.push(format!("Cannot read package entry '{entry_rel}'.")),
            Ok(res) => {
                if res.has_errors() {
                    violations.push(format!("Package entry '{entry_rel}' has compile errors."));
                }
                for item in &res.program.items {
                    match item {
                        Item::Fn(f) => {
                            for e in &f.uses {
                                actual_set.insert(e.name.clone());
                            }
                            if let Some(ext) = &f.extern_from {
                                extern_fns.push(format!("{} ({})", f.name, ext.path));
                            }
                        }
                        Item::Service(s) => {
                            for m in &s.methods {
                                for e in &m.uses {
                                    actual_set.insert(e.name.clone());
                                }
                            }
                        }
                        Item::View(v) => {
                            for e in &v.uses {
                                actual_set.insert(e.name.clone());
                            }
                            for m in &v.methods {
                                for e in &m.uses {
                                    actual_set.insert(e.name.clone());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let actual_effects: Vec<String> = actual_set.into_iter().collect();
        if let Some(allowed) = &declared {
            for eff in &actual_effects {
                if !allowed.iter().any(|a| a == eff) {
                    violations.push(format!(
                        "Uses undeclared capability '{}' (allowed: [{}])",
                        eff,
                        allowed.join(", ")
                    ));
                }
            }
        }
        out.push(AuditEntry {
            name: name.clone(),
            version,
            source,
            integrity,
            declared_permissions: declared,
            actual_effects,
            extern_fns,
            violations,
        });
        if let Some(dm) = dep_manifest_opt {
            let pins = dependency_pins(&dm.dir);
            collect_audit_entries(&dm, seen, out, None, &pins)?;
        }
    }
    Ok(())
}

pub fn format_audit_json(manifest: &PackageManifest, entries: &[AuditEntry]) -> String {
    let ok = entries.iter().all(|e| e.violations.is_empty());
    let items: Vec<Json> = entries
        .iter()
        .map(|e| {
            Json::obj(vec![
                ("name", Json::s(&e.name)),
                ("version", Json::s(&e.version)),
                ("source", Json::s(&e.source)),
                ("integrity", Json::s(&e.integrity)),
                (
                    "permissions",
                    match &e.declared_permissions {
                        Some(ps) => Json::Arr(ps.iter().map(Json::s).collect()),
                        None => Json::Null,
                    },
                ),
                (
                    "actual_effects",
                    Json::Arr(e.actual_effects.iter().map(Json::s).collect()),
                ),
                (
                    "extern_fns",
                    Json::Arr(e.extern_fns.iter().map(Json::s).collect()),
                ),
                (
                    "violations",
                    Json::Arr(e.violations.iter().map(Json::s).collect()),
                ),
            ])
        })
        .collect();
    Json::obj(vec![
        ("ok", Json::Bool(ok)),
        ("package", Json::s(&manifest.name)),
        ("dependency_count", Json::n(entries.len())),
        ("dependencies", Json::Arr(items)),
    ])
    .to_pretty()
}

struct PackagePlan {
    manifest: PackageManifest,
    files: Vec<String>,
    digest: String,
}

// Preview and pack share compilation, permission checks, inclusion rules and hashing.
fn plan_archive(project_dir: &Path) -> Result<PackagePlan, String> {
    let manifest_path = find_manifest_path(project_dir)
        .ok_or_else(|| format!("No package manifest found in '{}'", project_dir.display()))?;
    let manifest = load_manifest(&manifest_path)?;
    let entry_path = manifest.dir.join(&manifest.entry);
    if !entry_path.is_file() {
        return Err(format!(
            "Package entry '{}' not found",
            entry_path.display()
        ));
    }
    // Verify entry compiles cleanly & respects its own declared permissions!
    let analysis = crate::analyze_file(&entry_path)?;
    if analysis.has_errors() {
        return Err(format!(
            "Cannot pack '{}': {} compile error(s) in '{}'",
            manifest.name,
            analysis.diagnostics.len(),
            manifest.entry
        ));
    }
    if let Some(allowed) = &manifest.permissions {
        for item in &analysis.program.items {
            let effs: Vec<&str> = match item {
                Item::Fn(f) => f.uses.iter().map(|u| u.name.as_str()).collect(),
                Item::Service(s) => s
                    .methods
                    .iter()
                    .flat_map(|m| m.uses.iter().map(|u| u.name.as_str()))
                    .collect(),
                Item::View(v) => v
                    .uses
                    .iter()
                    .map(|u| u.name.as_str())
                    .chain(
                        v.methods
                            .iter()
                            .flat_map(|m| m.uses.iter().map(|u| u.name.as_str())),
                    )
                    .collect(),
                _ => Vec::new(),
            };
            for eff in effs {
                if !allowed.iter().any(|a| a == eff) {
                    return Err(format!(
                        "Cannot pack '{}': uses capability '{}' not listed in manifest permissions [{}]",
                        manifest.name,
                        eff,
                        allowed.join(", ")
                    ));
                }
            }
        }
    }

    let files = collect_package_files(&manifest.dir)?;
    let digest = hash_package_files(&manifest.dir, &files)?;
    Ok(PackagePlan {
        manifest,
        files,
        digest,
    })
}

pub fn preview_package(project_dir: &Path) -> Result<Json, String> {
    let PackagePlan {
        manifest,
        files,
        digest,
    } = plan_archive(project_dir)?;
    Ok(Json::obj(vec![
        ("ok", Json::Bool(true)),
        ("dry_run", Json::Bool(true)),
        ("package", Json::s(manifest.name)),
        ("version", Json::s(manifest.version)),
        ("entry", Json::s(manifest.entry)),
        ("integrity", Json::s(digest)),
        (
            "permissions",
            manifest
                .permissions
                .map(|p| Json::Arr(p.into_iter().map(Json::s).collect()))
                .unwrap_or(Json::Null),
        ),
        ("files", Json::Arr(files.into_iter().map(Json::s).collect())),
    ]))
}

/// Verify and bundle an Aether package directory into a `.tar.gz` archive.
pub fn pack_package(
    project_dir: &Path,
    out_path: Option<&Path>,
) -> Result<(PathBuf, String, usize), String> {
    let PackagePlan {
        manifest,
        files,
        digest,
    } = plan_archive(project_dir)?;
    let dest = out_path.map(|p| p.to_path_buf()).unwrap_or_else(|| {
        manifest
            .dir
            .join(format!("{}-{}.tar.gz", manifest.name, manifest.version))
    });
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating '{}': {}", parent.display(), e))?;
    }
    let abs_dest = if dest.is_absolute() {
        dest.clone()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(&dest)
    };

    let mut cmd = Command::new("tar");
    cmd.current_dir(&manifest.dir)
        .arg("-czf")
        .arg(&abs_dest)
        .arg("--");
    for rel in &files {
        cmd.arg(rel);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Failed running tar to pack package: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "tar failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok((abs_dest, digest, files.len()))
}

fn collect_package_files(root: &Path) -> Result<Vec<String>, String> {
    let mut rels = Vec::new();
    walk_pkg_dir(root, root, &mut rels)?;
    rels.sort();
    Ok(rels)
}

fn walk_pkg_dir(root: &Path, cur: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let rd = fs::read_dir(cur).map_err(|e| format!("Cannot read '{}': {}", cur.display(), e))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("Cannot read a package entry: {e}"))?;
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git"
                | ".aether"
                | ".aether-data"
                | ".onza-data"
                | ".smoke-data"
                | "dist"
                | "target"
                | "node_modules"
                | ".DS_Store"
        ) || name.ends_with(".tar.gz")
        {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|e| format!("Cannot inspect '{}': {e}", p.display()))?;
        if kind.is_symlink() {
            return Err(format!(
                "Package contains symbolic link '{}'. Use regular files in the package.",
                p.display()
            ));
        }
        if kind.is_dir() {
            walk_pkg_dir(root, &p, out)?;
        } else if kind.is_file() {
            let include = Brand::from_manifest(&p).is_some()
                || name == "README.md"
                || name == "LICENSE"
                || Brand::from_source(&p)
                    .is_some_and(|b| b != Brand::OrcaPreview || root.join(b.manifest()).is_file())
                || name.ends_with(".mjs");
            if include {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    Ok(())
}

/// Deterministic SHA-256 content digest across all package source & manifest files.
pub fn hash_package_dir(root: &Path) -> Result<String, String> {
    hash_package_files(root, &collect_package_files(root)?)
}

fn hash_package_files(root: &Path, files: &[String]) -> Result<String, String> {
    let mut payload = Vec::new();
    for rel in files {
        payload.extend_from_slice(rel.as_bytes());
        payload.push(0);
        let bytes =
            fs::read(root.join(rel)).map_err(|e| format!("Failed reading '{}': {}", rel, e))?;
        payload.extend_from_slice(&bytes);
        payload.push(0xFF);
    }
    Ok(format!("sha256:{}", sha256_hex(&payload)))
}

/// Pure zero-dependency FIPS 180-4 SHA-256 implementation.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{:08x}", word));
    }
    out
}
