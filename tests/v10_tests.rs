use std::fs;
use std::path::PathBuf;
use std::process::Command;

use aether::codegen::{build_program_with_options, test_runner, BuildOptions, BuildTarget};
use aether::json_parse::parse_json;
use aether::migrate::{build_migration, migration_plan_json};
use aether::package::{
    add_dependency, audit_project, format_audit_json, install_dependencies, pack_package,
    DepSource, DepSpec,
};
use aether::scaffold::{scaffold_project, ProjectTemplate};

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether_v10_{}_{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn v10_package_scaffold_add_imports_sandbox_audit_and_pack() {
    let root = tmp_dir("pkg_full");
    let pkg_dir = root.join("my-kit");
    let app_dir = root.join("my-app");

    // 1. Scaffold a reusable Aether package (`aether new my-kit --template package`)
    let files = scaffold_project(&pkg_dir, "my-kit", ProjectTemplate::Package).unwrap();
    assert!(files.iter().any(|p| p.ends_with("src/lib.ae")));
    assert!(files.iter().any(|p| p.ends_with("aether.json")));

    // Verify package's own inline tests pass!
    let pkg_entry = pkg_dir.join("src/lib.ae");
    let pkg_res = aether::analyze_file(&pkg_entry).unwrap();
    assert!(!pkg_res.has_errors(), "{:#?}", pkg_res.diagnostics);
    let (pkg_ok, pkg_out) = test_runner::run_inline_tests(&pkg_res.program).unwrap();
    assert!(pkg_ok, "{}", pkg_out);
    assert!(pkg_out.contains("\"passed\": 2"), "{}", pkg_out);

    // Extend package with a submodule `src/ui.ae` (uses [ui]) re-exported by `src/lib.ae`,
    // and update its manifest permissions to `["ui"]`.
    fs::write(
        pkg_dir.join("src/ui.ae"),
        r#"
view PillTag(label: String) uses [ui] {
  render {
    Badge(label, tone: "accent")
  }
}
"#,
    )
    .unwrap();
    let mut lib_src = fs::read_to_string(&pkg_entry).unwrap();
    lib_src = format!("import \"./ui.ae\"\n{}", lib_src);
    fs::write(&pkg_entry, lib_src).unwrap();
    fs::write(
        pkg_dir.join("aether.json"),
        r#"{
  "name": "my-kit",
  "version": "0.1.0",
  "kind": "package",
  "entry": "src/lib.ae",
  "permissions": ["ui"]
}
"#,
    )
    .unwrap();

    // 2. Pack package into deterministic .tar.gz with SHA-256 integrity digest
    let out_tgz = root.join("my-kit-0.1.0.tar.gz");
    let (archive, digest, file_count) = pack_package(&pkg_dir, Some(&out_tgz)).unwrap();
    assert!(archive.is_file());
    assert!(digest.starts_with("sha256:") && digest.len() == 71);
    assert!(file_count >= 4);

    // 3. Create consumer app, add dependency via `add_dependency`, verify `aether.lock`
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(
        app_dir.join("aether.json"),
        r#"{"name": "my-app", "version": "0.1.0", "entry": "app.ae"}"#,
    )
    .unwrap();
    let (_manifest, note) = add_dependency(
        &app_dir,
        "my-kit",
        DepSpec {
            source: DepSource::Path("../my-kit".to_string()),
            permissions: None,
        },
    )
    .unwrap();
    assert!(note.contains("my-kit") && note.contains("sha256:"));
    let lock_text = fs::read_to_string(app_dir.join("aether.lock")).unwrap();
    assert!(lock_text.contains("\"lockfile_version\": 1"));
    assert!(lock_text.contains("\"my-kit\""));
    assert!(lock_text.contains("\"ui\""));

    // Consumer imports via selective barrel re-export (`slugify` + `PillTag`)
    let app_ae = app_dir.join("app.ae");
    fs::write(
        &app_ae,
        r#"
import { slugify, PillTag } from "my-kit"

view Home() uses [ui] {
  render {
    Page(title: "Pkg Demo", theme: "docs") {
      Column(gap: 12) {
        Heading(slugify("Hello Aether Packages"))
        PillTag(label: "Sandboxed")
      }
    }
  }
}

route "/" -> Home

test "consumer runs only its own tests and uses package helper" {
  assert slugify("My Cool Pkg") == "my-cool-pkg"
}
"#,
    )
    .unwrap();

    let app_res = aether::analyze_file(&app_ae).unwrap();
    assert!(!app_res.has_errors(), "{:#?}", app_res.diagnostics);

    // Context snapshot includes installed package & granted permissions!
    let ctx_md = aether::context::build_context_markdown(
        &app_res.program,
        &app_res.files,
        &app_res.diagnostics,
    );
    assert!(ctx_md.contains("Packages: my-kit@0.1.0 [ui]"), "{}", ctx_md);

    // Consumer tests run cleanly (1 consumer test; package internal tests skipped!)
    let (app_ok, app_out) = test_runner::run_inline_tests(&app_res.program).unwrap();
    assert!(app_ok, "{}", app_out);
    assert!(
        app_out.contains("\"total\": 1") && app_out.contains("\"passed\": 1"),
        "{}",
        app_out
    );

    // Build all 3 targets minified + verify Web/Server JS
    let dist_dir = app_dir.join("dist");
    build_program_with_options(
        &app_res.program,
        Some(&app_res.files),
        BuildTarget::All,
        &dist_dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    let chk = Command::new("node")
        .arg("--check")
        .arg(dist_dir.join("web/app.js"))
        .output()
        .unwrap();
    assert!(
        chk.status.success(),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    // Audit reports clean OK!
    let (m, audit) = audit_project(&app_dir).unwrap();
    assert_eq!(audit.len(), 1);
    assert!(audit[0].violations.is_empty(), "{:#?}", audit[0].violations);
    assert_eq!(audit[0].actual_effects, vec!["ui".to_string()]);
    let audit_json = parse_json(&format_audit_json(&m, &audit)).unwrap();
    assert_eq!(audit_json.get("ok").and_then(|v| v.as_bool()), Some(true));

    // 4. SECURITY TEST (`E0309`): Supply-chain attack where package tries to use `secrets`
    //    or consumer narrows permissions to `[]` (pure)!
    add_dependency(
        &app_dir,
        "my-kit",
        DepSpec {
            source: DepSource::Path("../my-kit".to_string()),
            permissions: Some(vec![]), // Consumer caps my-kit to 100% pure!
        },
    )
    .unwrap();
    let restricted = aether::analyze_file(&app_ae).unwrap();
    assert!(
        restricted.diagnostics.iter().any(|d| d.code == "E0309"),
        "Expected E0309 capability sandbox error, got: {:#?}",
        restricted.diagnostics
    );
    let (_m2, audit2) = audit_project(&app_dir).unwrap();
    assert!(
        !audit2[0].violations.is_empty(),
        "Expected audit violation when consumer restricts permissions to []"
    );

    // 5. Unknown package error (`E0046`)
    let bad_ae = app_dir.join("missing_pkg.ae");
    fs::write(&bad_ae, "import \"ghost-pkg\"\nfn main() -> Int { 1 }\n").unwrap();
    let bad_res = aether::analyze_file(&bad_ae).unwrap();
    assert!(
        bad_res.diagnostics.iter().any(|d| d.code == "E0046"),
        "Expected E0046 for unknown package, got: {:#?}",
        bad_res.diagnostics
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn v10_git_package_dependency_and_install() {
    let root = tmp_dir("pkg_git");
    let git_pkg = root.join("remote-math");
    let app_dir = root.join("consumer");

    fs::create_dir_all(git_pkg.join("src")).unwrap();
    fs::write(
        git_pkg.join("aether.json"),
        r#"{"name":"remote-math","version":"1.2.0","kind":"package","entry":"src/lib.ae","permissions":[]}"#,
    )
    .unwrap();
    fs::write(
        git_pkg.join("src/lib.ae"),
        "fn double_it(x: Int) -> Int { x * 2 }\n",
    )
    .unwrap();

    // Initialize local git repo to simulate a remote git package deterministically
    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&git_pkg)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_git(&["init", "-q"]);
    run_git(&["config", "user.email", "ci@aether.dev"]);
    run_git(&["config", "user.name", "Aether CI"]);
    run_git(&["add", "."]);
    run_git(&["commit", "-q", "-m", "initial"]);

    fs::create_dir_all(&app_dir).unwrap();
    let url = format!("file://{}", git_pkg.display());
    add_dependency(
        &app_dir,
        "remote-math",
        DepSpec {
            source: DepSource::Git {
                url,
                rev: None,
                tag: None,
                branch: None,
            },
            permissions: Some(vec![]),
        },
    )
    .unwrap();

    // Verify lockfile recorded pinned git rev SHA + `install_dependencies` succeeds idempotently
    let lock = fs::read_to_string(app_dir.join("aether.lock")).unwrap();
    assert!(lock.contains("\"rev\":"), "{}", lock);
    let installed = install_dependencies(&app_dir).unwrap();
    assert_eq!(installed.len(), 1);
    let (_, locked) = aether::package::audit_project_with_lock(&app_dir, true).unwrap();
    assert!(locked[0].violations.is_empty(), "{locked:?}");

    let app_ae = app_dir.join("app.ae");
    fs::write(
        &app_ae,
        r#"
import "remote-math" as m

test "git package executes cleanly" {
  assert m.double_it(21) == 42
}
"#,
    )
    .unwrap();
    let res = aether::analyze_file(&app_ae).unwrap();
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let (ok, out) = test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok, "{}", out);
    assert!(out.contains("\"passed\": 1"), "{}", out);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn v10_relational_children_parent_migration_and_12_mcp_tools() {
    // 1. Typed `db.children` and `db.parent` runtime + static typecheck
    let src = r#"
model Author {
  id: String
  name: String
}

model Book {
  id: String
  @ref(Author, cascade) @index author_id: String
  title: String
}

service Library {
  fn author_books(author_id: String) -> List<Book> uses [db.read] {
    db.children("Book", "author_id", author_id)
  }

  fn book_author(book_id: String) -> Option<Author> uses [db.read] {
    match db.find("Book", book_id) {
      Some(b) => db.parent("Author", b.author_id)
      None => None
    }
  }
}

test "db.children and db.parent traverse @ref relations cleanly" {
  db.insert("Author", Author(id: "a1", name: "Ada"))
  db.insert("Book", Book(id: "b1", author_id: "a1", title: "Engines"))
  db.insert("Book", Book(id: "b2", author_id: "a1", title: "Notes"))
  let books = Library.author_books("a1")
  assert books.len() == 2
  match Library.book_author("b1") {
    Some(a) => { assert a.name == "Ada" }
    None => { assert false }
  }
  assert db.parent("Author", "missing").is_none()
}
"#;
    let res = aether::analyze("v10_rel.ae", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let (ok, out) = test_runner::run_inline_tests(&res.program).unwrap();
    assert!(ok, "{}", out);
    assert!(out.contains("\"passed\": 1"), "{}", out);

    // Invalid FK field in db.children must trigger E0112!
    let bad = aether::analyze(
        "v10_bad_rel.ae",
        r#"
model Book { id: String; title: String }
fn f() -> List<Book> uses [db.read] { db.children("Book", "no_such_col", "1") }
"#,
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.code == "E0112"),
        "{:#?}",
        bad.diagnostics
    );

    // 2. Deterministic SQLite DDL migration generator on `apps/shop.ae`
    let shop = aether::analyze_file("apps/shop.ae").unwrap();
    assert!(!shop.has_errors(), "{:#?}", shop.diagnostics);
    let plan = build_migration(&shop.program);
    assert!(plan.fingerprint.starts_with("sha256:"));
    assert!(plan.sql.contains("PRAGMA foreign_keys = ON;"));
    assert!(plan
        .sql
        .contains("FOREIGN KEY (\"product_id\") REFERENCES \"Product\"(\"id\") ON DELETE CASCADE"));
    // Topological order: Product MUST be created before Review!
    let pos_prod = plan
        .sql
        .find("CREATE TABLE IF NOT EXISTS \"Product\"")
        .unwrap();
    let pos_rev = plan
        .sql
        .find("CREATE TABLE IF NOT EXISTS \"Review\"")
        .unwrap();
    assert!(
        pos_prod < pos_rev,
        "Parent table Product must precede Review:\n{}",
        plan.sql
    );
    let mjson = parse_json(&migration_plan_json(&plan)).unwrap();
    assert!(
        mjson
            .get("foreign_keys")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            >= 1
    );

    // 3. MCP server exposes all 12 tools including `aether_pkg_audit` and `aether_migrate`
    let mut mcp = aether::mcp::McpServer::new();
    let list_req = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let list_raw = mcp.handle_message(&list_req).unwrap();
    let list_json = parse_json(&list_raw).unwrap();
    let tools = list_json
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(|t| t.as_arr())
        .unwrap();
    assert!(
        tools.len() >= 12,
        "expected at least 12 MCP tools, got {}",
        tools.len()
    );
    assert!(tools
        .iter()
        .any(|t| t.get("name").and_then(|n| n.as_str()) == Some("aether_pkg_audit")));
    assert!(tools
        .iter()
        .any(|t| t.get("name").and_then(|n| n.as_str()) == Some("aether_migrate")));

    let mig_req = parse_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aether_migrate","arguments":{"file":"apps/shop.ae"}}}"#,
    )
    .unwrap();
    let mig_raw = mcp.handle_message(&mig_req).unwrap();
    assert!(mig_raw.contains("ON DELETE CASCADE"), "{}", mig_raw);
}
