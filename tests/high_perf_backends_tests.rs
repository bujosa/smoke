use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use aether::analyze;
use aether::codegen::{build_program_with_options, BuildOptions, BuildTarget};

fn temp_dir(prefix: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "orkalio-{prefix}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn wasm_backend_validates_and_executes_scalar_and_vector_kernels_in_node() {
    let src = r#"
let MOD: Int = 1000000007

fn triple(x: Int) -> Int { x * 3 }

fn sum_mod(n: Int) -> Int {
  let mut acc = 0
  let mut i = 1
  while i <= n {
    acc = (acc + triple(i)) % MOD
    i = i + 1
  }
  return acc
}

fn fib(n: Int) -> Int {
  if n <= 1 { return n }
  return fib(n - 1) + fib(n - 2)
}

fn hyp_sq(a: Float, b: Float) -> Float {
  return (a * a) + (b * b)
}

fn in_range(x: Int) -> Bool {
  return x >= 10 && x <= 20
}
"#;
    let res = analyze("math.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = temp_dir("wasm");
    let artifacts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Wasm,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    assert_eq!(artifacts.len(), 3);

    let wasm_bytes = fs::read(dir.join("wasm/module.wasm")).unwrap();
    assert_eq!(&wasm_bytes[..4], b"\0asm");

    // Validate binary and execute exported functions + linear-memory kernels in Node.js
    let runner = dir.join("run.mjs");
    fs::write(
        &runner,
        r#"
import assert from "node:assert/strict";
import fs from "node:fs";
import { loadWasm } from "./wasm/module.mjs";

const bytes = fs.readFileSync(new URL("./wasm/module.wasm", import.meta.url));
assert.equal(WebAssembly.validate(bytes), true, "WASM binary failed WebAssembly.validate");

const mod = await loadWasm();
assert.equal(mod.sum_mod(100), 15150);
assert.equal(mod.fib(20), 6765);
assert.equal(mod.hyp_sq(3, 4), 25);
assert.equal(mod.in_range(15), true);
assert.equal(mod.in_range(25), false);
assert.equal(mod.sumF64(new Float64Array([1.5, 2.5, 6.0])), 10);
assert.equal(mod.dotF64(new Float64Array([1, 2, 3]), new Float64Array([4, 5, 6])), 32);
assert.equal(mod.sumI64(new BigInt64Array([10n, 20n, 30n])), 60n);
console.log("WASM_OK");
"#,
    )
    .unwrap();

    let out = Command::new("node").arg(&runner).output().unwrap();
    assert!(
        out.status.success(),
        "WASM Node test failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("WASM_OK"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn c_backend_compiles_simd_cli_and_arena_http_server() {
    // 1. CLI compute + SIMD List<Float>.sum()
    let cli_src = r#"
let MULT: Int = 2 + 1
fn sum_mod(n: Int) -> Int {
  let mut acc = 0
  for i in 1..=n {
    acc = (acc + (i * MULT)) % 1000000007
  }
  return acc
}
fn main() {
  let xs = [1.5, 2.5, 6.0]
  let total = xs.sum()
  print("{sum_mod(100)} {total}")
}
"#;
    let res = analyze("cli.oki", cli_src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let dir = temp_dir("c-cli");
    let arts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::C,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    assert!(dir.join("c/main.c").is_file());
    if arts.len() >= 2 {
        let bin = dir.join(format!("c/main{}", std::env::consts::EXE_SUFFIX));
        let out = Command::new(&bin).output().unwrap();
        assert!(out.status.success(), "{:?}", out);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            "15150 10\n"
        );
    }
    let _ = fs::remove_dir_all(&dir);

    // 2. Arena multi-threaded HTTP server (Unix)
    #[cfg(unix)]
    {
        let api_src = r#"
model Calc {
  n: Int
  total: Int
  label: String
}
service MathApi {
  @get "/hello"
  fn hello() -> String { "Hola C11" }

  @get "/calc/:n"
  fn calc(n: Int) -> Calc {
    let mut acc = 0
    for i in 1..=n {
      acc = acc + i
    }
    return Calc(n: n, total: acc, label: "ok")
  }
}
"#;
        let res = analyze("api.oki", api_src);
        assert!(!res.has_errors(), "{:#?}", res.diagnostics);
        let dir = temp_dir("c-http");
        let arts = build_program_with_options(
            &res.program,
            Some(&res.files),
            BuildTarget::C,
            &dir,
            BuildOptions { minify: true },
        )
        .unwrap();
        if arts.len() >= 2 {
            let bin = dir.join("c/main");
            let port = 22400 + (std::process::id() % 1000);
            let mut child = Command::new(&bin)
                .env("PORT", port.to_string())
                .env("ORKALIO_HOST", "127.0.0.1")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();

            // Verify live HTTP endpoints via Node fetch
            let probe = Command::new("node")
                .arg("-e")
                .arg(format!(
                    r#"
const base = "http://127.0.0.1:{port}";
async function waitUp() {{
  for (let i = 0; i < 500; i++) {{
    try {{ const r = await fetch(base + "/_aether/health"); if (r.ok) return await r.json(); }} catch {{}}
    await new Promise(r => setTimeout(r, 20));
  }}
  throw new Error("C server timeout");
}}
const health = await waitUp();
if (!health.ok || health.runtime !== "smoke-native-c11") throw new Error(JSON.stringify(health));
const hi = await (await fetch(base + "/hello")).json();
if (hi !== "Hola C11") throw new Error("unexpected hi: " + hi);
const calc = await (await fetch(base + "/calc/10")).json();
if (calc.n !== 10 || calc.total !== 55 || calc.label !== "ok") throw new Error(JSON.stringify(calc));
console.log("C_HTTP_OK");
"#
                ))
                .output()
                .unwrap();

            let _ = child.kill();
            let _ = child.wait();
            assert!(
                probe.status.success(),
                "C HTTP probe failed:\nstdout={}\nstderr={}",
                String::from_utf8_lossy(&probe.stdout),
                String::from_utf8_lossy(&probe.stderr)
            );
            assert!(String::from_utf8_lossy(&probe.stdout).contains("C_HTTP_OK"));
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn rust_native_backend_serves_typed_model_json_over_http() {
    let api_src = r#"
model Summary {
  n: Int
  total: Int
  ok_flag: Bool
}
service Stats {
  @get "/sum/:n"
  fn sum(n: Int) -> Summary {
    let mut acc = 0
    for i in 1..=n {
      acc = acc + i
    }
    return Summary(n: n, total: acc, ok_flag: true)
  }
}
"#;
    let res = analyze("stats.oki", api_src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let dir = temp_dir("rs-http");
    let arts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Native,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    let bin = &arts[0].path;
    assert!(bin.is_file());

    let port = 23400 + (std::process::id() % 1000);
    let mut child = Command::new(bin)
        .env("PORT", port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    std::thread::sleep(Duration::from_millis(20));
    let probe = Command::new("node")
        .arg("-e")
        .arg(format!(
            r#"
const base = "http://127.0.0.1:{port}";
async function waitUp() {{
  for (let i = 0; i < 500; i++) {{
    try {{ const r = await fetch(base + "/_aether/health"); if (r.ok) return await r.json(); }} catch {{}}
    await new Promise(r => setTimeout(r, 20));
  }}
  throw new Error("Rust native server timeout");
}}
const health = await waitUp();
if (!health.ok || health.runtime !== "smoke-native-rust") throw new Error(JSON.stringify(health));
const s = await (await fetch(base + "/sum/10")).json();
if (s.n !== 10 || s.total !== 55 || s.ok_flag !== true) throw new Error(JSON.stringify(s));
console.log("RS_HTTP_OK");
"#
        ))
        .output()
        .unwrap();

    let _ = child.kill();
    let _ = child.wait();
    assert!(
        probe.status.success(),
        "Rust native HTTP probe failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&probe.stdout),
        String::from_utf8_lossy(&probe.stderr)
    );
    assert!(String::from_utf8_lossy(&probe.stdout).contains("RS_HTTP_OK"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn zig_backend_emits_arena_and_vector_simd_source() {
    let api_src = r#"
model Metric {
  label: String
  score: Float
}
service Telemetry {
  @get "/score"
  fn score() -> Metric {
    let vals = [1.0, 2.0, 3.0, 4.0]
    return Metric(label: "simd", score: vals.sum())
  }
}
"#;
    let res = analyze("zig_api.oki", api_src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let dir = temp_dir("zig");
    let arts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::Zig,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    assert!(arts.len() >= 2);
    let main_zig = fs::read_to_string(dir.join("zig/main.zig")).unwrap();
    let build_zig = fs::read_to_string(dir.join("zig/build.zig")).unwrap();
    assert!(main_zig.contains("@Vector(4, f64)"));
    assert!(main_zig.contains("ArenaAllocator"));
    assert!(main_zig.contains("aeSumF64Simd"));
    assert!(main_zig.contains("M_Metric"));
    assert!(build_zig.contains(".ReleaseFast"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compiled_json_serializers_and_ir_optimizer_accelerate_server_and_edge() {
    let src = r#"
let BASE: Int = 10 + 10
model Product {
  id: String
  price: Float
  in_stock: Bool
}
fn add_base(x: Int) -> Int { x + BASE }
service Catalog {
  @get "/products"
  fn list() -> List<Product> {
    let n = add_base(5)
    return [Product(id: "p1", price: 19.99, in_stock: n > 0)]
  }
}
"#;
    let res = analyze("catalog.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let dir = temp_dir("opt-json");
    for target in [BuildTarget::Server, BuildTarget::Edge] {
        build_program_with_options(
            &res.program,
            Some(&res.files),
            target,
            &dir,
            BuildOptions { minify: true },
        )
        .unwrap();
    }
    let srv = fs::read_to_string(dir.join("server/server.mjs")).unwrap();
    let edge = fs::read_to_string(dir.join("edge/worker.mjs")).unwrap();
    for code in [&srv, &edge] {
        assert!(code.contains("function __ae_json_Product("));
        assert!(code.contains("__ae_httpResponseJson("));
        assert!(code.contains("serialize:__ae_json_list") || code.contains("__ae_json_Product"));
    }
    // Constant folding + inlining folded add_base(5) -> 5 + 20 -> 25
    assert!(
        srv.contains("25"),
        "expected folded constant 25 in server.mjs"
    );
    for path in [dir.join("server/server.mjs"), dir.join("edge/worker.mjs")] {
        let chk = Command::new("node")
            .arg("--check")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            chk.status.success(),
            "node --check failed on {}: {}",
            path.display(),
            String::from_utf8_lossy(&chk.stderr)
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn c_backend_serves_persistent_sqlite_crud_rest_api() {
    let api_src = r#"
model Item {
  id: String
  name: String
  price: Float
  active: Bool
}

service Inventory {
  @post "/items"
  fn create(id: String, name: String, price: Float) -> Result<Item, String> uses [db.write] {
    if name.trim().is_empty() {
      return err("Name cannot be empty")
    }
    let rec = Item(id: id, name: name.trim(), price: price, active: true)
    return ok(db.upsert("Item", rec))
  }

  @get "/items"
  fn list() -> List<Item> uses [db.read] {
    return db.all("Item")
  }

  @get "/items/:id"
  fn get(id: String) -> Result<Item, String> uses [db.read] {
    return db.find("Item", id).ok_or("Item not found")
  }

  @get "/count"
  fn count() -> Int uses [db.read] {
    return db.count("Item")
  }

  @delete "/items/:id"
  fn remove(id: String) -> Bool uses [db.write] {
    return db.delete("Item", id)
  }
}
"#;
    let res = analyze("inventory.oki", api_src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    let dir = temp_dir("c-sqlite");
    let db_path = dir.join("inventory.db");
    let arts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::C,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    assert!(dir.join("c/main.c").is_file());
    if arts.len() < 2 {
        let _ = fs::remove_dir_all(&dir);
        return;
    }

    let bin = dir.join("c/main");
    let port = 24400 + (std::process::id() % 1000);

    // Run 1: create, validate, list, get, 404, count, delete
    let mut child1 = Command::new(&bin)
        .env("PORT", port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("ORKALIO_DB_PATH", &db_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let probe1 = Command::new("node")
        .arg("-e")
        .arg(format!(
            r#"
const base = "http://127.0.0.1:{port}";
async function waitUp() {{
  for (let i = 0; i < 500; i++) {{
    try {{ const r = await fetch(base + "/_aether/health"); if (r.ok) return await r.json(); }} catch {{}}
    await new Promise(r => setTimeout(r, 20));
  }}
  throw new Error("C SQLite server timeout");
}}
const h = await waitUp();
if (!h.ok || h.runtime !== "smoke-native-c11" || h.db !== "sqlite") throw new Error(JSON.stringify(h));

// Validation error -> 400
const bad = await fetch(base + "/items", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "bad", name: "   ", price: 1.0 }})
}});
if (bad.status !== 400) throw new Error("expected 400, got " + bad.status);

// Create two items
const r1 = await fetch(base + "/items", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "k1", name: "  Espresso  ", price: 4.5 }})
}});
if (r1.status !== 200) throw new Error("create k1 failed: " + r1.status);
const it1 = await r1.json();
if (it1.id !== "k1" || it1.name !== "Espresso" || it1.price !== 4.5 || it1.active !== true) {{
  throw new Error("unexpected k1: " + JSON.stringify(it1));
}}

await fetch(base + "/items", {{
  method: "POST",
  headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "k2", name: "Matcha", price: 6.25 }})
}});

const all = await (await fetch(base + "/items")).json();
if (all.length !== 2 || all[0].id !== "k1" || all[1].id !== "k2") throw new Error("list: " + JSON.stringify(all));

const one = await (await fetch(base + "/items/k2")).json();
if (one.name !== "Matcha") throw new Error("get k2: " + JSON.stringify(one));

const miss = await fetch(base + "/items/nope");
if (miss.status !== 404) throw new Error("expected 404, got " + miss.status);

const del = await (await fetch(base + "/items/k2", {{ method: "DELETE" }})).json();
if (del !== true) throw new Error("expected delete=true");

const cnt = await (await fetch(base + "/count")).json();
if (cnt !== 1) throw new Error("expected count=1, got " + cnt);
console.log("C_SQLITE_PHASE1_OK");
"#
        ))
        .output()
        .unwrap();

    let _ = child1.kill();
    let _ = child1.wait();
    assert!(
        probe1.status.success(),
        "C SQLite phase 1 failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&probe1.stdout),
        String::from_utf8_lossy(&probe1.stderr)
    );
    assert!(String::from_utf8_lossy(&probe1.stdout).contains("C_SQLITE_PHASE1_OK"));

    // Run 2: restart binary against the SAME SQLite file and verify persistence
    let mut child2 = Command::new(&bin)
        .env("PORT", (port + 1).to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("ORKALIO_DB_PATH", &db_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let probe2 = Command::new("node")
        .arg("-e")
        .arg(format!(
            r#"
const base = "http://127.0.0.1:{}";
for (let i = 0; i < 500; i++) {{
  try {{ const r = await fetch(base + "/_aether/health"); if (r.ok) break; }} catch {{}}
  await new Promise(r => setTimeout(r, 20));
}}
const all = await (await fetch(base + "/items")).json();
if (all.length !== 1 || all[0].id !== "k1" || all[0].name !== "Espresso") {{
  throw new Error("persistence failed: " + JSON.stringify(all));
}}
console.log("C_SQLITE_PERSIST_OK");
"#,
            port + 1
        ))
        .output()
        .unwrap();

    let _ = child2.kill();
    let _ = child2.wait();
    assert!(
        probe2.status.success(),
        "C SQLite persistence failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&probe2.stdout),
        String::from_utf8_lossy(&probe2.stderr)
    );
    assert!(String::from_utf8_lossy(&probe2.stdout).contains("C_SQLITE_PERSIST_OK"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn direct_native_bin_executes_zero_toolchain_machine_code() {
    let src = r#"
let MOD: Int = 1000000007

fn triple(x: Int) -> Int { x * 3 }

fn fib(n: Int) -> Int {
  if n <= 1 { return n }
  return fib(n - 1) + fib(n - 2)
}

fn sum_mod(n: Int) -> Int {
  let mut acc = 0
  let mut i = 1
  while i <= n {
    acc = (acc + triple(i)) % MOD
    i = i + 1
  }
  return acc
}

fn sum_evens(limit: Int) -> Int {
  let mut total = 0
  for i in 1..=limit {
    if i % 2 != 0 { continue }
    total = total + i
    if total > 20 { break }
  }
  return total
}

fn main() {
  print("Orkalio Direct Bin")
  print(fib(20))
  print(sum_mod(100))
  print(sum_evens(10))
  print(-42)
  print(10 > 5 && 2 < 3)
  print(10 == 5 || false)
}
"#;
    let res = analyze("direct.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    // Verify all three binary container formats emit valid magic headers
    let macho = aether::codegen::direct_native::emit_executable(
        &res.program,
        aether::codegen::direct_native::NativeArch::MacOsArm64,
    )
    .unwrap();
    assert_eq!(&macho[0..4], &[0xCF, 0xFA, 0xED, 0xFE]);

    let elf_x64 = aether::codegen::direct_native::emit_executable(
        &res.program,
        aether::codegen::direct_native::NativeArch::LinuxX86_64,
    )
    .unwrap();
    assert_eq!(&elf_x64[0..4], b"\x7FELF");
    assert_eq!(u16::from_le_bytes([elf_x64[18], elf_x64[19]]), 62);

    let elf_a64 = aether::codegen::direct_native::emit_executable(
        &res.program,
        aether::codegen::direct_native::NativeArch::LinuxArm64,
    )
    .unwrap();
    assert_eq!(&elf_a64[0..4], b"\x7FELF");
    assert_eq!(u16::from_le_bytes([elf_a64[18], elf_a64[19]]), 183);

    // On supported hosts (macOS ARM64 & Linux x86_64/ARM64), build via --target bin and execute!
    if aether::codegen::direct_native::NativeArch::host().is_ok() {
        let dir = temp_dir("direct-bin");
        let arts = build_program_with_options(
            &res.program,
            Some(&res.files),
            BuildTarget::Bin,
            &dir,
            BuildOptions { minify: true },
        )
        .unwrap();
        assert_eq!(arts.len(), 1);
        let out = Command::new(&arts[0].path).output().unwrap();
        assert!(
            out.status.success(),
            "direct bin exited with {:?}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "Orkalio Direct Bin\n6765\n15150\n30\n-42\ntrue\nfalse\n"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(unix)]
#[test]
fn c_backend_enforces_hmac_auth_rate_limit_db_cache_and_metrics() {
    let api_src = r#"
model Note {
  id: String
  body: String
}

service SecureApi {
  @post "/login"
  fn login(id: String, role: String) -> String uses [secrets] {
    return auth.issue_token(id, role)
  }

  @get "/me"
  fn me() -> String uses [auth.user] {
    return auth.user.id
  }

  @get "/admin"
  fn admin_only() -> String uses [auth.admin] {
    return "ok-admin"
  }

  @get "/notes"
  @cache 60
  fn list() -> List<Note> uses [db.read] {
    return db.all("Note")
  }

  @post "/notes"
  fn create(id: String, body: String) -> Note uses [db.write] {
    return db.upsert("Note", Note(id: id, body: body))
  }

  @get "/limited"
  @rate_limit 2
  fn limited() -> String {
    return "ok"
  }
}
"#;
    let res = analyze("secure.oki", api_src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);
    let dir = temp_dir("c-mw");
    let arts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::C,
        &dir,
        BuildOptions { minify: true },
    )
    .unwrap();
    if arts.len() < 2 {
        let _ = fs::remove_dir_all(&dir);
        return;
    }
    let bin = dir.join("c/main");
    let port = 25400 + (std::process::id() % 1000);
    let mut child = Command::new(&bin)
        .env("PORT", port.to_string())
        .env("ORKALIO_HOST", "127.0.0.1")
        .env("ORKALIO_DB_PATH", dir.join("mw.db"))
        .env("ORKALIO_AUTH_SECRET", "super-secret-test-key-123456")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let probe = Command::new("node")
        .arg("-e")
        .arg(format!(
            r#"
const base = "http://127.0.0.1:{port}";
for (let i = 0; i < 500; i++) {{
  try {{ const r = await fetch(base + "/_aether/health"); if (r.ok) break; }} catch {{}}
  await new Promise(r => setTimeout(r, 20));
}}
// 1. Auth 401 -> login -> 200 /me -> 403 /admin -> admin login -> 200 /admin
if ((await fetch(base + "/me")).status !== 401) throw new Error("expected 401");
const userTok = await (await fetch(base + "/login", {{
  method: "POST", headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "u42", role: "user" }})
}})).json();
const meRes = await fetch(base + "/me", {{ headers: {{ Authorization: "Bearer " + userTok }} }});
if (meRes.status !== 200 || (await meRes.json()) !== "u42") throw new Error("expected u42");
if ((await fetch(base + "/admin", {{ headers: {{ Authorization: "Bearer " + userTok }} }})).status !== 403) throw new Error("expected 403");
const adminTok = await (await fetch(base + "/login", {{
  method: "POST", headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "a1", role: "admin" }})
}})).json();
const admRes = await fetch(base + "/admin", {{ headers: {{ Authorization: "Bearer " + adminTok }} }});
if (admRes.status !== 200 || (await admRes.json()) !== "ok-admin") throw new Error("expected ok-admin");

// 2. DB-invalidated @cache
const c1 = await fetch(base + "/notes");
if (c1.headers.get("x-smoke-cache") !== "MISS" || (await c1.json()).length !== 0) throw new Error("expected MISS []");
const c2 = await fetch(base + "/notes");
if (c2.headers.get("x-smoke-cache") !== "HIT") throw new Error("expected HIT");
await fetch(base + "/notes", {{
  method: "POST", headers: {{ "Content-Type": "application/json" }},
  body: JSON.stringify({{ id: "n1", body: "hello" }})
}});
const c3 = await fetch(base + "/notes");
const c3Body = await c3.json();
if (c3.headers.get("x-smoke-cache") !== "MISS" || c3Body.length !== 1 || c3Body[0].body !== "hello") {{
  throw new Error("cache did not invalidate on DB write: " + c3.headers.get("x-smoke-cache") + " " + JSON.stringify(c3Body));
}}

// 3. @rate_limit 2
const rl1 = await fetch(base + "/limited");
const rl2 = await fetch(base + "/limited");
const rl3 = await fetch(base + "/limited");
if (rl1.status !== 200 || rl2.status !== 200 || rl3.status !== 429) {{
  throw new Error(`unexpected rate limit statuses: ${{rl1.status}}, ${{rl2.status}}, ${{rl3.status}}`);
}}
if (rl1.headers.get("x-ratelimit-limit") !== "2") throw new Error("missing X-RateLimit-Limit");

// 4. Atomic metrics
const m = await (await fetch(base + "/_aether/metrics")).json();
if (m.runtime !== "smoke-native-c11" || m.cache_hits_total < 1 || m.rate_limited_total < 1 || m.db_writes_total < 1) {{
  throw new Error("unexpected metrics: " + JSON.stringify(m));
}}
console.log("C_MIDDLEWARE_OK");
"#
        ))
        .output()
        .unwrap();

    let _ = child.kill();
    let _ = child.wait();
    assert!(
        probe.status.success(),
        "C middleware probe failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&probe.stdout),
        String::from_utf8_lossy(&probe.stderr)
    );
    assert!(String::from_utf8_lossy(&probe.stdout).contains("C_MIDDLEWARE_OK"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn auto_target_selects_direct_bin_c_native_or_server_fallback() {
    // 1. Pure scalar CLI -> auto:bin on supported hosts (zero toolchain)
    let cli = analyze("cli.oki", "fn main() { print(40 + 2) }\n");
    assert!(!cli.has_errors());
    let d1 = temp_dir("auto-bin");
    let a1 = build_program_with_options(
        &cli.program,
        Some(&cli.files),
        BuildTarget::Auto,
        &d1,
        BuildOptions { minify: true },
    )
    .unwrap();
    if aether::codegen::direct_native::NativeArch::host().is_ok() {
        assert_eq!(a1[0].target, "auto:bin");
    }
    let _ = fs::remove_dir_all(&d1);

    // 2. SQLite REST API -> auto:c on Unix
    #[cfg(unix)]
    {
        let api = analyze(
            "api.oki",
            r#"
model T { id: String, name: String }
service S {
  @get "/t"
  fn list() -> List<T> uses [db.read] { db.all("T") }
}
"#,
        );
        assert!(!api.has_errors(), "{:#?}", api.diagnostics);
        let d2 = temp_dir("auto-c");
        let a2 = build_program_with_options(
            &api.program,
            Some(&api.files),
            BuildTarget::Auto,
            &d2,
            BuildOptions { minify: true },
        )
        .unwrap();
        assert_eq!(a2[0].target, "auto:c");
        let _ = fs::remove_dir_all(&d2);
    }

    // 3. AI-powered service -> now compiles natively to C11 (`auto:c`) on Unix!
    let ai_api = analyze(
        "ai_api.oki",
        r#"
service Brain {
  @get "/ask"
  fn ask(q: String) -> Result<String, String> uses [ai] {
    ai.complete(q)
  }
}
"#,
    );
    assert!(!ai_api.has_errors(), "{:#?}", ai_api.diagnostics);
    #[cfg(unix)]
    {
        let d3a = temp_dir("auto-ai-c");
        let a3a = build_program_with_options(
            &ai_api.program,
            Some(&ai_api.files),
            BuildTarget::Auto,
            &d3a,
            BuildOptions { minify: true },
        )
        .unwrap();
        assert_eq!(a3a[0].target, "auto:c");
        let _ = fs::remove_dir_all(&d3a);
    }

    // 4. Service using JS-only host interop (`node:os`) -> falls back seamlessly to JS server
    let js_api = analyze(
        "js_api.smoke",
        r#"
extern fn platform() -> String from "node:os" uses [env]

service Host {
  @get "/host"
  fn info() -> String uses [env] {
    platform()
  }
}
"#,
    );
    assert!(!js_api.has_errors(), "{:#?}", js_api.diagnostics);
    let d3 = temp_dir("auto-srv");
    let a3 = build_program_with_options(
        &js_api.program,
        Some(&js_api.files),
        BuildTarget::Auto,
        &d3,
        BuildOptions { minify: true },
    )
    .unwrap();
    assert!(a3.iter().any(|a| a.target == "server"));
    let _ = fs::remove_dir_all(&d3);
}

#[test]
fn direct_native_bin_v2_floats_pe32_and_instant_run() {
    let src = r#"
fn hyp(a: Float, b: Float) -> Float {
  return math.sqrt(a * a + b * b)
}

fn main() {
  print(hyp(3.0, 4.0))
  print(1.05 + 2.0)
  print(-0.001)
  print(-17 / 5)
  print(-17 % 5)
  print(1000000009 % 1000000007)
  print(3.5 > 2.5)
}
"#;
    let res = analyze("bin_v2.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    // Validate Windows PE32+ x86_64 executable container structure
    let pe = aether::codegen::direct_native::emit_executable(
        &res.program,
        aether::codegen::direct_native::NativeArch::WindowsX86_64,
    )
    .unwrap();
    assert_eq!(&pe[0..2], b"MZ");
    assert_eq!(&pe[0x40..0x44], b"PE\0\0");
    assert_eq!(u16::from_le_bytes([pe[0x44], pe[0x45]]), 0x8664); // AMD64
    assert!(
        pe.windows(12).any(|w| w == b"KERNEL32.dll"),
        "PE32+ should import KERNEL32.dll"
    );

    if aether::codegen::direct_native::NativeArch::host().is_ok() {
        let dir = temp_dir("bin-v2");
        let bin = aether::codegen::direct_native::build_bin(&res.program, &dir).unwrap();
        let out = Command::new(&bin).output().unwrap();
        assert!(out.status.success(), "{:?}", out);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "5\n3.05\n-0.001\n-3.4\n-2\n2\ntrue\n"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(unix)]
#[test]
fn c_backend_fullstack_single_binary_db_where_hardening_and_native_deploy() {
    if Command::new("clang").arg("--version").output().is_err()
        && Command::new("cc").arg("--version").output().is_err()
    {
        return;
    }
    let src = r#"
model Tag {
  label: String
}

model Task {
  id: String
  title: String
  score: Int
  done: Bool = false
}

model BatchReq {
  tag: Tag
  scores: List<Int>
}

service Tasks {
  fn create(title: String, score: Int) -> Result<Task, String> uses [db.write, net] {
    let clean = title.trim()
    if len(clean) == 0 {
      return err("Title required")
    }
    let t = Task(id: uid(), title: clean, score: score, done: false)
    db.insert("Task", t)
    ok(t)
  }

  fn search(q: String, min_score: Int) -> List<Task> uses [db.read, net] {
    db.where("Task", title_contains: q, score_gte: min_score, order_by: "-score", limit: 10)
  }

  @get "/api/top"
  fn top_task() -> Option<Task> uses [db.read] {
    db.first("Task", order_by: "-score")
  }

  @post "/api/batch"
  fn batch(req: BatchReq) -> Int {
    req.scores.sum() + len(req.tag.label)
  }
}

view App {
  state items: List<Task> = []
  render {
    Page(title: "Orkalio Native Fullstack") {
      Heading("Orkalio Native")
    }
  }
}
"#;
    let res = analyze("fullstack_native.oki", src);
    assert!(!res.has_errors(), "{:#?}", res.diagnostics);

    // 1. Verify `deploy --native` generates tiny multi-stage Alpine C11 Dockerfile
    let dep_dir = temp_dir("deploy-native");
    let plan = aether::deploy::generate_deploy_bundle_with_options(
        &res.program,
        &res.files,
        &dep_dir,
        Some("tasks-app"),
        true,
    )
    .unwrap();
    assert!(plan.native_c);
    let df = fs::read_to_string(dep_dir.join("Dockerfile")).unwrap();
    assert!(df.contains("FROM alpine:3.21 AS builder"));
    assert!(df.contains("gcc -std=c11 -O3"));
    assert!(df.contains("sqlite-libs"));
    assert!(dep_dir.join("dist/c/main.c").exists());
    let _ = fs::remove_dir_all(&dep_dir);

    // 2. Compile and run live single native full-stack binary!
    let dir = temp_dir("c-fullstack");
    let arts = build_program_with_options(
        &res.program,
        Some(&res.files),
        BuildTarget::C,
        &dir,
        BuildOptions::default(),
    )
    .unwrap();
    let bin = arts
        .iter()
        .find(|a| a.path.file_name().and_then(|n| n.to_str()) == Some("main"))
        .expect("compiled C11 fullstack binary")
        .path
        .clone();
    let db_file = dir.join("tasks.db");

    let mut child = Command::new(&bin)
        .env("PORT", "0")
        .env("ORKALIO_DB_PATH", &db_file)
        .env("ORKALIO_IDLE_TIMEOUT_MS", "250")
        .env("ORKALIO_MAX_BODY_BYTES", "2048")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let stdout = child.stdout.take().unwrap();
    let mut reader = std::io::BufReader::new(stdout);
    let mut line = String::new();
    std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
    let port: u16 = line
        .split("http://127.0.0.1:")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("Failed reading native port from: {line:?}"));

    let probe = Command::new("python3")
        .arg("-c")
        .arg(format!(
            r#"
import json, socket, urllib.request, urllib.error, time

base = "http://127.0.0.1:{port}"

# 1. Health + OpenAPI + Web SPA + ETag 304
h = json.loads(urllib.request.urlopen(base + "/_aether/health").read())
assert h["mode"] == "fullstack" and h["db"] == "sqlite", h
oa = json.loads(urllib.request.urlopen(base + "/_aether/openapi.json").read())
assert oa["openapi"].startswith("3.1"), oa

r_html = urllib.request.urlopen(base + "/")
etag = r_html.headers["ETag"]
assert "Orkalio Native Fullstack" in r_html.read().decode()
try:
    urllib.request.urlopen(urllib.request.Request(base + "/", headers={{"If-None-Match": etag}}))
    raise AssertionError("expected 304")
except urllib.error.HTTPError as e:
    assert e.code == 304
assert "__ae_rpc" in urllib.request.urlopen(base + "/app.js").read().decode()
assert len(urllib.request.urlopen(base + "/styles.css").read()) > 50

# 2. Typed RPC + db.where (_contains, _gte, order_by, limit) + db.first
def rpc(m, args):
    req = urllib.request.Request(
        f"{{base}}/_aether/rpc/Tasks/{{m}}",
        data=json.dumps({{"args": args}}).encode(),
        headers={{"Content-Type": "application/json"}},
        method="POST",
    )
    return json.loads(urllib.request.urlopen(req).read())

c1 = rpc("create", ["Ship native binary", 95])
c2 = rpc("create", ["Write docs", 50])
c3 = rpc("create", ["Ship WASM playground", 80])
assert c1["result"]["_tag"] == "Ok" and c2["result"]["_tag"] == "Ok" and c3["result"]["_tag"] == "Ok"

sr = rpc("search", ["ship", 70])
titles = [t["title"] for t in sr["result"]]
assert titles == ["Ship native binary", "Ship WASM playground"], sr

top = json.loads(urllib.request.urlopen(base + "/api/top").read())
assert top["title"] == "Ship native binary" and top["score"] == 95, top

# 1b. Pre-gzipped /app.js and /styles.css (zero-CPU gzip fast path vs pure-C11 inflate fallback)
import gzip
raw_js = urllib.request.urlopen(base + "/app.js").read()
gz_req = urllib.request.Request(base + "/app.js", headers={{"Accept-Encoding": "gzip"}})
gz_resp = urllib.request.urlopen(gz_req)
assert gz_resp.headers.get("Content-Encoding") == "gzip", gz_resp.headers
gz_js = gz_resp.read()
assert len(gz_js) * 2 < len(raw_js), (len(gz_js), len(raw_js))
assert gzip.decompress(gz_js) == raw_js

raw_css = urllib.request.urlopen(base + "/styles.css").read()
gz_css_resp = urllib.request.urlopen(urllib.request.Request(base + "/styles.css", headers={{"Accept-Encoding": "gzip"}}))
assert gz_css_resp.headers.get("Content-Encoding") == "gzip"
assert gzip.decompress(gz_css_resp.read()) == raw_css

# 3. Nested model + List<Int> JSON POST body
req_b = urllib.request.Request(
    base + "/api/batch",
    data=json.dumps({{"req": {{"tag": {{"label": "fast"}}, "scores": [10, 20, 30]}}}}).encode(),
    headers={{"Content-Type": "application/json"}},
    method="POST",
)
assert json.loads(urllib.request.urlopen(req_b).read()) == 64

# 4. OPTIONS CORS 204 + Connection: close + 413 Payload Too Large
req_opt = urllib.request.Request(base + "/api/batch", method="OPTIONS")
assert urllib.request.urlopen(req_opt).status == 204

s = socket.create_connection(("127.0.0.1", {port}), timeout=2)
s.sendall(b"GET /_aether/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
raw = b""
while True:
    c = s.recv(4096)
    if not c: break
    raw += c
s.close()
assert b"Connection: close\r\n" in raw

s2 = socket.create_connection(("127.0.0.1", {port}), timeout=2)
s2.sendall(b"POST /api/batch HTTP/1.1\r\nHost: localhost\r\nContent-Length: 99999\r\n\r\n")
r413 = s2.recv(4096)
s2.close()
assert b"413 Payload Too Large" in r413, r413

# 5. Slowloris 0-byte idle connection reaper
slow = socket.create_connection(("127.0.0.1", {port}), timeout=2)
slow.settimeout(2.0)
assert slow.recv(16) == b""
slow.close()

m = json.loads(urllib.request.urlopen(base + "/_aether/metrics").read())
assert m["idle_closed_total"] >= 1, m
print("C_FULLSTACK_HARDENED_OK")
"#
        ))
        .output()
        .unwrap();

    let _ = child.kill();
    let _ = child.wait();
    assert!(
        probe.status.success(),
        "C fullstack probe failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&probe.stdout),
        String::from_utf8_lossy(&probe.stderr)
    );
    assert!(String::from_utf8_lossy(&probe.stdout).contains("C_FULLSTACK_HARDENED_OK"));
    let _ = fs::remove_dir_all(&dir);
}
