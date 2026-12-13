// Exercise the generated server over HTTP. Each invocation has a fresh database.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const runtime = process.execPath;
const database = resolve("local.db");
const children = new Set();
const statsPath = "/_aether/queues";
async function stop(child) {
  if (child.exitCode === null && !child.signalCode) {
    const exit = once(child, "exit");
    child.kill("SIGTERM");
    await exit;
  }
  children.delete(child);
}

async function start() {
  const child = spawn(runtime, ["dist/server/server.mjs"], {
    // Loopback only: another local program may hold the same port number on 127.0.0.1.
    env: { PORT: "0", ORKALIO_HOST: "127.0.0.1", AETHER_DB_PATH: database, AETHER_DISABLE_JOBS: "1", PATH: process.env.PATH },
    stdio: ["ignore", "pipe", "inherit"],
  });
  children.add(child);
  const port = await new Promise((resolvePort, reject) => {
    const timeout = setTimeout(() => reject(new Error("server startup timed out")), 15000);
    let output = "";
    child.stdout.on("data", chunk => {
      output += chunk;
      const match = output.match(/server running at http:\/\/localhost:(\d+)/);
      if (match) {
        clearTimeout(timeout);
        resolvePort(Number(match[1]));
      }
    });
    child.once("error", reject);
    child.once("exit", code => {
      clearTimeout(timeout);
      reject(new Error("server exited with " + code));
    });
  });
  return { stop: () => stop(child), send: (route, data) =>
    request(fetch, "http://127.0.0.1:" + port + route, data) };
}

async function request(send, url, data) {
  const req = new Request(url, data === undefined ? {} : {
    method: "POST", body: JSON.stringify(data), headers: { "Content-Type": "application/json" },
  });
  const response = await send(req);
  assert.equal(response.status, 200, url);
  return response.json();
}

try {
  const first = await start();
  const job = await first.send("/enqueue", { value: "fail" });
  const successful = await first.send("/enqueue", { value: "once" });
  const before = await first.send(statsPath);
  assert.equal(before.storage, "sqlite");
  assert.equal(before.pending, 2);
  assert.equal(JSON.stringify(before).includes(successful), false);
  await first.stop();

  const a = await start();
  const b = await start();
  const runs = await Promise.all([a.send("/drain", {}), b.send("/drain", {})]);
  assert.equal(runs[0] + runs[1], 2);
  assert.equal(await a.send("/retry", { id: successful }), false);
  assert.equal((await a.send(statsPath)).dead, 1);
  const results = (await b.send("/events")).map(e => e.value).sort();
  assert.deepEqual(results, ["fail", "fail", "once"]);
  await a.stop();
  await b.stop();

  const c = await start();
  const after = await c.send(statsPath);
  assert.equal(after.completed, 1);
  assert.equal(after.dead, 1);
  assert.equal(await c.send("/retry", { id: job }), true);
  assert.equal(await c.send("/retry", { id: job }), false);
  assert.equal(await c.send("/drain", {}), 1);
  assert.equal((await c.send("/events")).length, 5);

  // Reproduce an interrupted consumer in this fixture without sleeping through a lease.
  const orphan = await c.send("/enqueue", { value: "recovered" });
  const SQLite = typeof Bun !== "undefined" ? (await import("bun:sqlite")).Database
    : (await import("node:sqlite")).DatabaseSync;
  const fixture = new SQLite(database);
  try {
    const lease = fixture.prepare(`UPDATE "orkalio:jobs" SET status='running', owner='previous', lease_until=? WHERE id=?`);
    lease.run(Date.now() + 60000, orphan);
    assert.equal(await c.send("/drain", {}), 0);
    lease.run(Date.now() - 1, orphan);
    assert.equal(await c.send("/drain", {}), 1);
    assert.equal((await c.send(statsPath)).completed, 2);
    assert.equal((await c.send("/events")).filter(e => e.value === "recovered").length, 1);
    assert.equal(await c.send("/drain", {}), 0);
  } finally {
    fixture.close();
  }
  await c.stop();

  const edge = (await import(pathToFileURL(resolve("dist/edge/worker.mjs")).href)).default;
  const send = (route, data) => request(r => edge.fetch(r, {}), "http://example.test" + route, data);
  const edgeJob = await send("/enqueue", { value: "fail" });
  assert.equal(await send("/drain", {}), 1);
  assert.equal((await send("/events")).length, 2);
  assert.equal(await send("/retry", { id: edgeJob }), true);
  assert.equal(await send("/retry", { id: edgeJob }), false);
} finally {
  await Promise.all([...children].map(stop));
}
