//! An offline registry is a directory of versioned package snapshots. Consumers
//! keep using ordinary path dependencies, including the existing lockfile audit.
//!
//! A library may depend on versions already published in the same registry.
//! Its snapshot records the exact version and content digest of each one, so
//! the digest of a library covers every package it reaches.
use super::{
    collect_package_files, dependency_pins, hash_package_dir, is_valid_package_name, load_manifest,
    manifest_path, pack_package, pinned_path, write_manifest, DepSource, DependencyPins,
    PackageManifest,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Bounds the work a registry can demand from one `add` or `publish`.
const MAX_PACKAGES: usize = 64;

fn version_path(root: &Path, name: &str, version: &str) -> Result<PathBuf, String> {
    if !is_valid_package_name(name) {
        return Err("Invalid registry package name.".into());
    }
    if version.split('.').count() != 3
        || !version
            .split('.')
            .all(|s| s.parse::<u32>().is_ok_and(|n| n.to_string() == s))
    {
        return Err("Choose an exact release version, such as 1.2.3.".into());
    }
    Ok(root.join(name).join(version))
}

fn library(path: &Path) -> Result<PackageManifest, String> {
    let manifest = load_manifest(&manifest_path(path))?;
    if manifest.kind != "package" {
        return Err("The local registry accepts libraries (kind: package).".into());
    }
    if manifest.permissions.is_none() {
        return Err("Declare package permissions, using [] for a pure library.".into());
    }
    let entry = path.join(&manifest.entry);
    if Path::new(&manifest.entry).is_absolute()
        || !entry
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(path)
    {
        return Err("The package entry must be inside the library.".into());
    }
    Ok(manifest)
}

struct Verified {
    version: String,
    integrity: String,
    permissions: Vec<String>,
    dir: PathBuf,
}

/// Verifies a snapshot and every snapshot it depends on, each one once.
struct Closure {
    root: PathBuf,
    verified: BTreeMap<String, Verified>,
    visiting: Vec<String>,
}

impl Closure {
    fn new(root: &Path) -> Result<Self, String> {
        Ok(Closure {
            root: root.canonicalize().map_err(|e| e.to_string())?,
            verified: BTreeMap::new(),
            visiting: Vec::new(),
        })
    }

    fn snapshot(&mut self, name: &str, version: &str, pin: Option<&str>) -> Result<(), String> {
        let expected_dir = version_path(&self.root, name, version)?;
        if self.visiting.iter().any(|n| n == name) {
            return Err(format!("Circular dependency through {name}."));
        }
        if let Some(done) = self.verified.get(name) {
            if done.version != version {
                return Err(format!(
                    "Conflicting versions of {name}: {} and {version}. Use one version per package.",
                    done.version
                ));
            }
            if pin.is_some_and(|pin| pin != done.integrity) {
                return Err(format!("Integrity check failed for {name}@{version}."));
            }
            return Ok(());
        }
        if self.verified.len() + self.visiting.len() >= MAX_PACKAGES {
            return Err(format!(
                "Too many dependencies. A library can reach {MAX_PACKAGES} packages."
            ));
        }
        let dir = expected_dir
            .canonicalize()
            .map_err(|_| format!("Missing local package {name}@{version}."))?;
        if dir != expected_dir {
            return Err("Unexpected symbolic link in registry path.".into());
        }
        let integrity =
            fs::read_to_string(dir.join("integrity.sha256")).map_err(|e| e.to_string())?;
        if hash_package_dir(&dir)? != integrity || pin.is_some_and(|pin| pin != integrity) {
            return Err(format!("Integrity check failed for {name}@{version}."));
        }
        let manifest = library(&dir)?;
        if manifest.name != name || manifest.version != version {
            return Err("Registry entry does not match the requested package.".into());
        }
        self.dependencies(&manifest)?;
        self.verified.insert(
            name.to_owned(),
            Verified {
                version: version.to_owned(),
                integrity,
                permissions: manifest.permissions.unwrap_or_default(),
                dir,
            },
        );
        Ok(())
    }

    /// Check the pinned dependencies of a snapshot located at `manifest.dir`.
    fn dependencies(&mut self, manifest: &PackageManifest) -> Result<(), String> {
        let pins = dependency_pins(&manifest.dir);
        let allowed = manifest.permissions.as_deref().unwrap_or_default();
        self.visiting.push(manifest.name.clone());
        for (dep, spec) in &manifest.dependencies {
            let pinned = pins
                .get(dep)
                .filter(|(version, _)| spec.source == DepSource::Path(pinned_path(dep, version)));
            let Some((version, integrity)) = pinned else {
                return Err(format!(
                    "Dependency '{dep}' of {} has no pinned registry version and integrity.",
                    manifest.name
                ));
            };
            self.snapshot(dep, version, Some(integrity))?;
            // A library answers for what its dependencies can do.
            let granted = &self.verified[dep].permissions;
            let cap = spec.permissions.as_ref();
            if let Some(extra) = granted
                .iter()
                .find(|p| !cap.is_some_and(|cap| !cap.contains(p)) && !allowed.contains(p))
            {
                return Err(format!(
                    "{} must declare permission '{extra}', which its dependency '{dep}' can use.",
                    manifest.name
                ));
            }
        }
        self.visiting.pop();
        Ok(())
    }
}

/// Replace the dependencies of the staged manifest with pinned versions of
/// this registry. Paths become registry-relative, so the snapshot does not
/// depend on where the publisher keeps the registry.
fn pin_dependencies(
    source: &PackageManifest,
    staging: &Path,
    registry: &Path,
) -> Result<(), String> {
    if source.dependencies.is_empty() {
        return Ok(());
    }
    let advice = "Add each dependency with --registry and --version from this registry.";
    let root = registry
        .canonicalize()
        .map_err(|_| format!("Dependencies must already be published. {advice}"))?;
    let mut pins = DependencyPins::new();
    for (dep, spec) in &source.dependencies {
        let outside = || format!("Dependency '{dep}' is not a version of this registry. {advice}");
        let DepSource::Path(path) = &spec.source else {
            return Err(outside());
        };
        let dir = source
            .dir
            .join(path)
            .canonicalize()
            .map_err(|_| outside())?;
        let version = dir
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(outside)?;
        if version_path(&root, dep, version).ok().as_ref() != Some(&dir) {
            return Err(outside());
        }
        let integrity = fs::read_to_string(dir.join("integrity.sha256")).map_err(|_| outside())?;
        pins.insert(dep.clone(), (version.to_owned(), integrity));
    }
    let mut staged = load_manifest(&manifest_path(staging))?;
    staged.dir = staging.to_path_buf();
    write_manifest(&staged, &pins)
}

pub fn publish(source: &Path, registry: &Path) -> Result<PathBuf, String> {
    let source = source.canonicalize().map_err(|e| e.to_string())?;
    let manifest = library(&source)?;
    let destination = version_path(registry, &manifest.name, &manifest.version)?;
    if destination.try_exists().map_err(|e| e.to_string())? {
        return Err("Version already exists. Bump the package version before publishing.".into());
    }
    let files = collect_package_files(&source)?;
    let parent = destination.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let parent = parent.canonicalize().map_err(|e| e.to_string())?;
    if parent.starts_with(&source)
        || !parent.starts_with(registry.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err("Choose a registry outside the package and avoid symbolic links.".into());
    }
    let staging = parent.join(format!(".staging-{}", std::process::id()));
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        for rel in files {
            let file = staging.join(&rel);
            fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
            fs::copy(source.join(rel), file).map_err(|e| e.to_string())?;
        }
        pin_dependencies(&manifest, &staging, registry)?;
        // Validate the actual copy. A relative import outside this tree must
        // not make the snapshot depend on the publisher's checkout.
        let copy = library(&staging)?;
        if copy.version != manifest.version || copy.name != manifest.name {
            return Err("Package changed while publishing.".into());
        }
        let mut closure = Closure::new(registry)?;
        closure.dependencies(&copy)?;
        let checked = crate::analyze_file(staging.join(&copy.entry))?;
        for module in &checked.program.modules {
            let actual = Path::new(&module.name)
                .canonicalize()
                .map_err(|e| e.to_string())?;
            if !actual.starts_with(&staging)
                && !closure
                    .verified
                    .values()
                    .any(|dep| actual.starts_with(&dep.dir))
            {
                return Err(
                    "Registry packages can import their own files and verified dependencies."
                        .into(),
                );
            }
        }
        let (_, digest, _) = pack_package(&staging, Some(&staging.join("package.tar.gz")))?;
        fs::write(staging.join("integrity.sha256"), digest).map_err(|e| e.to_string())?;
        fs::rename(&staging, &destination).map_err(|e| e.to_string())?;
        let _ = write_registry_index(registry);
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_dir_all(staging);
        return Err(e);
    }
    Ok(destination)
}

