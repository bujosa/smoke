// The same service answers the same on Node.js and as a C11 binary: right and wrong
// values, bodies that are not JSON, missing fields, other methods and unknown paths.
//
//   node --test tests/same_services.mjs                              what CI runs
//   SAME_COUNT=500 SAME_SEED=100 node --test tests/same_services.mjs  a long search
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { Expressions } from "./same/expressions.mjs";
import { Random, times } from "./same/random.mjs";
import { compiler, each } from "./same/targets.mjs";

const count = Number(process.env.SAME_COUNT ?? 12), seed = Number(process.env.SAME_SEED ?? 1);
const PLAIN = ["Int", "Float", "Bool", "String"];
const SENT = [...PLAIN, "List<Int>", "P", "Q", "U", "Option<Int>", "List<P>", "List<String>", "List<Float>"];

function value(type, r) {
  switch (type) {
    case "Int": return r.pick([0, 1, -3, 7, 1000, 65536]);
    case "Float": return r.pick([0.5, 1, -2.25, 1e3, 0.1]);
    case "Bool": return r.chance(0.5);
    case "String": return r.pick(["", "a", "ñandú 🎉", 'q"\\\n', "x y"]);
    case "U": return r.pick(["Red", "Blue"]);
    case "P": return { x: value("Int", r), y: value("Float", r), s: value("String", r) };
    case "Q": return { p: value("P", r), tags: value("List<String>", r), o: value("Option<Int>", r) };
    case "Option<Int>": return r.pick([null, 4]);
    default: return times(r.int(0, 3), () => value(type.slice(5, -1), r));
  }
}
const wrong = r => r.pick([null, "text", 1.5, [], {}, true, "12", -1, 1e30]);
const RAW = ["", "  ", "{", '{"a0":1,}', "[1,]", "nul", '{"a0":01}', '{"a0":"\\u0041\\ud83c\\udf89\\n"}', '{"\\u0061\\u0030":1}',
  '{"a0":1,"a0":2}', '"x', '{"a0":1} x', '{"a0":"a\tb"}', "\0", '{"a0":-}', '{"a0":1.}', '{"a0":"\\x"}', Buffer.from('{"a0":"\xff"}', "latin1")];
const TEXTS = ["%zz", "%ff", "%C3", "+", "%20", "%41", "0x1F", "1e3", "-0", "%20TRUE%20", "1_0", "9007199254740993", "%"];

/** A service for each random function whose values can come in a request. */
function services(id) {
  const program = new Expressions(id, 2), routes = [];
  let source = program.library();
  program.functions.forEach(({ name, params, returns }, index) => {
    if (!params.every(type => SENT.includes(type))) return;
    const list = params.map((type, i) => `a${i}: ${type}`).join(", ");
    const call = `${name}(${params.map((_, i) => `a${i}`).join(", ")})`, verb = ["post", "put", "patch"][index % 3];
    source += `service S${index} {\n  @${verb} "/m${index}"\n  fn m${index}(${list}) -> ${returns} {\n    ${call}\n  }\n`;
    routes.push({ params, path: `/m${index}`, method: verb.toUpperCase(), rpc: `/_smoke/rpc/S${index}/m${index}` });
    if (params.length < 4 && params.every(type => PLAIN.includes(type))) {
      source += `  @get "/g${index}/:a0"\n  fn g${index}(${list}) -> ${returns} {\n    ${call}\n  }\n`;
      routes.push({ params, path: `/g${index}/`, method: "GET" });
    }
    source += "}\n";
  });
  return { source, routes };
}

