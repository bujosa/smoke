use crate::ast::*;
use crate::codegen::js_expr::*;
use crate::json::escape_str;

pub const DB_RUNTIME_JS: &str = r#"
// ---- Aether data layer: relational SQLite (per-model tables) + JSON fallback ----
function __ae_db_plain(v) {
  if (v && typeof v === "object" && v._tag === "Some") return v.value;
  if (v === undefined || (v && typeof v === "object" && v._tag === "None")) return null;
  return v;
}
function __ae_db_is_thenable(v) {
  return Boolean(v && typeof v === "object" && typeof v.then === "function");
}

function createJsonDb(filePath = null) {
  let tables = new Map();
  let schema = {};
  const txStack = [];
  const txDirty = [];
  const listeners = new Set();
  function emitChange(models) {
    if (!models || models.length === 0) return;
    for (const fn of listeners) {
      try { fn(models); } catch (_) {}
    }
  }
  function recordWrite(name) {
    if (txDirty.length > 0) txDirty[txDirty.length - 1].add(String(name));
    else emitChange([String(name)]);
  }
  if (filePath && typeof __aeNodeFs !== "undefined" && __aeNodeFs.existsSync(filePath)) {
    const raw = JSON.parse(__aeNodeFs.readFileSync(filePath, "utf8"));
    for (const [k, v] of Object.entries(raw)) {
      if (Array.isArray(v)) tables.set(k, v);
    }
  }
  function cloneTables(src) {
    const copy = new Map();
    for (const [k, v] of src.entries()) copy.set(k, [...v]);
    return copy;
  }
  function persist(nextTables) {
    if (filePath && typeof __aeNodeFs !== "undefined") {
      const dir = path.dirname(filePath);
      __aeNodeFs.mkdirSync(dir, { recursive: true });
      const obj = {};
      for (const [k, v] of nextTables.entries()) obj[k] = v;
      const tmp = path.join(
        dir,
        `.${path.basename(filePath)}.${process.pid}.${Date.now()}.${Math.random().toString(36).slice(2, 8)}.tmp`
      );
      try {
        __aeNodeFs.writeFileSync(tmp, JSON.stringify(obj, null, 2), "utf8");
        __aeNodeFs.renameSync(tmp, filePath);
      } catch (e) {
        try { if (__aeNodeFs.existsSync(tmp)) __aeNodeFs.unlinkSync(tmp); } catch (_) {}
        throw e;
      }
    }
  }
  // Inside db.transaction writes stay in memory; the outermost commit persists atomically.
  function commitSnapshot(nextTables) {
    if (txStack.length === 0) persist(nextTables);
    tables = nextTables;
  }
  function table(name) {
    if (!tables.has(name)) tables.set(name, []);
    return tables.get(name);
  }
  function requireId(op, name, record) {
    if (!record || record.id === undefined || record.id === null) {
      throw new Error(`${op}("${name}") requires a record with an 'id'`);
    }
  }
  function splitFilterKey(name, k) {
    const t = schema[name];
    if (t && t.fields.some((f) => f.name === k)) return [k, "eq"];
    for (const [suf, op] of [["_contains", "contains"], ["_gte", "gte"], ["_lte", "lte"], ["_gt", "gt"], ["_lt", "lt"], ["_ne", "ne"], ["_in", "in"]]) {
      if (k.endsWith(suf) && k.length > suf.length) return [k.slice(0, -suf.length), op];
    }
    return [k, "eq"];
  }
  function isQueryOpt(name, k) {
    const t = schema[name];
    return (k === "order_by" || k === "limit" || k === "offset") && !(t && t.fields.some((f) => f.name === k));
  }
  function parseQueryOpts(name, filters, allowOrder, allowPaging) {
    let orderCol = null, orderDesc = false, limit = null, offset = null;
    const preds = [];
    const t = schema[name];
    for (const k of Object.keys(filters || {})) {
      if (isQueryOpt(name, k)) {
        const val = filters[k];
        if (k === "order_by") {
          if (!allowOrder) throw new Error(`db: 'order_by' is not supported here`);
          if (val !== undefined && val !== null && val !== "") {
            const raw = String(val);
            orderDesc = raw.startsWith("-");
            orderCol = orderDesc ? raw.slice(1) : raw;
            if (t && !t.fields.some((f) => f.name === orderCol)) {
              throw new Error(`db: model '${name}' has no field '${orderCol}' for order_by`);
            }
          }
        } else if (k === "limit") {
          if (!allowPaging) throw new Error(`db: 'limit' is only supported on db.where`);
          if (val !== undefined && val !== null) {
            if (typeof val !== "number" || !Number.isInteger(val) || val < 0) throw new Error(`db: 'limit' must be a non-negative Int`);
            limit = val;
          }
        } else if (k === "offset") {
          if (!allowPaging) throw new Error(`db: 'offset' is only supported on db.where`);
          if (val !== undefined && val !== null) {
            if (typeof val !== "number" || !Number.isInteger(val) || val < 0) throw new Error(`db: 'offset' must be a non-negative Int`);
            offset = val;
          }
        }
        continue;
      }
      const [col, op] = splitFilterKey(name, k);
      if (t && !t.fields.some((f) => f.name === col)) {
        throw new Error(`db: model '${name}' has no field '${col}'`);
      }
      preds.push([col, op, filters[k]]);
    }
    return { preds, orderCol, orderDesc, limit, offset };
  }
  function matchesPreds(row, preds) {
    for (const [col, op, rawVal] of preds) {
      const rv = __ae_db_plain(row ? row[col] : undefined);
      if (op === "eq") {
        if (!__ae_eq(rv, __ae_db_plain(rawVal))) return false;
      } else if (op === "ne") {
        if (__ae_eq(rv, __ae_db_plain(rawVal))) return false;
      } else if (op === "contains") {
        const needle = String(rawVal ?? "").toLowerCase();
        if (typeof rv !== "string" || !rv.toLowerCase().includes(needle)) return false;
      } else if (op === "in") {
        if (!Array.isArray(rawVal)) throw new Error(`db: '_in' filter on '${col}' expects a List`);
        if (!rawVal.some((item) => __ae_eq(rv, __ae_db_plain(item)))) return false;
      } else {
        const cv = __ae_db_plain(rawVal);
        if (rv === null || rv === undefined || cv === null || cv === undefined) return false;
        if (op === "gt" && !(rv > cv)) return false;
        if (op === "gte" && !(rv >= cv)) return false;
        if (op === "lt" && !(rv < cv)) return false;
        if (op === "lte" && !(rv <= cv)) return false;
      }
    }
    return true;
  }
  function applyOrderAndPaging(rows, opts) {
    let out = rows;
    if (opts.orderCol) {
      const col = opts.orderCol;
      const desc = opts.orderDesc;
      out = [...out].sort((a, b) => {
        const av = __ae_db_plain(a ? a[col] : undefined);
        const bv = __ae_db_plain(b ? b[col] : undefined);
        if (av === null && bv === null) return 0;
        if (av === null) return desc ? 1 : -1;
        if (bv === null) return desc ? -1 : 1;
        if (av < bv) return desc ? 1 : -1;
        if (av > bv) return desc ? -1 : 1;
        return 0;
      });
    }
    if (opts.offset !== null || opts.limit !== null) {
      const start = opts.offset || 0;
      out = opts.limit !== null ? out.slice(start, start + opts.limit) : out.slice(start);
    }
    return out;
  }
  function checkUnique(op, name, record, skipId) {
    const t = schema[name];
    if (!t) return;
    const rows = table(name);
    for (const f of t.fields) {
      if (!f.unique) continue;
      const v = __ae_db_plain(record[f.name]);
      if (v === null || v === undefined) continue;
      if (rows.some((r) => r && r.id !== skipId && __ae_eq(__ae_db_plain(r[f.name]), v))) {
        throw new Error(`${op} failed: UNIQUE constraint failed: ${name}.${f.name}`);
      }
    }
  }
  return {
    driver: "json",
    __onChange(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    __init(nextSchema) {
      schema = nextSchema || {};
    },
    all(name) {
      return [...table(name)];
    },
    find(name, id) {
      const found = table(name).find((row) => row && row.id === id);
      return found !== undefined ? some(found) : None;
    },
    where(name, filters) {
      const opts = parseQueryOpts(name, filters, true, true);
      return applyOrderAndPaging(table(name).filter((row) => matchesPreds(row, opts.preds)), opts);
    },
    first(name, filters) {
      const opts = parseQueryOpts(name, filters, true, false);
      const list = applyOrderAndPaging(table(name).filter((row) => matchesPreds(row, opts.preds)), opts);
      return list.length > 0 ? some(list[0]) : None;
    },
    count(name, filters) {
      if (!filters) return table(name).length;
      const opts = parseQueryOpts(name, filters, false, false);
      return table(name).filter((row) => matchesPreds(row, opts.preds)).length;
    },
    insert(name, record) {
      requireId("db.insert", name, record);
      if (table(name).some((row) => row && row.id === record.id)) {
        throw new Error(`db.insert failed: duplicate id '${record.id}' in table '${name}' (use db.upsert to replace)`);
      }
      checkUnique("db.insert", name, record, null);
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      next.get(name).push(record);
      commitSnapshot(next);
      recordWrite(name);
      return record;
    },
    upsert(name, record) {
      requireId("db.upsert", name, record);
      checkUnique("db.upsert", name, record, record.id);
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      const rows = next.get(name);
      const idx = rows.findIndex((row) => row && row.id === record.id);
      if (idx >= 0) rows[idx] = record;
      else rows.push(record);
      commitSnapshot(next);
      recordWrite(name);
      return record;
    },
    update(name, id, record) {
      checkUnique("db.update", name, record, id);
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      const rows = next.get(name);
      const idx = rows.findIndex((row) => row && row.id === id);
      if (idx >= 0) {
        rows[idx] = record;
        commitSnapshot(next);
        recordWrite(name);
      }
      return record;
    },
    delete(name, id) {
      const next = cloneTables(tables);
      if (!next.has(name)) return false;
      const rows = next.get(name);
      const idx = rows.findIndex((row) => row && row.id === id);
      if (idx >= 0) {
        rows.splice(idx, 1);
        commitSnapshot(next);
        recordWrite(name);
        return true;
      }
      return false;
    },
    transaction(fn) {
      txStack.push(tables);
      txDirty.push(new Set());
      let result;
      try {
        result = fn();
      } catch (e) {
        tables = txStack.pop();
        txDirty.pop();
        if (e && e.__aeBail === true) return e.v;
        throw e;
      }
      if (__ae_db_is_thenable(result)) {
        tables = txStack.pop();
        txDirty.pop();
        throw new Error("db.transaction callback must be synchronous");
      }
      if (result && result._tag === "Err") {
        tables = txStack.pop();
        txDirty.pop();
        return result;
      }
      const snapshot = txStack.pop();
      const dirty = txDirty.pop();
      if (txStack.length === 0) {
        try {
          persist(tables);
        } catch (e) {
          tables = snapshot;
          throw e;
        }
        if (dirty && dirty.size > 0) emitChange(Array.from(dirty));
      } else if (dirty && dirty.size > 0) {
        for (const m of dirty) txDirty[txDirty.length - 1].add(m);
      }
      return result;
    },
    reset() {
      txStack.length = 0;
      txDirty.length = 0;
      commitSnapshot(new Map());
    }
  };
}

function createSqliteDb(SqliteCtor, dbPath) {
  if (dbPath !== ":memory:" && typeof __aeNodeFs !== "undefined" && typeof path !== "undefined") {
    __aeNodeFs.mkdirSync(path.dirname(dbPath), { recursive: true });
  }
  const conn = new SqliteCtor(dbPath);
  if (dbPath !== ":memory:") {
    try {
      conn.exec("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;");
    } catch (_) {}
  }
  const SQL_TYPE = { text: "TEXT", int: "INTEGER", bool: "INTEGER", real: "REAL", json: "TEXT" };
  let schema = {};
  let seq = 0;
  let txDepth = 0;
  const txDirty = [];
  const listeners = new Set();
  const stmtCache = new Map();
  function emitChange(models) {
    if (!models || models.length === 0) return;
    for (const fn of listeners) {
      try { fn(models); } catch (_) {}
    }
  }
  function recordWrite(name) {
    if (txDirty.length > 0) txDirty[txDirty.length - 1].add(String(name));
    else emitChange([String(name)]);
  }
  const q = (ident) => '"' + String(ident).replace(/"/g, '""') + '"';
  function prep(sql) {
    let stmt = stmtCache.get(sql);
    if (!stmt) {
      stmt = conn.prepare(sql);
      stmtCache.set(sql, stmt);
    }
    return stmt;
  }
  function tableOf(name) {
    const t = schema[String(name)];
    if (!t) throw new Error(`db: unknown table '${name}' (declare a model with an 'id' field)`);
    return t;
  }
  // Aether value -> SQLite column value
  function enc(f, value) {
    const v = f.opt ? __ae_db_plain(value) : value;
    if (v === undefined || v === null) return null;
    switch (f.kind) {
      case "bool": return v ? 1 : 0;
      case "json": return JSON.stringify(v);
      case "int":
      case "real": return typeof v === "number" ? v : Number(v);
      default: return typeof v === "string" ? v : String(v);
    }
  }
  // SQLite column value -> Aether value (Bool hydrated back to true/false, NULL -> None)
  function dec(f, raw) {
    if (raw === null || raw === undefined) {
      if (f.opt) return None;
      return f.def ? f.def() : null;
    }
    let v;
    switch (f.kind) {
      case "bool": v = Number(raw) !== 0; break;
      case "json": v = JSON.parse(raw); break;
      case "int":
      case "real": v = Number(raw); break;
      default: v = raw;
    }
    return f.opt ? some(v) : v;
  }
  function hydrate(t, row) {
    const out = {};
    for (const f of t.fields) out[f.name] = dec(f, row[f.name]);
    return out;
  }
  function valueFor(f, record) {
    const v = record[f.name];
    return v === undefined && f.def ? f.def() : v;
  }
  function ensureIndexes(t) {
    for (const f of t.cols) {
      if (f.unique) {
        conn.exec(`CREATE UNIQUE INDEX IF NOT EXISTS ${q("uidx_" + t.name + "_" + f.name)} ON ${q(t.name)}(${q(f.name)})`);
      } else if (f.indexed) {
        conn.exec(`CREATE INDEX IF NOT EXISTS ${q("idx_" + t.name + "_" + f.name)} ON ${q(t.name)}(${q(f.name)})`);
      }
    }
  }
  function createTable(t) {
    const cols = t.cols.map((f) => `, ${q(f.name)} ${SQL_TYPE[f.kind]}`).join("");
    conn.exec(`CREATE TABLE IF NOT EXISTS ${q(t.name)} (id TEXT PRIMARY KEY, _seq INTEGER NOT NULL${cols})`);
    conn.exec(`CREATE INDEX IF NOT EXISTS ${q("idx_" + t.name + "_seq")} ON ${q(t.name)}(_seq)`);
    ensureIndexes(t);
  }
  function insertRow(t, record, seqVal, conflict) {
    const names = ["id", "_seq", ...t.cols.map((f) => f.name)];
    const sql = `INSERT ${conflict}INTO ${q(t.name)} (${names.map(q).join(", ")}) VALUES (${names.map(() => "?").join(", ")})`;
    return prep(sql).run(String(record.id), seqVal, ...t.cols.map((f) => enc(f, valueFor(f, record))));
  }
  function tableExists(name) {
    return Boolean(prep("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?").get(String(name)));
  }
  // One-time v0.4 -> v0.5 migration: aether_records (JSON blobs) -> per-model relational tables.
  function migrateLegacy() {
    if (!tableExists("aether_records")) return;
    const rows = conn.prepare("SELECT table_name, id, seq, data FROM aether_records ORDER BY seq ASC").all();
    let moved = 0;
    for (const r of rows) {
      const t = schema[r.table_name];
      if (!t) continue;
      let rec;
      try { rec = JSON.parse(r.data); } catch (_) { continue; }
      if (!rec || typeof rec !== "object") continue;
      if (rec.id === undefined || rec.id === null) rec.id = r.id;
      insertRow(t, rec, Number(r.seq), "OR IGNORE ");
      moved++;
    }
    const backup = tableExists("aether_records_v04") ? `aether_records_v04_${Date.now()}` : "aether_records_v04";
    conn.exec("DROP INDEX IF EXISTS idx_aether_table_seq");
    conn.exec(`ALTER TABLE aether_records RENAME TO ${q(backup)}`);
    console.log(`[aether] Migrated ${moved} legacy record(s) into per-model tables (backup kept in '${backup}')`);
  }
  // Schema evolution at boot: create tables, ADD COLUMN + backfill for new fields.
  function migrate(nextSchema) {
    schema = {};
    for (const [name, def] of Object.entries(nextSchema || {})) {
      const fields = def.fields;
      schema[name] = {
        name,
        fields,
        cols: fields.filter((f) => f.name !== "id"),
        byName: new Map(fields.map((f) => [f.name, f])),
      };
    }
    stmtCache.clear();
    conn.exec("BEGIN IMMEDIATE");
    try {
      for (const t of Object.values(schema)) {
        const info = conn.prepare(`PRAGMA table_info(${q(t.name)})`).all();
        if (info.length === 0) {
          createTable(t);
          continue;
        }
        const existing = new Map(info.map((c) => [String(c.name), String(c.type || "").toUpperCase()]));
        if (!existing.has("id") || !existing.has("_seq")) {
          throw new Error(`table '${t.name}' already exists but was not created by Aether`);
        }
        const rowCount = Number(conn.prepare(`SELECT COUNT(*) AS c FROM ${q(t.name)}`).get().c);
        const changed = t.cols.find((f) => existing.has(f.name) && existing.get(f.name) !== SQL_TYPE[f.kind]);
        if (changed) {
          if (rowCount > 0) {
            throw new Error(
              `field '${t.name}.${changed.name}' changed storage type from ${existing.get(changed.name)} to ${SQL_TYPE[changed.kind]} ` +
              `but table '${t.name}' has ${rowCount} row(s); migrate the data manually or restore the previous field type`
            );
          }
          conn.exec(`DROP TABLE ${q(t.name)}`);
          createTable(t);
          continue;
        }
        for (const f of t.cols) {
          if (existing.has(f.name)) continue;
          if (rowCount > 0 && !f.opt && !f.def) {
            throw new Error(
              `model '${t.name}' added required field '${f.name}' but table '${t.name}' has ${rowCount} existing row(s); ` +
              `give it a default ('${f.name}: Type = value') or make it Option<Type>`
            );
          }
          conn.exec(`ALTER TABLE ${q(t.name)} ADD COLUMN ${q(f.name)} ${SQL_TYPE[f.kind]}`);
          if (rowCount > 0 && f.def) {
            conn.prepare(`UPDATE ${q(t.name)} SET ${q(f.name)} = ? WHERE ${q(f.name)} IS NULL`).run(enc(f, f.def()));
          }
        }
        ensureIndexes(t);
      }
      migrateLegacy();
      conn.exec("COMMIT");
    } catch (e) {
      try { conn.exec("ROLLBACK"); } catch (_) {}
      throw new Error("Aether schema migration failed: " + (e && e.message ? e.message : e));
    }
    stmtCache.clear();
    seq = 0;
    for (const t of Object.values(schema)) {
      const row = conn.prepare(`SELECT COALESCE(MAX(_seq), 0) AS m FROM ${q(t.name)}`).get();
      seq = Math.max(seq, row ? Number(row.m) : 0);
    }
  }
  function splitKey(t, k) {
    if (t.byName.has(k)) return [k, "eq"];
    for (const [suf, op] of [["_contains", "contains"], ["_gte", "gte"], ["_lte", "lte"], ["_gt", "gt"], ["_lt", "lt"], ["_ne", "ne"], ["_in", "in"]]) {
      if (k.endsWith(suf) && k.length > suf.length) return [k.slice(0, -suf.length), op];
    }
    return [k, "eq"];
  }
  // Parameterized WHERE + ORDER BY + LIMIT/OFFSET builder. Only schema-declared column names are
  // ever interpolated (quoted); every value is bound as a SQL parameter.
  function buildQuery(t, filters, allowOrder, allowPaging) {
    const clauses = [];
    const params = [];
    let orderSql = " ORDER BY _seq ASC";
    let limit = null;
    let offset = null;
    for (const k of Object.keys(filters || {})) {
      if ((k === "order_by" || k === "limit" || k === "offset") && !t.byName.has(k)) {
        const val = filters[k];
        if (k === "order_by") {
          if (!allowOrder) throw new Error(`db: 'order_by' is not supported here`);
          if (val !== undefined && val !== null && val !== "") {
            const raw = String(val);
            const desc = raw.startsWith("-");
            const col = desc ? raw.slice(1) : raw;
            const f = t.byName.get(col);
            if (!f) throw new Error(`db: model '${t.name}' has no field '${col}' for order_by`);
            if (f.kind === "json") throw new Error(`db: field '${t.name}.${col}' is not a scalar column and cannot be ordered`);
            orderSql = ` ORDER BY ${q(col)} ${desc ? "DESC" : "ASC"}, _seq ASC`;
          }
        } else if (k === "limit") {
          if (!allowPaging) throw new Error(`db: 'limit' is only supported on db.where`);
          if (val !== undefined && val !== null) {
            if (typeof val !== "number" || !Number.isInteger(val) || val < 0) throw new Error(`db: 'limit' must be a non-negative Int`);
            limit = val;
          }
        } else if (k === "offset") {
          if (!allowPaging) throw new Error(`db: 'offset' is only supported on db.where`);
          if (val !== undefined && val !== null) {
            if (typeof val !== "number" || !Number.isInteger(val) || val < 0) throw new Error(`db: 'offset' must be a non-negative Int`);
            offset = val;
          }
        }
        continue;
      }
      const [col, op] = splitKey(t, k);
      const f = t.byName.get(col);
      if (!f) throw new Error(`db: model '${t.name}' has no field '${col}'`);
      if (f.kind === "json") throw new Error(`db: field '${t.name}.${col}' is not a scalar column and cannot be filtered`);
      const val = filters[k];
      if (op === "eq") {
        const raw = enc({ kind: f.kind, opt: true }, val);
        if (raw === null) clauses.push(`${q(col)} IS NULL`);
        else { clauses.push(`${q(col)} = ?`); params.push(raw); }
      } else if (op === "ne") {
        const raw = enc({ kind: f.kind, opt: true }, val);
        if (raw === null) clauses.push(`${q(col)} IS NOT NULL`);
        else { clauses.push(`(${q(col)} IS NULL OR ${q(col)} != ?)`); params.push(raw); }
      } else if (op === "contains") {
        const esc = String(val ?? "").toLowerCase().replace(/[\\%_]/g, "\\$&");
        clauses.push(`LOWER(${q(col)}) LIKE ? ESCAPE '\\'`);
        params.push(`%${esc}%`);
      } else if (op === "in") {
        if (!Array.isArray(val)) throw new Error(`db: '_in' filter on '${t.name}.${col}' expects a List`);
        const encoded = val.map((item) => enc({ kind: f.kind, opt: true }, item));
        const hasNull = encoded.some((x) => x === null);
        const nonNull = encoded.filter((x) => x !== null);
        if (!hasNull && nonNull.length === 0) {
          clauses.push("1 = 0");
        } else {
          const parts = [];
          if (hasNull) parts.push(`${q(col)} IS NULL`);
          if (nonNull.length > 0) {
            parts.push(`${q(col)} IN (${nonNull.map(() => "?").join(", ")})`);
            params.push(...nonNull);
          }
          clauses.push(parts.length > 1 ? `(${parts.join(" OR ")})` : parts[0]);
        }
      } else {
        const raw = enc({ kind: f.kind, opt: true }, val);
        if (raw === null) {
          clauses.push("1 = 0");
        } else {
          const sym = op === "gt" ? ">" : op === "gte" ? ">=" : op === "lt" ? "<" : "<=";
          clauses.push(`${q(col)} ${sym} ?`);
          params.push(raw);
        }
      }
    }
    const whereSql = clauses.length ? " WHERE " + clauses.join(" AND ") : "";
    let pageSql = "";
    if (allowPaging) {
      if (limit !== null && offset !== null) {
        pageSql = " LIMIT ? OFFSET ?";
        params.push(limit, offset);
      } else if (limit !== null) {
        pageSql = " LIMIT ?";
        params.push(limit);
      } else if (offset !== null) {
        pageSql = " LIMIT -1 OFFSET ?";
        params.push(offset);
      }
    }
    return { whereSql, orderSql: allowOrder ? orderSql : "", pageSql, params };
  }
  function rollbackTo(depth) {
    if (depth === 0) {
      conn.exec("ROLLBACK");
    } else {
      conn.exec(`ROLLBACK TO SAVEPOINT ae_${depth}`);
      conn.exec(`RELEASE SAVEPOINT ae_${depth}`);
    }
  }

  return {
    driver: "sqlite",
    __onChange(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    __init(nextSchema) {
      migrate(nextSchema);
    },
    all(name) {
      const t = tableOf(name);
      return prep(`SELECT * FROM ${q(t.name)} ORDER BY _seq ASC`).all().map((r) => hydrate(t, r));
    },
    find(name, id) {
      const t = tableOf(name);
      const row = prep(`SELECT * FROM ${q(t.name)} WHERE id = ?`).get(String(id));
      return row ? some(hydrate(t, row)) : None;
    },
    where(name, filters) {
      const t = tableOf(name);
      const b = buildQuery(t, filters, true, true);
      return prep(`SELECT * FROM ${q(t.name)}${b.whereSql}${b.orderSql}${b.pageSql}`).all(...b.params).map((r) => hydrate(t, r));
    },
    first(name, filters) {
      const t = tableOf(name);
      const b = buildQuery(t, filters, true, false);
      const row = prep(`SELECT * FROM ${q(t.name)}${b.whereSql}${b.orderSql} LIMIT 1`).get(...b.params);
      return row ? some(hydrate(t, row)) : None;
    },
    count(name, filters) {
      const t = tableOf(name);
      const b = buildQuery(t, filters, false, false);
      const row = prep(`SELECT COUNT(*) AS c FROM ${q(t.name)}${b.whereSql}`).get(...b.params);
      return row ? Number(row.c) : 0;
    },
    insert(name, record) {
      const t = tableOf(name);
      if (!record || record.id === undefined || record.id === null) {
        throw new Error(`db.insert("${t.name}") requires a record with an 'id'`);
      }
      if (prep(`SELECT 1 AS x FROM ${q(t.name)} WHERE id = ?`).get(String(record.id))) {
        throw new Error(`db.insert failed: duplicate id '${record.id}' in table '${t.name}' (use db.upsert to replace)`);
      }
      insertRow(t, record, ++seq, "");
      recordWrite(t.name);
      return record;
    },
    upsert(name, record) {
      const t = tableOf(name);
      if (!record || record.id === undefined || record.id === null) {
        throw new Error(`db.upsert("${t.name}") requires a record with an 'id'`);
      }
      const names = ["id", "_seq", ...t.cols.map((f) => f.name)];
      const action = t.cols.length
        ? "DO UPDATE SET " + t.cols.map((f) => `${q(f.name)} = excluded.${q(f.name)}`).join(", ")
        : "DO NOTHING";
      const sql = `INSERT INTO ${q(t.name)} (${names.map(q).join(", ")}) VALUES (${names.map(() => "?").join(", ")}) ON CONFLICT(id) ${action}`;
      prep(sql).run(String(record.id), ++seq, ...t.cols.map((f) => enc(f, valueFor(f, record))));
      recordWrite(t.name);
      return record;
    },
    update(name, id, record) {
      const t = tableOf(name);
      if (t.cols.length === 0) return record;
      const sql = `UPDATE ${q(t.name)} SET ${t.cols.map((f) => `${q(f.name)} = ?`).join(", ")} WHERE id = ?`;
      const res = prep(sql).run(...t.cols.map((f) => enc(f, valueFor(f, record))), String(id));
      if (Number(res && res.changes) > 0) recordWrite(t.name);
      return record;
    },
    delete(name, id) {
      const t = tableOf(name);
      const res = prep(`DELETE FROM ${q(t.name)} WHERE id = ?`).run(String(id));
      const deleted = Number(res && res.changes) > 0;
      if (deleted) recordWrite(t.name);
      return deleted;
    },
    // ACID transaction: BEGIN IMMEDIATE / COMMIT / ROLLBACK, nested via SAVEPOINT ae_n.
    transaction(fn) {
      const depth = txDepth;
      conn.exec(depth === 0 ? "BEGIN IMMEDIATE" : `SAVEPOINT ae_${depth}`);
      txDepth = depth + 1;
      txDirty.push(new Set());
      let result;
      try {
        result = fn();
      } catch (e) {
        txDepth = depth;
        txDirty.pop();
        rollbackTo(depth);
        if (e && e.__aeBail === true) return e.v;
        throw e;
      }
      txDepth = depth;
      if (__ae_db_is_thenable(result)) {
        txDirty.pop();
        rollbackTo(depth);
        throw new Error("db.transaction callback must be synchronous");
      }
      if (result && result._tag === "Err") {
        txDirty.pop();
        rollbackTo(depth);
        return result;
      }
      conn.exec(depth === 0 ? "COMMIT" : `RELEASE SAVEPOINT ae_${depth}`);
      const dirty = txDirty.pop();
      if (depth === 0) {
        if (dirty && dirty.size > 0) emitChange(Array.from(dirty));
      } else if (dirty && dirty.size > 0 && txDirty.length > 0) {
        for (const m of dirty) txDirty[txDirty.length - 1].add(m);
      }
      return result;
    },
    reset() {
      if (txDepth > 0) {
        try { conn.exec("ROLLBACK"); } catch (_) {}
        txDepth = 0;
      }
      txDirty.length = 0;
      for (const t of Object.values(schema)) conn.exec(`DELETE FROM ${q(t.name)}`);
      seq = 0;
    },
    close() {
      if (typeof conn.close === "function") conn.close();
    }
  };
}

async function createAetherDb() {
  const isMemory = typeof process !== "undefined" && process.env.AETHER_DB_MEMORY === "1";
  const envDriver = typeof process !== "undefined" ? process.env.AETHER_DB_DRIVER : "";
  const envPath = typeof process !== "undefined" ? process.env.AETHER_DB_PATH : "";
  const wantJson = envDriver === "json" || (!isMemory && envPath && envPath.endsWith(".json"));

  if (!wantJson) {
    let SqliteCtor = null;
    if (typeof Bun !== "undefined") {
      try {
        const mod = await import("bun:sqlite");
        if (mod && mod.Database) SqliteCtor = mod.Database;
      } catch (_) {}
    }
    if (!SqliteCtor) {
      try {
        const mod = await import("node:sqlite");
        if (mod && mod.DatabaseSync) SqliteCtor = mod.DatabaseSync;
      } catch (_) {}
    }
    if (SqliteCtor) {
      const dbPath = isMemory
        ? ":memory:"
        : (envPath || (typeof path !== "undefined" && typeof process !== "undefined"
            ? path.resolve(process.cwd(), ".aether-data/aether.db")
            : ":memory:"));
      return createSqliteDb(SqliteCtor, dbPath);
    }
  }

  const jsonPath = isMemory
    ? null
    : (envPath || (typeof path !== "undefined" && typeof process !== "undefined" && typeof __aeNodeFs !== "undefined"
        ? path.resolve(process.cwd(), ".aether-data/db.json")
        : null));
  return createJsonDb(jsonPath);
}

const db = await createAetherDb();

const __aeAuthStore = new AsyncLocalStorage();
const __aeAuthSecret = (typeof process !== "undefined" && process.env.AETHER_AUTH_SECRET)
  || crypto.randomBytes(32).toString("hex");
let __aeTestAuthUser = null;

function __aeSignPayload(payload) {
  const body = Buffer.from(JSON.stringify(payload), "utf8").toString("base64url");
  const sig = crypto.createHmac("sha256", __aeAuthSecret).update(body).digest("base64url");
  return `${body}.${sig}`;
}

function __aeVerifyToken(token) {
  if (typeof token !== "string") return null;
  const dot = token.indexOf(".");
  if (dot <= 0) return null;
  const body = token.slice(0, dot);
  const sig = token.slice(dot + 1);
  const expected = crypto.createHmac("sha256", __aeAuthSecret).update(body).digest("base64url");
  const a = Buffer.from(sig, "utf8");
  const b = Buffer.from(expected, "utf8");
  if (a.length !== b.length || !crypto.timingSafeEqual(a, b)) return null;
  try {
    const data = JSON.parse(Buffer.from(body, "base64url").toString("utf8"));
    if (!data || typeof data.id !== "string" || typeof data.role !== "string") return null;
    if (typeof data.exp === "number" && Date.now() > data.exp) return null;
    return { id: data.id, role: data.role };
  } catch (_) {
    return null;
  }
}

const auth = {
  get user() {
    const store = __aeAuthStore.getStore();
    if (store !== undefined) return store.user;
    return __aeTestAuthUser;
  },
  get admin() {
    const u = this.user;
    return Boolean(u && u.role === "admin");
  },
  issue_token(id, role = "user", ttlMs = 7 * 24 * 60 * 60 * 1000) {
    const nowMs = Date.now();
    return __aeSignPayload({ id: String(id), role: String(role), iat: nowMs, exp: nowMs + Number(ttlMs) });
  },
  verify_token(token) {
    const verified = __aeVerifyToken(token);
    return verified ? some(verified) : None;
  },
  hash_password(password) {
    const salt = crypto.randomBytes(16).toString("hex");
    const derived = crypto.scryptSync(String(password), salt, 64).toString("hex");
    return `scrypt$${salt}$${derived}`;
  },
  verify_password(password, stored) {
    const parts = String(stored || "").split("$");
    if (parts.length !== 3 || parts[0] !== "scrypt") return false;
    const [, salt, hex] = parts;
    if (!salt || !hex || hex.length !== 128) return false;
    try {
      const derived = crypto.scryptSync(String(password), salt, 64);
      const expected = Buffer.from(hex, "hex");
      return derived.length === expected.length && crypto.timingSafeEqual(derived, expected);
    } catch (_) {
      return false;
    }
  },
  act_as(id, role = "user") {
    __aeTestAuthUser = { id: String(id), role: String(role) };
  },
  clear() {
    __aeTestAuthUser = null;
  },
};

// ---- fs: sandboxed server file storage (uses [fs.read] / [fs.write]) ----
const __aeMemFs = new Map();
function __aeFsSafeRel(rel) {
  const clean = String(rel || "").replace(/\\/g, "/").replace(/^\/+/, "");
  if (!clean || clean.split("/").some((seg) => seg === ".." || seg === ".")) {
    return null;
  }
  return clean;
}
function __aeFsResolve(rel) {
  const clean = __aeFsSafeRel(rel);
  if (!clean) return null;
  const root = (typeof process !== "undefined" && process.env && process.env.AETHER_FS_ROOT)
    ? path.resolve(process.env.AETHER_FS_ROOT)
    : path.resolve(process.cwd(), ".aether-data/files");
  const full = path.resolve(root, clean);
  if (full !== root && !full.startsWith(root + path.sep)) return null;
  return { root, full, clean };
}
const fs = {
  read_text(rel) {
    const isMem = typeof process !== "undefined" && process.env && process.env.AETHER_DB_MEMORY === "1";
    const clean = __aeFsSafeRel(rel);
    if (!clean) return err("Invalid or unsafe file path");
    if (isMem || typeof __aeNodeFs === "undefined") {
      return __aeMemFs.has(clean) ? ok(__aeMemFs.get(clean)) : err(`File not found: ${clean}`);
    }
    const target = __aeFsResolve(clean);
    if (!target) return err("Invalid or unsafe file path");
    try {
      return ok(__aeNodeFs.readFileSync(target.full, "utf8"));
    } catch (e) {
      return err(`fs.read_text failed: ${e && e.message ? e.message : e}`);
    }
  },
  write_text(rel, content) {
    const isMem = typeof process !== "undefined" && process.env && process.env.AETHER_DB_MEMORY === "1";
    const clean = __aeFsSafeRel(rel);
    if (!clean) return err("Invalid or unsafe file path");
    if (isMem || typeof __aeNodeFs === "undefined") {
      __aeMemFs.set(clean, String(content ?? ""));
      return ok(true);
    }
    const target = __aeFsResolve(clean);
    if (!target) return err("Invalid or unsafe file path");
    try {
      __aeNodeFs.mkdirSync(path.dirname(target.full), { recursive: true });
      __aeNodeFs.writeFileSync(target.full, String(content ?? ""), "utf8");
      return ok(true);
    } catch (e) {
      return err(`fs.write_text failed: ${e && e.message ? e.message : e}`);
    }
  },
  exists(rel) {
    const isMem = typeof process !== "undefined" && process.env && process.env.AETHER_DB_MEMORY === "1";
    const clean = __aeFsSafeRel(rel);
    if (!clean) return false;
    if (isMem || typeof __aeNodeFs === "undefined") return __aeMemFs.has(clean);
    const target = __aeFsResolve(clean);
    return Boolean(target && __aeNodeFs.existsSync(target.full));
  },
  delete(rel) {
    const isMem = typeof process !== "undefined" && process.env && process.env.AETHER_DB_MEMORY === "1";
    const clean = __aeFsSafeRel(rel);
    if (!clean) return err("Invalid or unsafe file path");
    if (isMem || typeof __aeNodeFs === "undefined") {
      return ok(__aeMemFs.delete(clean));
    }
    const target = __aeFsResolve(clean);
    if (!target) return err("Invalid or unsafe file path");
    try {
      if (!__aeNodeFs.existsSync(target.full)) return ok(false);
      __aeNodeFs.unlinkSync(target.full);
      return ok(true);
    } catch (e) {
      return err(`fs.delete failed: ${e && e.message ? e.message : e}`);
    }
  },
};
function __ae_fs_reset() { __aeMemFs.clear(); }

const log = { info: (...a) => console.log("[aether]", ...a), error: (...a) => console.error("[aether]", ...a) };

// ---- env: server-only configuration (uses [env]); env.set is test-only ----
const __aeEnvOverrides = new Map();
const env = {
  get(key) {
    const k = String(key);
    if (__aeEnvOverrides.has(k)) return some(__aeEnvOverrides.get(k));
    const v = typeof process !== "undefined" && process.env ? process.env[k] : undefined;
    return v !== undefined ? some(String(v)) : None;
  },
  require(key) {
    const found = env.get(key);
    return found._tag === "Some" ? ok(found.value) : err(`Missing required environment variable '${key}'`);
  },
  set(key, value) {
    __aeEnvOverrides.set(String(key), String(value));
  },
};
function __ae_env_reset() { __aeEnvOverrides.clear(); }
"#;

/// SQLite storage class for a model field.
fn field_storage(ty: &TypeExpr, ctx: &EmitCtx, program: &Program) -> (&'static str, bool) {
    fn scalar(ty: &TypeExpr, ctx: &EmitCtx, program: &Program) -> &'static str {
        match ty.name.as_str() {
            "String" | "Id" => "text",
            "Int" => "int",
            "Bool" => "bool",
            "Float" => "real",
            name => {
                if ctx.enums.contains_key(name) && enum_is_unit_only(program, name) {
                    "text"
                } else {
                    "json"
                }
            }
        }
    }
    if ty.name == "Option" {
        match ty.args.first() {
            Some(inner) if inner.name != "Option" => (scalar(inner, ctx, program), true),
            _ => ("json", false),
        }
    } else {
        (scalar(ty, ctx, program), false)
    }
}

fn enum_is_unit_only(program: &Program, name: &str) -> bool {
    program.items.iter().any(|it| match it {
        Item::Enum(e) if e.name == name => e.variants.iter().all(|v| v.payload.is_none()),
        _ => false,
    })
}

/// A model is database-backed when it declares `id: String` (or `Id<T>`).
pub fn model_has_db_id(m: &ModelDecl) -> bool {
    m.fields
        .iter()
        .any(|f| f.name == "id" && matches!(f.ty.name.as_str(), "String" | "Id"))
}

/// Emits the relational schema registration (`db.__init({...})`): one table per model with an
/// `id` field. Must run after enums/models are defined (field defaults may reference them).
pub fn emit_db_schema_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::from("const __aetherSchema = {\n");
    for item in &program.items {
        let Item::Model(m) = item else { continue };
        if !model_has_db_id(m) {
            continue;
        }
        out.push_str(&format!("  {}: {{ fields: [\n", escape_str(&m.name)));
        for f in &m.fields {
            let (kind, opt) = if f.name == "id" {
                ("text", false)
            } else {
                field_storage(&f.ty, ctx, program)
            };
            let def = match &f.default {
                Some(d) => format!(", def: () => ({})", emit_expr(d, ctx)),
                None => String::new(),
            };
            let idx = if f.indexed { ", indexed: true" } else { "" };
            let uniq = if f.unique { ", unique: true" } else { "" };
            out.push_str(&format!(
                "    {{ name: {}, kind: {}, opt: {}{}{}{} }},\n",
                escape_str(&f.name),
                escape_str(kind),
                opt,
                def,
                idx,
                uniq
            ));
        }
        out.push_str("  ] },\n");
    }
    out.push_str("};\n");
    out
}


pub fn emit_services_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::new();
    for item in &program.items {
        if let Item::Service(s) = item {
            out.push_str(&format!("const {} = {{\n", s.name));
            for m in &s.methods {
                let params: Vec<String> = m.params.iter().map(|p| p.name.clone()).collect();
                let needs_admin = m.uses.iter().any(|u| u.name == "auth.admin");
                let needs_user = needs_admin || m.uses.iter().any(|u| u.name == "auth.user");
                let returns_result = m
                    .return_type
                    .as_ref()
                    .map_or(false, |t| t.name == "Result");
                let is_async = ctx
                    .async_methods
                    .contains(&format!("{}.{}", s.name, m.name));
                out.push_str(&format!(
                    "  {}{}({}) {{\n",
                    if is_async { "async " } else { "" },
                    m.name,
                    params.join(", ")
                ));
                if needs_user {
                    if returns_result {
                        out.push_str("    if (!auth.user) return err(\"No autorizado: inicia sesión primero\");\n");
                    } else {
                        out.push_str("    if (!auth.user) throw Object.assign(new Error(\"No autorizado: inicia sesión primero\"), { statusCode: 401 });\n");
                    }
                }
                if needs_admin {
                    if returns_result {
                        out.push_str("    if (!auth.admin) return err(\"Acceso denegado: se requiere rol admin\");\n");
                    } else {
                        out.push_str("    if (!auth.admin) throw Object.assign(new Error(\"Acceso denegado: se requiere rol admin\"), { statusCode: 403 });\n");
                    }
                }
                out.push_str(&emit_fn_body(m, ctx, "    ", Some(&s.name)));
                out.push_str("  },\n");
            }
            out.push_str("};\n\n");
        }
    }
    out
}

