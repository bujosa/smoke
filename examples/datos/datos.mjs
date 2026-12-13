import { randomUUID } from "node:crypto";
import pg from "pg";
import { createClient } from "redis";

// The URL is optional only for a local PostgreSQL socket. Keep credentials
// and driver exceptions out of user-facing Result values.
let pool;
async function query(text, values) {
  const connectionString = process.env.ORKALIO_POSTGRES_URL;
  if (!connectionString && !process.env.PGHOST?.startsWith("/")) {
    throw new Error("Configura ORKALIO_POSTGRES_URL o PGHOST para un socket local");
  }
  try {
    if (!pool) {
      pool = new pg.Pool({ connectionString, max: 8, allowExitOnIdle: true,
        connectionTimeoutMillis: 3000, statement_timeout: 5000 });
      pool.on("error", () => console.error("PostgreSQL lost an idle connection"));
    }
    return await pool.query({ text, values, queryMode: "extended" });
  } catch (error) {
    const code = /^[0-9A-Z]{5}$/.test(error.code) ? " (" + error.code + ")" : "";
    throw new Error("Error de PostgreSQL" + code);
  }
}

export async function pg_rows(sql, params) {
  return JSON.stringify((await query(sql, params)).rows);
}

// Short-lived connections let scripts exit immediately. The client never
// retries an ambiguous write automatically.
async function cache(operation) {
  const url = process.env.ORKALIO_REDIS_URL;
  const path = process.env.ORKALIO_REDIS_SOCKET;
  if (!url && !path) throw new Error("Configura ORKALIO_REDIS_URL u ORKALIO_REDIS_SOCKET");
  let client;
  try {
    const socket = { reconnectStrategy: false, connectTimeout: 3000 };
    client = createClient({ ...(path ? { socket: { ...socket, path } } : { url, socket }),
      disableOfflineQueue: true });
    client.on("error", () => {});
    await client.connect();
    return await operation(client);
  } catch {
    throw new Error("Error de Redis");
  } finally {
    if (client?.isOpen) client.destroy();
  }
}

export function cache_put(key, value, seconds) {
  if (!Number.isSafeInteger(seconds) || seconds < 1) throw new Error("TTL inválido");
  return cache(async c => (await c.set(key, value, { EX: seconds })) === "OK");
}
export const cache_get = key => cache(c => c.get(key));
export const cache_remove = key => cache(async c => (await c.del(key)) > 0);

export async function enviar(key, payload) {
  const result = await query(`INSERT INTO orkalio_trabajos (clave, carga) VALUES ($1, $2)
    ON CONFLICT (clave) DO NOTHING`, [key, payload]);
  return result.rowCount === 1;
}

// At-least-once delivery. Lease ownership changes on every attempt, even
// for the same worker. Expired final attempts go to the dead-letter state.
export async function reservar(seconds) {
  if (!Number.isSafeInteger(seconds) || seconds < 1 || seconds > 86400) throw new Error("Plazo inválido");
  const result = await query(`WITH expired AS (
    UPDATE orkalio_trabajos SET estado = 'agotado', reserva = NULL
    WHERE estado = 'reservado' AND disponible <= now() AND intento >= 3
  ), next_job AS (
    SELECT clave FROM orkalio_trabajos
    WHERE estado IN ('pendiente', 'reservado') AND disponible <= now() AND intento < 3
    ORDER BY creado, clave FOR UPDATE SKIP LOCKED LIMIT 1
  )
  UPDATE orkalio_trabajos j SET estado = 'reservado', intento = intento + 1,
    disponible = now() + $1::int * interval '1 second', reserva = $2
  FROM next_job WHERE j.clave = next_job.clave
  RETURNING j.clave, j.carga, j.intento, j.reserva`, [seconds, randomUUID()]);
  return result.rows[0] ?? null;
}

async function finish(key, lease, success) {
  const result = await query(`UPDATE orkalio_trabajos SET
    estado = CASE WHEN $3 THEN 'hecho' WHEN intento >= 3 THEN 'agotado' ELSE 'pendiente' END,
    disponible = now(), reserva = NULL
    WHERE clave = $1 AND reserva = $2 AND estado = 'reservado' AND disponible > now()`,
    [key, lease, success]);
  return result.rowCount === 1;
}
export const confirmar = (key, lease) => finish(key, lease, true);
export const reintentar = (key, lease) => finish(key, lease, false);