function* requests(routes, r) {
  const json = { "content-type": "application/json" };
  const send = (path, method, body) => ({ path, method, headers: json, body: body === undefined ? undefined : JSON.stringify(body) });
  for (const { params, path, method, rpc } of routes) {
    if (method === "GET") {
      for (let turn = 0; turn < 14; turn++) {
        const text = type => r.chance(0.3) ? r.pick(TEXTS) : encodeURIComponent(turn % 3 ? value(type, r) : JSON.stringify(wrong(r)));
        const query = params.slice(1).flatMap((type, i) => r.chance(0.92) ? [`a${i + 1}=${text(type)}`] : []).join("&");
        yield send(`${path}${text(params[0]) || "x"}${query && "?"}${query}`, method);
      }
      continue;
    }
    // One parameter that is not a plain value is the whole body.
    const whole = params.length === 1 && ![...PLAIN, "Option<Int>"].includes(params[0]);
    for (let turn = 0; turn < 10; turn++) {
      const values = params.map(type => value(type, r));
      if (turn >= 6 && values.length) values[r.int(0, values.length - 1)] = wrong(r);
      let fields = values.map((item, i) => [`a${i}`, item]);
      if (turn === 5) fields = fields.slice(1);
      if (turn === 4) fields = [["extra", [1, { a: null }]], ...fields.reverse()];
      yield send(path, method, whole && !(params[0] === "U" && turn % 2) ? values[0] : Object.fromEntries(fields));
      yield send(rpc, "POST", { args: turn === 5 ? values.slice(1) : values });
    }
    for (const raw of RAW) {
      yield { path, method, headers: json, body: raw };
      yield { path: rpc, method: "POST", headers: json, body: typeof raw === "string" ? raw.replaceAll('"a0":', '"args":') : raw };
    }
    yield send(path, "DELETE");
    yield { ...send(rpc, "POST", { args: [] }), headers: { "content-type": "text/plain" } };
  }
  yield send("/nope", "POST", {});
  yield send("/_smoke/rpc/A/b", "POST", { args: [] });
  yield send("/_smoke/rpc/A/b", "GET");
}

async function start(command, args, cwd) {
  const probe = createServer().listen(0, "127.0.0.1");
  await new Promise(done => probe.once("listening", done));
  const { port } = probe.address();
  await new Promise(done => probe.close(done));
  const child = spawn(command, args, { cwd, stdio: "ignore", env: { PATH: process.env.PATH, PORT: String(port), SMOKE_AUTH_SECRET: "a".repeat(32) } });
  for (let turn = 0; turn < 400; turn++) {
    if (await fetch(`http://127.0.0.1:${port}/_smoke/health`).then(reply => reply.ok, () => false)) break;
    assert.equal(child.exitCode, null, `${command} stopped before it answered`);
    await new Promise(done => setTimeout(done, 25));
  }
  return {
    ask: async ({ path, ...init }) => {
      const reply = await fetch(`http://127.0.0.1:${port}${path}`, { ...init, signal: AbortSignal.timeout(10000) });
      return `${reply.status} ${await reply.text()}`;
    },
    stop: () => new Promise(done => { child.once("exit", done); child.kill("SIGKILL"); }),
  };
}

test("random services answer the same on Node.js and in C11", async t => {
  let compared = 0;
  await each(times(count, index => seed + index), async id => {
    const { source, routes } = services(id);
    if (!routes.length) return;
    const cwd = mkdtempSync(join(tmpdir(), "smoke-same-")), running = [];
    try {
      writeFileSync(join(cwd, "p.smoke"), source);
      for (const target of ["server", "c"]) execFileSync(compiler, ["build", "p.smoke", "--target", target, "--out", "."], { cwd, stdio: "pipe" });
      running.push(await start(process.execPath, ["server/server.mjs"], cwd), await start("./c/main", [], cwd));
      const [node, c] = running;
      for (const request of requests(routes, new Random(id))) {
        const [wanted, got] = await Promise.all([node.ask(request), c.ask(request)]);
        assert.equal(got, wanted, `seed ${id}: ${request.method} ${request.path} ${request.body ?? ""}\n${source}`);
        compared++;
      }
    } finally {
      await Promise.all(running.map(server => server.stop()));
      rmSync(cwd, { recursive: true, force: true });
    }
  });
  t.diagnostic(`${compared} requests compared`);
  assert.ok(compared > count * 20, "too few requests");
});
