// Smokehouse from both sides: publish packages, open the page in a simulated browser
// document, and run the command it shows against the same folder served over HTTP.
const assert = require("node:assert/strict");
const { execFile, execFileSync } = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const { promisify } = require("node:util");
const { JSDOM } = require("jsdom");

const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");
const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "smokehouse-"));
test.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
const env = { ...process.env, SMOKE_REGISTRY_CACHE: path.join(cwd, "cache") };
const smoke = (...args) => execFileSync(compiler, args, { cwd, env, encoding: "utf8" });
const registry = path.join(cwd, "registry");
const page = path.join(cwd, "house/web");

test.before(() => {
  for (const name of ["smoke-money", "smoke-ui"]) {
    smoke("pkg", "publish", path.resolve("packages", name), "--registry", registry);
  }
  smoke("build", path.resolve("apps/smokehouse/app.smoke"), "--target", "web", "--strict", "--out", path.join(cwd, "house"));
  fs.cpSync(page, registry, { recursive: true });
  // The page is not a package, so the registry works as before with it inside.
  smoke("pkg", "publish", path.resolve("packages/smoke-http"), "--registry", registry);
});

async function serve(t, folder) {
  const server = http.createServer((request, response) => {
    const file = path.join(folder, new URL(request.url, "http://localhost").pathname);
    if (!fs.existsSync(file) || !fs.statSync(file).isFile()) return response.writeHead(404).end();
    response.end(fs.readFileSync(file));
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise(resolve => server.close(resolve)));
  return `http://127.0.0.1:${server.address().port}`;
}

async function open(t, base) {
  const { window } = new JSDOM(await (await fetch(base + "/index.html")).text(), {
    url: base + "/", runScripts: "outside-only",
  });
  t.after(() => window.close());
  // Node.js does not accept the abort signals of the simulated document.
  window.fetch = (url, { method, headers }) => fetch(new URL(url, base + "/"), { method, headers });
  globalThis.document = { baseURI: base + "/index.html?x=1#y" };
  // The simulated document has no modules, so Node.js loads the one of the page.
  window.address = await import(pathToFileURL(path.join(registry, "extern/address.mjs")));
  const script = await (await fetch(base + "/app.js")).text();
  const load = 'await import("./extern/address.mjs")';
  assert.ok(script.includes(load));
  window.eval(script.replace(load, "window.address"));
  const { document } = window;
  await until(() => !document.querySelector(".ae-spinner"));
  return { window, document };
}

async function until(done) {
  for (let i = 0; i < 200 && !done(); i++) await new Promise(resolve => setTimeout(resolve, 10));
  assert.ok(done());
}
const names = document => [...document.querySelectorAll(".package h2")].map(h => h.textContent);

test("the page lists the folder and its command installs the package", async t => {
  const base = await serve(t, registry);
  const { document } = await open(t, base);
  assert.deepEqual(names(document), ["smoke-http", "smoke-money", "smoke-ui"]);
  assert.equal(document.querySelector(".amount").textContent, "3 packages");
  const money = [...document.querySelectorAll(".package")][1];
  assert.equal(money.querySelector(".ability").textContent, "Pure. It only calculates.");
  const digest = fs.readFileSync(path.join(registry, "smoke-money/1.0.0/integrity.sha256"), "utf8").trim();
  assert.ok(money.textContent.includes(digest));

  const command = money.querySelector(".ae-codeblock-code").textContent;
  assert.equal(command, `smoke add smoke-money --registry ${base} --version 1.0.0`);
  const app = path.join(cwd, "app");
  fs.mkdirSync(app);
  fs.writeFileSync(path.join(app, "smoke.json"), '{"name":"app","version":"0.1.0","entry":"app.smoke"}');
  fs.writeFileSync(path.join(app, "app.smoke"), 'import "smoke-money"\ntest "money" { assert Money.usd(150).cents == 150 }\n');
  // This process serves the registry, so it cannot wait for the command in one piece.
  const run = (...args) => promisify(execFile)(compiler, args, { cwd: app, env });
  await run(...command.split(" ").slice(1));
  await run("test");
  await run("pkg", "audit", "--locked");
  assert.equal(JSON.parse(fs.readFileSync(path.join(app, "smoke.json"))).dependencies["smoke-money"].registry, base);
});

test("search and the pure filter narrow the list", async t => {
  const { window, document } = await open(t, await serve(t, registry));
  const search = document.querySelector("input[type=search]");
  const type = async text => {
    search.value = text;
    search.dispatchEvent(new window.Event("input", { bubbles: true }));
    await new Promise(resolve => setTimeout(resolve, 20));
  };
  await type("  CURRENCY ");
  assert.deepEqual(names(document), ["smoke-money"]);
  assert.equal(document.querySelector(".amount").textContent, "1 of 3 packages");
  await type("");
  document.querySelector("input[type=checkbox]").click();
  await until(() => names(document).length === 2);
  assert.deepEqual(names(document), ["smoke-http", "smoke-money"]);
  await type("draws");
  assert.deepEqual(names(document), []);
  [...document.querySelectorAll("button")].find(b => b.textContent === "Show all").click();
  await until(() => names(document).length === 3);
  assert.equal(search.value, "");
});

test("without a registry the page says so, and finds it later", async t => {
  const folder = path.join(cwd, "alone");
  fs.cpSync(page, folder, { recursive: true });
  const { document } = await open(t, await serve(t, folder));
  assert.match(document.querySelector(".notice").textContent, /could not read an index\.json/);
  const retry = () => [...document.querySelectorAll("button")].find(b => b.textContent === "Try again").click();
  fs.writeFileSync(path.join(folder, "index.json"), "[1]");
  retry();
  await until(() => /not one of a Smoke registry/.test(document.querySelector(".notice")?.textContent));
  fs.writeFileSync(path.join(folder, "index.json"), '{"packages":[]}');
  retry();
  await until(() => /The registry is empty/.test(document.querySelector(".notice")?.textContent));
});
