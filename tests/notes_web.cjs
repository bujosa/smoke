// Exercise the generated app with controlled RPC responses. Only this test needs jsdom.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { setImmediate: flush } = require("node:timers/promises");
const { JSDOM } = require("jsdom");

const binary = process.env.ORKALIO_BIN || path.resolve(process.env.CARGO_TARGET_DIR || "target", "release", "orkalio");

function openNotes(t) {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-notes-"));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  execFileSync(binary, ["new", "fullstack", "notas", "--es"], { cwd });
  execFileSync(binary, ["build", "--minify"], { cwd: path.join(cwd, "notas") });
  const read = file => fs.readFileSync(path.join(cwd, "notas/dist/web", file), "utf8");
  const { window } = new JSDOM(read("index.html"), {
    runScripts: "outside-only", url: "http://localhost/", pretendToBeVisual: true
  });
  t.after(() => window.close());
  const requests = [];
  window.fetch = (url, options) => new Promise((resolve, reject) => {
    requests.push({
      url, args: JSON.parse(options.body).args,
      ok: value => resolve({ ok: true, json: () => ({ result: { _tag: "Ok", value } }) }),
      offline: () => reject(new Error("offline"))
    });
  });
  let stream;
  window.EventSource = class extends window.EventTarget {
    constructor() { super(); stream = this; }
    close() {}
  };
  window.eval(read("app.js"));
  const find = selector => window.document.querySelector(selector);
  return {
    requests, find,
    change: () => stream.dispatchEvent(new window.Event("change")),
    edit(selector, value) {
      const field = find(selector);
      field.value = value;
      field.dispatchEvent(new window.Event("input", { bubbles: true }));
    },
    next(method) {
      const call = requests.shift();
      assert.equal(call?.url, "/_aether/rpc/Notes/" + method);
      return call;
    }
  };
}

test("a late save preserves newer text and a second click cannot submit twice", async t => {
  const { next, find, edit, requests } = openNotes(t);
  next("list").ok([]);
  await flush();
  const save = () => find("button").click();
  edit("input", "   ");
  save();
  await flush();
  assert.match(find(".ae-banner").textContent, /Escribe un título/);
  assert.equal(requests.length, 0);
  edit("input", "Primera");
  save();
  save();
  await flush();
  assert.equal(find("button").disabled, true);
  const create = next("create");
  assert.deepEqual(create.args, ["Primera", ""]);
  assert.equal(requests.length, 0);
  edit("textarea", "Texto nuevo");
  create.ok({ id: "n1", title: "Primera", body: "", done: false });
  await flush();
  next("list").ok([{ id: "n1", title: "Primera", body: "", done: false }]);
  await flush();
  assert.equal(find("button").disabled, false);
  assert.equal(find("textarea").value, "Texto nuevo");
  assert.match(find("#app").textContent, /Primera/);
});

test("an offline save shows one warning and retrying the list never resubmits a draft", async t => {
  const { next, find, edit, requests } = openNotes(t);
  next("list").offline();
  await flush();
  edit("input", "Borrador");
  find("button").click();
  next("create").offline();
  await flush();
  assert.equal(find("#app").querySelectorAll(".ae-banner").length, 1);
  assert.match(find(".ae-banner").textContent, /No se confirmó/);
  find("button.ae-btn-secondary").click();
  next("list").ok([]);
  await flush();
  assert.equal(find("input").value, "Borrador");
  assert.equal(find("button.ae-btn-secondary"), null);
  assert.equal(requests.length, 0);
});

test("a live change during a pending list read schedules a fresh read", async t => {
  const { next, find, edit, change, requests } = openNotes(t);
  const first = next("list");
  edit("input", "Pendiente");
  change();
  // Allow the web runtime to debounce the event before releasing the first read.
  await new Promise(resolve => setTimeout(resolve, 120));
  assert.equal(requests.length, 0);
  first.ok([]);
  await flush();
  next("list").ok([{ id: "n2", title: "Desde el móvil", body: "", done: false }]);
  await flush();
  assert.match(find("#app").textContent, /Desde el móvil/);
  assert.equal(find("input").value, "Pendiente");
  assert.equal(requests.length, 0);
});
