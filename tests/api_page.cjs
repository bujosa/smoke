// The page at /_smoke/docs, opened in a simulated browser document against each
// server that has one: Node.js, a native binary and an edge worker.
const assert = require("node:assert/strict");
const { execFileSync, spawn } = require("node:child_process");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const { JSDOM } = require("jsdom");

const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");
const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "smoke-api-page-"));
test.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
fs.writeFileSync(path.join(cwd, "app.smoke"), `
enum Size { Small, Large }
model Cup { id: String name: String where name.len() > 0 size: Size = Size.Small }

service Cups {
  @get "/api/cups"
  @cache 30
  @rate_limit 120
  fn list(q: String = "") -> Result<List<String>, String> { ok(["Red " + q]) }

  @get "/api/cups/:id"
  fn by_id(id: String) -> Result<String, String> {
    if id == "a b" { ok("<b>Blue</b>") } else { err("No cup " + id) }
  }

  @post "/api/cups"
  fn add(name: String, size: Size, count: Int) -> Result<String, String> { ok("{count} {name}") }

  @delete "/api/cups/:id"
  fn remove(id: String) -> Result<String, String> uses [auth.user] {
    ok("{auth.user.id} removed {id}")
  }
}
`);
const build = target => execFileSync(compiler,
  ["build", "app.smoke", "--target", target, "--out", path.join(cwd, target)], { cwd, encoding: "utf8" });

async function start(t, command, args) {
  const probe = net.createServer().listen(0, "127.0.0.1");
  await new Promise(resolve => probe.once("listening", resolve));
  const { port } = probe.address();
  await new Promise(resolve => probe.close(resolve));
  const child = spawn(command, args, { cwd, stdio: "ignore", env: { ...process.env, PORT: String(port), SMOKE_AUTH_SECRET: "a".repeat(32) } });
  t.after(() => child.kill());
  const base = `http://127.0.0.1:${port}`;
  for (let i = 0; i < 200; i++) {
    if (await fetch(base + "/_smoke/health").then(r => r.ok, () => false)) return (url, init) => fetch(base + url, init);
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw Error("The server did not start");
}

async function until(check) {
  for (let i = 0; i < 200; i++) {
    const found = check();
    if (found) return found;
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  throw Error("Timed out");
}

async function useThePage(t, request) {
  const reply = await request("/_smoke/docs");
  assert.equal(reply.status, 200);
  assert.match(reply.headers.get("content-type"), /^text\/html/);
  const html = await reply.text();
  assert.match(html, /<title>Smoke API<\/title>/);
  assert.doesNotMatch(html, /[Aa]ether(?!-)/);
  const { window } = new JSDOM(html, {
    url: "http://localhost/_smoke/docs", runScripts: "dangerously",
    beforeParse(window) {
      window.fetch = (url, init) => {
        const { pathname, search } = new URL(url, window.location);
        return request(pathname + search, init);
      };
    },
  });
  t.after(() => window.close());
  const { document } = window;
  await until(() => document.querySelector(".group"));
  assert.equal(document.querySelector("h1").textContent, "Cups API");
  const routes = [...document.querySelectorAll("section details")];
  const names = routes.map(r => r.querySelector(".method").textContent + " " + r.querySelector(".path").textContent);
  assert.deepEqual(names.sort(), ["DELETE /api/cups/{id}", "GET /api/cups", "GET /api/cups/{id}", "POST /api/cups"]);
  const find = name => routes.find(r => r.querySelector("summary").textContent.startsWith(name));
  const send = async (box, values = {}) => {
    for (const [label, value] of Object.entries(values)) {
      [...box.querySelectorAll("label")].find(l => l.textContent.startsWith(label)).querySelector("input,textarea").value = value;
    }
    box.querySelector("form").dispatchEvent(new window.Event("submit", { cancelable: true }));
    await until(() => !box.querySelector("button").disabled);
    return { line: box.querySelector("output p"), text: box.querySelector("output pre")?.textContent };
  };

  const list = find("GET/api/cups" + "cached");
  assert.equal(list.querySelector(".notes").textContent, "cached 30 s, 120 a minute");
  let answer = await send(list, { q: "tea & milk" });
  assert.match(answer.line.textContent, /^200 .*not cached yet$/);
  assert.deepEqual(JSON.parse(answer.text), ["Red tea & milk"]);
  answer = await send(list);
  assert.match(answer.line.textContent, /^200 .*from the cache$/);

  // An id is one part of the address, and an answer is shown as text.
  const one = find("GET/api/cups/{id}");
  answer = await send(one, { id: "a b" });
  assert.equal(answer.text, '"<b>Blue</b>"');
  assert.equal(document.querySelector("output b"), null);
  answer = await send(one, { id: "zz" });
  assert.equal(answer.line.className, "bad");
  assert.match(answer.text, /No cup zz/);

  // The body starts with every field of the route.
  const add = find("POST");
  assert.deepEqual(JSON.parse(add.querySelector("textarea").value), { name: "", size: "Small", count: 0 });
  answer = await send(add, { Body: '{"name":"tea","size":"Large","count":2}' });
  assert.equal(answer.text, '"2 tea"');

  const remove = find("DELETE");
  assert.equal(remove.querySelector(".notes").textContent, "needs a session");
  answer = await send(remove, { id: "1" });
  assert.match(answer.line.textContent, /^401/);

  const calls = document.querySelector(".group");
  assert.equal(calls.open, false);
  assert.equal(calls.querySelectorAll("details").length, 4);
}

test("the API page works on the JavaScript server", async t => {
  build("server");
  await useThePage(t, await start(t, process.execPath, [path.join(cwd, "server/server/server.mjs")]));
});

test("the API page works in a native binary", { skip: process.platform === "win32" }, async t => {
  build("c");
  await useThePage(t, await start(t, path.join(cwd, "c/c/main"), []));
});

test("the API page works in an edge worker", async t => {
  build("edge");
  const { default: worker } = await import(pathToFileURL(path.join(cwd, "edge/edge/worker.mjs")));
  await useThePage(t, (url, init) => worker.fetch(new Request("http://localhost" + url, init), { SMOKE_AUTH_SECRET: "a".repeat(32) }, {}));
});
