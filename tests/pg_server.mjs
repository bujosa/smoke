import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import test from "node:test";
import pg from "pg";

test("generated PostgreSQL server, typed RPC and competing queue consumers", { timeout: 25000 }, async t => {
  assert.match(process.env.PGHOST ?? "", /^\/tmp\/orkalio-data\./);
  const pool = new pg.Pool();
  t.after(() => pool.end());
  async function start() {
    const child = spawn(process.execPath, ["dist/postgres/server.mjs"], {
      env: { ...process.env, PORT: "0", HOST: "127.0.0.1", ORKALIO_HOST: "127.0.0.1", AETHER_DISABLE_JOBS: "1" },
      stdio: ["ignore", "pipe", "inherit"]
    });
    t.after(async () => {
      if (child.exitCode == null && child.signalCode == null) {
        const done = once(child, "exit");
        child.kill();
        await done;
      }
    });
    for await (const line of createInterface({ input: child.stdout })) {
      const port = line.match(/localhost:(\d+) \(db=postgres/);
      if (!port) continue;
      return async (name, args = [], status = 200) => {
        const response = await fetch("http://127.0.0.1:" + port[1] + "/_aether/rpc/Datos/" + name, {
          method: "POST", headers: {"content-type":"application/json"}, body: JSON.stringify({args})
        });
        const body = await response.json();
        assert.equal(response.status, status, JSON.stringify(body));
        return body.result;
      };
    }
    throw new Error("Generated server did not start");
  }
  const a = await start(), b = await start();
  assert.equal(await a("abrir", [{valor: 42}]), 42);
  await a("abrir", [{valor: "42"}], 400);
  assert.equal((await a("crear", ["rollback", -1]))._tag, "Err");
  const rows = async sql => (await pool.query(sql)).rows;
  assert.deepEqual(await rows('SELECT id FROM "Entrada"'), []);
  assert.deepEqual(await rows('SELECT id FROM "orkalio:jobs"'), []);
  const results = await Promise.all([0,1,2,3,4,5].map(i => a("crear", ["O'Neil-" + i, i])));
  await b("ajustar", ["O'Neil-1", -2], 400);
  await b("crear", ["O'Neil-1", 1], 409);
  assert.deepEqual(await rows('SELECT puntos FROM "Entrada" WHERE puntos < 0'), []);

  assert.ok(results.every(r => r._tag === "Ok"));
  const list = await b("listar", [1]);
  assert.deepEqual(list.map(x => x.puntos), [5,4,3]);
  assert.deepEqual(list[0].etiquetas, ["a","b"]);
  assert.equal(list[0].nota.value, "hola");
  assert.equal((await a("buscar", ["o'neil-3"])).length, 1);
  await pool.query(`UPDATE "orkalio:jobs" SET status='running',owner='expired',
    lease_until=clock_timestamp()-interval '1 minute' WHERE payload=$1`, ["O'Neil-1"]);
  const processed = await Promise.all([a("procesar_cola"), b("procesar_cola")]);
  assert.equal(processed[0]+processed[1], 6);
  assert.equal((await b("listar", [0])).length, 1);
  const dead = await rows('SELECT id, status, attempts FROM "orkalio:jobs"');
  assert.equal(dead.length, 1);
  assert.equal(dead[0].status, "dead");
  assert.equal(dead[0].attempts, 2);
  await pool.query('UPDATE "Entrada" SET puntos=10 WHERE puntos=0');
  assert.equal(await a("reintentar", [dead[0].id]), true);
  assert.equal(await b("reintentar", [dead[0].id]), false);
  assert.equal(await b("procesar_cola"), 1);
  assert.equal(await a("borrar", [3]), 2);
  assert.deepEqual(await rows('SELECT completed::int FROM "orkalio:queue_totals"'), [{ completed: 6 }]);
});
