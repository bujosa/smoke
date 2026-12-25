//! The members of the built-in modules: what the checker accepts, and what edge workers can run.
use aether::analyze;
use aether::codegen::{build_program, BuildTarget};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("smoke-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn errors(source: &str) -> Vec<(String, String, Option<String>)> {
    analyze("members.smoke", source)
        .diagnostics
        .into_iter()
        .filter(|d| d.code == "E0114")
        .map(|d| {
            (
                d.message,
                d.hint.unwrap_or_default(),
                d.suggested_fixes.into_iter().next().map(|f| f.replacement),
            )
        })
        .collect()
}

fn in_service(line: &str) -> String {
    format!(
        "service S {{\n  fn go() -> Result<String, String> uses [auth.admin, auth.user] {{\n    {line}\n    return ok(\"\")\n  }}\n}}\n"
    )
}

#[test]
fn the_signed_in_user_is_a_value_and_not_a_function() {
    for member in ["admin", "user"] {
        let found = errors(&in_service(&format!("let it = auth.{member}()")));
        assert_eq!(found.len(), 1, "{found:#?}");
        let (message, hint, fix) = &found[0];
        assert_eq!(
            message,
            &format!("'auth.{member}' is a value, not a function")
        );
        assert_eq!(hint, &format!("Write 'auth.{member}' without parentheses."));
        assert_eq!(fix.as_deref(), Some(format!("auth.{member}").as_str()));
        assert!(errors(&in_service(&format!("let it = auth.{member}"))).is_empty());
    }
}

#[test]
fn a_member_that_does_not_exist_is_an_error_in_every_module() {
    for module in [
        "db", "ui", "net", "fs", "env", "auth", "time", "log", "storage", "device", "json", "http",
        "realtime", "ai", "queue", "email", "crypto", "rand",
    ] {
        for call in ["", "()"] {
            let found = errors(&in_service(&format!("let it = {module}.nothing{call}")));
            assert!(
                found
                    .iter()
                    .any(|(message, ..)| message == &format!("Unknown method '{module}.nothing'")),
                "{module}.nothing{call}: {found:#?}"
            );
        }
    }
    let found = errors(&in_service("let it = auth.issue_tokn(\"a\", \"b\")"));
    assert_eq!(found[0].2.as_deref(), Some("issue_token"));
    let found = errors(&in_service("let it = device.camera()"));
    assert_eq!(found[0].0, "'device.camera' is not a function");
}

#[test]
fn a_local_with_the_name_of_a_module_keeps_its_fields() {
    let result = analyze(
        "locals.smoke",
        "model Box { size: Int }\nfn go() -> Int {\n  let storage = Box(size: 2)\n  let auth = Box(size: 3)\n  storage.size + auth.size\n}\n",
    );
    assert!(!result.has_errors(), "{:#?}", result.diagnostics);
}

#[test]
fn edge_workers_sign_with_hmac() {
    let result = analyze(
        "webhook.smoke",
        r#"
service Hooks {
  @post "/sign"
  fn sign(secret: String, payload: String) -> String uses [secrets] {
    return auth.hmac_sha256(secret, payload)
  }
}
"#,
    );
    assert!(!result.has_errors(), "{:#?}", result.diagnostics);
    let dir = temp_dir("edge-hmac");
    build_program(&result.program, BuildTarget::Edge, &dir).unwrap();
    let script = r#"
import assert from "node:assert/strict";
import { createHmac } from "node:crypto";
import { pathToFileURL } from "node:url";
const worker = (await import(pathToFileURL(process.argv[1]).href)).default;
const long = "k".repeat(64);
for (const [secret, payload] of [["", ""], ["whsec", "{\"id\":1}"], ["clave ñ", "día 🌫️"], [long, "a"], [long + "k", "a".repeat(200)]]) {
  const answer = await worker.fetch(new Request("https://edge.test/sign", {
    method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ secret, payload }),
  }), {}, { waitUntil() {} });
  assert.equal(await answer.json(), createHmac("sha256", secret).update(payload).digest("hex"));
}
"#;
    let output = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .arg(dir.join("edge/worker.mjs"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn edge_builds_refuse_password_functions() {
    let result = analyze(
        "accounts.smoke",
        r#"
service Accounts {
  @post "/join"
  fn join(password: String) -> String uses [secrets] {
    return auth.hash_password(password)
  }
}
"#,
    );
    assert!(!result.has_errors(), "{:#?}", result.diagnostics);
    let dir = temp_dir("edge-password");
    let error = build_program(&result.program, BuildTarget::Edge, &dir).unwrap_err();
    assert!(
        error.contains("'auth.hash_password' in 'Accounts.join' does not run on edge workers"),
        "{error}"
    );
    assert!(build_program(&result.program, BuildTarget::Server, &dir).is_ok());
    let _ = fs::remove_dir_all(&dir);
}
