// Offline evaluation. Only execute solutions the operator has already reviewed.
import { compilerPath } from "./local-compiler.mjs";
import { checkHello, withLocalServer } from "./check-hello.mjs";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const tasks = [
  ["hello", "Escribe un programa que imprima exactamente Hello, world! y termine.",
   'print("Hello, world!")', null],
  ["slug", "Implementa fn slug(value: String) -> String. Recorta extremos, convierte a minúsculas y sustituye los espacios por guiones.",
   'fn slug(value: String) -> String { value.trim().to_lower().replace(" ", "-") }',
   'assert slug("  Blue Sky  ") == "blue-sky"\n assert slug("") == ""'],
  ["first", "Implementa fn first_or<T>(items: List<T>, fallback: T) -> T para cualquier tipo de elemento.",
   'fn first_or<T>(items: List<T>, fallback: T) -> T { items.first().unwrap_or(fallback) }',
   'assert first_or([2,3], 7) == 2\n assert first_or([], "none") == "none"\n assert first_or([false], true) == false'],
  ["result", "Implementa fn positive(n: Int) -> Result<Int, String>. Acepta solo números mayores que cero y devuelve el número sin cambiar.",
   'fn positive(n: Int) -> Result<Int, String> { if n > 0 { ok(n) } else { err("positive") } }',
   'assert positive(8).unwrap() == 8\n assert positive(0).is_err()\n assert positive(-1).is_err()'],
  ["service", "Crea un service Echo con fn greet(name: String) -> String que devuelva Hola, seguido de un espacio y del nombre sin espacios en los extremos.",
   'service Echo { fn greet(name: String) -> String { "Hola, {name.trim()}" } }',
   'assert Echo.greet("  Ada ") == "Hola, Ada"\n assert Echo.greet("Leo") == "Hola, Leo"'],
  ["endpoint", "Crea un endpoint REST GET /hello que devuelva la cadena Hello, world! y una prueba automática en Smoke de la función.",
   readFileSync(new URL("../examples/hello.smoke",import.meta.url),"utf8"), null]
];
const [mode, directory] = process.argv.slice(2);
if (!mode || mode === "--prompts") {
  console.log(JSON.stringify(tasks.map(([task,prompt]) => ({ file: task + ".smoke", prompt })), null, 2));
  process.exit(0);
}
if (mode !== "--reference" && !(mode === "--reviewed" && directory)) {
  throw new Error("Use --prompts, --reference, or --reviewed <directory> for trusted code.");
}

const compiler = compilerPath();
const workspace = mkdtempSync(join(tmpdir(), "smoke-eval-"));
const results = [];
try {
  for (const [task, , reference, assertions] of tasks) {
    const cwd = join(workspace, task);
    mkdirSync(cwd);
    const file = task + ".smoke";
    if (mode === "--reviewed" && !existsSync(join(directory, file))) {
      results.push({ task, compiled: false, passed: false, reason: "missing" });
      continue;
    }
    const answer = mode === "--reference" ? reference : readFileSync(join(directory, file), "utf8");
    const invoke = (...args) => spawnSync(compiler, args, {
      cwd, env: { PATH: process.env.PATH, HOME: cwd, TMPDIR: cwd, AETHER_DB_MEMORY: "1" },
      encoding: "utf8", timeout: 10000, maxBuffer: 1024 * 1024
    });
    writeFileSync(join(cwd, file), answer);
    const checked = invoke("check", file, "--strict", "--json");
    let passed = false;
    if (checked.status === 0) {
      if (task === "endpoint") {
        const verified = invoke("verify",file,"--target","server","--out",cwd,"--strict","--minify","--json");
        if (verified.status === 0 && JSON.parse(verified.stdout).tests_passed > 0) {
          try {
            await withLocalServer(cwd,checkHello);
            passed = true;
          } catch { passed = false; }
        }
      } else if (assertions) {
        writeFileSync(join(cwd, file), answer + '\ntest "evaluation" {\n ' + assertions + '\n}\n');
        const tested = invoke("test", file, "--strict", "--json");
        if (tested.status === 0) {
          const report = JSON.parse(tested.stdout);
          passed = report.results.some(t => t.name === "evaluation" && t.ok);
        }
      } else {
        const ran = invoke("run", file, "--strict");
        passed = ran.status === 0 && ran.stdout.replace(/\r\n/g, "\n") === "Hello, world!\n";
      }
    }
    results.push({ task, bytes: Buffer.byteLength(answer), compiled: checked.status === 0, passed });
  }
  const passed = results.filter(r => r.passed).length;
  console.log(JSON.stringify({ source: mode.slice(2), total: tasks.length, compiled: results.filter(r => r.compiled).length, passed, results }, null, 2));
  if (passed !== tasks.length) process.exitCode = 1;
} finally {
  rmSync(workspace, { recursive: true, force: true });
}
