// The real HTTP, RPC and SSE server and a simulated browser document.
const assert = require("node:assert/strict");
const { execFileSync, spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createInterface } = require("node:readline");
const { pathToFileURL } = require("node:url");
const test = require("node:test");
const { setTimeout: delay } = require("node:timers/promises");
const { JSDOM } = require("jsdom");

const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");

async function start(cwd, env = {}, expectedDriver = env.AETHER_DB_DRIVER || "sqlite") {
  const child = spawn(process.execPath, ["dist/server/server.mjs"], {
    // Loopback only: another local program may hold the same port number on 127.0.0.1.
    cwd, env: { PORT: "0", ORKALIO_HOST: "127.0.0.1", AETHER_DB_PATH: path.join(cwd, "app.db"), ...env },
    stdio: ["ignore", "pipe", "inherit"],
  });
  const timer = setTimeout(() => child.kill(), 10000);
  try {
    for await (const line of createInterface({ input: child.stdout })) {
      const base = line.match(/http:\/\/localhost:\d+/)?.[0]?.replace("localhost", "127.0.0.1");
      if (!base) continue;
      assert.ok(line.includes("db=" + expectedDriver), line);
      return {
        base,
        async stop() {
          if (child.exitCode !== null || child.signalCode !== null) return;
          const done = once(child, "exit");
          child.kill();
          await done;
        },
      };
    }
    assert.fail("The compiled server did not start");
  } catch (err) {
    child.kill();
    throw err;
  } finally {
    clearTimeout(timer);
  }
}

async function waitFor(check) {
  for (let n = 0; n < 150; n++) {
    if (check()) return;
    await delay(20);
  }
  assert.fail("Timed out waiting for " + check);
}

