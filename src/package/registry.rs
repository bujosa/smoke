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
        fs::rename(&staging, &destination).map_err(|e| e.to_string())
    })();
    if let Err(e) = result {
        let _ = fs::remove_dir_all(staging);
        return Err(e);
    }
    Ok(destination)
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
