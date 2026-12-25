// Run the minified output, including the real file input and upload endpoint.
const assert = require("node:assert/strict");
const { execFileSync, spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { setTimeout: delay } = require("node:timers/promises");
const { JSDOM } = require("jsdom");

const compiler = process.env.ORKALIO_BIN || path.resolve(process.env.CARGO_TARGET_DIR || "target", "release", "orkalio");

test("FileUpload submits the selected bytes, reports errors and can retry", { timeout: 20000 }, async t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-adjuntos-"));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  fs.copyFileSync(path.resolve("examples/archivos.smoke"), path.join(cwd, "app.oki"));
  execFileSync(compiler, ["build", "--strict", "--minify"], { cwd });
  const read = file => fs.readFileSync(path.join(cwd, "dist", file), "utf8");
  const child = spawn(process.execPath, ["dist/server/server.mjs"], {
    cwd, env: { PORT: "0", ORKALIO_HOST: "127.0.0.1", AETHER_DB_MEMORY: "1", AETHER_UPLOADS_DIR: path.join(cwd, "uploads") },
    stdio: ["ignore", "pipe", "inherit"]
  });
  t.after(async () => {
    if (child.exitCode == null && child.signalCode == null) {
      const done = once(child, "exit");
      child.kill();
      await done;
    }
  });
  const [line] = await once(child.stdout, "data");
  const port = String(line).match(/localhost:(\d+)/)?.[1];
  assert.ok(port, String(line));
  const url = "http://127.0.0.1:" + port;
  const { window } = new JSDOM(read("web/index.html"), { runScripts: "outside-only", url });
  t.after(() => window.close());

  // Use the same File, FormData, AbortSignal and fetch implementation.
  let requests = 0;
  const send = (route, options) => {
    requests++;
    return fetch(new URL(route, url), options);
  };
  Object.assign(window, { fetch: send, FormData, AbortController });
  window.eval(read("web/app.js"));
  const app = window.document.getElementById("app");
  const input = app.querySelector('input[type="file"]');
  assert.ok(input.accept.includes("application/json"));
  function select(file) {
    Object.defineProperty(input, "files", { configurable: true, value: file ? [file] : [] });
    input.dispatchEvent(new window.Event("change", { bubbles: true }));
  }
  async function settled() {
    for (let i = 0; i < 200 && input.hasAttribute("aria-busy"); i++) await delay(10);
    await delay(0);
    assert.equal(input.hasAttribute("aria-busy"), false);
  }
  select();
  await settled();
  assert.equal(app.querySelector(".ae-banner"), null);
  for (const [file, error] of [
    [new File([], "empty.txt", { type: "text/plain" }), /vacío/],
    [new File(["bytes"], "data.zip", { type: "application/zip" }), /no admitido/],
    [new File([new Uint8Array(5242881)], "large.txt", { type: "text/plain" }), /5 MiB/]
  ]) {
    select(file);
    await settled();
    assert.match(app.textContent, error);
  }
  assert.equal(requests, 0);

  const content = JSON.stringify({ titulo: "Prueba de acentos y eñes" });
  const file = new File([content], "prueba.json", { type: "application/json" });
  window.fetch = async () => new Response("unavailable", { status: 503 });
  select(file);
  await settled();
  assert.match(app.textContent, /No se pudo subir/);
  assert.doesNotMatch(app.textContent, /Último archivo/);

  window.fetch = send;
  select(file);
  select(file);
  await settled();
  assert.equal(requests, 1);
  assert.equal(app.querySelector(".ae-banner"), null);
  const remote = app.textContent.match(/\/_aether\/files\/[a-f0-9]+-prueba\.json/)?.[0];
  assert.ok(remote, app.textContent);
  const saved = await fetch(url + remote);
  assert.equal(saved.status, 200);
  assert.equal(await saved.text(), content);
});