test("route specificity, decoding and REST contracts agree across generated targets", async (t) => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-routes-"));
  fs.writeFileSync(path.join(cwd, "app.oki"), `
model Note { body: String }
api Note { crud }
service Catalog {
  @post "/api/webhook"
  fn webhook(body: String) -> String { body }
  @post "/api/two"
  fn two(title: String, body: String) -> String { "{title}-{body}" }
  @get "/api/items/:id"
  fn detail(id: String) -> String { "item-{id}" }
  @get "/api/items/new"
  fn new_item() -> String { "new" }
  @get "/api/:section/info"
  fn general(section: String) -> String { section }
  @get "/api/filter"
  fn filter_items(term: String, limit: Int, visible: Bool, tag: Option<String>) -> String {
    let label = tag.unwrap_or("all")
    "{term}-{limit}-{visible}-{label}"
  }
  @get "/api/maybe/:id"
  fn maybe(id: String) -> Option<String> {
    if id == "missing" { return none }
    some(id)
  }
  @post "/api/items"
  fn add(count: Int) -> Int { count }
}
view Detail(id: String) { render { Heading("item-{id}") } }
view Form() { render { Heading("new") } }
route "/items/:id" -> Detail
route "/items/new" -> Form
`);
  let server;
  t.after(async () => {
    await server?.stop();
    fs.rmSync(cwd, { recursive: true, force: true });
  });
  for (const target of ["all", "edge"]) {
    execFileSync(compiler, ["build", "app.oki", "--strict", "--minify", "--target", target], {cwd});
  }
  server = await start(cwd, {}, "none");
  const {default: edge} = await import(pathToFileURL(path.join(cwd, "dist/edge/worker.mjs")));
  for (const request of [req => fetch(req), req => edge.fetch(req)]) {
    const check = async (endpoint, status, value, init) => {
      const res = await request(new Request(server.base + endpoint, init));
      assert.equal(res.status, status, endpoint);
      assert.match(res.headers.get("content-type"), /application\/json/);
      const data = await res.json();
      if (status < 400) assert.deepEqual(data, value);
      else assert.equal(typeof data.error, "string");
      return res;
    };
    const json = {method: "POST", body: JSON.stringify({body: "café"})};
    await check("/api/webhook", 200, json.body, json);
    await check("/api/two", 200, "A-café", {...json, body: JSON.stringify({title:"A", body:"café"})});
    const created = await request(new Request(server.base + "/api/notes", json));
    assert.equal(created.status, 200);
    const note = await created.json();
    assert.equal(note.body, "café");
    await check("/api/notes/" + note.id, 200, {...note, body:"otro"}, {method:"PUT", body:'{"body":"otro"}'});
    await check("/api/notes", 400, null, {method:"POST", body:"plain"});
    await check("/api/items/new/?source=menu", 200, "new");
    await check("/api/items/azul%2Fmar", 200, "item-azul/mar");
    await check("/api/items/info", 200, "item-info");
    const spec = await (await request(new Request(server.base + "/_aether/openapi.json"))).json();
    const responses = spec.paths["/api/maybe/{id}"].get.responses;
    assert.equal(responses["200"].content["application/json"].schema.type, "string");
    assert.ok(responses["404"]);
    assert.ok(spec.paths["/api/notes"].post.requestBody.content["application/json"]);
    assert.ok(spec.paths["/api/webhook"].post.requestBody.content["text/plain"]);
    await check("/api/maybe/found", 200, "found");
    await check("/api/maybe/missing", 404);
    await check("/api/filter?term=tea&limit=2&visible=1", 200, "tea-2-true-all");
    await check("/api/filter?term=tea&limit=2&visible=0&tag=red", 200, "tea-2-false-red");
    for (const query of ["limit=2&visible=1", "term=a&visible=1", "term=a&limit=2&visible=maybe",
      "term=a&limit=9007199254740993&visible=1", "term=a&limit=1.5&visible=1"]) {
      await check("/api/filter?" + query, 400);
    }
    const denied = await check("/api/items/new", 405, null, {method: "DELETE"});
    assert.equal(denied.headers.get("allow"), "GET");
    for (const body of ["{", '{"count":false}']) {
      await check("/api/items", 400, null, {method: "POST", body});
    }
    await check("/api/items", 200, 4, {method: "POST", body: '{"count":4}'});
  }
  const read = file => fs.readFileSync(path.join(cwd, "dist", file), "utf8");
  const {window} = new JSDOM(read("web/index.html"), {
    url: server.base + "/items/new", runScripts: "outside-only",
  });
  t.after(() => window.close());
  window.eval(read("web/app.js"));
  assert.equal(window.document.querySelector("h1").textContent, "new");
  window.history.pushState({}, "", "/items/caf%C3%A9");
  window.dispatchEvent(new window.PopStateEvent("popstate"));
  assert.equal(window.document.querySelector("h1").textContent, "item-café");

  const native = await import("data:text/javascript;base64," + Buffer.from(read("mobile/aether-runtime.js")).toString("base64"));
  const routes = native.__ae_routeTable([{path: "/items/:id"}, {path: "/items/new"}]);
  assert.equal(native.__ae_matchRoute(routes, "/items/new/?source=x#tab").route.path, "/items/new");
  assert.equal(native.__ae_matchRoute(routes, "/items/azul%2Fmar").params.id, "azul/mar");
});

