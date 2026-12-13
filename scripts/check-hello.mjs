// Exercise only a fresh, generated server on loopback. There is no remote URL option.
import { compilerPath, root } from "./local-compiler.mjs";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { createInterface } from "node:readline";
import { once } from "node:events";

const bin = compilerPath();
const origin = "https://demo.example";
export async function withLocalServer(cwd, task, runtime = process.execPath, options = {}) {
  const child = spawn(runtime, ["server/server.mjs"], {
    cwd, stdio: ["ignore","pipe","ignore"],
    env: { PATH: process.env.PATH, HOME: cwd, TMPDIR: cwd, AETHER_DB_MEMORY:"1",
      AETHER_DISABLE_JOBS:"1", ORKALIO_ORIGINS:origin, ...options, PORT:"0", ORKALIO_HOST:"127.0.0.1" },
  });
  const ended = once(child,"close").catch(() => {});
  const start = setTimeout(() => child.kill("SIGKILL"), 10000);
  try {
    for await (const line of createInterface({input:child.stdout})) {
      const port = line.match(/Full-stack server running at http:\/\/(?:localhost|127\.0\.0\.1):(\d+)/)?.[1];
      if (!port) continue;
      clearTimeout(start);
      const request = (path, init = {}) => fetch("http://127.0.0.1:" + port + path,
        { ...init, redirect:"error", signal: AbortSignal.timeout(5000) });
      return await task(request);
    }
    throw Error("The generated server did not start");
  } finally {
    clearTimeout(start);
    child.kill();
    const stop = setTimeout(() => child.kill("SIGKILL"),2000);
    await ended;
    clearTimeout(stop);
  }
}

async function greeting(request, headers = {}) {
  const response = await request("/hello", {headers});
  assert.equal(response.status,200);
  assert.match(response.headers.get("content-type") || "", /^application\/json\b/i);
  assert.equal(await response.json(),"Hello, world!");
  return response.headers;
}

export async function checkHello(request) {
  const headers = await greeting(request);
  assert.equal(headers.get("x-content-type-options"),"nosniff");
  assert.equal(headers.get("access-control-allow-origin"),null);
  const allowed = await greeting(request,{origin, "x-request-id":"hello-123"});
  assert.equal(allowed.get("x-request-id"),"hello-123");
  assert.equal(allowed.get("access-control-allow-origin"),origin);
  assert.match(allowed.get("vary"),/Origin/i);
  const options = await request("/hello",{method:"OPTIONS",headers:{origin}});
  assert.equal(options.status,204);
  assert.equal(options.headers.get("access-control-allow-origin"),origin);
  const denied = await request("/hello",{headers:{origin:"https://other.example"}});
  assert.equal(denied.status,403);
  assert.equal(denied.headers.get("access-control-allow-origin"),null);
  await denied.text();
  const post = await request("/hello",{method:"POST"});
  assert.equal(post.status,405);
  assert.equal(post.headers.get("allow"),"GET");
  await post.text();
  const schema = await (await request("/_aether/openapi.json")).json();
  assert.equal(schema.paths["/hello"].get.responses["200"].content["application/json"].schema.type,"string");
}

async function load(request, count, concurrency) {
  let next = 0, failures = 0;
  const latency = [];
  const start = performance.now();
  await Promise.all(Array.from({ length:concurrency },async () => {
    while (next++ < count) {
      const before = performance.now();
      try { await greeting(request); latency.push(performance.now() - before); }
      catch { failures++; }
    }
  }));
  const seconds = (performance.now() - start)/1000;
  latency.sort((a,b)=>a-b);
  const percentile = p => latency.length ? Number(latency[Math.ceil(p*latency.length)-1].toFixed(2)) : null;
  return { count, concurrency, failures, successes:latency.length, seconds:Number(seconds.toFixed(3)),
    responses_per_second:Math.round(latency.length/seconds), p50_ms:percentile(.50),
    p95_ms:percentile(.95), p99_ms:percentile(.99) };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [n="1000", c="16", runtime="node"] = process.argv.slice(2);
  const count = Number(n), concurrency = Number(c);
  assert.ok(Number.isInteger(count) && count >= 1 && count <= 100000);
  assert.ok(Number.isInteger(concurrency) && concurrency >= 1 && concurrency <= Math.min(count,128));
  assert.ok(["node","bun"].includes(runtime));
  const cwd = mkdtempSync(join(tmpdir(),"orkalio-hello-"));
  try {
    const report = JSON.parse(execFileSync(bin,["verify",join(root,"examples/hello.oki"),"--target","server",
      "--strict","--minify","--json","--out",cwd], {cwd,encoding:"utf8"}));
    assert.ok(report.ok && report.tests_passed === 1);
    await withLocalServer(cwd,async request => {
      await checkHello(request);
      // These additional checks use the service name from the bundled example.
      const cleaned = await greeting(request, {"x-request-id":"not a valid id"});
      assert.match(cleaned.get("x-request-id"),/^ae-/);
      const payload = await request("/_aether/rpc/Saludos/saludar", {
        method:"POST", headers:{"content-type":"application/json"}, body:" ".repeat(1024 * 1024 + 1)
      });
      assert.equal(payload.status,413);
      await payload.text();
      const warm = await load(request,100,Math.min(concurrency,100));
      assert.equal(warm.failures,0);
      const result = await load(request,count,concurrency);
      console.log(JSON.stringify({runtime, endpoint:"GET /hello", warmup:100, ...result}));
      assert.equal(result.failures,0);
      assert.equal(result.successes,count);
    },runtime);
  } finally { rmSync(cwd,{recursive:true,force:true}); }
}
