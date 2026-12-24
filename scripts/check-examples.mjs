// Compile and run the reviewed examples shipped with the compiler, offline.
import { compilerPath, root } from "./local-compiler.mjs";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const compiler = compilerPath();
const consoleOutput = new Map([
  ["hola", "Hello, world!"],
  ["guion", "Pedido 1: 125\nPedido 2: 300\nok([100, 240])\nok(\"Listo\")"],
  ["nativo", "¡Hola, David!"],
  ["genericos", "Luna\n42"],
  ["cajas", "Hello, world!\n42"],
  ["canales", "Hola desde otra rutina"],
  ["rutinas", "Pedido 5, Pedido 2, Pedido 4, Pedido 1"],
  ["paralelo", "primero, segundo"],
]);
const pages = ["archivos", "aurora", "chat", "eclipse", "luna/app", "marea", "norte/app", "ondas", "orbita", "pulso", "panel", "reservas", "taller", "tareas"];
const projects = [
  ...[...consoleOutput.keys(), ...pages].map(name => ["examples/" + name + ".smoke", consoleOutput.get(name)]),
  ["examples/lotes.smoke"], ["examples/hello.smoke"], ["examples/checkout/app.smoke"], ["examples/modular/app.smoke"], ["examples/middleware/app.smoke"], ["apps/shop.ae"], ["apps/ai-studio.ae"],
];
const cwd = mkdtempSync(join(tmpdir(), "smoke-examples-"));
const options = {
  cwd, encoding: "utf8", timeout: 30000,
  env: { PATH: process.env.PATH, HOME: cwd, TMPDIR: cwd, AETHER_DB_MEMORY: "1",
    AETHER_TEST_RUNTIME: process.env.SMOKE_TEST_RUNTIME || process.env.AETHER_TEST_RUNTIME || "node" },
};
const run = (...args) => execFileSync(compiler, args, options);
const results = [];
try {
  for (const [file, expected] of projects) {
    const entry = join(root, file);
    const dir = join(cwd, String(results.length));
    const api = file === "examples/lotes.smoke" || file === "examples/hello.smoke" || file === "examples/checkout/app.smoke";
    const report = JSON.parse(run("verify", entry, ...(api ? ["--target","server"] : []), "--strict", "--minify", "--json", "--out", dir));
    assert.equal(report.ok, true, file);
    const targets = [...new Set(report.artifacts.map(a => a.target))].sort();
    assert.deepEqual(targets, api ? ["server"] : expected === undefined ? ["mobile", "server", "web"] : ["console"], file);
    for (const artifact of report.artifacts) {
      assert.ok(statSync(artifact.path).size > 0, artifact.path);
      if (/\.(m?js)$/.test(artifact.path)) {
        execFileSync(process.execPath, ["--input-type=module", "--check"], {
          ...options, input: readFileSync(artifact.path),
        });
      }
    }
    if (expected !== undefined) {
      const format = text => text.trimEnd().replaceAll("\r\n", "\n");
      const built = execFileSync(process.execPath, [join(dir, "console/main.mjs")], options);
      assert.equal(format(built), expected, file);
      assert.equal(format(run("run", entry, "--strict")), expected, file);
    }
    results.push({file, targets, tests: report.tests_passed});
  }
  console.log(JSON.stringify({ok: true, projects: results.length,
    tests_passed: results.reduce((n, r) => n + r.tests, 0), results}));
} finally {
  rmSync(cwd, {recursive: true, force: true});
}