test("Edge keeps overlapping calls isolated and validates the same RPC input as the server", async (t) => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-scope-"));
  let server;
  t.after(async () => {
    await server?.stop();
    fs.rmSync(cwd, { recursive: true, force: true });
  });
  fs.writeFileSync(path.join(cwd, "app.oki"), `
service Calls {
  @post "/api/echo"
  fn echo(value: Int) -> String uses [env] {
    let lang = http.header("x-language").unwrap_or("none")
    let label = env.get("LABEL").unwrap_or("local")
    "{lang}-{label}-{value}"
  }
  fn next(value: Int) -> Result<Int, String> { ok(value + 1) }
  @post "/api/guest"
  fn guest() -> String uses [secrets] { auth.issue_token(uid(), "user") }
  @get "/api/me"
  @cache 30
  fn who() -> String uses [auth.user] { auth.user.id }
}
`);
  for (const target of ["server", "edge"]) {
    execFileSync(compiler, ["build", "app.oki", "--strict", "--minify", "--target", target], {cwd});
  }
  const {default: edge} = await import(pathToFileURL(path.join(cwd, "dist/edge/worker.mjs")));
  server = await start(cwd, {}, "none");
  const post = (endpoint, data, headers = {}) => new Request(server.base + endpoint, {
    method: "POST", headers: {"Content-Type": "application/json", ...headers}, body: JSON.stringify(data),
  });
  // The second call finishes while the first is still reading its body.
  const first = post("/api/echo", {value: 1}, {"x-language": "es"});
  let finish;
  first.text = () => new Promise(resolve => { finish = resolve; });
  const pending = edge.fetch(first, {LABEL: "a"});
  const second = await edge.fetch(post("/api/echo", {value: 2}, {"x-language": "en"}), {LABEL: "b"});
  finish('{"value":1}');
  assert.equal(await (await pending).json(), "es-a-1");
  assert.equal(await second.json(), "en-b-2");
  for (const request of [req => fetch(req), req => edge.fetch(req)]) {
    const rpc = (name, args) => request(post("/_aether/rpc/Calls/" + name, {args}));
    assert.equal((await rpc("echo", [])).status, 400);
    assert.equal((await rpc("echo", ["wrong"])).status, 400);
    const invalid = await rpc("next", [false]);
    assert.equal(invalid.status, 200);
    assert.equal((await invalid.json()).result._tag, "Err");
    assert.deepEqual((await (await rpc("next", [5])).json()).result, {_tag: "Ok", value: 6});
    assert.equal((await rpc("who", [])).status, 401);
    const guest = async () => {
      const token = await (await request(post("/api/guest", {}))).json();
      return () => request(new Request(server.base + "/api/me", {headers: {Authorization: "Bearer " + token}}));
    };
    const alice = await guest();
    const bob = await guest();
    const response = await alice();
    assert.equal(response.status, 200);
    const id = await response.json();
    assert.equal(typeof id, "string");
    assert.equal((await request(new Request(server.base + "/api/me"))).status, 401);
    const other = await bob();
    assert.equal(other.status, 200);
    assert.notEqual(await other.json(), id);
    assert.equal((await alice()).headers.get("x-aether-cache"), "HIT");
  }
});