#[derive(Debug, Clone)]
pub struct RegistryPackageInfo {
    pub name: String,
    pub version: String,
    pub versions: Vec<String>,
    pub description: String,
    pub license: String,
    pub permissions: Vec<String>,
    pub integrity: String,
    pub dependencies: Vec<String>,
}

fn is_http_registry(registry: &str) -> bool {
    registry.starts_with("http://") || registry.starts_with("https://")
}

/// Resolve `name@version` from either a local registry directory or an HTTP/HTTPS registry URL.
pub fn resolve_any(registry: &str, name: &str, version: &str) -> Result<DepSource, String> {
    if is_http_registry(registry) {
        resolve_http(registry, name, version)
    } else {
        resolve(Path::new(registry), name, version)
    }
}

fn resolve_http(base_url: &str, name: &str, version: &str) -> Result<DepSource, String> {
    let _ = version_path(Path::new("."), name, version)?;
    let base = base_url.trim_end_matches('/');
    let cache_root = std::env::var_os("SMOKE_REGISTRY_CACHE")
        .or_else(|| std::env::var_os("ONZA_REGISTRY_CACHE"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".smoke").join("registry-cache"))
        })
        .unwrap_or_else(|| PathBuf::from(".smoke-cache/registry"));
    let dest = cache_root.join(name).join(version);
    if dest.join("integrity.sha256").is_file() {
        let stored = fs::read_to_string(dest.join("integrity.sha256"))
            .map_err(|e| e.to_string())?
            .trim()
            .to_string();
        if hash_package_dir(&dest)? == stored {
            return Ok(DepSource::Path(
                dest.to_str()
                    .ok_or("Expected UTF-8 cache path.")?
                    .to_owned(),
            ));
        }
        let _ = fs::remove_dir_all(&dest);
    }

    let curl_get = |url: &str, out_file: Option<&Path>| -> Result<Vec<u8>, String> {
        let mut cmd = std::process::Command::new("curl");
        cmd.args(["-fsSL", "--max-time", "30"]);
        if let Some(p) = out_file {
            cmd.arg("-o").arg(p);
        }
        cmd.arg(url);
        let out = cmd
            .output()
            .map_err(|e| format!("Failed to invoke curl for '{url}': {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "HTTP registry fetch failed for '{url}': {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(out.stdout)
    };

    let integrity_bytes = curl_get(&format!("{base}/{name}/{version}/integrity.sha256"), None)
        .or_else(|_| {
            curl_get(
                &format!("{base}/api/packages/{name}/{version}/integrity"),
                None,
            )
        })?;
    let expected_integrity = String::from_utf8_lossy(&integrity_bytes).trim().to_string();
    if !expected_integrity.starts_with("sha256:") {
        return Err(format!(
            "Invalid integrity digest returned by registry for {name}@{version}."
        ));
    }

    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let staging = parent.join(format!(".http-staging-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let tarball = staging.join("package.tar.gz");
    let fetch_res = curl_get(
        &format!("{base}/{name}/{version}/package.tar.gz"),
        Some(&tarball),
    )
    .or_else(|_| {
        curl_get(
            &format!("{base}/api/packages/{name}/{version}/tarball"),
            Some(&tarball),
        )
    });
    if let Err(e) = fetch_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    let untar = std::process::Command::new("tar")
        .args(["-xzf"])
        .arg(&tarball)
        .arg("-C")
        .arg(&staging)
        .output()
        .map_err(|e| format!("Failed to extract package archive: {e}"))?;
    let _ = fs::remove_file(&tarball);
    if !untar.status.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!(
            "Failed to unpack {name}@{version}: {}",
            String::from_utf8_lossy(&untar.stderr).trim()
        ));
    }

    let actual_integrity = hash_package_dir(&staging)?;
    if actual_integrity != expected_integrity {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!(
            "Integrity check failed for remote package {name}@{version} (expected {expected_integrity}, got {actual_integrity})."
        ));
    }
    fs::write(staging.join("integrity.sha256"), &expected_integrity).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&dest);
    fs::rename(&staging, &dest).map_err(|e| e.to_string())?;
    Ok(DepSource::Path(
        dest.to_str()
            .ok_or("Expected UTF-8 cache path.")?
            .to_owned(),
    ))
}

