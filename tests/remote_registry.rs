//! Projects that depend on a registry served over HTTP: what the manifest and the
//! lockfile hold, and what a second computer gets from them.
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;

struct Team(PathBuf);

impl Team {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("smoke-remote-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }
    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    /// Runs in `folder` with the package cache of `computer`.
    fn smoke(&self, computer: &str, folder: &str, args: &[&str]) -> Result<String, String> {
        let run = Command::new(env!("CARGO_BIN_EXE_smoke"))
            .current_dir(self.path(folder))
            .env("SMOKE_REGISTRY_CACHE", self.path(computer))
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&[run.stdout, run.stderr].concat()).into_owned();
        if run.status.success() {
            Ok(text)
        } else {
            Err(text)
        }
    }
    fn library(&self, registry: &str, name: &str, source: &str) {
        self.write(
            &format!("{registry}-src/{name}/smoke.json"),
            &format!(
                r#"{{"name":"{name}","version":"1.0.0","kind":"package","entry":"src/lib.smoke","permissions":[]}}"#
            ),
        );
        self.write(&format!("{registry}-src/{name}/src/lib.smoke"), source);
    }
    fn publish(&self, registry: &str, name: &str) -> Result<String, String> {
        let source = format!("{registry}-src/{name}");
        self.smoke(
            "author",
            ".",
            &["pkg", "publish", &source, "--registry", registry],
        )
    }
    fn app(&self, folder: &str, source: &str) {
        self.write(
            &format!("{folder}/smoke.json"),
            r#"{"name":"app","version":"0.1.0","entry":"app.smoke"}"#,
        );
        self.write(&format!("{folder}/app.smoke"), source);
    }
    /// Serve a folder and return its address.
    fn serve(&self, folder: &str) -> String {
        let root = self.path(folder);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buffer = [0u8; 4096];
                let n = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
                let target = request.split_whitespace().nth(1).unwrap_or("/");
                let (status, body) = match fs::read(root.join(target.trim_start_matches('/'))) {
                    Ok(body) => ("200 OK", body),
                    Err(_) => ("404 Not Found", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        address
    }
}

impl Drop for Team {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const BASE: &str = "fn tidy(text: String) -> String { text.trim().to_lower() }\n";
const LABEL: &str =
    "import \"base\"\nfn label(text: String) -> String { \"<\" + tidy(text) + \">\" }\n";
const APP: &str =
    "import \"label\"\ntest \"uses the package\" { assert label(\" HI \") == \"<hi>\" }\n";

#[test]
fn a_second_computer_restores_the_same_packages_from_the_registry() {
    let team = Team::new("restore");
    team.library("registry", "base", BASE);
    team.library("registry", "label", LABEL);
    team.publish("registry", "base").unwrap();
    let url = team.serve("registry");
    let add = |computer: &str, folder: &str, name: &str| {
        let address = format!("{url}/");
        let args = ["add", name, "--registry", &address, "--version", "1.0.0"];
        team.smoke(computer, folder, &args)
    };
    // The author of `label` works with the served copy of `base` and publishes
    // to the directory behind it.
    add("author", "registry-src/label", "base").unwrap();
    team.publish("registry", "label").unwrap();

    team.app("app", APP);
    let added = add("first", "app", "label").unwrap();
    assert!(
        added.contains(&format!("label (1.0.0 from {url}, sha256:")),
        "{added}"
    );
    let manifest = team.read("app/smoke.json");
    let lock = team.read("app/smoke.lock");
    assert!(
        manifest.contains(&format!("\"registry\": \"{url}\"")),
        "{manifest}"
    );
    assert!(manifest.contains("\"version\": \"1.0.0\""), "{manifest}");
    let folder = team.0.to_str().unwrap();
    assert!(
        !manifest.contains(folder) && !lock.contains(folder),
        "{manifest}{lock}"
    );
    team.smoke("first", "app", &["test"]).unwrap();

    // Another computer has the two files and nothing else.
    let missing = team.smoke("second", "app", &["test"]).unwrap_err();
    assert!(missing.contains("Run 'smoke install' first"), "{missing}");
    let installed = team.smoke("second", "app", &["install"]).unwrap();
    assert!(
        installed.contains(&format!("registry:{url}")),
        "{installed}"
    );
    team.smoke("second", "app", &["test"]).unwrap();
    let audit = team
        .smoke("second", "app", &["pkg", "audit", "--locked"])
        .unwrap();
    assert!(
        audit.contains("base@1.0.0"),
        "the audit reaches indirect packages: {audit}"
    );
    assert_eq!(team.read("app/smoke.json"), manifest);
    assert_eq!(team.read("app/smoke.lock"), lock);

    // Installing again does not need the registry.
    fs::rename(team.path("registry"), team.path("away")).unwrap();
    team.smoke("second", "app", &["install"]).unwrap();
}

#[test]
fn a_changed_version_is_refused_and_the_lockfile_stays() {
    let team = Team::new("changed");
    team.library("registry", "base", BASE);
    team.publish("registry", "base").unwrap();
    let url = team.serve("registry");
    let add = ["add", "base", "--registry", &url, "--version", "1.0.0"];
    team.app(
        "app",
        "import \"base\"\ntest \"tidy\" { assert tidy(\" A\") == \"a\" }\n",
    );
    team.smoke("first", "app", &add).unwrap();
    let lock = team.read("app/smoke.lock");

    fs::remove_dir_all(team.path("registry/base")).unwrap();
    team.library(
        "registry",
        "base",
        "fn tidy(text: String) -> String { \"other\" }\n",
    );
    team.publish("registry", "base").unwrap();
    for args in [&["install"][..], &add] {
        let refused = team.smoke("second", "app", args).unwrap_err();
        assert!(refused.contains("base@1.0.0 changed"), "{refused}");
    }
    assert_eq!(team.read("app/smoke.lock"), lock);

    // The copy a computer already has is checked too, and downloaded again.
    let cached = fs::read_dir(team.path("first"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let file = cached.path().join("base/1.0.0/src/lib.smoke");
    fs::write(&file, "fn tidy(text: String) -> String { \"edited\" }\n").unwrap();
    let refused = team.smoke("first", "app", &["install"]).unwrap_err();
    assert!(refused.contains("base@1.0.0 changed"), "{refused}");
}

#[test]
fn registries_with_the_same_package_name_do_not_mix() {
    let team = Team::new("names");
    for (registry, answer) in [("ours", "ours"), ("theirs", "theirs")] {
        let source = format!("fn origin() -> String {{ \"{answer}\" }}\n");
        team.library(registry, "same", &source);
        team.publish(registry, "same").unwrap();
        let url = team.serve(registry);
        let test =
            format!("import \"same\"\ntest \"origin\" {{ assert origin() == \"{answer}\" }}\n");
        let app = format!("app-{registry}");
        team.app(&app, &test);
        let add = ["add", "same", "--registry", &url, "--version", "1.0.0"];
        team.smoke("one", &app, &add).unwrap();
        team.smoke("one", &app, &["test"]).unwrap();
    }
}

#[test]
fn addresses_that_should_not_be_in_a_manifest_are_refused() {
    let team = Team::new("addresses");
    team.app("app", "test \"nothing\" { assert true }\n");
    let manifest = team.read("app/smoke.json");
    for (url, reason) in [
        ("https://ana:secret@packages.example.com", "~/.netrc"),
        ("https://", "starts with https://"),
        ("https://packages.example.com?key=1", "plain address"),
    ] {
        let add = ["add", "base", "--registry", url, "--version", "1.0.0"];
        let refused = team.smoke("one", "app", &add).unwrap_err();
        assert!(refused.contains(reason), "{refused}");
        assert!(!refused.contains("secret"), "{refused}");
    }
    assert_eq!(team.read("app/smoke.json"), manifest);
    for dependency in [
        r#"{"registry":"https://packages.example.com"}"#,
        r#"{"registry":"https://packages.example.com","version":"^1.0"}"#,
        r#"{"registry":"ftp://packages.example.com","version":"1.0.0"}"#,
    ] {
        team.write(
            "app/smoke.json",
            &format!(
                r#"{{"name":"app","entry":"app.smoke","dependencies":{{"base":{dependency}}}}}"#
            ),
        );
        team.smoke("one", "app", &["install"]).unwrap_err();
    }
}
