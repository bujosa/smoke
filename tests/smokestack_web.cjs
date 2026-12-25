// The application Smokestack writes, used through its pages: the real server and a
// simulated browser document.
const assert = require("node:assert/strict");
const { execFileSync, spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createInterface } = require("node:readline");
const test = require("node:test");
const { setTimeout: delay } = require("node:timers/promises");
const { JSDOM } = require("jsdom");

const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");

async function start(t, cwd) {
  const server = spawn(process.execPath, ["dist/server/server.mjs"], {
    cwd, stdio: ["ignore", "pipe", "inherit"],
    env: { PORT: "0", ORKALIO_HOST: "127.0.0.1", AETHER_DB_PATH: path.join(cwd, "app.db") },
  });
  t.after(async () => {
    const done = once(server, "exit");
    server.kill();
    await done;
  });
  for await (const line of createInterface({ input: server.stdout })) {
    const base = line.match(/http:\/\/localhost:\d+/)?.[0];
    if (base) return base.replace("localhost", "127.0.0.1");
  }
  assert.fail("The compiled server did not start");
}

test("an administrator sets up the app, adds records and deletes one", async t => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-smokestack-"));
  t.after(() => fs.rmSync(temp, { recursive: true, force: true }));
  execFileSync(compiler, ["new", "smokestack", "taller", "--es"], { cwd: temp });
  const cwd = path.join(temp, "taller");
  execFileSync(compiler, ["verify", "--strict", "--minify"], { cwd });
  const base = await start(t, cwd);

  const { window } = new JSDOM(fs.readFileSync(path.join(cwd, "dist/web/index.html"), "utf8"), {
    runScripts: "outside-only", url: base, pretendToBeVisual: true,
  });
  t.after(() => window.close());
  const { document } = window;
  window.AbortController = AbortController;
  window.EventSource = class extends window.EventTarget { close() {} };
  window.scrollTo = () => {};
  window.Element.prototype.getClientRects = () => [{}]; // This document has no layout.
  window.fetch = (url, options) => fetch(new URL(url, base), options);
  window.eval(fs.readFileSync(path.join(cwd, "dist/web/app.js"), "utf8"));

  const until = async (what, check) => {
    for (let n = 0; n < 250; n++) {
      const found = check();
      if (found) return found;
      await delay(20);
    }
    assert.fail(`Waiting for ${what} at ${window.location.pathname}: ${document.body.textContent.slice(0, 400)}`);
  };
  const at = where => until(where, () => window.location.pathname === where);
  const named = (selector, name) => until(name, () => [...document.querySelectorAll(selector)]
    .find(e => (e.getAttribute("aria-label") || e.textContent).trim() === name && !e.disabled));
  const click = async name => (await named("button, a", name)).click();
  const field = name => named("input, select, textarea", name);
  const fill = async (name, value) => {
    const input = await field(name);
    input.value = value;
    input.dispatchEvent(new window.Event(input.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
  };
  const banner = text => until(text, () => document.querySelector(".ae-banner")?.textContent.includes(text));
  const rows = count => until(`${count} rows`, () => {
    const found = [...document.querySelectorAll(".s-item")];
    return found.length === count && found.map(row => row.textContent);
  });

  // Without a session every page leads to the entry, which sets up the first account.
  await at("/sign-in");
  assert.equal(document.documentElement.lang, "es");
  await fill("Nombre", "Ana");
  await fill("Correo", "ana@taller.example");
  await fill("Contraseña", "corta");
  await click("Crear cuenta");
  await banner("10 caracteres");
  await fill("Contraseña", "una-clave-larga");
  await click("Crear cuenta");
  await until("the list", () => document.querySelector("h1, h2")?.textContent === "Obras");

  await click("Clientes");
  await at("/clientes");
  await click("Añadir cliente");
  await click("Guardar");
  await banner("Nombre");
  await fill("Nombre", "Rosa");
  await click("Guardar");
  await at("/clientes");
  assert.match((await rows(1))[0], /Rosa/);

  await click("Obras");
  await click("Añadir obra");
  await fill("Nombre", "Cocina");
  const client = await field("Cliente");
  const rosa = await until("the client", () => [...client.options].find(o => o.textContent === "Rosa"));
  await fill("Cliente", rosa.value);
  await fill("Etapa", "EnCurso");
  await click("Guardar");
  await at("/obras");
  assert.match((await rows(1))[0], /Cocina.*Rosa.*En curso/s);

  // The client is in use. The dialog holds the keyboard while it is open.
  await click("Clientes");
  await at("/clientes");
  (await until("Rosa", () => document.querySelector(".s-item"))).click();
  const remove = await named("button", "Eliminar");
  remove.focus();
  remove.click();
  let dialog = await until("the dialog", () => document.querySelector('[role="dialog"]'));
  await until("focus in the dialog", () => dialog.contains(document.activeElement));
  const press = (key, shiftKey = false) => document.activeElement.dispatchEvent(
    new window.KeyboardEvent("keydown", { key, shiftKey, bubbles: true, cancelable: true }));
  press("Escape");
  await until("the closed dialog", () => !document.querySelector('[role="dialog"]'));
  assert.equal(document.activeElement, remove, "the focus returns to the button that opened it");
  remove.click();
  dialog = await until("the dialog", () => document.querySelector('[role="dialog"]'));
  const last = [...dialog.querySelectorAll("button")].at(-1);
  last.focus();
  press("Tab");
  assert.ok(dialog.contains(document.activeElement) && document.activeElement !== last, "Tab goes round");
  press("Tab", true);
  assert.equal(document.activeElement, last);
  last.click();
  await banner("Obras");
  assert.equal(document.querySelector('[role="dialog"]'), null);

  // Signing out closes the session on the server too.
  const token = window.localStorage.getItem("__ae_token");
  const ask = () => fetch(base + "/api/clientes", { headers: { Authorization: "Bearer " + token } });
  assert.equal((await ask()).status, 200);
  await click("Tu cuenta");
  await click("Salir");
  await at("/sign-in");
  assert.equal((await ask()).status, 401);
});