fn semver_key(v: &str) -> (u32, u32, u32) {
    let mut parts = v.split('.').filter_map(|p| p.parse::<u32>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// Regenerate `<registry>/index.json` so any static file server or CDN can serve the catalog.
pub fn write_registry_index(root: &Path) -> Result<(), String> {
    let pkgs = list_local_packages(root)?;
    let arr: Vec<crate::json::Json> = pkgs.iter().map(package_info_to_json).collect();
    let doc = crate::json::Json::obj(vec![
        ("schema", crate::json::Json::s("smoke.registry.v1")),
        ("packages", crate::json::Json::Arr(arr)),
    ]);
    fs::write(root.join("index.json"), doc.to_pretty() + "\n").map_err(|e| e.to_string())
}

pub fn package_info_to_json(p: &RegistryPackageInfo) -> crate::json::Json {
    use crate::json::Json;
    Json::obj(vec![
        ("name", Json::s(&p.name)),
        ("version", Json::s(&p.version)),
        (
            "versions",
            Json::Arr(p.versions.iter().map(Json::s).collect()),
        ),
        ("description", Json::s(&p.description)),
        ("license", Json::s(&p.license)),
        (
            "permissions",
            Json::Arr(p.permissions.iter().map(Json::s).collect()),
        ),
        ("integrity", Json::s(&p.integrity)),
        (
            "dependencies",
            Json::Arr(p.dependencies.iter().map(Json::s).collect()),
        ),
    ])
}

fn list_local_packages(root: &Path) -> Result<Vec<RegistryPackageInfo>, String> {
    if !root.is_dir() {
        return Err(format!(
            "Registry directory '{}' does not exist.",
            root.display()
        ));
    }
    let mut out = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(root)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let dir = entry.path();
        let dir_name = entry.file_name().to_string_lossy().to_string();
        if dir_name.starts_with('.') {
            continue;
        }
        // Mode A: Direct package folder (e.g. `packages/smoke-money/smoke.json`)
        let direct_manifest = manifest_path(&dir);
        if direct_manifest.is_file() {
            if let Ok(m) = load_manifest(&direct_manifest) {
                if m.kind == "package" {
                    let integrity = hash_package_dir(&dir).unwrap_or_default();
                    out.push(RegistryPackageInfo {
                        name: m.name,
                        version: m.version.clone(),
                        versions: vec![m.version],
                        description: m.description,
                        license: m.license,
                        permissions: m.permissions.unwrap_or_default(),
                        integrity,
                        dependencies: m.dependencies.keys().cloned().collect(),
                    });
                    continue;
                }
            }
        }
        // Mode B: Versioned registry directory (`<root>/<name>/<version>/smoke.json`)
        let mut versions: Vec<(String, PathBuf)> = fs::read_dir(&dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                let v = e.file_name().to_string_lossy().to_string();
                if v.starts_with('.') {
                    return None;
                }
                let mp = manifest_path(&e.path());
                if mp.is_file() {
                    Some((v, e.path()))
                } else {
                    None
                }
            })
            .collect();
        if versions.is_empty() {
            continue;
        }
        versions.sort_by_key(|a| semver_key(&a.0));
        let (latest_ver, latest_dir) = versions.last().unwrap().clone();
        if let Ok(m) = load_manifest(&manifest_path(&latest_dir)) {
            let integrity = fs::read_to_string(latest_dir.join("integrity.sha256"))
                .ok()
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| hash_package_dir(&latest_dir).unwrap_or_default());
            out.push(RegistryPackageInfo {
                name: m.name,
                version: latest_ver,
                versions: versions.into_iter().map(|(v, _)| v).collect(),
                description: m.description,
                license: m.license,
                permissions: m.permissions.unwrap_or_default(),
                integrity,
                dependencies: m.dependencies.keys().cloned().collect(),
            });
        }
    }
    Ok(out)
}

