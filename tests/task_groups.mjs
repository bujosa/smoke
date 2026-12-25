// Exercise the generated HTTP boundary and overlapping requests on loopback.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { withLocalServer } from "../scripts/check-hello.mjs";
import { compilerPath, root } from "../scripts/local-compiler.mjs";

test("concurrent batches preserve order, validate inputs and isolate cancellation", async t => {
  const cwd = mkdtempSync(join(tmpdir(), "orkalio-batches-"));
  t.after(() => rmSync(cwd, {recursive:true, force:true}));
  execFileSync(compilerPath(), ["build", join(root, "examples/lotes.smoke"),
    "--target", "server", "--strict", "--minify", "--out", cwd]);
  await withLocalServer(cwd, async request => {
    const path = "/api/lotes";
    const spec = await (await request("/_aether/openapi.json")).json();
    const schema = spec.paths[path].post.requestBody.content["application/json"].schema;
    assert.equal(schema.type, "array");
    assert.equal(schema.items.type, "integer");
    const post = async (ids, status) => {
      const res = await request(path, {method:"POST",
        headers:{"content-type":"application/json"}, body:JSON.stringify(ids)});
      const body = await res.json();
      assert.equal(res.status, status, JSON.stringify(body));
      if (status === 200) assert.deepEqual(body, ids.map(n => "Producto " + n));
    };
    await Promise.all([
      post([3, 1, 3, 7, 6, 8, 1, 4, 6], 200),
      post([1, 0, 2], 400),
      post([], 200),
      post(["texto"], 400),
      post(Array(101).fill(1), 400),
      post(Array(100).fill(2), 200),
    ]);
  }, process.env.AETHER_TEST_RUNTIME || process.execPath);
});

test("a scoped producer replies only to its own client", async t => {
  const cwd = mkdtempSync(join(tmpdir(), "orkalio-channels-"));
  t.after(() => rmSync(cwd, {recursive:true, force:true}));
  const entry = join(cwd, "app.oki");
  writeFileSync(entry, `
service Messages {
  @get "/greet/:name"
  fn greet(name: String) -> Result<String,String> uses [server.tasks,time] {
    let messages = channel<String>(0)
    let fallback = channel<String>(0)
    let sender = spawn {
      time.wait(2)
      messages.send("Hola, {name}",1000)
    }
    spawn { fallback.receive(1000) }
    let text = parallel.select([messages,fallback],1000)?
    sender.join()?
    ok(text)
  }
}
`);
  execFileSync(compilerPath(), ["build", entry, "--target", "server", "--strict", "--minify", "--out", cwd]);
  await withLocalServer(cwd, async request => {
    await Promise.all(Array.from({length:24}, async (_,i) => {
      const response = await request("/greet/guest" + i);
      assert.equal(response.status, 200);
      assert.equal(await response.json(), "Hola, guest" + i);
    }));
  }, process.env.AETHER_TEST_RUNTIME || process.execPath);
});

test("group cancellation stops net and AI handlers while an individual deadline is recoverable", t => {
  const cwd = mkdtempSync(join(tmpdir(), "orkalio-request-cancel-"));
  t.after(() => rmSync(cwd, {recursive:true, force:true}));
  const entry = join(cwd, "app.oki");
  writeFileSync(entry, `
fn request_data() -> Result<String,String> uses [net] {
  let result = net.get("https://demo.invalid/slow")
  print("unexpected http handler")
  result
}
fn complete() -> Result<String,String> uses [ai] {
  let result = ai.complete("hello")
  print("unexpected completion handler")
  result
}
fn stream() -> Result<String,String> uses [ai] {
  let result = ai.stream("hello", on_token: (token) => print(token))
  print("unexpected streaming handler")
  result
}
fn embed() -> Result<String,String> uses [ai] {
  let result = ai.embed("hello")
  print("unexpected embedding handler")
  ok("vector")
}
fn main() uses [net,ai,server.tasks] {
  let first = parallel.race([request_data(), complete(), stream(), embed(), ok("winner")], 1000)
  print(first.unwrap())
  match net.get("https://demo.invalid/deadline", timeout_ms: 5) {
    Ok(text) => print(text)
    Err(message) => print(message)
  }
}
`);
  execFileSync(compilerPath(), ["build", entry, "--target", "console", "--strict", "--minify", "--out", cwd]);
  // Install a transport double before loading the generated module. No sockets.
  writeFileSync(join(cwd, "runner.mjs"), `
let started = 0, aborted = 0;
globalThis.fetch = (_, {signal}) => new Promise((resolve, reject) => {
  started++;
  const stop = () => {
    aborted++;
    reject(Object.assign(new Error("cancelled"), {name:"AbortError"}));
  };
  if (signal.aborted) stop();
  else signal.addEventListener("abort", stop, {once:true});
});
await import("./console/main.mjs");
console.log(started,aborted);
`);
  const out = execFileSync(process.env.AETHER_TEST_RUNTIME || process.execPath, ["runner.mjs"], {
    cwd, encoding:"utf8", timeout:5000, env:{PATH:process.env.PATH, HOME:cwd,
      AI_BASE_URL:"http://localhost", AETHER_DB_MEMORY:"1"},
  });
  assert.deepEqual(out.trim().split(/\r?\n/), ["winner","net.get timed out after 5ms","5 5"]);
});