test("simple syncs a typed checkbox with SQLite, RPC, REST and live changes", async (t) => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-simple-"));
  const cwd = path.join(temp, "demo");
  t.after(() => fs.rmSync(temp, { recursive: true, force: true }));
  execFileSync(compiler, ["new", "simple", "demo", "--es"], { cwd: temp });
  execFileSync(compiler, ["verify", "--strict", "--minify"], { cwd });
  const server = await start(cwd);
  const { base } = server;
  const { window } = new JSDOM(fs.readFileSync(path.join(cwd, "dist/web/index.html"), "utf8"), {
    runScripts: "outside-only", url: base, pretendToBeVisual: true,
  });
  const abort = new AbortController();
  const element = (selector) => window.document.querySelector(selector);
  const tasks = base + "/api/tasks";
  async function api(method, suffix = "", body, status = 200) {
    const res = await fetch(tasks + suffix, {
      method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body),
    });
    const data = await res.json();
    assert.equal(res.status, status, JSON.stringify(data));
    return data;
  }
  try {
    const spec = await (await fetch(base + "/_aether/openapi.json")).json();
    assert.ok(spec.paths["/api/tasks/{id}/done"].patch);
    const subscribed = await fetch(base + "/_aether/events?models=Task", { signal: abort.signal });
    const reader = subscribed.body.pipeThrough(new TextDecoderStream()).getReader();
    let events;
    window.EventSource = class extends window.EventTarget {
      constructor(url) {
        super();
        assert.equal(url, "/_aether/events?models=Task");
        events = this;
      }
    };
    window.AbortController = AbortController;
    window.fetch = (url, opts) => fetch(new URL(url, base), opts);
    window.eval(fs.readFileSync(path.join(cwd, "dist/web/app.js"), "utf8"));
    await waitFor(() => element("input") && events);
    events.onopen();
    const draft = element("input");
    const input = value => {
      draft.value = value;
      draft.dispatchEvent(new window.Event("input", { bubbles: true }));
    };
    input("   ");
    await delay(0);
    assert.ok(element("button").disabled);
    await api("POST", "", { title: " " }, 400);
    await api("POST", "", { title: 7 }, 400);
    input("  Estudiar  ");
    draft.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    input("El siguiente borrador");
    const checkbox = () => element('input[type="checkbox"]');
    await waitFor(() => checkbox() && !checkbox().disabled);
    const [task] = await api("GET");
    assert.deepEqual(task, { id: task.id, title: "Estudiar", done: false });
    assert.equal(draft.value, "El siguiente borrador");
    const id = "/" + task.id;
    await api("PUT", id, { title: "Nuevo título", done: false });
    checkbox().click();
    await waitFor(() => checkbox()?.checked && !checkbox().disabled);
    const edited = await api("GET", id);
    assert.deepEqual(edited, { id: task.id, title: "Nuevo título", done: true });
    assert.deepEqual(await api("PATCH", id + "/done", { done: true }), edited);
    await api("PATCH", id + "/done", { done: 1 }, 400);

    await api("POST", "", { title: "Otra pantalla" });
    let data = "";
    const timeout = setTimeout(() => abort.abort(), 5000);
    try {
      while (!data.includes("event: change\n")) {
        const chunk = await reader.read();
        assert.ok(!chunk.done);
        data += chunk.value;
      }
    } finally {
      clearTimeout(timeout);
    }
    assert.match(data, /"models":\["Task"\]/);
    const previous = events;
    previous.onerror();
    await waitFor(() => events !== previous);
    events.onopen();
    await waitFor(() => window.document.body.textContent.includes("Otra pantalla"));
    await api("DELETE", id);
    await api("GET", id, undefined, 404);
  } finally {
    abort.abort();
    window.close();
    await server.stop();
  }
  const restarted = await start(cwd);
  try {
    const rows = await (await fetch(restarted.base + "/api/tasks")).json();
    assert.deepEqual(rows.map(t => t.title), ["Otra pantalla"]);
  } finally {
    await restarted.stop();
  }
});

function example(t, name) {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-example-"));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  execFileSync(compiler, ["verify", path.resolve("examples", name + ".oki"), "--strict", "--minify"], { cwd });
  return cwd;
}

function openPage(t, cwd, url) {
  const { window } = new JSDOM(fs.readFileSync(path.join(cwd, "dist/web/index.html"), "utf8"), {
    runScripts: "outside-only", url, pretendToBeVisual: true,
  });
  t.after(() => window.close());
  window.AbortController = AbortController;
  window.fetch = (path, opts) => fetch(new URL(path, url), opts);
  window.eval(fs.readFileSync(path.join(cwd, "dist/web/app.js"), "utf8"));
  return {
    window,
    button: label => [...window.document.querySelectorAll("button")].find(b => b.textContent === label),
    text: () => window.document.body.textContent,
  };
}