/// Typed RPC argument decoders: every `POST /_aether/rpc/Service/method` payload is validated
/// (arity, primitives, List/Option/Map, model shape + defaults + `where` constraints, unknown
/// keys stripped) before the service method runs.
pub fn emit_rpc_decoders_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::from("const __aetherRpc = {\n");
    for item in &program.items {
        let Item::Service(s) = item else { continue };
        for m in &s.methods {
            let returns_result = m
                .return_type
                .as_ref()
                .map_or(false, |t| t.name == "Result");
            let decs: Vec<String> = m
                .params
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    format!(
                        "{}(a[{}], {})",
                        decoder_expr(&p.ty, ctx),
                        idx,
                        escape_str(&p.name)
                    )
                })
                .collect();
            out.push_str(&format!(
                "  {}: {{ arity: {}, result: {}, decode: (a) => [{}] }},\n",
                escape_str(&format!("{}.{}", s.name, m.name)),
                m.params.len(),
                returns_result,
                decs.join(", ")
            ));
        }
    }
    out.push_str("};\n\n");
    out
}

pub fn emit_server(program: &Program) -> String {
    let ctx = EmitCtx::from_program(program);
    let mut out = String::new();

    out.push_str("// Generated by Aether Compiler v0.6.1 — Backend Target (Node/Bun)\n");
    out.push_str("import http from \"node:http\";\n");
    out.push_str("import __aeNodeFs from \"node:fs\";\n");
    out.push_str("import path from \"node:path\";\n");
    out.push_str("import crypto from \"node:crypto\";\n");
    out.push_str("import { AsyncLocalStorage } from \"node:async_hooks\";\n");
    out.push_str("import { fileURLToPath } from \"node:url\";\n");
    out.push_str(CORE_RUNTIME_JS);
    out.push_str(DB_RUNTIME_JS);
    out.push_str(&emit_enums_js(program));
    out.push_str(&emit_models_js(program, &ctx));
    out.push_str(&emit_shared_fns_js(program, &ctx));
    out.push_str(&emit_services_js(program, &ctx));
    out.push_str(&emit_db_schema_js(program, &ctx));
    out.push_str(
        r#"try {
  db.__init(__aetherSchema);
} catch (e) {
  console.error("[aether] " + (e && e.message ? e.message : e));
  process.exit(1);
}

"#,
    );
    out.push_str(&emit_rpc_decoders_js(program, &ctx));

    // Service dispatch table and auth requirement metadata
    let mut svc_names = Vec::new();
    let mut auth_entries = Vec::new();
    for item in &program.items {
        if let Item::Service(s) = item {
            svc_names.push(s.name.clone());
            for m in &s.methods {
                let req = if m.uses.iter().any(|u| u.name == "auth.admin") {
                    Some("admin")
                } else if m.uses.iter().any(|u| u.name == "auth.user") {
                    Some("user")
                } else {
                    None
                };
                if let Some(level) = req {
                    auth_entries.push(format!(
                        "  {}: {}",
                        escape_str(&format!("{}.{}", s.name, m.name)),
                        escape_str(level)
                    ));
                }
            }
        }
    }
    out.push_str(&format!(
        "const __aetherServices = {{ {} }};\n",
        svc_names.join(", ")
    ));
    if auth_entries.is_empty() {
        out.push_str("const __aetherAuthMeta = {};\n\n");
    } else {
        out.push_str(&format!(
            "const __aetherAuthMeta = {{\n{}\n}};\n\n",
            auth_entries.join(",\n")
        ));
    }

    out.push_str(
        r#"const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, "../web");
const PORT = process.env.PORT !== undefined && process.env.PORT !== "" ? Number(process.env.PORT) : 3000;

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".ico": "image/x-icon",
};

