// The website shows messages of the compiler. Read them from the page, give the code next
// to them to the compiler and compare.
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { JSDOM } = require("jsdom");

const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");
const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "smoke-site-"));
test.after(() => fs.rmSync(cwd, { recursive: true, force: true }));

// Returns what a person reads, without colors.
function smoke(...args) {
  const env = { ...process.env, NO_COLOR: "1" };
  delete env.FORCE_COLOR;
  const run = spawnSync(compiler, args, { cwd, encoding: "utf8", env });
  assert.equal(run.error, undefined);
  return { ok: run.status === 0, text: (run.stdout + run.stderr).replaceAll("\r\n", "\n") };
}

function open(t) {
  const built = smoke("build", path.resolve("site/app.smoke"), "--target", "html", "--strict", "--out", cwd);
  assert.ok(built.ok, built.text);
  const html = fs.readFileSync(path.join(cwd, "html/index.html"), "utf8");
  const { window } = new JSDOM(html, { url: "http://localhost/", runScripts: "outside-only" });
  t.after(() => window.close());
  // This document cannot draw. Keep what the page asks to draw.
  window.eval('customElements.define("smoke-canvas", class extends HTMLElement { set scene(value) { this.asked = value; } })');
  const script = window.document.querySelector("script[type=module]").src;
  window.eval(decodeURIComponent(script.slice(script.indexOf(",") + 1)));
  return { html, window, document: window.document };
}

const tick = () => new Promise(setImmediate);
const press = (document, name) => {
  const button = [...document.querySelectorAll("button")].find(b => b.textContent.trim() === name);
  assert.ok(button, name);
  button.click();
  return tick();
};
// The lines around the mistake are blocks and the parts of its line are one row.
const code = band => [...band.querySelector(".listing").children]
  .map(part => [...part.querySelectorAll(".ae-codeblock-code")].map(c => c.textContent).join(""))
  .join("\n") + "\n";
const message = band => [...band.querySelector(".message").children]
  .filter(line => !line.querySelector("button"))
  .map(line => line.textContent);

test("the page is one file with an outline and links that arrive", t => {
  const { html, document } = open(t);
  assert.doesNotMatch(html, /(?:src|href)="(?!data:|#|https:\/\/github\.com\/bujosa\/|mailto:)/);
  assert.equal(document.querySelectorAll("h1").length, 1);
  assert.equal(document.querySelectorAll("h2").length, 5);
  const inside = [...document.querySelectorAll('a[href^="#"]')].map(a => a.getAttribute("href").slice(1));
  assert.deepEqual(inside, ["stack", "start"]);
  for (const id of inside) assert.equal(document.getElementById(id).localName, "h2");
});

test("each mistake on the page is what the compiler says about that code", async t => {
  const { document } = open(t);
  const band = document.querySelector(".proof").closest(".band");
  const names = [...band.querySelectorAll(".ae-tab")].map(b => b.textContent);
  assert.equal(names.length, 3);
  for (const name of names) {
    await press(document, name);
    fs.writeFileSync(path.join(cwd, "app.smoke"), code(band));
    const { ok, text } = smoke("check", "app.smoke");
    assert.equal(ok, false, name);
    const [error, place, hint] = message(band);
    const said = text.split("\n").map(line => line.trim());
    for (const line of [error, place, hint]) assert.ok(said.includes(line.trim()), `${line}\n---\n${text}`);
    assert.equal(text.match(/^error\[/gm).length, 1, text);

    const wrong = band.querySelector(".wrong .ae-codeblock-code").textContent;
    const [, row, column] = place.match(/:(\d+):(\d+)$/);
    assert.ok(code(band).split("\n")[row - 1].slice(column - 1).startsWith(wrong), place);
  }
});

test("the failed test and the fixed one print what the page shows", async t => {
  const { document } = open(t);
  const band = document.querySelector(".verdict");
  for (const [passes, next] of [[false, "Fix the test"], [true, "Break it again"], [false, "Fix the test"]]) {
    fs.writeFileSync(path.join(cwd, "cart.smoke"), code(band));
    const { ok, text } = smoke("test", "cart.smoke");
    assert.equal(ok, passes, text);
    const [command, ...lines] = message(band);
    assert.equal(command, "$ smoke test");
    assert.equal(lines.join("\n"), text.trimEnd().replace(/\n\n/g, "\n"));
    assert.equal(band.querySelector("h2").textContent, passes ? "White smoke." : "Black smoke.");
    await press(document, next);
  }
});

test("the Smokestack example compiles, and the page says what its picture shows", async t => {
  const { document } = open(t);
  const band = document.querySelector(".soft");
  fs.writeFileSync(path.join(cwd, "workshop.smoke"), band.querySelector(".ae-codeblock-code").textContent);
  const checked = smoke("check", "workshop.smoke");
  assert.ok(checked.ok, checked.text);
  assert.match(band.querySelector(".shot").textContent, /list of jobs/);
});

test("a person can stop the smoke", async t => {
  const { document } = open(t);
  const paused = () => [...document.querySelectorAll("smoke-canvas")].map(canvas => canvas.asked.paused);
  assert.deepEqual(paused(), [false, false]);
  await press(document, "Pause smoke");
  assert.deepEqual(paused(), [true, true]);
  await press(document, "Play smoke");
  assert.deepEqual(paused(), [false, false]);
});