test("a hold, Shift+Enter or a short click invokes just its own action", async t => {
  const cwd = example(t, "panel");
  const { window, button, text } = openPage(t, cwd, "http://localhost/");
  const emit = (kind, detail = 1) => button("Añadir gasto").dispatchEvent(
    new window.MouseEvent(kind, { bubbles: true, button: 0, detail }));
  assert.ok(window.document.querySelector(".ae-motion").getAttribute("style").includes("ae-motion-bounce"));
  emit("pointerdown");
  emit("pointercancel");
  await delay(550);
  assert.ok(button("Ver detalle"));
  emit("pointerdown");
  await waitFor(() => button("Ocultar detalle"));
  emit("pointerup");
  emit("click");
  await delay(0);
  assert.ok(!text().includes("Escribe el concepto"));
  button("Añadir gasto").dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", shiftKey: true }));
  await waitFor(() => button("Ver detalle"));
  button("Añadir gasto").click();
  await waitFor(() => text().includes("Escribe el concepto"));
});

test("guest sessions can book and simulate payment without exposing the admin panel", async t => {
  const cwd = example(t, "reservas");
  const server = await start(cwd);
  t.after(() => server.stop());
  const { button, text } = openPage(t, cwd, server.base);
  const denied = await fetch(server.base + "/api/resumen");
  assert.equal(denied.status, 401);
  button("Entrar como visitante").click();
  await waitFor(() => button("Reservar"));
  button("Reservar").click();
  await waitFor(() => button("Simular pago") && !button("Simular pago").disabled);
  button("Simular pago").click();
  await waitFor(() => text().includes("Confirmado"));
  assert.ok(!text().includes("Reservas de hoy"));
  button("Salir").click();
  await waitFor(() => button("Entrar como visitante"));
  button("Entrar como visitante").click();
  await waitFor(() => text().includes("Ocupado"));
  assert.ok(!text().includes("Confirmado"));
});

test("admin access is opt-in and the dashboard shows confirmed slots only once", async t => {
  const cwd = example(t, "reservas");
  const key = require("node:crypto").randomUUID();
  const server = await start(cwd, { ORKALIO_DEMO_ADMIN: key });
  try {
    const rpc = async (method, args) => {
      const res = await fetch(server.base + "/_aether/rpc/Agenda/" + method, {
        method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ args }),
      });
      return (await res.json()).result;
    };
    assert.equal((await rpc("gestionar", [""]))._tag, "Err");
    const guest = await rpc("entrar", []);
    const headers = { Authorization: "Bearer " + guest.value };
    assert.equal((await fetch(server.base + "/api/resumen", { headers })).status, 403);
    const slot = server.base + "/api/turnos/09%3A00";
    for (const url of [slot, slot + "/simulacion", slot + "/simulacion"]) {
      assert.equal((await fetch(url, { method: "PUT", headers })).status, 200);
    }
    const { button, window, text } = openPage(t, cwd, server.base);
    const details = window.document.querySelector("summary");
    if (details) details.click();
    const field = window.document.querySelector("input[type=password]");
    assert.ok(field);
    field.value = key;
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
    button("Abrir panel").click();
    await waitFor(() => text().includes("Reservas de hoy"));
    const admin = await rpc("gestionar", [key]);
    const data = await fetch(server.base + "/api/resumen", { headers: { Authorization: "Bearer " + admin.value } });
    assert.deepEqual(await data.json(), { ocupados: 1, cobrados: 1 });
  } finally {
    await server.stop();
  }
});