let __aeDevHook = null;
if (process.env.AETHER_DEV_HOOK) {
  try {
    const mod = await import(process.env.AETHER_DEV_HOOK);
    __aeDevHook = mod && (mod.default || mod);
  } catch (e) {
    console.error("[aether] Failed to load AETHER_DEV_HOOK:", e);
  }
}

function sendJson(res, status, payload) {
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Access-Control-Allow-Origin": "*",
    "Access-Control-Allow-Headers": "Content-Type, Authorization",
    "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  });
  res.end(JSON.stringify(payload));
}

const MAX_BODY_BYTES = 1024 * 1024; // 1 MiB RPC body limit

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    let aborted = false;
    req.on("data", (chunk) => {
      if (aborted) return;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
      size += buf.length;
      if (size > MAX_BODY_BYTES) {
        aborted = true;
        const err = new Error("Payload too large");
        err.statusCode = 413;
        reject(err);
        req.destroy();
        return;
      }
      chunks.push(buf);
    });
    req.on("end", () => { if (!aborted) resolve(Buffer.concat(chunks).toString("utf8")); });
    req.on("error", (e) => { if (!aborted) reject(e); });
  });
}

function extractBearerUser(req) {
  const header = String(req.headers["authorization"] || "");
  if (!header.toLowerCase().startsWith("bearer ")) return null;
  const token = header.slice(7).trim();
  return token ? __aeVerifyToken(token) : null;
}