fn list_http_packages(base_url: &str) -> Result<Vec<RegistryPackageInfo>, String> {
    let base = base_url.trim_end_matches('/');
    let fetch = |url: &str| -> Result<String, String> {
        let out = std::process::Command::new("curl")
            .args(["-fsSL", "--max-time", "15", url])
            .output()
            .map_err(|e| format!("Failed to invoke curl: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "Failed fetching '{url}': {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    };
    let raw =
        fetch(&format!("{base}/index.json")).or_else(|_| fetch(&format!("{base}/api/packages")))?;
    let val = crate::json_parse::parse_json(&raw)?;
    let arr = val
        .get("packages")
        .and_then(|v| v.as_arr())
        .or_else(|| val.as_arr())
        .ok_or("Expected a JSON array or { \"packages\": [...] } from registry.")?;
    let mut out = Vec::new();
    for item in arr {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let version = item
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("0.1.0")
            .to_string();
        let versions: Vec<String> = item
            .get("versions")
            .and_then(|v| v.as_arr())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or_else(|| vec![version.clone()]);
        let permissions: Vec<String> = item
            .get("permissions")
            .and_then(|v| v.as_arr())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let dependencies: Vec<String> = item
            .get("dependencies")
            .and_then(|v| v.as_arr())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        out.push(RegistryPackageInfo {
            name: name.to_string(),
            version,
            versions,
            description: item
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            license: item
                .get("license")
                .and_then(|v| v.as_str())
                .unwrap_or("MIT")
                .to_string(),
            permissions,
            integrity: item
                .get("integrity")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            dependencies,
        });
    }
    Ok(out)
}

/// Resolve the default registry location when `--registry` is omitted.
pub fn default_registry_source() -> String {
    for name in ["SMOKE_REGISTRY", "ONZA_REGISTRY"] {
        match std::env::var(name) {
            Ok(registry) if !registry.trim().is_empty() => return registry,
            _ => {}
        }
    }
    if Path::new("registry").is_dir() {
        return "registry".to_string();
    }
    if Path::new("packages").is_dir() {
        return "packages".to_string();
    }
    "registry".to_string()
}

pub fn search(registry: &str, query: &str) -> Result<Vec<RegistryPackageInfo>, String> {
    let all = if is_http_registry(registry) {
        list_http_packages(registry)?
    } else {
        list_local_packages(Path::new(registry))?
    };
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Ok(all);
    }
    Ok(all
        .into_iter()
        .filter(|p| {
            p.name.to_ascii_lowercase().contains(&q)
                || p.description.to_ascii_lowercase().contains(&q)
                || p.permissions
                    .iter()
                    .any(|perm| perm.to_ascii_lowercase().contains(&q))
        })
        .collect())
}

pub fn info(registry: &str, name: &str) -> Result<RegistryPackageInfo, String> {
    let all = search(registry, "")?;
    all.into_iter()
        .find(|p| p.name == name)
        .ok_or_else(|| format!("Package '{name}' was not found in registry '{registry}'."))
}

/// Verify `name@version` with all of its dependencies and return its location.
pub fn resolve(root: &Path, name: &str, version: &str) -> Result<DepSource, String> {
    let missing = || format!("Missing local package {name}@{version}.");
    if !version_path(root, name, version)?.is_dir() {
        return Err(missing());
    }
    let mut closure = Closure::new(root)?;
    closure.snapshot(name, version, None)?;
    Ok(DepSource::Path(
        closure.verified[name]
            .dir
            .to_str()
            .ok_or("Expected a UTF-8 registry path.")?
            .to_owned(),
    ))
}
