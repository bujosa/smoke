//! Registry libraries that depend on other registry versions.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Workspace(PathBuf);
impl Workspace {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("orkalio-deps-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn run(&self, args: &[&str]) -> (bool, String) {
        let r = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let text = [r.stdout, r.stderr].concat();
        (r.status.success(), String::from_utf8_lossy(&text).into())
    }
    fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.run(args);
        assert!(ok, "{args:?} -> {text}");
        text
    }
    fn reject(&self, args: &[&str], reason: &str) {
        let (ok, text) = self.run(args);
        assert!(!ok && text.contains(reason), "{args:?} -> {text}");
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
    /// Create a library whose only function wraps `inner`, a function it imports.
    fn library(&self, name: &str, function: &str, imports: &[&str], inner: &str) {
        self.ok(&["new", "package", name]);
        let imports = imports
            .iter()
            .fold(String::new(), |all, i| all + &format!("import \"{i}\"\n"));
        let body = format!("{imports}\nfn {function}(text: String) -> String {{\n  {inner}\n}}\n");
        fs::write(self.path(name).join("src/lib.oki"), body).unwrap();
    }
    fn add(&self, name: &str, version: &str, project: &str) -> Vec<String> {
        [
            "add",
            name,
            "--registry",
            "registro",
            "--version",
            version,
            "--dir",
            project,
        ]
        .map(String::from)
        .to_vec()
    }
    fn publish(&self, name: &str, dependencies: &[(&str, &str)]) {
        for (dep, version) in dependencies {
            let add = self.add(dep, version, name);
            self.ok(&add.iter().map(String::as_str).collect::<Vec<_>>());
        }
        self.ok(&["pkg", "publish", name, "--registry", "registro"]);
    }
    fn edit(&self, rel: &str, from: &str, to: &str) {
        let file = self.path(rel);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(from), "{rel} lacks {from}");
        fs::write(file, text.replace(from, to)).unwrap();
    }
    /// Published base <- medio <- tope, where tope also uses base directly.
    fn chain() -> Self {
        let w = Self::new(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        w.library("base", "limpia", &[], "text.trim().to_lower()");
        w.library("medio", "marca", &["base"], "\"<\" + limpia(text) + \">\"");
        w.library(
            "tope",
            "titulo",
            &["medio", "base"],
            "marca(text) + limpia(\" FIN \")",
        );
        w.publish("base", &[]);
        w.publish("medio", &[("base", "0.1.0")]);
        w.publish("tope", &[("medio", "0.1.0"), ("base", "0.1.0")]);
        w
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn strs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn a_library_brings_its_pinned_dependencies() {
    let w = Workspace::chain();
    let manifest = fs::read_to_string(w.path("registro/tope/0.1.0/orkalio.json")).unwrap();
    let base = fs::read_to_string(w.path("registro/base/0.1.0/integrity.sha256")).unwrap();
    assert!(
        manifest.contains(r#""path": "../../medio/0.1.0""#),
        "{manifest}"
    );
    assert!(manifest.contains(&base) && !manifest.contains(w.0.to_str().unwrap()));

    // The snapshots name each other by registry position, so a copy of the
    // registry in another place serves the same verified versions.
    copy_dir(&w.path("registro"), &w.path("copia"));
    fs::remove_dir_all(w.path("registro")).unwrap();
    w.ok(&["new", "minimal", "demo"]);
    w.ok(&[
        "add",
        "tope",
        "--registry",
        "copia",
        "--version",
        "0.1.0",
        "--dir",
        "demo",
    ]);
    fs::write(
        w.path("demo/app.oki"),
        "import \"tope\"\nprint(titulo(\" Sol Azul \"))",
    )
    .unwrap();
    assert_eq!(
        w.ok(&["run", "demo/app.oki", "--strict"]),
        "<sol azul>fin\n"
    );
    let audit = w.ok(&["pkg", "audit", "demo", "--locked", "--json"]);
    assert!(audit.contains("\"dependency_count\": 4"), "{audit}");

    // The lockfile records tope. Its digest covers the pins of medio and base.
    fs::write(
        w.path("copia/base/0.1.0/src/lib.oki"),
        "fn limpia(text: String) -> String {\n  text\n}\n",
    )
    .unwrap();
    w.reject(&["pkg", "audit", "demo", "--locked"], "pinned by 'medio'");
    w.reject(&["pkg", "audit", "demo", "--locked"], "pinned by 'tope'");
}

#[test]
fn a_changed_dependency_stops_add_and_publish() {
    let w = Workspace::chain();
    w.ok(&["new", "minimal", "demo"]);
    let add = w.add("tope", "0.1.0", "demo");
    // Replace base with a consistent snapshot of other content. Its own
    // digest matches. The pins of medio and tope do not.
    w.library("otra", "limpia", &[], "text");
    w.edit("otra/orkalio.json", "\"otra\"", "\"base\"");
    w.ok(&["pkg", "publish", "otra", "--registry", "aparte"]);
    fs::remove_dir_all(w.path("registro/base/0.1.0")).unwrap();
    copy_dir(&w.path("aparte/base/0.1.0"), &w.path("registro/base/0.1.0"));
    w.ok(&strs(&w.add("base", "0.1.0", "demo")));
    w.reject(&strs(&add), "Integrity check failed for base@0.1.0");
    w.reject(
        &strs(&w.add("medio", "0.1.0", "demo")),
        "Integrity check failed for base@0.1.0",
    );
    assert!(!fs::read_to_string(w.path("demo/orkalio.json"))
        .unwrap()
        .contains("tope"));

    w.library("nueva", "saludo", &["medio"], "marca(text)");
    w.reject(
        &strs(&w.add("medio", "0.1.0", "nueva")),
        "Integrity check failed",
    );

    fs::remove_dir_all(w.path("registro/base")).unwrap();
    w.reject(&strs(&add), "Missing local package base@0.1.0");
}

#[test]
fn dependencies_come_from_the_same_registry() {
    let w = Workspace::chain();
    w.library("suelta", "saludo", &["base"], "limpia(text)");
    w.ok(&["add", "base", "--path", "../base", "--dir", "suelta"]);
    let publish = ["pkg", "publish", "suelta", "--registry", "registro"];
    w.reject(&publish, "not a version of this registry");
    assert!(!w.path("registro/suelta/0.1.0").exists());

    w.ok(&["pkg", "publish", "base", "--registry", "ajeno"]);
    w.ok(&[
        "add",
        "base",
        "--registry",
        "ajeno",
        "--version",
        "0.1.0",
        "--dir",
        "suelta",
    ]);
    w.reject(&publish, "not a version of this registry");
    let leftovers = fs::read_dir(w.path("registro/suelta")).unwrap().count();
    assert_eq!(leftovers, 0);

    // A snapshot edited by hand to drop its pin is refused, even when its own
    // digest was recomputed to match.
    w.edit(
        "registro/medio/0.1.0/orkalio.json",
        "\"version\": \"0.1.0\",\n      ",
        "",
    );
    let plan = w.ok(&["pkg", "pack", "registro/medio/0.1.0", "--dry-run"]);
    let digest = plan.split("\"integrity\": \"").nth(1).unwrap();
    let digest = &digest[..digest.find('"').unwrap()];
    fs::write(w.path("registro/medio/0.1.0/integrity.sha256"), digest).unwrap();
    w.ok(&["new", "minimal", "demo"]);
    w.reject(
        &strs(&w.add("medio", "0.1.0", "demo")),
        "no pinned registry version",
    );
}

#[test]
fn one_version_per_package_and_no_hidden_permissions() {
    let w = Workspace::chain();
    w.edit("base/orkalio.json", "0.1.0", "0.2.0");
    w.publish("base", &[]);
    w.library(
        "mezcla",
        "saludo",
        &["medio", "base"],
        "marca(limpia(text))",
    );
    w.ok(&strs(&w.add("medio", "0.1.0", "mezcla")));
    w.ok(&strs(&w.add("base", "0.2.0", "mezcla")));
    let publish = ["pkg", "publish", "mezcla", "--registry", "registro"];
    w.reject(&publish, "Conflicting versions of base");

    // A pure library cannot hide a dependency that may use the network.
    w.library("red", "consulta", &[], "text");
    w.edit(
        "red/orkalio.json",
        "\"permissions\": []",
        "\"permissions\": [\"net\"]",
    );
    w.publish("red", &[]);
    w.library("pura", "saludo", &["red"], "consulta(text)");
    w.ok(&strs(&w.add("red", "0.1.0", "pura")));
    let publish = ["pkg", "publish", "pura", "--registry", "registro"];
    w.reject(&publish, "must declare permission 'net'");
    // Declaring it, or capping the dependency to nothing, is accepted.
    w.edit(
        "pura/orkalio.json",
        "\"permissions\": []",
        "\"permissions\": [\"net\"]",
    );
    w.ok(&publish);
    w.library("tapada", "saludo", &["red"], "consulta(text)");
    let capped = [
        w.add("red", "0.1.0", "tapada"),
        vec!["--permissions".into(), "none".into()],
    ]
    .concat();
    w.ok(&strs(&capped));
    w.ok(&["pkg", "publish", "tapada", "--registry", "registro"]);
}

#[test]
fn package_limit_includes_the_root_and_rejects_the_next_dependency() {
    let w = Workspace::new("maximum");
    w.library("rootpkg", "raiz", &[], "text");
    for i in 1..=64 {
        let name = format!("lib{i}");
        w.library(&name, &format!("value{i}"), &[], "text");
        w.publish(&name, &[]);
        let args = w.add(&name, "0.1.0", "rootpkg");
        w.ok(&strs(&args));
        if i == 63 {
            w.publish("rootpkg", &[]);
            w.edit(
                "rootpkg/orkalio.json",
                "\"version\": \"0.1.0\"",
                "\"version\": \"0.1.1\"",
            );
        }
    }
    w.reject(
        &["pkg", "publish", "rootpkg", "--registry", "registro"],
        "Too many dependencies",
    );
    assert!(w.path("registro/rootpkg/0.1.0/integrity.sha256").is_file());
    assert!(!w.path("registro/rootpkg/0.1.1").exists());
}
