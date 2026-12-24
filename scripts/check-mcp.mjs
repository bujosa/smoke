// Validate the bundled MCP server over stdio using disposable starter projects.
import { compilerPath, root } from "./local-compiler.mjs";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

const compiler = compilerPath(process.argv[2]);
const isSmoke = basename(compiler).toLowerCase().startsWith("smoke");
const brand = isSmoke ? "smoke" : "orkalio";
const brandTitle = isSmoke ? "Smoke" : "Orkalio";
const ext = isSmoke ? "smoke" : "oki";
const clientAlias = isSmoke ? "SmokeClient" : "OrkalioClient";
const workspace = mkdtempSync(join(tmpdir(), `${brand}-mcp-`));
const requests = [];
const checks = new Map();
const exercised = new Set();

function request(method, params, check) {
  const packet = { jsonrpc: "2.0", method, params };
  if (check) {
    packet.id = checks.size + 1;
    checks.set(packet.id, check);
  }
  requests.push(JSON.stringify(packet));
}

function call(tool, args, check, expectError = false) {
  const name = `${brand}_${tool}`;
  request("tools/call", { name, arguments: args }, result => {
    const text = result.content[0].text;
    assert.equal(result.isError, expectError, name + " " + text.slice(0, 160));
    if (expectError) return;
    exercised.add(name);
    const value = ["spec", "sdk"].includes(tool) ? text : JSON.parse(text);
    assert.notEqual(value.ok, false, name + " reported a failure");
    if (check) check(value);
  });
}

const starters = ["fullstack", "smokestack", "simple", "endpoint", "api", "web", "mobile", "edge", "worker", "minimal", "animation", "console", "routines", "package"];
let catalog;
let passed = 0;
request("initialize", { protocolVersion: "2024-11-05", capabilities: {},
  clientInfo: { name: `${brand}-check`, version: "1" } }, r => assert.equal(r.serverInfo.name, `${brand}-mcp`));