const __aeLiveClients = new Set();
let __aeLiveSeq = 0;
if (db && typeof db.__onChange === "function") {
  db.__onChange((models) => {
    __aeLiveSeq += 1;
    for (const client of __aeLiveClients) {
      const hit = client.filter ? models.filter((m) => client.filter.has(m)) : models;
      if (hit.length === 0) continue;
      try {
        client.res.write(`event: change\ndata: ${JSON.stringify({ models: hit, seq: __aeLiveSeq })}\n\n`);
      } catch (_) {
        __aeLiveClients.delete(client);
      }
    }
  });
}
setInterval(() => {
  for (const client of __aeLiveClients) {
    try { client.res.write(": ping\n\n"); } catch (_) { __aeLiveClients.delete(client); }
  }
}, 25000).unref();

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url || "/", `http://${req.headers.host || "localhost"}`);

  if (req.method === "OPTIONS") {
    res.writeHead(204, {
      "Access-Control-Allow-Origin": "*",
      "Access-Control-Allow-Headers": "Content-Type, Authorization",
      "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
    });
    res.end();
    return;
  }

  if (__aeDevHook && typeof __aeDevHook.handleRequest === "function") {
    const handled = await __aeDevHook.handleRequest(req, res, url);
    if (handled) return;
  }

  if (url.pathname === "/_aether/health") {
    sendJson(res, 200, {
      ok: true,
      runtime: "aether-v0.6",
      db_driver: db.driver,
      live_clients: __aeLiveClients.size,
      services: Object.keys(__aetherServices),
    });
    return;
  }

  if (url.pathname === "/_aether/events") {
    if (req.method !== "GET") {
      sendJson(res, 405, { error: "Method Not Allowed: /_aether/events requires GET" });
      return;
    }
    const rawModels = url.searchParams.get("models");
    const filter = rawModels
      ? new Set(rawModels.split(",").map((s) => s.trim()).filter(Boolean))
      : null;
    res.writeHead(200, {
      "Content-Type": "text/event-stream; charset=utf-8",
      "Cache-Control": "no-cache, no-transform",
      "Connection": "keep-alive",
      "X-Accel-Buffering": "no",
      "Access-Control-Allow-Origin": "*",
    });
    res.write(": connected\n\n");
    const client = { res, filter };
    __aeLiveClients.add(client);
    req.on("close", () => __aeLiveClients.delete(client));
    return;
  }

  if (url.pathname.startsWith("/_aether/rpc/")) {
    if (req.method !== "POST") {
      sendJson(res, 405, { error: "Method Not Allowed: RPC endpoints require POST" });
      return;
    }
    const contentType = String(req.headers["content-type"] || "").toLowerCase();
    if (!contentType.includes("application/json")) {
      sendJson(res, 415, { error: "Content-Type must be application/json" });
      return;
    }
    const parts = url.pathname.slice("/_aether/rpc/".length).split("/");
    const [svcName, methodName] = parts;
    const svc = Object.prototype.hasOwnProperty.call(__aetherServices, svcName)
      ? __aetherServices[svcName]
      : null;
    if (!svc || !Object.prototype.hasOwnProperty.call(svc, methodName) || typeof svc[methodName] !== "function") {
      sendJson(res, 404, { error: `Unknown RPC endpoint ${svcName}.${methodName}` });
      return;
    }
    const reqUser = extractBearerUser(req);
    const requiredAuth = __aetherAuthMeta[`${svcName}.${methodName}`];
    if (requiredAuth === "user" || requiredAuth === "admin") {
      if (!reqUser) {
        sendJson(res, 401, { error: "No autorizado: token ausente o inválido" });
        return;
      }
      if (requiredAuth === "admin" && reqUser.role !== "admin") {
        sendJson(res, 403, { error: "Acceso denegado: se requiere rol admin" });
        return;
      }
    }
    try {
      const raw = await readBody(req);
      let parsed;
      try {
        parsed = raw ? JSON.parse(raw) : { args: [] };
      } catch (_) {
        sendJson(res, 400, { error: "Invalid JSON body" });
        return;
      }
      const rpcKey = `${svcName}.${methodName}`;
      const rpcMeta = Object.prototype.hasOwnProperty.call(__aetherRpc, rpcKey) ? __aetherRpc[rpcKey] : null;
      let args;
      try {
        if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
          throw new Error("body must be a JSON object like { \"args\": [...] }");
        }
        const rawArgs = parsed.args === undefined ? [] : parsed.args;
        if (!Array.isArray(rawArgs)) throw new Error("'args' must be an array");
        if (rpcMeta) {
          if (rawArgs.length !== rpcMeta.arity) {
            throw new Error(`expected ${rpcMeta.arity} argument(s), got ${rawArgs.length}`);
          }
          args = rpcMeta.decode(rawArgs);
        } else {
          args = rawArgs;
        }
      } catch (e) {
        const msg = `Invalid RPC arguments for ${rpcKey}: ${e && e.message ? e.message : e}`;
        if (rpcMeta && rpcMeta.result) {
          sendJson(res, 200, { result: err(msg) });
        } else {
          sendJson(res, 400, { error: msg });
        }
        return;
      }
      const result = await __aeAuthStore.run({ user: reqUser }, () => svc[methodName](...args));
      sendJson(res, 200, { result });
    } catch (e) {
      if (e && e.statusCode === 413) {
        sendJson(res, 413, { error: "Request payload exceeds 1 MiB limit" });
        return;
      }
      if (e && (e.statusCode === 401 || e.statusCode === 403)) {
        sendJson(res, e.statusCode, { error: e.message || "Unauthorized" });
        return;
      }
      console.error("[aether] RPC error:", e);
      sendJson(res, 500, { error: "Internal RPC error" });
    }
    return;
  }

  // Static Web Frontend serving with SPA history fallback
  let relPath = url.pathname === "/" ? "index.html" : url.pathname.replace(/^\/+/, "");
  let filePath = path.resolve(WEB_DIR, relPath);
  const insideWeb = filePath === WEB_DIR || filePath.startsWith(WEB_DIR + path.sep);
  if (!insideWeb || !__aeNodeFs.existsSync(filePath) || __aeNodeFs.statSync(filePath).isDirectory()) {
    filePath = path.join(WEB_DIR, "index.html");
  }
  if (__aeNodeFs.existsSync(filePath)) {
    const ext = path.extname(filePath);
    if (ext === ".html" && __aeDevHook && typeof __aeDevHook.transformHtml === "function") {
      const html = __aeDevHook.transformHtml(__aeNodeFs.readFileSync(filePath, "utf8"));
      res.writeHead(200, { "Content-Type": MIME[ext] || "text/html; charset=utf-8" });
      res.end(html);
      return;
    }
    res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
    __aeNodeFs.createReadStream(filePath).pipe(res);
  } else {
    res.writeHead(404, { "Content-Type": "text/plain" });
    res.end("Not found");
  }
});

if (__aeDevHook && typeof __aeDevHook.attachServer === "function") {
  __aeDevHook.attachServer(server, db);
}

const __aeShutdown = () => {
  try { if (typeof server.closeAllConnections === "function") server.closeAllConnections(); } catch (_) {}
  try { server.close(() => { try { if (db && typeof db.close === "function") db.close(); } catch (_) {} process.exit(0); }); } catch (_) { process.exit(0); }
};
process.on("SIGTERM", __aeShutdown);
process.on("SIGINT", __aeShutdown);

server.listen(PORT, () => {
  const addr = server.address();
  const boundPort = addr && typeof addr === "object" ? addr.port : PORT;
  console.log(`[aether] Full-stack server running at http://localhost:${boundPort} (db=${db.driver})`);
});
"#,
    );

    out
}
