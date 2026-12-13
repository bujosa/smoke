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
  for (let i = 0; i < 80; i++) {{
    try {{ const r = await fetch(base + "/_aether/health"); if (r.ok) return await r.json(); }} catch {{}}
    await new Promise(r => setTimeout(r, 20));
  }}
  throw new Error("C server timeout");
}}
const health = await waitUp();
if (!health.ok || health.runtime !== "orkalio-native-c11") throw new Error(JSON.stringify(health));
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
  for (let i = 0; i < 80; i++) {{
    try {{ const r = await fetch(base + "/_aether/health"); if (r.ok) return await r.json(); }} catch {{}}
    await new Promise(r => setTimeout(r, 20));
  }}
  throw new Error("Rust native server timeout");
}}
const health = await waitUp();
if (!health.ok || health.runtime !== "orkalio-native-rust") throw new Error(JSON.stringify(health));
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