request("notifications/initialized", {});
request("tools/list", {}, r => {
  catalog = r.tools.map(t => t.name);
  for (const name of ["check", "test", "build", "verify"]) {
    const schema = r.tools.find(t => t.name === `${brand}_${name}`).inputSchema;
    assert.equal(schema.properties.strict, undefined);
    if (name === "build" || name === "verify") {
      for (const target of ["html","native"]) assert.ok(schema.properties.target.enum.includes(target));
    }
  }
});
call("spec", {}, text => assert.match(text, new RegExp(brandTitle)));
call("spec", { core: true }, text => {
  assert.match(text, /## Core Rules/);
  assert.doesNotMatch(text, /## UI Primitives/);
});
call("examples", { es: true }, r => assert.deepEqual(r.templates.map(t => t.name).sort(), [...starters].sort()));
call("ui", { component: "Button" }, r => {
  assert.equal(r.components[0].name, "Button");
  assert.ok(r.components[0].props.includes("class"));
});
call("ui", { component: "Motion" }, r => assert.ok(r.components[0].props.includes("paused")));
call("ui", { component: "Shape" }, r => assert.ok(r.components[0].props.includes("path")));
call("ui", { component: "Scene" }, r => assert.ok(r.components[0].props.includes("alt")));
call("ui", { component: "Landscape" }, r => {
  for (const prop of ["sky", "terrain", "wind", "time", "paused"]) assert.ok(r.components[0].props.includes(prop));
});
call("ui", { component: "Canvas" }, r => assert.ok(r.components[0].props.includes("fps")));
call("ui", { component: "Shader" }, r => assert.ok(r.components[0].props.includes("field")));
call("ui", { component: "Particles" }, r => assert.ok(r.components[0].props.includes("seed")));
for (const template of starters) {
  const dir = "demo-" + template;
  const args = { template, name: dir, es: true };
  let plan;
  call("plan", args, r => {
    assert.equal(r.dry_run, true);
    assert.equal(r.language, "es");
    if (template === "endpoint") assert.equal(r.preview, "/hello");
    if (template === "animation") assert.equal(r.preview, "dist/html/index.html");
    plan = r;
  });
  call("new", args, r => {
    assert.deepEqual(r.files, plan.files);
    assert.ok(r.entry.endsWith(`.${ext}`));
  });
  call("new", args, null, true);
  if (template === "minimal" || template === "animation") {
    call("build", {dir, target: "html", strict: true, minify: true}, r => {
      assert.deepEqual(r.artifacts.map(a => a.target), ["html"]);
    });
  }
  if (template === "web") {
    call("build", {dir, target: "html", strict: true}, null, true);
    call("context", {file: `${dir}/app.${ext}`}, r => {
      assert.deepEqual(r.stylesheets, ["styles.css"]);
      assert.deepEqual(r.themes, ["Tinta"]);
      assert.match(r.brief, /styles\.css/);
    });
  }
  if (template === "mobile") {
    call("outline", {file: `${dir}/app.${ext}`}, r => assert.equal(r.themes[0].name, "Calma"));
  }
  if (template === "endpoint") {
    call("openapi", {file: `${dir}/app.${ext}`}, r => assert.ok(r.paths["/hello"].get));
    call("context", {file: `${dir}/app.${ext}`}, r => {
      assert.equal(r.http_routes, 1);
      assert.equal(r.tests, 1);
      assert.equal(readFileSync(join(workspace, dir, `app.${ext}`), "utf8"), readFileSync(join(root, "examples/hello.smoke"), "utf8"));
    });
  }
  if (template === "simple") {
    call("context", {file: `${dir}/app.${ext}`}, r => {
      assert.equal(r.http_routes, 6);
      assert.equal(r.tests, 1);
      assert.match(r.brief, /TaskApi/);
    });
  }
  if (template === "api") {
    const module = { dir, kind: "crud", name: "Product" };
    let proposal;
    call("plan", module, r => { proposal = r; });
    call("generate", module, r => {
      assert.equal(r.module, proposal.module);
      assert.equal(readFileSync(join(workspace, dir, r.module), "utf8"), proposal.source);
    });
  }
  call("verify", { dir, minify: true, strict: true }, r => {
    assert.ok(r.tests_passed >= 1);
    if (template === "routines") {
      assert.deepEqual(r.artifacts.map(a => a.target), ["console"]);
      assert.equal(r.tests_passed, 2);
      assert.match(readFileSync(join(workspace, dir, `app.${ext}`), "utf8"), /spawn \{/);
    }
    if (template === "endpoint") assert.deepEqual(r.artifacts.map(a => a.target), ["server"]);
    if (template === "animation") assert.deepEqual(r.artifacts.map(a => a.target), ["html"]);
    passed += r.tests_passed;
    assert.equal(r.artifacts.length === 0, template === "package");
    for (const artifact of r.artifacts) assert.ok(existsSync(join(workspace, artifact.path)));
  });
}

const file = { file: `demo-api/app.${ext}` };
call("check", { ...file, strict: true }, r => assert.equal(r.error_count, 0));
call("context", file, r => assert.equal(r.error_count, 0));
call("outline", file, r => assert.ok(r.models.length >= 2));
call("symbol", { ...file, symbol: "Product" }, r => assert.equal(r.symbol, "Product"));
call("schema", { ...file, model: "Product" }, r => assert.ok(r.$defs.Product));
call("openapi", file, r => assert.ok(r.paths["/api/products"].post));
call("migrate", file, r => assert.match(r.sql, /Product/));
call("sdk", file, text => assert.match(text, new RegExp(clientAlias)));
call("test", file, r => assert.equal(r.passed, 4));
call("build", { dir: "demo-api" }, r => assert.equal(r.artifacts[0].target, "server"));
call("pkg_preview", { dir: "demo-package" }, r => {
  assert.equal(r.dry_run, true);
  assert.ok(r.files.includes(`src/lib.${ext}`));
  assert.ok(r.files.includes(`${brand}.json`));
  assert.match(r.integrity, /[0-9a-f]{64}$/);
  assert.ok(!existsSync(join(workspace, "demo-package", r.package + "-" + r.version + ".tar.gz")));
});
call("pkg_preview", { dir: "../outside" }, null, true);
call("pkg_audit", { dir: "demo-package" }, r => assert.equal(r.dependency_count, 0));
call("bench", { ...file, iterations: 2 }, r => assert.ok(r.timings_us));
call("deploy", { ...file, out: "bundle", name: "demo" }, r => assert.ok(r.files.length));
call("fix", file, r => assert.equal(r.remaining_errors, 0));
call("fmt", file, r => assert.ok(r.formatted));

try {
  // Compiler errors must be machine-readable even when the MCP call succeeds.
  const invalid = "fn sample() { let bad = 42.toFixed(101) }";
  writeFileSync(join(workspace, `invalid.${ext}`), invalid);
  request("tools/call", {
    name: `${brand}_check`, arguments: { file: `invalid.${ext}`, strict: true },
  }, result => {
    assert.equal(result.isError, false);
    const report = JSON.parse(result.content[0].text);
    assert.equal(report.ok, false);
    assert.equal(report.error_count, 1);
    const [diagnostic] = report.diagnostics;
    assert.equal(diagnostic.code, "E0145");
    assert.match(diagnostic.hint, /0 to 100/);
    const { byte_start, byte_end } = diagnostic.span;
    assert.equal(invalid.slice(byte_start, byte_end), "101");
  });
  const env = {};
  for (const key of ["PATH", "HOME", "LANG", "TMPDIR", "AETHER_TEST_RUNTIME"]) {
    if (process.env[key]) env[key] = process.env[key];
  }
  const run = spawnSync(compiler, ["mcp"], {
    cwd: workspace, input: requests.join("\n") + "\n", encoding: "utf8", env,
    maxBuffer: 16 * 1024 * 1024, timeout: 90000,
  });
  if (run.error) throw run.error;
  assert.equal(run.status, 0, run.stderr);
  for (const line of run.stdout.trim().split("\n")) {
    const response = JSON.parse(line);
    assert.ok(checks.has(response.id), "Unexpected response ID");
    assert.equal(response.error, undefined);
    checks.get(response.id)(response.result);
    checks.delete(response.id);
  }
  assert.equal(checks.size, 0, "Missing responses");
  assert.deepEqual([...exercised].sort(), catalog.sort());
  console.log(JSON.stringify({ ok: true, brand, tools: exercised.size, starters: starters.length, tests_passed: passed }));
} finally {
  rmSync(workspace, { recursive: true, force: true });
}
