
// The generated server never creates tables. Apply the reviewed schema.sql first.
import pg from "pg";
const __pgUrl = process.env.SMOKE_POSTGRES_URL || process.env.ONZA_POSTGRES_URL || process.env.ORKALIO_POSTGRES_URL;
if (!__pgUrl && !process.env.PGHOST?.startsWith("/")) {
  throw new Error("Configure SMOKE_POSTGRES_URL or a local PostgreSQL socket in PGHOST.");
}
const __pgPool = new pg.Pool({ connectionString: __pgUrl, connectionTimeoutMillis: 5000 });
__pgPool.on("error", () => console.error("PostgreSQL connection lost"));
const __pgTx = new AsyncLocalStorage();
function __pgQuery(text, values = []) {
  const tx = __pgTx.getStore();
  if (tx?.nested) throw new Error("Wait for the active savepoint before querying");
  if (tx?.closed) throw new Error("Transaction has ended");
  return (tx?.client ?? __pgPool).query(text, values);
}

const db = (() => {
  const tables = new Map();
  const quote = name => '"' + name.replaceAll('"', '""') + '"';
  let onChange = () => {};
  function changed(name) {
    const tx = __pgTx.getStore();
    if (tx) tx.dirty.add(name);
    else onChange([name]);
  }
  function table(name) {
    if (!tables.has(name)) throw new Error("Unknown model");
    return tables.get(name);
  }
  function column(t, name) {
    if (!t.fields.has(name)) throw new Error("Unknown model field");
    return t.fields.get(name);
  }
  function integer(v) {
    const n = Number(v);
    if (!Number.isSafeInteger(n)) throw new Error("Database integer outside safe range");
    return n;
  }
  function encode(f, value) {
    const v = f.opt ? __ae_db_plain(value) : value;
    if (v == null) return null;
    if (f.kind === "json") return JSON.stringify(v);
    if (f.kind === "int") return integer(v);
    return v;
  }
  function hydrate(t, row) {
    const record = {};
    for (const f of t.fields.values()) {
      let v = row[f.name];
      if (v != null && f.kind === "int") v = integer(v);
      if (v != null && f.kind === "json" && typeof v === "string") v = JSON.parse(v);
      record[f.name] = f.opt ? (v == null ? None : some(v)) : v;
    }
    return record;
  }
  const hasDeletedFilter = f => Boolean(f && Object.keys(f).some(k => k === "deleted_at" || k.startsWith("deleted_at_")));
  function queryParts(t, filters, mode, search) {
    const values = [], conditions = [];
    const bind = v => "$" + values.push(v);
    if (t.softDelete && !hasDeletedFilter(filters)) {
      conditions.push('"deleted_at" IS NULL');
    }
    let order = "_seq", limit = "", offset = "";
    if (search) {
      const p = bind(search);
      const tests = [...t.fields.values()].filter(f => ["text", "json"].includes(f.kind))
        .map(f => `strpos(lower(${quote(f.name)}::text), lower(${p})) > 0`);
      conditions.push(tests.length ? "(" + tests.join(" OR ") + ")" : `${p}::text IS NULL`);
    }
    const operators = { gt: ">", gte: ">=", lt: "<", lte: "<=", ne: "IS DISTINCT FROM", eq: "IS NOT DISTINCT FROM" };
    for (const [key, value] of Object.entries(filters ?? {})) {
      if (!t.fields.has(key) && key === "order_by") {
        if (mode !== "where" && mode !== "first") throw new Error("Unexpected ordering");
        const desc = value.startsWith("-");
        const f = column(t, desc ? value.slice(1) : value);
        if (f.kind === "json") throw new Error("Expected a scalar column");
        order = quote(f.name) + (desc ? " DESC NULLS LAST" : " ASC NULLS FIRST") + ", _seq";
        continue;
      }
      if (!t.fields.has(key) && (key === "limit" || key === "offset")) {
        if (mode !== "where" || !Number.isSafeInteger(value) || value < 0) throw new Error("Invalid page");
        if (key === "limit") limit = " LIMIT " + bind(value);
        else offset = " OFFSET " + bind(value);
        continue;
      }
      const match = !t.fields.has(key) && key.match(/^(.+)_(contains|gte|lte|gt|lt|ne|in)$/);
      const f = column(t, match ? match[1] : key);
      const op = match ? match[2] : "eq";
      const col = quote(f.name);
      if (op === "in") {
        conditions.push(value.length ? `${col} IN (${value.map(v => bind(encode(f, v))).join(", ")})` : "FALSE");
      } else if (op === "contains") {
        conditions.push(`strpos(lower(${col}::text), lower(${bind(value)})) > 0`);
      } else {
        conditions.push(`${col} ${operators[op]} ${bind(encode(f, value))}`);
      }
    }
    let sql = conditions.length ? " WHERE " + conditions.join(" AND ") : "";
    if (mode === "where" || mode === "first") sql += " ORDER BY " + order + (mode === "first" ? " LIMIT 1" : limit + offset);
    return { sql, values };
  }
  async function read(name, filters, mode, search) {
    const t = table(name);
    const {sql, values} = queryParts(t, filters, mode, search);
    if (mode === "delete") {
      if (t.softDelete) {
        const tsParam = "$" + (values.length + 1);
        const result = await __pgQuery(`UPDATE ${t.sql} SET "deleted_at" = ${tsParam}${sql}`, [...values, Date.now()]);
        if (result.rowCount) changed(name);
        return result.rowCount;
      }
      const result = await __pgQuery("DELETE FROM " + t.sql + sql, values);
      if (result.rowCount) changed(name);
      return result.rowCount;
    }
    const head = mode === "count" ? "SELECT count(*) AS n FROM " : "SELECT * FROM ";
    const result = await __pgQuery(head + t.sql + sql, values);
    if (mode === "count") return integer(result.rows[0].n);
    if (mode === "first") return result.rowCount ? some(hydrate(t, result.rows[0])) : None;
    return result.rows.map(row => hydrate(t, row));
  }
  async function save(name, record, upsert) {
    const t = table(name);
    const nowMs = Date.now();
    const rec = { ...record };
    if (t.timestamps) {
      if (!rec.created_at) rec.created_at = nowMs;
      rec.updated_at = nowMs;
    }
    t.validate?.(rec);
    if (!rec.id) throw new Error("Expected a record with an id");
    const fields = [...t.fields.values()];
    const values = fields.map(f => encode(f, rec[f.name] === undefined ? f.def?.() : rec[f.name]));
    const columns = fields.map(f => quote(f.name));
    const updates = fields.filter(f => f.name !== "id" && !f.immutable).map(f => `${quote(f.name)} = EXCLUDED.${quote(f.name)}`);
    let sql = `INSERT INTO ${t.sql} (${columns.join(", ")}) VALUES (${values.map((_, i) => "$" + (i + 1)).join(", ")})`;
    if (upsert) sql += " ON CONFLICT (id) " + (updates.length ? "DO UPDATE SET " + updates.join(", ") : "DO NOTHING");
    const result = await __pgQuery(sql, values);
    if (result.rowCount) changed(name);
    return rec;
  }
  async function transaction(fn) {
    const parent = __pgTx.getStore();
    if (parent?.nested || parent?.closed) throw new Error("Concurrent savepoints are not supported");
    if (parent) parent.nested = true;
    const client = parent?.client ?? await __pgPool.connect();
    const tx = {client, dirty: new Set(), closed: false};
    let active = false, broken = false;
    try {
      await client.query(parent ? "SAVEPOINT ae_nested" : "BEGIN");
      active = true;
      const result = await __pgTx.run(tx, fn);
      if (result?._tag === "Err") return result;
      await client.query(parent ? "RELEASE SAVEPOINT ae_nested" : "COMMIT");
      active = false;
      if (parent) for (const model of tx.dirty) parent.dirty.add(model);
      else if (tx.dirty.size) onChange([...tx.dirty]);
      return result;
    } catch (e) {
      if (e?.__aeBail) return e.v;
      throw e;
    } finally {
      tx.closed = true;
      try {
        if (active) {
          await client.query(parent ? "ROLLBACK TO SAVEPOINT ae_nested" : "ROLLBACK");
          if (parent) await client.query("RELEASE SAVEPOINT ae_nested");
        }
      } catch (e) {
        broken = true;
        throw e;
      } finally {
        if (parent) parent.nested = false;
        else client.release(broken);
      }
    }
  }
  return {
    driver: "postgres",
    async __init(schema) {
      for (const [name, model] of Object.entries(schema)) {
        const fields = new Map(model.fields.map(f => [f.name, f]));
        const sql = quote(model.table || name);
        if (!model.projection) {
          await __pgQuery(`SELECT _seq, ${[...fields.keys()].map(quote).join(", ")} FROM ${sql} LIMIT 0`);
        }
        tables.set(name, {
          fields, sql, validate: model.validate,
          timestamps: Boolean(model.timestamps),
          softDelete: Boolean(model.softDelete),
        });
      }
      await __pgQuery('SELECT id FROM "onza:jobs" LIMIT 0');
    },
    __onChange(fn) { onChange = fn; },
    close() { return __pgPool.end(); },
    async ping() { await __pgQuery("SELECT 1"); return true; },
    stores() { return { default: { driver: "postgres" } }; },
    transaction,
    all(name) { return read(name, {}, "where"); },
    find(name, id) { return read(name, {id}, "first"); },
    async exists(name, id) { return (await read(name, {id}, "count")) > 0; },
    parent(name, id) { const key = __ae_db_plain(id); return key ? this.find(name, key) : None; },
    children(name, fk, id) { return read(name, {[fk]: id}, "where"); },
    where(name, filters) { return read(name, filters, "where"); },
    first(name, filters) { return read(name, filters, "first"); },
    count(name, filters) { return read(name, filters, "count"); },
    search(name, query, opts) { return read(name, opts, "where", String(query ?? "").trim()); },
    insert(name, record) { return save(name, record, false); },
    upsert(name, record) { return save(name, record, true); },
    async update(name, id, record) {
      const t = table(name);
      const mutable = {};
      for (const k of Object.keys(record || {})) {
        if (k === "id") continue;
        const f = t.fields.get(k);
        if (f && !f.immutable) mutable[k] = record[k];
      }
      const res = await this.patch(name, id, mutable);
      return res?._tag === "Some" ? res.value : record;
    },
    async patch(name, id, fields) {
      const t = table(name);
      const patchObj = { ...fields };
      if (t.timestamps) patchObj.updated_at = Date.now();
      for (const k of Object.keys(patchObj)) {
        if (k === "id") continue;
        const f = column(t, k);
        if (f.immutable) throw new Error(`Cannot modify immutable field '${name}.${k}'`);
      }
      t.validate?.(patchObj);
      const values = [id];
      const sets = Object.keys(patchObj).filter(k => k !== "id").map(k => {
        const f = column(t, k);
        return quote(k) + " = $" + values.push(encode(f, patchObj[k]));
      });
      if (!sets.length) return this.find(name, id);
      const softGuard = t.softDelete ? ' AND "deleted_at" IS NULL' : "";
      const result = await __pgQuery(`UPDATE ${t.sql} SET ${sets.join(", ")} WHERE id = $1${softGuard} RETURNING *`, values);
      if (!result.rowCount) return None;
      changed(name);
      return some(hydrate(t, result.rows[0]));
    },
    async delete(name, id) { return (await read(name, {id}, "delete")) > 0; },
    delete_where(name, filters) { return read(name, filters, "delete"); },
    async sql(name, query, params = []) {
      const t = table(name);
      let idx = 0;
      const pgSql = String(query).replace(/\?/g, () => `$${++idx}`);
      const res = await __pgQuery(pgSql, Array.isArray(params) ? params : []);
      return res.rows.map((r) => hydrate(t, r));
    },
    async exec(query, params = []) {
      let idx = 0;
      const pgSql = String(query).replace(/\?/g, () => `$${++idx}`);
      const res = await __pgQuery(pgSql, Array.isArray(params) ? params : []);
      changed("*");
      return Number(res.rowCount || 0);
    }
  };
})();
