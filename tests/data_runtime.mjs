import { strict as assert } from "node:assert";
import { setTimeout as delay } from "node:timers/promises";
import { pg_rows, cache_get, cache_put, cache_remove, enviar, reservar, confirmar, reintentar } from "./datos.mjs";

const text = "L'été, café 🌿";
assert.deepEqual(JSON.parse(await pg_rows("SELECT $1::text AS texto", [text])), [{ texto: text }]);
await assert.rejects(pg_rows("SELECT 1 / 0", []), /22012/);
assert.equal(await cache_get("saludo"), null);
assert.equal(await cache_put("saludo", text, 1), true);
assert.equal(await cache_get("saludo"), text);
assert.throws(() => cache_put("saludo", text, 0), /TTL/);
assert.equal(await enviar("uno", text), true);
assert.equal(await enviar("uno", "otro"), false);
const claims = (await Promise.all(Array.from({length: 8}, () => reservar(1)))).filter(Boolean);
assert.equal(claims.length, 1);
const [first] = claims;
assert.equal(first.carga, text);
assert.equal(first.intento, 1);
await delay(1100);
assert.equal(await cache_get("saludo"), null);
assert.equal(await cache_remove("saludo"), false);
const second = await reservar(10);
assert.equal(second.intento, 2);
assert.equal(await confirmar("uno", first.reserva), false);
assert.equal(await confirmar("uno", second.reserva), true);
assert.equal(await confirmar("uno", second.reserva), false);
assert.equal(await reservar(10), null);
assert.equal(await enviar("dos", text), true);
for (let i = 1; i <= 3; i++) {
  const job = await reservar(10);
  assert.equal(job.intento, i);
  assert.equal(await reintentar(job.clave, job.reserva), true);
}
assert.equal(await reservar(10), null);
assert.deepEqual(JSON.parse(await pg_rows("SELECT estado FROM orkalio_trabajos WHERE clave = $1", ["dos"])), [{ estado: "agotado" }]);
console.log("PostgreSQL, Redis, lease expiry, stale acknowledgements, retries and dead letters passed");