test("conditional form siblings preserve the focused control, caret and optimistic rollback", async t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-focus-"));
  t.after(() => fs.rmSync(cwd, {recursive: true, force: true}));
  fs.writeFileSync(path.join(cwd, "app.oki"), `
fn failed() -> Result<Int, String> { err("try again") }
view Form() {
  state name: String = ""
  state count: Int = 0
  state attempts: Int = 0
  fn change() -> Result<Int, String> {
    optimistic {
      count = count + 10
      let value = failed()?
      ok(value)
    }
  }
  fn submit() {
    let result = change()
    if result.is_err() { attempts = attempts + 1 }
  }
  render {
    Column {
      if name.len() > 0 { Text("Hola, {name}") }
      Input(value: bind name, label: "Nombre")
      Text("count {count}, attempts {attempts}")
      Button(label: "Submit", on_click: submit)
    }
  }
}
route "/" -> Form
`);
  execFileSync(compiler, ["build", "--strict", "--minify", "--target", "web"], {cwd});
  const {window, text, button} = openPage(t, cwd, "http://localhost/");
  const input = window.document.querySelector("input");
  input.focus();
  for (const value of ["Luz", "", "Sol"]) {
    input.value = value;
    const pos = value ? 1 : 0;
    input.setSelectionRange(pos, pos);
    input.dispatchEvent(new window.Event("input", {bubbles:true}));
    await waitFor(() => value ? text().includes("Hola, " + value) : !text().includes("Hola, "));
    assert.equal(window.document.activeElement, input);
    assert.equal(input.selectionStart, pos);
  }
  button("Submit").click();
  await waitFor(() => text().includes("attempts 1"));
  assert.ok(text().includes("count 0"), text());
});

test("model constraints protect copies and persisted changes on SQLite, JSON and Edge", async t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-stock-"));
  t.after(() => fs.rmSync(cwd, {recursive: true, force: true}));
  fs.writeFileSync(path.join(cwd, "app.oki"), `
model Product {
  id: String
  @unique name: String where len(name) >= 1
  stock: Int where stock >= 0
}
service Inventory {
  @post "/products"
  fn add(name: String) -> Product uses [db.write] {
    let p = Product(id: uid(), name: name, stock: 1)
    db.insert("Product", p)
    p
  }
  @get "/products/:id"
  fn get_one(id: String) -> Option<Product> uses [db.read] { db.find("Product", id) }
  @patch "/products/:id"
  fn change(id: String, stock: Int) -> Option<Product> uses [db.write] {
    db.patch("Product", id, stock: stock)
  }
  fn copy(id: String, name: String) -> Product uses [db.read] {
    let p = db.find("Product", id).unwrap()
    p.with(name: name)
  }
}
`);
  for (const target of ["server", "edge"]) {
    execFileSync(compiler, ["build", "--strict", "--minify", "--target", target], {cwd});
  }
  const {default: edge} = await import(pathToFileURL(path.join(cwd, "dist/edge/worker.mjs")));
  for (const driver of ["sqlite", "json", "edge"]) {
    const server = driver === "edge" ? null : await start(cwd, {
      AETHER_DB_DRIVER: driver, AETHER_DB_PATH: path.join(cwd, driver + ".db"),
    });
    try {
      const check = async (method, url, data, status) => {
        const req = new Request((server?.base ?? "http://edge.local") + url, {
          method, headers: {"content-type":"application/json"}, body: JSON.stringify(data),
        });
        const res = await (server ? fetch(req) : edge.fetch(req));
        const body = await res.json();
        assert.equal(res.status, status, driver + " " + url + " " + JSON.stringify(body));
        if (status === 400) assert.match(body.error, /Product\.(stock|name)/);
        if (status === 409) assert.doesNotMatch(body.error, /INSERT|SQLITE|café/);
        return body;
      };
      await check("POST", "/products", {name:""}, 400);
      const p = await check("POST", "/products", {name:"café"}, 200);
      await check("POST", "/products", {name:"café"}, 409);
      await check("POST", "/_aether/rpc/Inventory/copy", {args:[p.id, ""]}, 400);
      const copy = await check("POST", "/_aether/rpc/Inventory/copy", {args:[p.id, "tea"]}, 200);
      assert.equal(copy.result.name, "tea");
      const url = "/products/" + p.id;
      await check("PATCH", url, {stock:-1}, 400);
      await check("POST", "/_aether/rpc/Inventory/change", {args:[p.id, -1]}, 400);
      assert.deepEqual(await check("GET", url, undefined, 200), p);
      assert.deepEqual(await check("PATCH", url, {stock:0}, 200), {...p, stock:0});
    } finally {
      await server?.stop();
    }
  }
});
