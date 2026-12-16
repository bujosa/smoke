use crate::ast::*;
use crate::checker::route_param_names;
use crate::codegen::js_expr::*;
use crate::json::escape_str;
use crate::openapi::build_openapi_compact_json;

macro_rules! server_db_helpers_js {
    () => {
        r#"
function __ae_db_plain(v) {
  if (v && typeof v === "object" && v._tag === "Some") return v.value;
  if (v === undefined || (v && typeof v === "object" && v._tag === "None")) return null;
  return v;
}
function __ae_db_is_thenable(v) {
  return Boolean(v && typeof v === "object" && typeof v.then === "function");
}
"#
    };
}

macro_rules! server_auth_core_js {
    () => {
        r#"
const __aeAuthStore = new AsyncLocalStorage();
const __aeAuthSecret = (typeof process !== "undefined" && process.env.AETHER_AUTH_SECRET)
  || crypto.randomBytes(32).toString("hex");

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
"#
    };
}

macro_rules! server_auth_api_js {
    () => {
        r#"
let __aeTestAuthUser = null;

function __aeSignPayload(payload) {
  const body = Buffer.from(JSON.stringify(payload), "utf8").toString("base64url");
  const sig = crypto.createHmac("sha256", __aeAuthSecret).update(body).digest("base64url");
  return `${body}.${sig}`;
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
  hmac_sha256(secret, payload) {
    return crypto.createHmac("sha256", String(secret)).update(String(payload)).digest("hex");
  },
  timing_safe_eq(a, b) {
    const ba = Buffer.from(String(a ?? ""), "utf8");
    const bb = Buffer.from(String(b ?? ""), "utf8");
    if (ba.length !== bb.length) return false;
    return crypto.timingSafeEqual(ba, bb);
  },
  act_as(id, role = "user") {
    __aeTestAuthUser = { id: String(id), role: String(role) };
  },
  clear() {
    __aeTestAuthUser = null;
  },
};
"#
    };
}

macro_rules! server_fs_js {
    () => {
        r#"
// ---- fs: sandboxed server file storage (uses [fs.read] / [fs.write]) ----
const __aeMemFs = new Map();
function __aeFsSafeRel(rel) {
  const clean = String(rel || "").replace(/\\/g, "/").replace(/^\/+/, "");
  if (!clean || clean.split("/").some((seg) => seg === ".." || seg === ".")) {
    return null;
  }
  return clean;
}
function __aeFsDefaultDataDir() {
  if (typeof path === "undefined" || typeof process === "undefined") return ".onza-data";
  const onzaDir = path.resolve(process.cwd(), ".onza-data");
  const legacyDir = path.resolve(process.cwd(), ".aether-data");
  if (typeof __aeNodeFs !== "undefined" && !__aeNodeFs.existsSync(onzaDir) && __aeNodeFs.existsSync(legacyDir)) {
    return legacyDir;
  }
  return onzaDir;
}
function __aeFsResolve(rel) {
  const clean = __aeFsSafeRel(rel);
  if (!clean) return null;
  const root = (typeof process !== "undefined" && process.env && process.env.AETHER_FS_ROOT)
    ? path.resolve(process.env.AETHER_FS_ROOT)
    : path.join(__aeFsDefaultDataDir(), "files");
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
"#
    };
}

macro_rules! server_http_ctx_js {
    () => {
        r#"
// ---- http: per-request server metadata, context & response headers ----
const __aeTestHttpHeaders = new Map();
const __aeTestHttpCtx = new Map();
const http = {
  header(name) {
    const k = String(name || "").toLowerCase();
    const store = __aeAuthStore.getStore();
    if (store && store.req && store.req.headers) {
      const v = store.req.headers[k];
      if (v !== undefined) return some(Array.isArray(v) ? v.join(", ") : String(v));
    }
    if (__aeTestHttpHeaders.has(k)) return some(__aeTestHttpHeaders.get(k));
    return None;
  },
  cookie(name) {
    const target = String(name || "").trim();
    if (!target) return None;
    const hdr = http.header("cookie");
    if (!hdr || hdr._tag !== "Some") return None;
    for (const part of String(hdr.value).split(";")) {
      const eq = part.indexOf("=");
      if (eq < 0) continue;
      if (part.slice(0, eq).trim() === target) {
        try { return some(decodeURIComponent(part.slice(eq + 1).trim())); }
        catch (_) { return some(part.slice(eq + 1).trim()); }
      }
    }
    return None;
  },
  method() {
    const store = __aeAuthStore.getStore();
    return (store && store.req && store.req.method) || "";
  },
  path() {
    const store = __aeAuthStore.getStore();
    return (store && store.req && store.req.path) || "";
  },
  ip() {
    const store = __aeAuthStore.getStore();
    return (store && store.req && store.req.ip) || "";
  },
  ctx(key) {
    const k = String(key || "");
    const store = __aeAuthStore.getStore();
    if (store && store.req && store.req.ctx && store.req.ctx.has(k)) return some(store.req.ctx.get(k));
    if (__aeTestHttpCtx.has(k)) return some(__aeTestHttpCtx.get(k));
    return None;
  },
  set_ctx(key, val) {
    const k = String(key || "");
    const v = String(val ?? "");
    const store = __aeAuthStore.getStore();
    if (store && store.req) {
      if (!store.req.ctx) store.req.ctx = new Map();
      store.req.ctx.set(k, v);
    } else {
      __aeTestHttpCtx.set(k, v);
    }
  },
  set_response_header(name, val) {
    const store = __aeAuthStore.getStore();
    if (store && store.req) {
      if (!store.req.resHeaders) store.req.resHeaders = Object.create(null);
      store.req.resHeaders[String(name)] = String(val ?? "");
    }
  },
  set_cookie(name, val) {
    const store = __aeAuthStore.getStore();
    if (store && store.req) {
      if (!store.req.setCookies) store.req.setCookies = [];
      store.req.setCookies.push(`${String(name)}=${encodeURIComponent(String(val ?? ""))}; Path=/; HttpOnly; SameSite=Lax`);
    }
  },
  mock_header(name, val) {
    __aeTestHttpHeaders.set(String(name || "").toLowerCase(), String(val ?? ""));
  },
  mock_clear() {
    __aeTestHttpHeaders.clear();
    __aeTestHttpCtx.clear();
  },
  set_header(name, val) {
    __aeTestHttpHeaders.set(String(name || "").toLowerCase(), String(val ?? ""));
  },
  clear() {
    __aeTestHttpHeaders.clear();
    __aeTestHttpCtx.clear();
  },
};
function __ae_http_reset() { __aeTestHttpHeaders.clear(); __aeTestHttpCtx.clear(); }
"#
    };
}

macro_rules! server_env_js {
    () => {
        r#"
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
"#
    };
}

macro_rules! server_realtime_js {
    () => {
        r#"
// ---- realtime: bidirectional WebSocket pub/sub & presence rooms (uses [net]) ----
const __aeWsRooms = new Map();
function __aeWsJoin(channel, client) {
  const ch = String(channel || "default");
  if (!__aeWsRooms.has(ch)) __aeWsRooms.set(ch, new Set());
  __aeWsRooms.get(ch).add(client);
  return __aeWsRooms.get(ch).size;
}
function __aeWsLeave(channel, client) {
  const ch = String(channel || "default");
  const set = __aeWsRooms.get(ch);
  if (!set) return 0;
  set.delete(client);
  if (set.size === 0) __aeWsRooms.delete(ch);
  return set.size;
}
function __aeWsBroadcast(channel, payload) {
  const ch = String(channel || "default");
  const set = __aeWsRooms.get(ch);
  if (!set || set.size === 0) return 0;
  const frame = JSON.stringify({ channel: ch, payload: String(payload), presence: set.size, ts: Date.now() });
  let count = 0;
  for (const client of Array.from(set)) {
    try { client.send(frame); count++; } catch (_) { set.delete(client); }
  }
  return count;
}
function __aeWsStats(filterChannel) {
  const channels = {};
  let total = 0;
  for (const [ch, set] of __aeWsRooms.entries()) {
    if (!filterChannel || filterChannel === ch) channels[ch] = set.size;
    total += set.size;
  }
  return { channels, total };
}
const realtime = {
  async publish(channel, payload) {
    __aeWsBroadcast(channel, payload);
    return true;
  },
  async presence(channel) {
    const set = __aeWsRooms.get(String(channel || "default"));
    return set ? set.size : 0;
  },
};
"#
    };
}

macro_rules! sqlite_driver_js {
    () => {
        r#"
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
        throw Object.assign(new Error(`${op} failed: UNIQUE constraint failed: ${name}.${f.name}`), { __aeConflict: true });
      }
    }
  }
  function checkForeignKeys(op, name, record, tablesRef) {
    const t = schema[name];
    if (!t) return;
    for (const f of t.fields) {
      if (!f.ref) continue;
      const v = __ae_db_plain(record[f.name]);
      if (v === null || v === undefined) continue;
      const parentRows = tablesRef.get(f.ref.model) || [];
      if (!parentRows.some((r) => r && r.id === v)) {
        throw new Error(`${op} failed: FOREIGN KEY constraint failed: ${name}.${f.name} -> ${f.ref.model}.id`);
      }
    }
  }
  function applyDeleteCascade(next, parentName, deletedIds, dirty) {
    if (!deletedIds || deletedIds.size === 0) return;
    for (const [childName, childDef] of Object.entries(schema)) {
      const childRows = next.get(childName);
      if (!childRows || childRows.length === 0) continue;
      for (const f of childDef.fields) {
        if (!f.ref || f.ref.model !== parentName) continue;
        const matching = childRows.filter((r) => r && deletedIds.has(__ae_db_plain(r[f.name])));
        if (matching.length === 0) continue;
        if (f.ref.onDelete === "restrict") {
          throw new Error(`db.delete failed: FOREIGN KEY constraint failed: ${childName}.${f.name} references ${parentName}`);
        } else if (f.ref.onDelete === "set_null") {
          for (const r of matching) r[f.name] = None;
          dirty.add(childName);
        } else if (f.ref.onDelete === "cascade") {
          const childIds = new Set(matching.map((r) => r.id));
          next.set(childName, childRows.filter((r) => !childIds.has(r.id)));
          dirty.add(childName);
          applyDeleteCascade(next, childName, childIds, dirty);
        }
      }
    }
  }
  const hasDeletedFilter = (f) => Boolean(f && Object.keys(f).some((k) => k === "deleted_at" || k.startsWith("deleted_at_")));
  const isAlive = (name, row) => {
    if (!schema[name]?.softDelete) return true;
    const d = row ? __ae_db_plain(row.deleted_at) : null;
    return d === null || d === undefined;
  };
  const activeRows = (name) => table(name).filter((row) => isAlive(name, row));
  return {
    driver: "json",
    ping() { return true; },
    stores() { return { default: { driver: "json", path: jsonPath || "memory", models: Object.keys(schema) } }; },
    __onChange(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    __init(nextSchema) {
      schema = nextSchema || {};
    },
    all(name) {
      return [...activeRows(name)];
    },
    find(name, id) {
      const found = activeRows(name).find((row) => row && row.id === id);
      return found !== undefined ? some(found) : None;
    },
    exists(name, id) {
      return activeRows(name).some((row) => row && row.id === id);
    },
    children(name, fkField, parentId) {
      return activeRows(name).filter((row) => row && row[fkField] === parentId);
    },
    parent(name, fkId) {
      if (fkId === null || fkId === undefined || (fkId && fkId._tag === "None")) return None;
      const key = fkId && fkId._tag === "Some" ? fkId.value : fkId;
      if (key === null || key === undefined || key === "") return None;
      return this.find(name, key);
    },
    where(name, filters) {
      const opts = parseQueryOpts(name, filters, true, true);
      const base = hasDeletedFilter(filters) ? table(name) : activeRows(name);
      return applyOrderAndPaging(base.filter((row) => matchesPreds(row, opts.preds)), opts);
    },
    first(name, filters) {
      const opts = parseQueryOpts(name, filters, true, false);
      const base = hasDeletedFilter(filters) ? table(name) : activeRows(name);
      const list = applyOrderAndPaging(base.filter((row) => matchesPreds(row, opts.preds)), opts);
      return list.length > 0 ? some(list[0]) : None;
    },
    count(name, filters) {
      if (!filters) return activeRows(name).length;
      const opts = parseQueryOpts(name, filters, false, false);
      const base = hasDeletedFilter(filters) ? table(name) : activeRows(name);
      return base.filter((row) => matchesPreds(row, opts.preds)).length;
    },
    search(name, query, opts) {
      const q = String(query ?? "").trim().toLowerCase();
      const o = opts || {};
      let rows = activeRows(name).slice();
      if (q.length > 0) {
        rows = rows.filter((row) => {
          if (!row || typeof row !== "object") return false;
          for (const k of Object.keys(row)) {
            const v = __ae_db_plain(row[k]);
            if (typeof v === "string" && v.toLowerCase().includes(q)) return true;
          }
          return false;
        });
      }
      const off = o.offset != null ? Math.max(0, Number(o.offset) || 0) : 0;
      if (off > 0) rows = rows.slice(off);
      if (o.limit != null) rows = rows.slice(0, Math.max(0, Number(o.limit) || 0));
      return rows;
    },
    insert(name, record) {
      const def = schema[name];
      const rec = def?.timestamps ? { ...record, created_at: record?.created_at || Date.now(), updated_at: Date.now() } : record;
      def?.validate?.(rec);
      requireId("db.insert", name, rec);
      if (table(name).some((row) => row && row.id === rec.id)) {
        throw Object.assign(new Error(`db.insert failed: duplicate id '${rec.id}' in table '${name}' (use db.upsert to replace)`), { __aeConflict: true });
      }
      checkUnique("db.insert", name, rec, null);
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      next.get(name).push(rec);
      checkForeignKeys("db.insert", name, rec, next);
      commitSnapshot(next);
      recordWrite(name);
      return rec;
    },
    upsert(name, record) {
      const def = schema[name];
      const nowMs = Date.now();
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      const rows = next.get(name);
      const idx = rows.findIndex((row) => row && row.id === record?.id);
      let rec = { ...record };
      if (def?.timestamps) {
        rec.created_at = idx >= 0 && rows[idx].created_at ? rows[idx].created_at : (rec.created_at || nowMs);
        rec.updated_at = nowMs;
      }
      if (idx >= 0 && def?.fields) {
        for (const f of def.fields) {
          if (f.immutable && rows[idx][f.name] !== undefined) rec[f.name] = rows[idx][f.name];
        }
      }
      def?.validate?.(rec);
      requireId("db.upsert", name, rec);
      checkUnique("db.upsert", name, rec, rec.id);
      if (idx >= 0) rows[idx] = rec;
      else rows.push(rec);
      checkForeignKeys("db.upsert", name, rec, next);
      commitSnapshot(next);
      recordWrite(name);
      return rec;
    },
    update(name, id, record) {
      const def = schema[name];
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      const rows = next.get(name);
      const idx = rows.findIndex((row) => row && row.id === id && isAlive(name, row));
      let rec = { ...record };
      if (def?.timestamps) rec.updated_at = Date.now();
      if (idx >= 0 && def?.fields) {
        for (const f of def.fields) {
          if (f.immutable && rows[idx][f.name] !== undefined) rec[f.name] = rows[idx][f.name];
        }
      }
      def?.validate?.(rec);
      checkUnique("db.update", name, rec, id);
      if (idx >= 0) {
        rows[idx] = rec;
        checkForeignKeys("db.update", name, rec, next);
        commitSnapshot(next);
        recordWrite(name);
      }
      return rec;
    },
    patch(name, id, fields) {
      const def = schema[name];
      const patchObj = { ...(fields || {}) };
      if (def?.fields) {
        for (const k of Object.keys(patchObj)) {
          if (k === "id") continue;
          const f = def.fields.find((x) => x.name === k);
          if (f && f.immutable) {
            throw Object.assign(new Error(`Cannot modify immutable field '${name}.${k}'`), { __aeImmutable: true });
          }
        }
      }
      if (def?.timestamps) patchObj.updated_at = Date.now();
      def?.validate?.(patchObj);
      const next = cloneTables(tables);
      const rows = next.get(name);
      if (!rows) return None;
      const idx = rows.findIndex((row) => row && row.id === id && isAlive(name, row));
      if (idx < 0) return None;
      const merged = { ...rows[idx], ...patchObj, id };
      checkUnique("db.patch", name, merged, id);
      rows[idx] = merged;
      checkForeignKeys("db.patch", name, merged, next);
      commitSnapshot(next);
      recordWrite(name);
      return some(merged);
    },
    delete(name, id) {
      const next = cloneTables(tables);
      if (!next.has(name)) return false;
      const rows = next.get(name);
      const idx = rows.findIndex((row) => row && row.id === id && isAlive(name, row));
      if (idx >= 0) {
        if (schema[name]?.softDelete) {
          rows[idx] = { ...rows[idx], deleted_at: some(Date.now()) };
          commitSnapshot(next);
          recordWrite(name);
          return true;
        }
        rows.splice(idx, 1);
        const dirty = new Set();
        applyDeleteCascade(next, name, new Set([id]), dirty);
        commitSnapshot(next);
        recordWrite(name);
        for (const m of dirty) recordWrite(m);
        return true;
      }
      return false;
    },
    delete_where(name, filters) {
      const opts = parseQueryOpts(name, filters || {}, false, false);
      const next = cloneTables(tables);
      const rows = next.get(name);
      if (!rows || rows.length === 0) return 0;
      if (schema[name]?.softDelete) {
        let count = 0;
        const ts = some(Date.now());
        for (let i = 0; i < rows.length; i++) {
          if (isAlive(name, rows[i]) && matchesPreds(rows[i], opts.preds)) {
            rows[i] = { ...rows[i], deleted_at: ts };
            count++;
          }
        }
        if (count > 0) {
          commitSnapshot(next);
          recordWrite(name);
        }
        return count;
      }
      const keep = [];
      const removedIds = new Set();
      for (const r of rows) {
        if (matchesPreds(r, opts.preds)) removedIds.add(r.id);
        else keep.push(r);
      }
      if (removedIds.size === 0) return 0;
      next.set(name, keep);
      const dirty = new Set();
      applyDeleteCascade(next, name, removedIds, dirty);
      commitSnapshot(next);
      recordWrite(name);
      for (const m of dirty) recordWrite(m);
      return removedIds.size;
    },
    transaction(fn) {
      const undoJobs = __aeVolatileQueue.snapshot();
      txStack.push(tables);
      txDirty.push(new Set());
      let result;
      try {
        result = fn();
      } catch (e) {
        undoJobs();
        tables = txStack.pop();
        txDirty.pop();
        if (e && e.__aeBail === true) return e.v;
        throw e;
      }
      if (__ae_db_is_thenable(result)) {
        undoJobs();
        tables = txStack.pop();
        txDirty.pop();
        throw new Error("db.transaction callback must be synchronous");
      }
      if (result && result._tag === "Err") {
        undoJobs();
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
          undoJobs();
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
  try { conn.exec("PRAGMA foreign_keys = ON;"); } catch (_) {}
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
        conn.exec(`CREATE UNIQUE INDEX IF NOT EXISTS ${q("uidx_" + t.sqlName + "_" + f.name)} ON ${q(t.sqlName)}(${q(f.name)})`);
      } else if (f.indexed) {
        // idx_<table>_seq belongs to the internal _seq column.
        const name = f.name.toLowerCase() === "seq" ? "aether_seq_field_" + t.sqlName : "idx_" + t.sqlName + "_" + f.name;
        conn.exec(`CREATE INDEX IF NOT EXISTS ${q(name)} ON ${q(t.sqlName)}(${q(f.name)})`);
      }
    }
  }
  function columnDef(f) {
    let def = `${q(f.name)} ${SQL_TYPE[f.kind]}`;
    if (f.ref) {
      const act = f.ref.onDelete === "cascade" ? "CASCADE" : f.ref.onDelete === "set_null" ? "SET NULL" : "RESTRICT";
      const targetTable = schema[f.ref.model]?.sqlName || f.ref.model;
      def += ` REFERENCES ${q(targetTable)}(id) ON DELETE ${act}`;
    }
    return def;
  }
  function createTable(t) {
    const cols = t.cols.map((f) => ", " + columnDef(f)).join("");
    conn.exec(`CREATE TABLE IF NOT EXISTS ${q(t.sqlName)} (id TEXT PRIMARY KEY, _seq INTEGER NOT NULL${cols})`);
    conn.exec(`CREATE INDEX IF NOT EXISTS ${q("idx_" + t.sqlName + "_seq")} ON ${q(t.sqlName)}(_seq)`);
    ensureIndexes(t);
  }
  function markDependentTablesDirty(parentName, visited = new Set()) {
    for (const t of Object.values(schema)) {
      if (visited.has(t.name)) continue;
      for (const f of t.cols) {
        if (f.ref && f.ref.model === parentName && (f.ref.onDelete === "cascade" || f.ref.onDelete === "set_null")) {
          visited.add(t.name);
          recordWrite(t.name);
          if (f.ref.onDelete === "cascade") markDependentTablesDirty(t.name, visited);
          break;
        }
      }
    }
  }
  function insertRow(t, record, seqVal, conflict) {
    const names = ["id", "_seq", ...t.cols.map((f) => f.name)];
    const sql = `INSERT ${conflict}INTO ${q(t.sqlName)} (${names.map(q).join(", ")}) VALUES (${names.map(() => "?").join(", ")})`;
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
        sqlName: def.table || name,
        projection: Boolean(def.projection),
        timestamps: Boolean(def.timestamps),
        softDelete: Boolean(def.softDelete),
        validate: def.validate,
        fields,
        cols: fields.filter((f) => f.name !== "id"),
        byName: new Map(fields.map((f) => [f.name, f])),
      };
    }
    stmtCache.clear();
    conn.exec("BEGIN IMMEDIATE");
    try {
      // A backfill may reference a new parent declared later in the source.
      const existingTables = [];
      for (const t of Object.values(schema)) {
        if (t.projection) continue;
        const info = conn.prepare(`PRAGMA table_info(${q(t.sqlName)})`).all();
        if (info.length === 0) createTable(t);
        else existingTables.push([t, info]);
      }
      for (const [t, info] of existingTables) {
        const existing = new Map(info.map((c) => [String(c.name), String(c.type || "").toUpperCase()]));
        if (!existing.has("id") || !existing.has("_seq")) {
          throw new Error(`table '${t.sqlName}' already exists but was not created by Aether`);
        }
        const changed = t.cols.find((f) => existing.has(f.name) && existing.get(f.name) !== SQL_TYPE[f.kind]);
        const added = t.cols.filter((f) => !existing.has(f.name));
        const rowCount = changed || added.length
          ? Number(conn.prepare(`SELECT COUNT(*) AS c FROM ${q(t.sqlName)}`).get().c)
          : 0;
        if (changed) {
          if (rowCount > 0) {
            throw new Error(
              `field '${t.name}.${changed.name}' changed storage type from ${existing.get(changed.name)} to ${SQL_TYPE[changed.kind]} ` +
              `but table '${t.sqlName}' has ${rowCount} row(s); migrate the data manually or restore the previous field type`
            );
          }
          conn.exec(`DROP TABLE ${q(t.sqlName)}`);
          createTable(t);
          continue;
        }
        for (const f of added) {
          if (rowCount > 0 && !f.opt && !f.def) {
            throw new Error(
              `model '${t.name}' added required field '${f.name}' but table '${t.sqlName}' has ${rowCount} existing row(s); ` +
              `give it a default ('${f.name}: Type = value') or make it Option<Type>`
            );
          }
          conn.exec(`ALTER TABLE ${q(t.sqlName)} ADD COLUMN ${columnDef(f)}`);
          if (rowCount > 0 && f.def) {
            conn.prepare(`UPDATE ${q(t.sqlName)} SET ${q(f.name)} = ? WHERE ${q(f.name)} IS NULL`).run(enc(f, f.def()));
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
      if (t.projection) continue;
      const row = conn.prepare(`SELECT COALESCE(MAX(_seq), 0) AS m FROM ${q(t.sqlName)}`).get();
      seq = Math.max(seq, row ? Number(row.m) : 0);
    }
  }
  const hasDeletedFilter = (f) => Boolean(f && Object.keys(f).some((k) => k === "deleted_at" || k.startsWith("deleted_at_")));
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
    if (t.softDelete && !hasDeletedFilter(filters)) {
      clauses.push('"deleted_at" IS NULL');
    }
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

  let jobStore;
  return {
    driver: "sqlite",
    ping() { prep("SELECT 1").get(); return true; },
    stores() { return { default: { driver: "sqlite", path: dbPath, models: Object.values(schema).filter((t) => !t.projection).map((t) => t.name) } }; },
    __queueStore(create = true) {
      if (jobStore) return jobStore;
      if (!create && !tableExists("onza:jobs")) return null;
      const store = __ae_sqlite_queue(conn, prep, dbPath !== ":memory:");
      // First use in a transaction can roll back the queue schema itself.
      if (!txDepth) jobStore = store;
      return store;
    },
    __queueStorage: dbPath === ":memory:" ? "memory" : "sqlite",
    __resetQueue() { this.__queueStore(false)?.reset(); },
    __onChange(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    __init(nextSchema) {
      migrate(nextSchema);
    },
    all(name) {
      const t = tableOf(name);
      const guard = t.softDelete ? ' WHERE "deleted_at" IS NULL' : "";
      return prep(`SELECT * FROM ${q(t.sqlName)}${guard} ORDER BY _seq ASC`).all().map((r) => hydrate(t, r));
    },
    find(name, id) {
      const t = tableOf(name);
      const guard = t.softDelete ? ' AND "deleted_at" IS NULL' : "";
      const row = prep(`SELECT * FROM ${q(t.sqlName)} WHERE id = ?${guard}`).get(String(id));
      return row ? some(hydrate(t, row)) : None;
    },
    exists(name, id) {
      const t = tableOf(name);
      const guard = t.softDelete ? ' AND "deleted_at" IS NULL' : "";
      return Boolean(prep(`SELECT 1 AS x FROM ${q(t.sqlName)} WHERE id = ?${guard}`).get(String(id)));
    },
    children(name, fkField, parentId) {
      return this.where(name, { [String(fkField)]: parentId });
    },
    parent(name, fkId) {
      if (fkId === null || fkId === undefined || (fkId && fkId._tag === "None")) return None;
      const key = fkId && fkId._tag === "Some" ? fkId.value : fkId;
      if (key === null || key === undefined || key === "") return None;
      return this.find(name, key);
    },
    where(name, filters) {
      const t = tableOf(name);
      const b = buildQuery(t, filters, true, true);
      return prep(`SELECT * FROM ${q(t.sqlName)}${b.whereSql}${b.orderSql}${b.pageSql}`).all(...b.params).map((r) => hydrate(t, r));
    },
    first(name, filters) {
      const t = tableOf(name);
      const b = buildQuery(t, filters, true, false);
      const row = prep(`SELECT * FROM ${q(t.sqlName)}${b.whereSql}${b.orderSql} LIMIT 1`).get(...b.params);
      return row ? some(hydrate(t, row)) : None;
    },
    count(name, filters) {
      const t = tableOf(name);
      const b = buildQuery(t, filters, false, false);
      const row = prep(`SELECT COUNT(*) AS c FROM ${q(t.sqlName)}${b.whereSql}`).get(...b.params);
      return row ? Number(row.c) : 0;
    },
    search(name, query, opts) {
      const t = tableOf(name);
      const needle = String(query ?? "").trim().toLowerCase();
      const o = opts || {};
      const params = [];
      const parts = [];
      if (t.softDelete) parts.push('"deleted_at" IS NULL');
      if (needle.length > 0) {
        const textCols = t.fields.filter((f) => f.kind === "text" || f.kind === "json");
        if (textCols.length === 0) return [];
        const pat = `%${needle}%`;
        parts.push("(" + textCols.map((f) => {
          params.push(pat);
          return `LOWER(COALESCE(CAST(${q(f.name)} AS TEXT), '')) LIKE ?`;
        }).join(" OR ") + ")");
      }
      const whereSql = parts.length ? " WHERE " + parts.join(" AND ") : "";
      let pageSql = "";
      if (o.limit != null) {
        pageSql += ` LIMIT ${Math.max(0, Number(o.limit) || 0)}`;
        if (o.offset != null) pageSql += ` OFFSET ${Math.max(0, Number(o.offset) || 0)}`;
      } else if (o.offset != null) {
        pageSql += ` LIMIT -1 OFFSET ${Math.max(0, Number(o.offset) || 0)}`;
      }
      return prep(`SELECT * FROM ${q(t.sqlName)}${whereSql} ORDER BY _seq ASC${pageSql}`).all(...params).map((r) => hydrate(t, r));
    },
    insert(name, record) {
      const t = tableOf(name);
      const nowMs = Date.now();
      const rec = t.timestamps ? { ...record, created_at: record?.created_at || nowMs, updated_at: nowMs } : record;
      t.validate?.(rec);
      if (!rec || rec.id === undefined || rec.id === null) {
        throw new Error(`db.insert("${t.name}") requires a record with an 'id'`);
      }
      if (prep(`SELECT 1 AS x FROM ${q(t.sqlName)} WHERE id = ?`).get(String(rec.id))) {
        throw Object.assign(new Error(`db.insert failed: duplicate id '${rec.id}' in table '${t.name}' (use db.upsert to replace)`), { __aeConflict: true });
      }
      insertRow(t, rec, ++seq, "");
      recordWrite(t.name);
      return rec;
    },
    upsert(name, record) {
      const t = tableOf(name);
      const nowMs = Date.now();
      const rec = t.timestamps ? { ...record, created_at: record?.created_at || nowMs, updated_at: nowMs } : record;
      t.validate?.(rec);
      if (!rec || rec.id === undefined || rec.id === null) {
        throw new Error(`db.upsert("${t.name}") requires a record with an 'id'`);
      }
      const names = ["id", "_seq", ...t.cols.map((f) => f.name)];
      const mutableCols = t.cols.filter((f) => !f.immutable);
      const action = mutableCols.length
        ? "DO UPDATE SET " + mutableCols.map((f) => `${q(f.name)} = excluded.${q(f.name)}`).join(", ")
        : "DO NOTHING";
      const sql = `INSERT INTO ${q(t.sqlName)} (${names.map(q).join(", ")}) VALUES (${names.map(() => "?").join(", ")}) ON CONFLICT(id) ${action}`;
      prep(sql).run(String(rec.id), ++seq, ...t.cols.map((f) => enc(f, valueFor(f, rec))));
      recordWrite(t.name);
      return rec;
    },
    update(name, id, record) {
      const t = tableOf(name);
      const rec = t.timestamps ? { ...record, updated_at: Date.now() } : record;
      t.validate?.(rec);
      const mutableCols = t.cols.filter((f) => !f.immutable);
      if (mutableCols.length === 0) return rec;
      const guard = t.softDelete ? ' AND "deleted_at" IS NULL' : "";
      const sql = `UPDATE ${q(t.sqlName)} SET ${mutableCols.map((f) => `${q(f.name)} = ?`).join(", ")} WHERE id = ?${guard}`;
      const res = prep(sql).run(...mutableCols.map((f) => enc(f, valueFor(f, rec))), String(id));
      if (Number(res && res.changes) > 0) recordWrite(t.name);
      return rec;
    },
    patch(name, id, fields) {
      const t = tableOf(name);
      const patchObj = { ...(fields || {}) };
      for (const k of Object.keys(patchObj)) {
        if (k === "id") continue;
        const f = t.byName.get(k);
        if (!f) throw new Error(`db.patch: model '${t.name}' has no field '${k}'`);
        if (f.immutable) {
          throw Object.assign(new Error(`Cannot modify immutable field '${t.name}.${k}'`), { __aeImmutable: true });
        }
      }
      if (t.timestamps) patchObj.updated_at = Date.now();
      t.validate?.(patchObj);
      const keys = Object.keys(patchObj).filter((k) => k !== "id");
      const guard = t.softDelete ? ' AND "deleted_at" IS NULL' : "";
      if (keys.length === 0) {
        const cur = prep(`SELECT * FROM ${q(t.sqlName)} WHERE id = ?${guard}`).get(String(id));
        return cur ? some(hydrate(t, cur)) : None;
      }
      const cols = keys.map((k) => t.byName.get(k));
      const sql = `UPDATE ${q(t.sqlName)} SET ${cols.map((f) => `${q(f.name)} = ?`).join(", ")} WHERE id = ?${guard}`;
      const res = prep(sql).run(...cols.map((f) => enc(f, patchObj[f.name])), String(id));
      if (Number(res && res.changes) === 0) return None;
      recordWrite(t.name);
      const updated = prep(`SELECT * FROM ${q(t.sqlName)} WHERE id = ?${guard}`).get(String(id));
      return updated ? some(hydrate(t, updated)) : None;
    },
    delete(name, id) {
      const t = tableOf(name);
      if (t.softDelete) {
        const res = prep(`UPDATE ${q(t.sqlName)} SET "deleted_at" = ? WHERE id = ? AND "deleted_at" IS NULL`).run(Date.now(), String(id));
        const deleted = Number(res && res.changes) > 0;
        if (deleted) recordWrite(t.name);
        return deleted;
      }
      const res = prep(`DELETE FROM ${q(t.sqlName)} WHERE id = ?`).run(String(id));
      const deleted = Number(res && res.changes) > 0;
      if (deleted) {
        recordWrite(t.name);
        markDependentTablesDirty(t.name);
      }
      return deleted;
    },
    delete_where(name, filters) {
      const t = tableOf(name);
      const b = buildQuery(t, filters || {}, false, false);
      if (t.softDelete) {
        const res = prep(`UPDATE ${q(t.sqlName)} SET "deleted_at" = ?${b.whereSql}`).run(Date.now(), ...b.params);
        const count = Number(res && res.changes) || 0;
        if (count > 0) recordWrite(t.name);
        return count;
      }
      const res = prep(`DELETE FROM ${q(t.sqlName)}${b.whereSql}`).run(...b.params);
      const count = Number(res && res.changes) || 0;
      if (count > 0) {
        recordWrite(t.name);
        markDependentTablesDirty(t.name);
      }
      return count;
    },
    sql(name, query, params = []) {
      const t = tableOf(name);
      const args = (Array.isArray(params) ? params : []).map((v) =>
        v === true ? 1 : v === false ? 0 : v && v._tag === "Some" ? v.value : v && v._tag === "None" ? null : v
      );
      return prep(String(query)).all(...args).map((r) => hydrate(t, r));
    },
    exec(query, params = []) {
      const args = (Array.isArray(params) ? params : []).map((v) =>
        v === true ? 1 : v === false ? 0 : v && v._tag === "Some" ? v.value : v && v._tag === "None" ? null : v
      );
      const res = prep(String(query)).run(...args);
      const count = Number(res && res.changes) || 0;
      if (count > 0) recordWrite("*");
      return count;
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
      try { conn.exec("PRAGMA foreign_keys = OFF;"); } catch (_) {}
      try {
        for (const t of Object.values(schema)) {
          if (t.projection) continue;
          conn.exec(`DELETE FROM ${q(t.sqlName)}`);
        }
      } finally {
        try { conn.exec("PRAGMA foreign_keys = ON;"); } catch (_) {}
      }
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

  let SqliteCtor = null;
  if (!wantJson) {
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
  }

  function openNamedStore(storeName) {
    const safeName = String(storeName || "default").replace(/[^a-zA-Z0-9_-]/g, "_");
    const __aeDefaultDataDir = () => {
      if (typeof path === "undefined" || typeof process === "undefined") return ".onza-data";
      const onzaDir = path.resolve(process.cwd(), ".onza-data");
      const legacyDir = path.resolve(process.cwd(), ".aether-data");
      if (typeof __aeNodeFs !== "undefined" && !__aeNodeFs.existsSync(onzaDir) && __aeNodeFs.existsSync(legacyDir)) {
        return legacyDir;
      }
      return onzaDir;
    };
    const envKey = "ONZA_DB_" + safeName.toUpperCase() + "_PATH";
    const namedPath = typeof process !== "undefined" ? (process.env[envKey] || "") : "";
    if (SqliteCtor) {
      let dbPath;
      if (isMemory) {
        dbPath = ":memory:";
      } else if (storeName === "default") {
        const ddir = __aeDefaultDataDir();
        const defaultFile = (typeof __aeNodeFs !== "undefined" && !__aeNodeFs.existsSync(path.join(ddir, "onza.db")) && __aeNodeFs.existsSync(path.join(ddir, "aether.db")))
          ? "aether.db"
          : "onza.db";
        dbPath = envPath || (typeof path !== "undefined" && typeof process !== "undefined"
          ? path.join(ddir, defaultFile)
          : ":memory:");
      } else {
        const baseDir = envPath && typeof path !== "undefined"
          ? path.dirname(path.resolve(envPath))
          : (typeof path !== "undefined" && typeof process !== "undefined"
              ? __aeDefaultDataDir()
              : null);
        dbPath = namedPath || (baseDir ? path.join(baseDir, `${safeName}.db`) : ":memory:");
      }
      return createSqliteDb(SqliteCtor, dbPath);
    }
    const jsonPath = isMemory
      ? null
      : (storeName === "default"
          ? (envPath || (typeof path !== "undefined" && typeof process !== "undefined" && typeof __aeNodeFs !== "undefined"
              ? path.join(__aeDefaultDataDir(), "db.json")
              : null))
          : (namedPath || (typeof path !== "undefined" && typeof process !== "undefined" && typeof __aeNodeFs !== "undefined"
              ? path.join(__aeDefaultDataDir(), `${safeName}.json`)
              : null)));
    return createJsonDb(jsonPath);
  }

  const primary = openNamedStore("default");
  const storeMap = new Map([["default", primary]]);
  const modelStore = new Map();
  const modelLists = new Map([["default", []]]);
  const changeListeners = new Set();
  primary.__onChange((models) => {
    for (const fn of changeListeners) {
      try { fn(models); } catch (_) {}
    }
  });
  function forModel(name) {
    return modelStore.get(String(name)) || primary;
  }

  return {
    get driver() { return storeMap.size > 1 ? `polyglot(${primary.driver}x${storeMap.size})` : primary.driver; },
    ...(primary.__queueStore ? {
      get __queueStorage() { return primary.__queueStorage; },
      __queueStore(create = true) { return primary.__queueStore(create); },
      __resetQueue() { primary.__resetQueue?.(); },
    } : {}),
    __onChange(fn) {
      changeListeners.add(fn);
      return () => changeListeners.delete(fn);
    },
    __init(fullSchema) {
      const grouped = new Map();
      modelStore.clear();
      modelLists.clear();
      for (const [mName, def] of Object.entries(fullSchema || {})) {
        const sName = def.db || "default";
        if (!grouped.has(sName)) grouped.set(sName, {});
        grouped.get(sName)[mName] = def;
      }
      if (!grouped.has("default")) grouped.set("default", {});
      for (const [sName, subSchema] of grouped.entries()) {
        let store = storeMap.get(sName);
        if (!store) {
          store = openNamedStore(sName);
          store.__onChange((models) => {
            for (const fn of changeListeners) {
              try { fn(models); } catch (_) {}
            }
          });
          storeMap.set(sName, store);
        }
        store.__init(subSchema);
        const names = Object.keys(subSchema);
        modelLists.set(sName, names);
        for (const mName of names) modelStore.set(mName, store);
      }
    },
    ping() {
      for (const store of storeMap.values()) {
        if (typeof store.ping === "function") store.ping();
      }
      return true;
    },
    stores() {
      const out = {};
      for (const [sName, store] of storeMap.entries()) {
        const info = typeof store.stores === "function" ? store.stores().default : { driver: store.driver };
        const urlEnv = typeof process !== "undefined"
          ? process.env["ORKALIO_DB_" + sName.toUpperCase().replace(/[^A-Z0-9]/g, "_") + "_URL"]
          : "";
        out[sName] = {
          driver: info?.driver || store.driver,
          models: modelLists.get(sName) || [],
          ...(urlEnv ? { configured_uri_scheme: String(urlEnv).split(":")[0] } : {}),
        };
      }
      return out;
    },
    all(name) { return forModel(name).all(name); },
    find(name, id) { return forModel(name).find(name, id); },
    exists(name, id) { return forModel(name).exists(name, id); },
    children(name, fkField, parentId) { return forModel(name).children(name, fkField, parentId); },
    parent(name, fkId) { return forModel(name).parent(name, fkId); },
    where(name, filters) { return forModel(name).where(name, filters); },
    first(name, filters) { return forModel(name).first(name, filters); },
    count(name, filters) { return forModel(name).count(name, filters); },
    search(name, query, opts) { return forModel(name).search(name, query, opts); },
    insert(name, record) { return forModel(name).insert(name, record); },
    upsert(name, record) { return forModel(name).upsert(name, record); },
    update(name, id, record) { return forModel(name).update(name, id, record); },
    patch(name, id, fields) { return forModel(name).patch(name, id, fields); },
    delete(name, id) { return forModel(name).delete(name, id); },
    delete_where(name, filters) { return forModel(name).delete_where(name, filters); },
    sql(name, query, params = []) { return forModel(name).sql(name, query, params); },
    exec(query, params = []) {
      const stores = [...storeMap.values()];
      return stores[0].exec(query, params);
    },
    transaction(fn) {
      const stores = [...storeMap.values()];
      if (stores.length === 1) return stores[0].transaction(fn);
      const runNested = (idx) => idx >= stores.length ? fn() : stores[idx].transaction(() => runNested(idx + 1));
      return runNested(0);
    },
    reset() {
      for (const store of storeMap.values()) store.reset?.();
    },
    close() {
      for (const store of storeMap.values()) store.close?.();
    },
  };
}

const db = await createAetherDb();

"#
    };
}

pub const DB_RUNTIME_JS: &str = concat!(
    include_str!("tasks.js"),
    include_str!("channels.js"),
    server_db_helpers_js!(),
    sqlite_driver_js!(),
    server_auth_core_js!(),
    server_auth_api_js!(),
    server_fs_js!(),
    server_http_ctx_js!(),
    server_env_js!(),
    server_realtime_js!(),
    include_str!("queue_sqlite.js"),
    include_str!("queue.js")
);

const NO_DB_STUB_JS: &str = r#"
const db = {
  driver: "none",
  async __init() {},
  __onChange() { return () => {}; },
  reset() {},
  close() {},
};
"#;

const NO_QUEUE_STUB_JS: &str = r#"
function __ae_queue_register() {}
async function __ae_queue_stats() { return { storage: "none", pending: 0, dead_letters: 0, completed: 0, topics: [] }; }
"#;

fn program_uses_tasks(program: &Program, ctx: &EmitCtx) -> bool {
    !ctx.task_ops.is_empty()
        || !ctx.task_calls.is_empty()
        || program_uses_ident(program, "server.tasks")
        || program_uses_ident(program, "parallel")
        || program_uses_ident(program, "channel")
}

pub(crate) fn program_uses_queue(program: &Program) -> bool {
    program_uses_ident(program, "queue")
        || program.items.iter().any(|it| match it {
            Item::Service(s) => s.methods.iter().any(|m| m.worker_topic.is_some()),
            _ => false,
        })
}

pub(crate) fn program_uses_db(program: &Program) -> bool {
    program_uses_queue(program)
        || program_uses_ident(program, "db")
        || program
            .items
            .iter()
            .any(|it| matches!(it, Item::Model(m) if m.has_db_id()))
}

fn program_uses_cron(program: &Program) -> bool {
    program.items.iter().any(|it| match it {
        Item::Service(s) => s.methods.iter().any(
            |m| matches!(&m.schedule, Some(sc) if matches!(sc.kind, ScheduleKind::CronExpr(_))),
        ),
        _ => false,
    })
}

pub(crate) fn program_has_http_hooks(program: &Program) -> bool {
    program.items.iter().any(|it| match it {
        Item::Fn(f) => f.http_hook.is_some(),
        Item::Service(s) => {
            !s.middlewares.is_empty() || s.methods.iter().any(|m| !m.middlewares.is_empty())
        }
        _ => false,
    })
}

pub(crate) fn emit_http_hooks_js(program: &Program) -> String {
    if !program_has_http_hooks(program) {
        return String::new();
    }
    let mut before_entries = Vec::new();
    let mut after_entries = Vec::new();
    let mut on_error: Option<(&str, usize)> = None;

    for item in &program.items {
        if let Item::Fn(f) = item {
            if let Some(hook) = &f.http_hook {
                match &hook.kind {
                    HttpHookKind::Before(pat) => {
                        let p = pat
                            .as_deref()
                            .map(escape_str)
                            .unwrap_or_else(|| "null".to_string());
                        before_entries.push(format!("{{ pattern: {p}, fn: {} }}", f.name));
                    }
                    HttpHookKind::After(pat) => {
                        let p = pat
                            .as_deref()
                            .map(escape_str)
                            .unwrap_or_else(|| "null".to_string());
                        let takes_status = !f.params.is_empty();
                        after_entries.push(format!(
                            "{{ pattern: {p}, fn: {}, takesStatus: {takes_status} }}",
                            f.name
                        ));
                    }
                    HttpHookKind::OnError => {
                        on_error = Some((f.name.as_str(), f.params.len()));
                    }
                    HttpHookKind::Middleware => {}
                }
            }
        }
    }

    let mut use_entries = Vec::new();
    for item in &program.items {
        if let Item::Service(s) = item {
            for m in &s.methods {
                let mut chain: Vec<&str> = s.middlewares.iter().map(|(n, _)| n.as_str()).collect();
                for (n, _) in &m.middlewares {
                    chain.push(n.as_str());
                }
                if !chain.is_empty() {
                    use_entries.push(format!(
                        "  {}: [{}]",
                        escape_str(&format!("{}.{}", s.name, m.name)),
                        chain.join(", ")
                    ));
                }
            }
        }
    }

    let (oe_fn, oe_arity) = match on_error {
        Some((name, arity)) => (name, arity),
        None => ("null", 0),
    };

    format!(
        r#"
const __aetherBeforeHooks = [{before}];
const __aetherAfterHooks = [{after}];
const __aetherUseMap = {{
{uses}
}};
const __aetherOnError = {oe_fn};
const __aetherOnErrorArity = {oe_arity};

function __ae_hookMatches(pat, p) {{
  if (!pat || pat === "*" || pat === "/*") return true;
  if (pat.endsWith("/*")) {{
    const pre = pat.slice(0, -2);
    return p === pre || p.startsWith(pre + "/");
  }}
  return p === pat;
}}
function __ae_parseHookErr(raw) {{
  const parsed = __ae_errStatusFromMsg(String(raw || "Request rejected"));
  return {{ status: parsed.status, message: parsed.error }};
}}
async function __ae_runBeforeHooks(pathname, svcKey) {{
  for (const h of __aetherBeforeHooks) {{
    if (!__ae_hookMatches(h.pattern, pathname)) continue;
    const r = await h.fn();
    if (r && typeof r === "object" && r._tag === "Err") return __ae_parseHookErr(r.error);
  }}
  const scoped = svcKey && Object.prototype.hasOwnProperty.call(__aetherUseMap, svcKey) ? __aetherUseMap[svcKey] : null;
  if (scoped) {{
    for (const mw of scoped) {{
      const r = await mw();
      if (r && typeof r === "object" && r._tag === "Err") return __ae_parseHookErr(r.error);
    }}
  }}
  return null;
}}
async function __ae_runAfterHooks(pathname, status) {{
  for (const h of __aetherAfterHooks) {{
    if (!__ae_hookMatches(h.pattern, pathname)) continue;
    if (h.takesStatus) await h.fn(status);
    else await h.fn();
  }}
}}
async function __ae_applyOnError(status, message, pathname) {{
  if (!__aetherOnError) return {{ error: message }};
  return __aetherOnErrorArity >= 3
    ? await __aetherOnError(status, message, pathname)
    : await __aetherOnError(status, message);
}}
"#,
        before = before_entries.join(", "),
        after = after_entries.join(", "),
        uses = use_entries.join(",\n"),
        oe_fn = oe_fn,
        oe_arity = oe_arity,
    )
}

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
    m.has_db_id()
}

/// Emits the relational schema registration (`db.__init({...})`): one table per model with an
/// `id` field. Must run after enums/models are defined (field defaults may reference them).
pub fn emit_db_schema_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::from("const __aetherSchema = {\n");
    for item in &program.items {
        let Item::Model(m) = item else { continue };
        if !m.type_params.is_empty() {
            continue;
        }
        let is_projection = !model_has_db_id(m);
        let proj_meta = if is_projection {
            "projection: true, "
        } else {
            ""
        };
        let validate = if !is_projection && m.fields.iter().any(|f| f.constraint.is_some()) {
            format!("validate: __ae_validate_{}, ", m.name)
        } else {
            String::new()
        };
        let table_meta = match &m.table {
            Some(t) => format!("table: {}, ", escape_str(t)),
            None => String::new(),
        };
        let db_meta = match &m.db {
            Some(d) => format!("db: {}, ", escape_str(d)),
            None => String::new(),
        };
        let ts_meta = if m.timestamps {
            "timestamps: true, "
        } else {
            ""
        };
        let sd_meta = if m.soft_delete {
            "softDelete: true, "
        } else {
            ""
        };
        out.push_str(&format!(
            "  {}: {{ {proj_meta}{validate}{table_meta}{db_meta}{ts_meta}{sd_meta}fields: [\n",
            escape_str(&m.name)
        ));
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
            let secret = if f.secret { ", secret: true" } else { "" };
            let immutable = if f.immutable { ", immutable: true" } else { "" };
            let fk = match &f.foreign_key {
                Some(r) => format!(
                    ", ref: {{ model: {}, onDelete: {} }}",
                    escape_str(&r.target_model),
                    escape_str(r.on_delete.as_str())
                ),
                None => String::new(),
            };
            out.push_str(&format!(
                "    {{ name: {}, kind: {}, opt: {}{}{}{}{}{}{} }},\n",
                escape_str(&f.name),
                escape_str(kind),
                opt,
                def,
                idx,
                uniq,
                secret,
                immutable,
                fk
            ));
        }
        out.push_str("  ] },\n");
    }
    out.push_str("};\n");
    // Emit model-exact @secret redaction helpers only when at least one model declares @secret.
    let secret_models: Vec<(&ModelDecl, Vec<&str>)> = program
        .items
        .iter()
        .filter_map(|item| {
            let Item::Model(m) = item else { return None };
            let secrets: Vec<&str> = m
                .fields
                .iter()
                .filter(|f| f.secret)
                .map(|f| f.name.as_str())
                .collect();
            if secrets.is_empty() {
                None
            } else {
                Some((m, secrets))
            }
        })
        .collect();
    if !secret_models.is_empty() {
        out.push_str("const __aeSecretShapes = [\n");
        for (m, secrets) in &secret_models {
            let all_fields: Vec<String> = m.fields.iter().map(|f| escape_str(&f.name)).collect();
            let secret_fields: Vec<String> = secrets.iter().map(|s| escape_str(s)).collect();
            out.push_str(&format!(
                "  {{ keys: [{}], secrets: new Set([{}]) }},\n",
                all_fields.join(", "),
                secret_fields.join(", ")
            ));
        }
        out.push_str(
            r#"];
function __ae_secretKeysFor(obj) {
  if (!obj || typeof obj !== "object" || Array.isArray(obj)) return null;
  for (const s of __aeSecretShapes) {
    if (s.keys.every((k) => Object.prototype.hasOwnProperty.call(obj, k))) return s.secrets;
  }
  return null;
}
function __ae_redactRpc(val) {
  if (val == null || typeof val !== "object") return val;
  if (Array.isArray(val)) return val.map(__ae_redactRpc);
  const redact = __ae_secretKeysFor(val);
  const out = {};
  for (const k of Object.keys(val)) {
    if (redact && redact.has(k)) continue;
    out[k] = __ae_redactRpc(val[k]);
  }
  return out;
}
"#,
        );
    }
    out
}

pub fn emit_services_js(program: &Program, ctx: &EmitCtx) -> String {
    emit_services_marked(program, ctx, false)
}

/// The services, optionally with source map markers on each service, method
/// and statement line.
fn emit_services_marked(program: &Program, ctx: &EmitCtx, mark: bool) -> String {
    use super::sourcemap;
    let mut all = String::new();
    for item in &program.items {
        if let Item::Service(s) = item {
            if mark {
                all.push_str(&sourcemap::mark(s.name_span.start));
            }
            all.push_str(&format!("const {} = {{\n", s.name));
            for m in &s.methods {
                let mut out = String::new();
                let params: Vec<String> = m.params.iter().map(|p| p.name.clone()).collect();
                let needs_admin = m.uses.iter().any(|u| u.name == "auth.admin");
                let needs_user = needs_admin || m.uses.iter().any(|u| u.name == "auth.user");
                let returns_result = m.return_type.as_ref().is_some_and(|t| t.name == "Result");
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
                        out.push_str(
                            "    if (!auth.user) return err(\"Unauthorized: sign in first\");\n",
                        );
                    } else {
                        out.push_str("    if (!auth.user) throw Object.assign(new Error(\"Unauthorized: sign in first\"), { statusCode: 401 });\n");
                    }
                }
                if needs_admin {
                    if returns_result {
                        out.push_str("    if (!auth.admin) return err(\"Forbidden: admin role required\");\n");
                    } else {
                        out.push_str("    if (!auth.admin) throw Object.assign(new Error(\"Forbidden: admin role required\"), { statusCode: 403 });\n");
                    }
                }
                out.push_str(&emit_fn_body(m, ctx, "    ", Some(&s.name)));
                out.push_str("  },\n");
                if mark {
                    out = sourcemap::annotate_fn(&out, m, ctx);
                }
                all.push_str(&out);
            }
            all.push_str("};\n\n");
        }
    }
    all
}

/// Typed RPC argument decoders: every `POST /_aether/rpc/Service/method` payload is validated
/// (arity, primitives, List/Option/Map, model shape + defaults + `where` constraints, unknown
/// keys stripped) before the service method runs.
pub fn emit_rpc_decoders_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::from("const __aetherRpc = {\n");
    for item in &program.items {
        let Item::Service(s) = item else { continue };
        for m in &s.methods {
            let returns_result = m.return_type.as_ref().is_some_and(|t| t.name == "Result");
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

fn is_scalar_type_name(name: &str) -> bool {
    matches!(name, "String" | "Id" | "Int" | "Float" | "Bool")
}

pub(super) const HTTP_RUNTIME_JS: &str = concat!(
    "const __aeRuntimeVersion = \"aether-v",
    env!("CARGO_PKG_VERSION"),
    "\";\n",
    include_str!("routes.js"),
    include_str!("http_contract.js")
);

fn json_expr_for_type(
    ty: &TypeExpr,
    val: &str,
    models: &std::collections::HashSet<&str>,
) -> String {
    match ty.name.as_str() {
        "String" => format!("JSON.stringify({val} ?? \"\")"),
        "Int" | "Float" => format!("(Number.isFinite({val}) ? String({val}) : \"null\")"),
        "Bool" => format!("({val} ? \"true\" : \"false\")"),
        "Option" => {
            let inner = ty
                .args
                .first()
                .map(|t| json_expr_for_type(t, "(__ov)", models))
                .unwrap_or_else(|| "JSON.stringify(__ae_restJson(__ov))".to_string());
            format!(
                "(({val} == null || {val}._tag === \"None\") ? \"null\" : ((__ov) => {inner})({val}._tag === \"Some\" ? {val}.value : {val}))"
            )
        }
        "List" => {
            if let Some(elem) = ty.args.first() {
                let item_fn = json_serializer_fn(elem, models);
                format!("__ae_json_list({val}, {item_fn})")
            } else {
                format!("JSON.stringify(__ae_restJson({val}))")
            }
        }
        name if models.contains(name) => format!("__ae_json_{name}({val})"),
        _ => format!("JSON.stringify(__ae_restJson({val}))"),
    }
}

fn json_serializer_fn(ty: &TypeExpr, models: &std::collections::HashSet<&str>) -> String {
    match ty.name.as_str() {
        "String" => "(v) => JSON.stringify(v ?? \"\")".to_string(),
        "Int" | "Float" => "(v) => Number.isFinite(v) ? String(v) : \"null\"".to_string(),
        "Bool" => "(v) => v ? \"true\" : \"false\"".to_string(),
        "List" => {
            if let Some(elem) = ty.args.first() {
                let elem_fn = json_serializer_fn(elem, models);
                format!("(v) => __ae_json_list(v, {elem_fn})")
            } else {
                "(v) => JSON.stringify(__ae_restJson(v))".to_string()
            }
        }
        name if models.contains(name) => format!("__ae_json_{name}"),
        _ => "(v) => JSON.stringify(__ae_restJson(v))".to_string(),
    }
}

fn emit_compiled_json_serializers(program: &Program) -> (String, std::collections::HashSet<&str>) {
    let mut model_names = std::collections::HashSet::new();
    let mut models = Vec::new();
    for item in &program.items {
        if let Item::Model(m) = item {
            model_names.insert(m.name.as_str());
            models.push(m);
        }
    }
    let has_http = program.items.iter().any(|item| match item {
        Item::Service(s) => s.methods.iter().any(|m| m.http_route.is_some()),
        _ => false,
    });
    if !has_http || models.is_empty() {
        return (String::new(), model_names);
    }
    let mut out = String::new();
    for m in models {
        out.push_str(&format!(
            "function __ae_json_{}(o) {{\n  if (!o || typeof o !== \"object\") return JSON.stringify(o);\n  return ",
            m.name
        ));
        let visible: Vec<&ModelField> = m.fields.iter().filter(|f| !f.secret).collect();
        if visible.is_empty() {
            out.push_str("\"{}\";\n}\n");
            continue;
        }
        let mut parts = Vec::with_capacity(visible.len());
        for (i, f) in visible.iter().enumerate() {
            let prefix = if i == 0 {
                format!("{{\"{}\":", f.name)
            } else {
                format!(",\"{}\":", f.name)
            };
            let access = format!("o.{}", f.name);
            let val_js = json_expr_for_type(&f.ty, &access, &model_names);
            parts.push(format!("{} + {}", escape_str(&prefix), val_js));
        }
        out.push_str(&parts.join(" + "));
        out.push_str(" + \"}\";\n}\n");
    }
    (out, model_names)
}

pub fn emit_http_and_jobs_js(program: &Program, ctx: &EmitCtx) -> String {
    let mut out = String::new();
    let (serializers_js, model_names) = emit_compiled_json_serializers(program);
    out.push_str(&serializers_js);
    out.push_str("const __aetherHttpRoutes = [\n");
    for item in &program.items {
        let Item::Service(s) = item else { continue };
        for m in &s.methods {
            let Some(route) = &m.http_route else { continue };
            let path_params = route_param_names(&route.path);
            let path_set: std::collections::HashSet<&str> =
                path_params.iter().map(|x| x.as_str()).collect();
            let non_path: Vec<&Param> = m
                .params
                .iter()
                .filter(|p| !path_set.contains(p.name.as_str()))
                .collect();
            let has_body_method = matches!(route.method.as_str(), "POST" | "PUT" | "PATCH");
            let raw_body_only = route.takes_raw_body(&non_path);
            let single_complex_body = has_body_method
                && non_path.len() == 1
                && !is_scalar_type_name(&non_path[0].ty.name)
                && !(non_path[0].ty.name == "Option"
                    && non_path[0]
                        .ty
                        .args
                        .first()
                        .is_some_and(|t| is_scalar_type_name(&t.name)));

            let mut arg_exprs = Vec::new();
            for p in &m.params {
                if path_set.contains(p.name.as_str()) {
                    if ctx.enums.contains_key(&p.ty.name) {
                        arg_exprs.push(format!(
                            "__ae_decode_{}(params[{}], {})",
                            p.ty.name,
                            escape_str(&p.name),
                            escape_str(&p.name)
                        ));
                    } else {
                        arg_exprs.push(format!(
                            "__ae_parseScalar(params[{}], {}, {})",
                            escape_str(&p.name),
                            escape_str(&p.ty.name),
                            escape_str(&p.name)
                        ));
                    }
                } else if raw_body_only {
                    arg_exprs.push("rawBody".to_string());
                } else if single_complex_body && p.name == non_path[0].name {
                    arg_exprs.push(format!(
                        "{}(parsedJson, {})",
                        decoder_expr(&p.ty, ctx),
                        escape_str(&p.name)
                    ));
                } else if has_body_method {
                    let dec = decoder_expr(&p.ty, ctx);
                    let k = escape_str(&p.name);
                    if let Some(def) = &p.default {
                        let def_js = emit_expr(def, ctx);
                        arg_exprs.push(format!(
                            "((() => {{ const __v = (parsedJson && typeof parsedJson === \"object\" && !Array.isArray(parsedJson) && Object.prototype.hasOwnProperty.call(parsedJson, {k})) ? parsedJson[{k}] : url.searchParams.get({k}); return __v == null ? ({def_js}) : {dec}(__v, {k}); }})())"
                        ));
                    } else if p.ty.name == "Option" {
                        arg_exprs.push(format!(
                            "((() => {{ const __v = (parsedJson && typeof parsedJson === \"object\" && !Array.isArray(parsedJson) && Object.prototype.hasOwnProperty.call(parsedJson, {k})) ? parsedJson[{k}] : url.searchParams.get({k}); return __v == null ? None : {dec}(__v, {k}); }})())"
                        ));
                    } else {
                        arg_exprs.push(format!(
                            "((() => {{ const __v = (parsedJson && typeof parsedJson === \"object\" && !Array.isArray(parsedJson) && Object.prototype.hasOwnProperty.call(parsedJson, {k})) ? parsedJson[{k}] : url.searchParams.get({k}); return {dec}(__v, {k}); }})())"
                        ));
                    }
                } else {
                    let k = escape_str(&p.name);
                    if let Some(def) = &p.default {
                        let def_js = emit_expr(def, ctx);
                        if p.ty.name == "Option" {
                            let inner_name =
                                p.ty.args
                                    .first()
                                    .map(|t| t.name.as_str())
                                    .unwrap_or("String");
                            if ctx.enums.contains_key(inner_name) {
                                arg_exprs.push(format!(
                                    "((() => {{ const __q = url.searchParams.get({k}); return __q === null ? ({def_js}) : some(__ae_decode_{inner_name}(__q, {k})); }})())"
                                ));
                            } else {
                                arg_exprs.push(format!(
                                    "((() => {{ const __q = url.searchParams.get({k}); return __q === null ? ({def_js}) : some(__ae_parseScalar(__q, {}, {k})); }})())",
                                    escape_str(inner_name)
                                ));
                            }
                        } else if ctx.enums.contains_key(&p.ty.name) {
                            arg_exprs.push(format!(
                                "((() => {{ const __q = url.searchParams.get({k}); return __q === null ? ({def_js}) : __ae_decode_{}(__q, {k}); }})())",
                                p.ty.name
                            ));
                        } else {
                            arg_exprs.push(format!(
                                "((() => {{ const __q = url.searchParams.get({k}); return __q === null ? ({def_js}) : __ae_parseScalar(__q, {}, {k}); }})())",
                                escape_str(&p.ty.name)
                            ));
                        }
                    } else if p.ty.name == "Option" {
                        let inner_name =
                            p.ty.args
                                .first()
                                .map(|t| t.name.as_str())
                                .unwrap_or("String");
                        if ctx.enums.contains_key(inner_name) {
                            arg_exprs.push(format!(
                                "((() => {{ const __q = url.searchParams.get({k}); return __q === null ? None : some(__ae_decode_{inner_name}(__q, {k})); }})())"
                            ));
                        } else {
                            arg_exprs.push(format!(
                                "((() => {{ const __q = url.searchParams.get({k}); return __q === null ? None : some(__ae_parseScalar(__q, {}, {k})); }})())",
                                escape_str(inner_name)
                            ));
                        }
                    } else if ctx.enums.contains_key(&p.ty.name) {
                        arg_exprs.push(format!(
                            "__ae_decode_{}(url.searchParams.get({k}), {k})",
                            p.ty.name
                        ));
                    } else {
                        arg_exprs.push(format!(
                            "__ae_parseScalar(url.searchParams.get({k}), {}, {k})",
                            escape_str(&p.ty.name)
                        ));
                    }
                }
            }

            let returns_result = m.return_type.as_ref().is_some_and(|t| t.name == "Result");
            let returns_option = m.return_type.as_ref().is_some_and(|t| t.name == "Option");
            let auth = if m.uses.iter().any(|u| u.name == "auth.admin") {
                "\"admin\""
            } else if m.uses.iter().any(|u| u.name == "auth.user") {
                "\"user\""
            } else {
                "null"
            };
            let uses_query = arg_exprs.iter().any(|e| e.contains("url.searchParams"));
            let unwrapped_ret = m.return_type.as_ref().and_then(|t| {
                if t.name == "Result" || t.name == "Option" {
                    t.args.first()
                } else {
                    Some(t)
                }
            });
            let serialize_js = match unwrapped_ret {
                Some(t)
                    if matches!(t.name.as_str(), "String" | "Int" | "Float" | "Bool")
                        || model_names.contains(t.name.as_str())
                        || (t.name == "List"
                            && t.args.first().is_some_and(|e| {
                                matches!(e.name.as_str(), "String" | "Int" | "Float" | "Bool")
                                    || model_names.contains(e.name.as_str())
                            })) =>
                {
                    json_serializer_fn(t, &model_names)
                }
                _ => "null".to_string(),
            };
            out.push_str(&format!(
                "  {{ method: {}, path: {}, service: {}, fnName: {}, auth: {}, returnsResult: {}, returnsOption: {}, rawBodyOnly: {}, usesQuery: {}, rateLimit: {}, cacheTtl: {}, serialize: {}, extract: (params, url, rawBody, parsedJson) => [{}] }},\n",
                escape_str(&route.method),
                escape_str(&route.path),
                escape_str(&s.name),
                escape_str(&m.name),
                auth,
                returns_result,
                returns_option,
                raw_body_only,
                uses_query,
                m.rate_limit_rpm.map(|(n, _)| n).unwrap_or(0),
                m.cache_ttl_secs.map(|(n, _)| n).unwrap_or(0),
                serialize_js,
                arg_exprs.join(", ")
            ));
        }
    }
    out.push_str("];\n\n");

    out.push_str("const __ae_httpTable = __ae_routeTable(__aetherHttpRoutes);\n");
    out.push_str("const __aetherPolicy = {\n");
    for item in &program.items {
        let Item::Service(s) = item else { continue };
        for m in &s.methods {
            if m.rate_limit_rpm.is_some() || m.cache_ttl_secs.is_some() {
                out.push_str(&format!(
                    "  {}: {{ rateLimit: {}, cacheTtl: {} }},\n",
                    escape_str(&format!("{}.{}", s.name, m.name)),
                    m.rate_limit_rpm.map(|(n, _)| n).unwrap_or(0),
                    m.cache_ttl_secs.map(|(n, _)| n).unwrap_or(0)
                ));
            }
        }
    }
    out.push_str("};\n\n");

    out.push_str(&format!(
        "const __aetherOpenApiJson = {};\n\n",
        escape_str(&build_openapi_compact_json(program))
    ));

    out.push_str("const __aetherJobs = [\n");
    for item in &program.items {
        let Item::Service(s) = item else { continue };
        for m in &s.methods {
            let Some(sched) = &m.schedule else { continue };
            match &sched.kind {
                ScheduleKind::EverySeconds(secs) => {
                    out.push_str(&format!(
                        "  {{ name: {}, service: {}, fnName: {}, kind: \"every\", seconds: {} }},\n",
                        escape_str(&format!("{}.{}", s.name, m.name)),
                        escape_str(&s.name),
                        escape_str(&m.name),
                        secs
                    ));
                }
                ScheduleKind::CronExpr(expr) => {
                    out.push_str(&format!(
                        "  {{ name: {}, service: {}, fnName: {}, kind: \"cron\", expr: {} }},\n",
                        escape_str(&format!("{}.{}", s.name, m.name)),
                        escape_str(&s.name),
                        escape_str(&m.name),
                        escape_str(expr)
                    ));
                }
            }
        }
    }
    out.push_str("];\n\n");
    out.push_str(&emit_workers_js(program));
    out
}

pub fn emit_workers_js(program: &Program) -> String {
    let mut out = String::new();
    out.push_str("const __aetherWorkers = [\n");
    for item in &program.items {
        if let Item::Service(s) = item {
            for m in &s.methods {
                if let Some((topic, _)) = &m.worker_topic {
                    let retries = m.worker_retries.map(|(n, _)| n.max(1)).unwrap_or(3);
                    out.push_str(&format!(
                        "  {{ topic: {}, retries: {}, service: {}, fnName: {}, run: (payload) => (typeof __aeAuthStore !== \"undefined\" ? __aeAuthStore.run({{ user: null }}, () => {}.{}({})) : {}.{}({})) }},\n",
                        escape_str(topic),
                        retries,
                        escape_str(&s.name),
                        escape_str(&m.name),
                        s.name,
                        m.name,
                        if m.params.is_empty() { "" } else { "payload" },
                        s.name,
                        m.name,
                        if m.params.is_empty() { "" } else { "payload" }
                    ));
                }
            }
        }
    }
    out.push_str("];\n__ae_queue_register(__aetherWorkers);\n\n");
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ServerDbDriver {
    Sqlite,
    Postgres,
    Mysql,
    Mongo,
}

pub fn emit_server(program: &Program) -> String {
    emit_server_with(
        program,
        EmitCtx::from_program(program),
        ServerDbDriver::Sqlite,
        false,
    )
}

/// The server with a Source Map v3 for `server.mjs`, written next to it in
/// `map_dir`. Without the project files there are no positions to map and the
/// code is the same as [`emit_server`], minified if asked.
pub(super) fn emit_server_mapped(
    program: &Program,
    minify: bool,
    files: Option<&crate::span::FileMap>,
    map_dir: &std::path::Path,
) -> (String, Option<String>) {
    let marked = emit_server_with(
        program,
        EmitCtx::from_program(program),
        ServerDbDriver::Sqlite,
        files.is_some(),
    );
    super::sourcemap::finish(
        &marked,
        minify,
        "server.mjs",
        files,
        map_dir,
        super::sourcemap::Content::Server,
    )
}

pub fn emit_postgres_server(program: &Program) -> String {
    emit_server_with(
        program,
        EmitCtx::for_async_db(program),
        ServerDbDriver::Postgres,
        false,
    )
}

pub fn emit_mysql_server(program: &Program) -> String {
    emit_server_with(
        program,
        EmitCtx::for_async_db(program),
        ServerDbDriver::Mysql,
        false,
    )
}

pub fn emit_mongo_server(program: &Program) -> String {
    emit_server_with(
        program,
        EmitCtx::for_async_db(program),
        ServerDbDriver::Mongo,
        false,
    )
}

fn emit_server_with(program: &Program, ctx: EmitCtx, driver: ServerDbDriver, mark: bool) -> String {
    let brand = crate::brand::Brand::for_program(program).title();

    // Service dispatch table and auth requirement metadata
    let mut svc_names = Vec::new();
    let mut auth_entries = Vec::new();
    let mut uses_rate_limit = false;
    let mut uses_cache = false;
    let mut uses_jobs = false;
    for item in &program.items {
        if let Item::Service(s) = item {
            svc_names.push(s.name.clone());
            for m in &s.methods {
                if m.rate_limit_rpm.is_some() {
                    uses_rate_limit = true;
                }
                if m.cache_ttl_secs.is_some() {
                    uses_cache = true;
                }
                if m.schedule.is_some() || m.worker_topic.is_some() {
                    uses_jobs = true;
                }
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

    let needs_tasks = program_uses_tasks(program, &ctx);
    let needs_db = driver != ServerDbDriver::Sqlite || program_uses_db(program);
    let uses_queue = program_uses_queue(program);
    let uses_auth_api = program_uses_ident(program, "auth") || !auth_entries.is_empty();
    let uses_fs = program_uses_ident(program, "fs");
    let uses_http_ctx = program_uses_ident(program, "http");
    let uses_env = program_uses_ident(program, "env");
    let has_hooks = program_has_http_hooks(program);

    let mut body = String::new();
    if needs_tasks {
        body.push_str(include_str!("tasks.js"));
        body.push_str(include_str!("channels.js"));
    }
    if needs_db {
        body.push_str(server_db_helpers_js!());
    }
    match driver {
        ServerDbDriver::Postgres => body.push_str(include_str!("postgres.js")),
        ServerDbDriver::Mysql => body.push_str(include_str!("mysql.js")),
        ServerDbDriver::Mongo => body.push_str(include_str!("mongo.js")),
        ServerDbDriver::Sqlite => {
            if needs_db {
                body.push_str(sqlite_driver_js!());
            } else {
                body.push_str(NO_DB_STUB_JS);
            }
        }
    }
    body.push_str(server_auth_core_js!());
    if uses_auth_api {
        body.push_str(server_auth_api_js!());
    }
    if uses_fs {
        body.push_str(server_fs_js!());
    }
    if uses_http_ctx {
        body.push_str(server_http_ctx_js!());
    }
    if uses_env {
        body.push_str(server_env_js!());
    }
    body.push_str(server_realtime_js!());
    match driver {
        ServerDbDriver::Postgres => body.push_str(include_str!("postgres_queue.js")),
        ServerDbDriver::Mysql => body.push_str(include_str!("mysql_queue.js")),
        ServerDbDriver::Mongo => body.push_str(include_str!("mongo_queue.js")),
        ServerDbDriver::Sqlite => {
            if needs_db && uses_queue {
                body.push_str(include_str!("queue_sqlite.js"));
                body.push_str(include_str!("queue.js"));
            } else {
                body.push_str(NO_QUEUE_STUB_JS);
            }
        }
    }
    body.push_str(&emit_enums_js(program));
    body.push_str(&emit_models_js(program, &ctx));
    let server_fns = emit_server_fns_js(program, &ctx);
    if mark {
        body.push_str(&super::sourcemap::annotate_decls(
            &server_fns,
            program,
            &ctx,
        ));
    } else {
        body.push_str(&server_fns);
    }
    body.push_str(&emit_services_marked(program, &ctx, mark));
    body.push_str(&emit_db_schema_js(program, &ctx));
    if needs_db {
        body.push_str(
            r#"try {
  await db.__init(__aetherSchema);
} catch (e) {
  console.error("[aether] " + (e && e.message ? e.message : e));
  process.exit(1);
}

"#,
        );
    }
    body.push_str(&emit_rpc_decoders_js(program, &ctx));
    body.push_str(HTTP_RUNTIME_JS);
    body.push_str(&emit_http_and_jobs_js(program, &ctx));
    body.push_str(&emit_http_hooks_js(program));

    body.push_str(&format!(
        "const __aetherServices = {{ {} }};\n",
        svc_names.join(", ")
    ));
    if auth_entries.is_empty() {
        body.push_str("const __aetherAuthMeta = {};\n\n");
    } else {
        body.push_str(&format!(
            "const __aetherAuthMeta = {{\n{}\n}};\n\n",
            auth_entries.join(",\n")
        ));
    }

    let needs_req_store = uses_auth_api || uses_http_ctx || has_hooks;
    let use_hook_pipeline = has_hooks || uses_http_ctx;
    body.push_str(&format!("const __aeNeedsReqStore = {needs_req_store};\n"));
    body.push_str(&format!("const __aeHasHooks = {has_hooks};\n"));
    body.push_str(&format!(
        "const __aeUseHookPipeline = {use_hook_pipeline};\n"
    ));
    body.push_str(&format!("const __aeCompilerName = \"{brand}\";\n"));
    let has_views = program.items.iter().any(|i| matches!(i, Item::View(_)));
    body.push_str(&format!("const __aeHasViews = {has_views};\n"));
    let out = &mut body;
    out.push_str(
        r#"const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, "../web");
const PORT = process.env.PORT !== undefined && process.env.PORT !== "" ? Number(process.env.PORT) : 3000;
const __aeHost = process.env.ORKALIO_HOST || undefined;
// Opt-in origin policy for browser traffic. Non-browser clients still need auth.
const __aeOrigins = process.env.ORKALIO_ORIGINS === undefined ? null : new Set(
  process.env.ORKALIO_ORIGINS.split(",").map(value => {
    const text = value.trim();
    let url;
    try { url = new URL(text); } catch {}
    if (!url || !["https:", "http:"].includes(url.protocol) || url.origin !== text) {
      throw new Error("ORKALIO_ORIGINS expects a comma-separated list of exact HTTP(S) origins");
    }
    return text;
  })
);
function __aeOriginAllowed(origin) {
  return !__aeOrigins || origin == null || __aeOrigins.has(origin);
}

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".map": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".ico": "image/x-icon",
  ".txt": "text/plain; charset=utf-8",
  ".md": "text/markdown; charset=utf-8",
  ".pdf": "application/pdf",
  ".gif": "image/gif",
  ".csv": "text/csv; charset=utf-8",
  ".mp4": "video/mp4",
  ".mp3": "audio/mpeg",
  ".zip": "application/zip",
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

const __aeMetrics = {
  startedAt: Date.now(),
  httpRequests: 0,
  httpErrors: 0,
  rpcCalls: 0,
  restCalls: 0,
  cacheHits: 0,
  cacheMisses: 0,
  rateLimited: 0,
  dbWrites: 0,
  latencies: [],
  latencyIdx: 0,
  routes: Object.create(null),
};
function __aeRecordMetric(method, pathname, status, durMs) {
  if (pathname === "/_aether/metrics") return;
  __aeMetrics.httpRequests += 1;
  if (status >= 400) __aeMetrics.httpErrors += 1;
  if (__aeMetrics.latencies.length < 512) __aeMetrics.latencies.push(durMs);
  else {
    __aeMetrics.latencies[__aeMetrics.latencyIdx] = durMs;
    __aeMetrics.latencyIdx = (__aeMetrics.latencyIdx + 1) % 512;
  }
  const key = `${method} ${pathname}`;
  __aeMetrics.routes[key] = (__aeMetrics.routes[key] || 0) + 1;
}
function __aeMetricsSnapshot() {
  const ws = __aeWsStats(null);
  const xs = __aeMetrics.latencies.slice().sort((a, b) => a - b);
  const avg = xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : 0;
  const p95 = xs.length ? xs[Math.min(xs.length - 1, Math.floor(xs.length * 0.95))] : 0;
  return {
    runtime: __aeRuntimeVersion,
    uptime_seconds: Number(((Date.now() - __aeMetrics.startedAt) / 1000).toFixed(2)),
    http_requests_total: __aeMetrics.httpRequests,
    http_errors_total: __aeMetrics.httpErrors,
    rpc_calls_total: __aeMetrics.rpcCalls,
    rest_calls_total: __aeMetrics.restCalls,
    cache_hits_total: __aeMetrics.cacheHits,
    cache_misses_total: __aeMetrics.cacheMisses,
    rate_limited_total: __aeMetrics.rateLimited,
    db_writes_total: __aeMetrics.dbWrites,
    ws_active_clients: ws.total,
    sse_active_clients: __aeLiveClients.size,
    http_duration_ms_avg: Number(avg.toFixed(3)),
    http_duration_ms_p95: Number(p95.toFixed(3)),
    routes: __aeMetrics.routes,
  };
}
function __aeMetricsPrometheus() {
  const s = __aeMetricsSnapshot();
  return [
    '# HELP aether_uptime_seconds Process uptime in seconds.',
    '# TYPE aether_uptime_seconds gauge',
    `aether_uptime_seconds ${s.uptime_seconds}`,
    '# HELP aether_http_requests_total Total HTTP requests handled.',
    '# TYPE aether_http_requests_total counter',
    `aether_http_requests_total ${s.http_requests_total}`,
    '# HELP aether_http_errors_total Total HTTP 4xx/5xx responses.',
    '# TYPE aether_http_errors_total counter',
    `aether_http_errors_total ${s.http_errors_total}`,
    '# HELP aether_rpc_calls_total Total typed RPC calls handled.',
    '# TYPE aether_rpc_calls_total counter',
    `aether_rpc_calls_total ${s.rpc_calls_total}`,
    '# HELP aether_rest_calls_total Total declarative REST/Webhook route calls handled.',
    '# TYPE aether_rest_calls_total counter',
    `aether_rest_calls_total ${s.rest_calls_total}`,
    '# HELP aether_cache_hits_total Response cache hits.',
    '# TYPE aether_cache_hits_total counter',
    `aether_cache_hits_total ${s.cache_hits_total}`,
    '# HELP aether_cache_misses_total Response cache misses.',
    '# TYPE aether_cache_misses_total counter',
    `aether_cache_misses_total ${s.cache_misses_total}`,
    '# HELP aether_rate_limited_total Requests rejected with HTTP 429.',
    '# TYPE aether_rate_limited_total counter',
    `aether_rate_limited_total ${s.rate_limited_total}`,
    '# HELP aether_db_writes_total Total committed database write mutations.',
    '# TYPE aether_db_writes_total counter',
    `aether_db_writes_total ${s.db_writes_total}`,
    '# HELP aether_ws_active_clients Currently connected WebSocket clients.',
    '# TYPE aether_ws_active_clients gauge',
    `aether_ws_active_clients ${s.ws_active_clients}`,
    '# HELP aether_sse_active_clients Currently connected Live SSE clients.',
    '# TYPE aether_sse_active_clients gauge',
    `aether_sse_active_clients ${s.sse_active_clients}`,
    '# HELP aether_http_duration_ms_avg Rolling average HTTP duration in milliseconds.',
    '# TYPE aether_http_duration_ms_avg gauge',
    `aether_http_duration_ms_avg ${s.http_duration_ms_avg}`,
    '# HELP aether_http_duration_ms_p95 Rolling 95th percentile HTTP duration in milliseconds.',
    '# TYPE aether_http_duration_ms_p95 gauge',
    `aether_http_duration_ms_p95 ${s.http_duration_ms_p95}`,
    "",
  ].join("\n");
}

const __aeLogJson = process.env.AETHER_LOG === "json";
const __aeReqPrefix = "ae-" + Date.now().toString(36) + "-";
let __aeReqSeq = 0;
function __aeNextReqId(incoming) {
  if (incoming) {
    const s = String(incoming).trim();
    if (/^[A-Za-z0-9_.:-]{1,128}$/.test(s)) return s;
  }
  return __aeReqPrefix + (++__aeReqSeq).toString(36);
}
function __aeAcceptsGzip(hdr) {
  return Boolean(hdr && /\bgzip\b/i.test(String(hdr)));
}
function __aeApplyMetaHeaders(hdrs, origin, reqId, dur) {
  if (__aeOrigins) {
    delete hdrs["Access-Control-Allow-Origin"];
    if (__aeOrigins.has(origin)) hdrs["Access-Control-Allow-Origin"] = origin;
    hdrs["Vary"] = hdrs["Vary"] ? hdrs["Vary"] + ", Origin" : "Origin";
  }
  if (!hdrs["X-Request-Id"]) hdrs["X-Request-Id"] = reqId;
  if (!hdrs["Server-Timing"]) hdrs["Server-Timing"] = `app;dur=${dur.toFixed(2)}`;
  if (!hdrs["Access-Control-Expose-Headers"]) hdrs["Access-Control-Expose-Headers"] = "X-Request-Id, Server-Timing";
  return hdrs;
}
function __aeWriteHead(req, res, pathname, reqHrStart, reqId, code, hdrs) {
  const dur = Math.max(0, performance.now() - reqHrStart);
  if (!res.__aeMetricRecorded) {
    res.__aeMetricRecorded = true;
    __aeRecordMetric(req.method || "GET", pathname, Number(code) || 200, dur);
  }
  const merged = __aeApplyMetaHeaders(hdrs || {}, req.headers.origin, reqId, dur);
  return res.writeHead(code, merged);
}

function sendRawJson(res, status, jsonStr, extraHeaders = null) {
  const useGzip = jsonStr.length >= 1024 && __aeAcceptsGzip(res.__aeAcceptEnc);
  let body;
  let byteLen;
  if (useGzip) {
    body = __aeNodeZlib.gzipSync(Buffer.from(jsonStr, "utf8"), { level: 6 });
    byteLen = body.length;
  } else {
    body = jsonStr;
    byteLen = Buffer.byteLength(jsonStr);
  }
  const headers = {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": String(byteLen),
    "X-Content-Type-Options": "nosniff",
    "X-Frame-Options": "DENY",
    "Referrer-Policy": "strict-origin-when-cross-origin",
    "Access-Control-Allow-Origin": "*",
    "Access-Control-Allow-Headers": "Content-Type, Authorization",
    "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE, OPTIONS",
  };
  if (useGzip) {
    headers["Content-Encoding"] = "gzip";
    headers["Vary"] = "Accept-Encoding";
  }
  if (extraHeaders) Object.assign(headers, extraHeaders);
  if (res.__aeMeta) {
    const m = res.__aeMeta;
    __aeWriteHead(m.req, res, m.pathname, m.start, m.reqId, status, headers);
  } else {
    res.writeHead(status, headers);
  }
  res.end(body);
}

function sendJson(res, status, payload, extraHeaders = null) {
  sendRawJson(res, status, JSON.stringify(payload), extraHeaders);
}

const __aeOpenApiBuf = Buffer.from(__aetherOpenApiJson, "utf8");
const __aeOpenApiGzip = __aeNodeZlib.gzipSync(__aeOpenApiBuf, { level: 6 });
const __aeOpenApiEtag = `W/"oa-${crypto.createHash("sha1").update(__aeOpenApiBuf).digest("hex").slice(0, 12)}"`;
const __aeStaticCache = new Map();
const __aeCompressibleExts = new Set([".html", ".js", ".mjs", ".css", ".json", ".map", ".svg", ".txt", ".md"]);
function __ae_getStaticAsset(filePath) {
  let cached = __aeStaticCache.get(filePath);
  if (cached) return cached;
  const stat = __aeNodeFs.statSync(filePath);
  const raw = __aeNodeFs.readFileSync(filePath);
  const ext = path.extname(filePath);
  const mime = MIME[ext] || "application/octet-stream";
  const etag = `W/"${stat.size}-${Math.trunc(stat.mtimeMs)}"`;
  const gzip = __aeCompressibleExts.has(ext) && raw.length >= 1024
    ? __aeNodeZlib.gzipSync(raw, { level: 6 })
    : null;
  cached = { raw, gzip, etag, mime, ext };
  if (__aeStaticCache.size < 256) __aeStaticCache.set(filePath, cached);
  return cached;
}

// Page routes are rendered on the server. `ssr.mjs`, next to this file, holds
// every routed view as a pure function from its starting state to HTML. It is
// loaded on the first page request, and again under `dev` when it is rebuilt.
// A missing or failing renderer only costs the prerender: the static shell is
// sent and the browser renders the page.
const __aeWebIndex = path.join(WEB_DIR, "index.html");
const __aeSsr = { on: __aeHasViews && process.env.AETHER_SSR !== "0", file: path.join(__dirname, "ssr.mjs"), stamp: null, mod: null, warned: false };
function __ae_wantsPage(req, pathname) {
  return String(req.headers.accept || "").includes("text/html") || !/\.[A-Za-z0-9]{1,8}$/.test(pathname);
}
async function __ae_ssrPage(doc, pathname) {
  if (!__aeSsr.on) return null;
  try {
    if (!__aeSsr.mod || __aeDevHook) {
      if (!__aeNodeFs.existsSync(__aeSsr.file)) {
        __aeSsr.mod = null;
        __aeSsr.on = Boolean(__aeDevHook);
        return null;
      }
      const stamp = __aeNodeFs.statSync(__aeSsr.file).mtimeMs;
      if (__aeSsr.stamp !== stamp) {
        __aeSsr.mod = await import(new URL("./ssr.mjs?v=" + stamp, import.meta.url).href);
        __aeSsr.stamp = stamp;
      }
    }
    return __aeSsr.mod.pageAsync
      ? await __aeSsr.mod.pageAsync(doc, pathname, __aetherServices)
      : __aeSsr.mod.page(doc, pathname);
  } catch (e) {
    if (!__aeSsr.warned) {
      __aeSsr.warned = true;
      console.error("[aether] Server rendering is off, pages fall back to the static shell:", e && e.message ? e.message : e);
    }
    return null;
  }
}
"#,
    );
    if uses_rate_limit {
        out.push_str(
            r#"
const __aeRateBuckets = new Map();
function __ae_checkRateLimit(key, rpm) {
  if (!rpm || rpm <= 0) return { ok: true, headers: null };
  const nowMs = Date.now();
  const windowMs = 60_000;
  let stamps = __aeRateBuckets.get(key);
  if (!stamps) {
    if (__aeRateBuckets.size > 4096) __aeRateBuckets.clear();
    stamps = [];
    __aeRateBuckets.set(key, stamps);
  }
  while (stamps.length > 0 && nowMs - stamps[0] >= windowMs) stamps.shift();
  if (stamps.length >= rpm) {
    const retryAfter = Math.max(1, Math.ceil((windowMs - (nowMs - stamps[0])) / 1000));
    return {
      ok: false,
      headers: {
        "Retry-After": String(retryAfter),
        "X-RateLimit-Limit": String(rpm),
        "X-RateLimit-Remaining": "0",
      },
    };
  }
  stamps.push(nowMs);
  return {
    ok: true,
    headers: {
      "X-RateLimit-Limit": String(rpm),
      "X-RateLimit-Remaining": String(Math.max(0, rpm - stamps.length)),
    },
  };
}
"#,
        );
    }
    out.push_str("\nlet __aeDbWriteGen = 0;\n");
    if uses_cache {
        out.push_str(
            r#"const __aeCache = new Map();
function __ae_cacheGet(key) {
  const entry = __aeCache.get(key);
  if (!entry) return null;
  if (entry.gen !== __aeDbWriteGen || Date.now() > entry.expiresAt) {
    __aeCache.delete(key);
    return null;
  }
  return entry;
}
function __ae_cacheSet(key, status, payload, ttlSecs, gen) {
  if (!ttlSecs || ttlSecs <= 0 || gen !== __aeDbWriteGen) return;
  if (__aeCache.size >= 500) {
    const first = __aeCache.keys().next().value;
    if (first !== undefined) __aeCache.delete(first);
  }
  __aeCache.set(key, { status, payload, gen, expiresAt: Date.now() + ttlSecs * 1000 });
}
"#,
        );
    } else {
        out.push_str("const __aeCache = { clear() {} };\n");
    }
    out.push_str(
        r#"
const __AETHER_DOCS_HTML = `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"/><meta name="viewport" content="width=device-width,initial-scale=1"/><title>${__aeCompilerName} API Explorer</title><style>:root{--bg:#0b0f19;--surface:#131a2a;--border:#23304d;--text:#eef2ff;--muted:#94a3b8;--accent:#6366f1}*{box-sizing:border-box}body{margin:0;font-family:ui-sans-serif,system-ui,-apple-system,sans-serif;background:var(--bg);color:var(--text);line-height:1.5}header{padding:20px 28px;border-bottom:1px solid var(--border);display:flex;flex-wrap:wrap;gap:14px;align-items:center;justify-content:space-between;background:var(--surface)}.title{font-size:20px;font-weight:700;display:flex;align-items:center;gap:10px}.pill{font-size:11px;padding:3px 9px;border-radius:999px;background:rgba(99,102,241,.2);color:#a5b4fc;font-weight:700}.bar{display:flex;gap:8px;align-items:center;flex-wrap:wrap}input,textarea{background:var(--bg);color:var(--text);border:1px solid var(--border);border-radius:8px;padding:8px 10px;font:13px ui-monospace,SFMono-Regular,monospace}a.btn,button{background:var(--accent);color:#fff;border:0;border-radius:8px;padding:8px 13px;font-weight:600;font-size:13px;cursor:pointer;text-decoration:none}main{max-width:1040px;margin:24px auto;padding:0 20px 60px;display:flex;flex-direction:column;gap:14px}.op{background:var(--surface);border:1px solid var(--border);border-radius:12px;overflow:hidden}.op-head{padding:12px 16px;display:flex;align-items:center;gap:10px;cursor:pointer;flex-wrap:wrap}.m{font-size:11px;font-weight:800;padding:3px 8px;border-radius:6px;text-transform:uppercase;min-width:58px;text-align:center}.m-get{background:rgba(16,185,129,.2);color:#6ee7b7}.m-post{background:rgba(99,102,241,.25);color:#a5b4fc}.m-put,.m-patch{background:rgba(245,158,11,.2);color:#fcd34d}.m-delete{background:rgba(244,63,94,.2);color:#fda4af}.path{font:14px ui-monospace,SFMono-Regular,monospace;font-weight:600}.meta{margin-left:auto;display:flex;gap:6px;font-size:11px;color:var(--muted)}.tag{padding:2px 7px;border-radius:999px;border:1px solid var(--border)}.op-body{display:none;padding:14px 16px;border-top:1px solid var(--border);gap:10px;flex-direction:column}.op.open .op-body{display:flex}pre{margin:0;background:var(--bg);border:1px solid var(--border);border-radius:8px;padding:12px;overflow:auto;font-size:12px;max-height:320px}</style></head><body><header><div class="title"><span>✦</span><span id="api-title">${__aeCompilerName} API Explorer</span><span class="pill">OpenAPI 3.1</span></div><div class="bar"><input id="bearer" placeholder="Bearer token (optional)" size="28"/><a class="btn" href="/_aether/openapi.json" target="_blank">openapi.json</a></div></header><main id="ops">Loading OpenAPI schema...</main><script>(async()=>{const s=await(await fetch("/_aether/openapi.json")).json();document.getElementById("api-title").textContent=(s.info&&s.info.title)||"${__aeCompilerName} API Explorer";const r=document.getElementById("ops");r.innerHTML="";const es=Object.entries(s.paths||{}).sort(([a],[b])=>a.startsWith("/_aether/")===b.startsWith("/_aether/")?a.localeCompare(b):a.startsWith("/_aether/")?1:-1);for(const[p,ms]of es)for(const[m,op]of Object.entries(ms)){const c=document.createElement("div");c.className="op";const b=[];if(op.security)b.push('<span class="tag">Bearer Auth</span>');if(op["x-aether-rate-limit-rpm"])b.push('<span class="tag">'+op["x-aether-rate-limit-rpm"]+' rpm</span>');if(op["x-aether-cache-ttl"])b.push('<span class="tag">cache '+op["x-aether-cache-ttl"]+'s</span>');c.innerHTML='<div class="op-head"><span class="m m-'+m+'">'+m+'</span><span class="path">'+p+'</span><div class="meta">'+b.join("")+'</div></div>';const bd=document.createElement("div");bd.className="op-body";const ui=document.createElement("input");ui.value=p;bd.appendChild(ui);let ra=null;if(["post","put","patch"].includes(m)){ra=document.createElement("textarea");ra.rows=3;ra.value=p.startsWith("/_aether/rpc/")?'{"args": []}':'{}';bd.appendChild(ra)}const bt=document.createElement("button");bt.textContent="Send "+m.toUpperCase();const o=document.createElement("pre");o.textContent="// Response will appear here";bt.onclick=async()=>{const h={},t=document.getElementById("bearer").value.trim();if(t)h.Authorization="Bearer "+t;const i={method:m.toUpperCase(),headers:h};if(ra){h["Content-Type"]="application/json";i.body=ra.value}const t0=performance.now(),res=await fetch(ui.value,i),tx=await res.text(),ms=Math.round(performance.now()-t0);let f=tx;try{f=JSON.stringify(JSON.parse(tx),null,2)}catch(_){}const ch=res.headers.get("x-aether-cache");o.textContent="HTTP "+res.status+" ("+ms+"ms)"+(ch?" [cache: "+ch+"]":"")+"\n\n"+f};bd.append(bt,o);c.querySelector(".op-head").onclick=()=>c.classList.toggle("open");c.appendChild(bd);r.appendChild(c)}})()</script></body></html>`;
"#,
    );
    if program_uses_cron(program) {
        out.push_str(
            r#"
function __ae_cronFieldMatches(field, val, isDow) {
  for (const part of String(field).split(",")) {
    const [base, stepStr] = part.split("/");
    const step = stepStr ? Number(stepStr) : 1;
    if (!Number.isInteger(step) || step <= 0) continue;
    const check = (n) => (isDow && n === 7 ? 0 : n);
    if (base === "*") {
      if (val % step === 0) return true;
    } else if (base.includes("-")) {
      const [aStr, bStr] = base.split("-");
      const a = Number(aStr);
      const b = Number(bStr);
      for (let x = a; x <= b; x += step) {
        if (check(x) === val) return true;
      }
    } else {
      const n = Number(base);
      if (stepStr) {
        if (val >= n && (val - n) % step === 0) return true;
      } else if (check(n) === val) {
        return true;
      }
    }
  }
  return false;
}

function __ae_cronMatches(expr, date) {
  const parts = String(expr).trim().split(/\s+/);
  if (parts.length !== 5) return false;
  return (
    __ae_cronFieldMatches(parts[0], date.getMinutes(), false) &&
    __ae_cronFieldMatches(parts[1], date.getHours(), false) &&
    __ae_cronFieldMatches(parts[2], date.getDate(), false) &&
    __ae_cronFieldMatches(parts[3], date.getMonth() + 1, false) &&
    __ae_cronFieldMatches(parts[4], date.getDay(), true)
  );
}
"#,
        );
    }
    out.push_str(
        r#"
const MAX_BODY_BYTES = 1024 * 1024; // 1 MiB RPC body limit
const MAX_UPLOAD_BYTES = 5 * 1024 * 1024; // 5 MiB binary upload limit
const UPLOAD_ACCESS = process.env.ORKALIO_UPLOAD_ACCESS ?? "public";
if (UPLOAD_ACCESS !== "public" && UPLOAD_ACCESS !== "private") {
  throw new Error("ORKALIO_UPLOAD_ACCESS must be public or private");
}
const UPLOADS_DIR = process.env.AETHER_UPLOADS_DIR
  ? path.resolve(process.env.AETHER_UPLOADS_DIR)
  : process.env.AETHER_DB_MEMORY === "1"
  ? path.join(path.resolve(process.env.TMPDIR || "/tmp"), `aether-uploads-${process.pid}`)
  : path.resolve(__dirname, "../data/uploads");

function readBodyBuffer(req, maxBytes = MAX_UPLOAD_BYTES) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    let aborted = false;
    req.on("data", (chunk) => {
      if (aborted) return;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
      size += buf.length;
      if (size > maxBytes) {
        aborted = true;
        const err = new Error("Payload too large");
        err.statusCode = 413;
        // Stop buffering, but let the server send the 413 response.
        chunks.length = 0;
        reject(err);
        return;
      }
      chunks.push(buf);
    });
    req.on("end", () => { if (!aborted) resolve(Buffer.concat(chunks)); });
    req.on("error", (e) => { if (!aborted) reject(e); });
  });
}

function __aeParseMultipartFile(buf, contentType) {
  const m = /boundary=(?:"([^"]+)"|([^\s;]+))/i.exec(String(contentType || ""));
  if (!m) return null;
  const boundary = Buffer.from("--" + (m[1] || m[2]));
  let pos = buf.indexOf(boundary);
  while (pos >= 0) {
    pos += boundary.length;
    if (buf[pos] === 0x2d && buf[pos + 1] === 0x2d) break;
    if (buf[pos] === 0x0d && buf[pos + 1] === 0x0a) pos += 2;
    const hdrEnd = buf.indexOf(Buffer.from("\r\n\r\n"), pos);
    if (hdrEnd < 0) break;
    const hdrText = buf.subarray(pos, hdrEnd).toString("utf8");
    const nextBoundary = buf.indexOf(boundary, hdrEnd + 4);
    const dataEnd = nextBoundary >= 2 ? nextBoundary - 2 : buf.length;
    const fnMatch = /filename="([^"]+)"/i.exec(hdrText);
    if (fnMatch) {
      const ctMatch = /content-type:\s*([^\r\n;]+)/i.exec(hdrText);
      return {
        filename: fnMatch[1],
        contentType: ctMatch ? ctMatch[1].trim() : "application/octet-stream",
        data: buf.subarray(hdrEnd + 4, Math.max(hdrEnd + 4, dataEnd)),
      };
    }
    pos = nextBoundary;
  }
  return null;
}

function __aeUploadDirectory(req, res) {
  if (UPLOAD_ACCESS === "public") return UPLOADS_DIR;
  res.setHeader("Cache-Control", "private, no-store");
  res.setHeader("Vary", "Authorization");
  const user = extractBearerUser(req);
  if (!user || !user.id) {
    sendJson(res, 401, { error: "Sign in to access files" });
    return null;
  }
  const owner = crypto.createHash("sha256").update(user.id).digest("hex");
  return path.join(UPLOADS_DIR, ".private", owner);
}

function __aeSaveUploadedFile(directory, filename, dataBuf, contentType) {
  __aeNodeFs.mkdirSync(directory, { recursive: true, mode: 0o700 });
  const rawName = path.basename(String(filename || "upload.bin"));
  const safeName = rawName.replace(/[^a-zA-Z0-9._-]/g, "_").replace(/\.{2,}/g, "_").slice(0, 80) || "upload.bin";
  const hash = UPLOAD_ACCESS === "private" ? crypto.randomBytes(16).toString("hex")
    : crypto.createHash("sha256").update(dataBuf).digest("hex").slice(0, 16);
  const key = `${hash}-${safeName}`;
  const fullPath = path.join(directory, key);
  __aeNodeFs.writeFileSync(fullPath, dataBuf, { mode: 0o600 });
  const ext = path.extname(safeName).toLowerCase();
  const mime = contentType && contentType !== "application/octet-stream"
    ? contentType
    : (MIME[ext] || "application/octet-stream");
  return { ok: true, id: key, filename: safeName, url: `/_aether/files/${key}`, size: dataBuf.length, content_type: mime };
}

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
"#,
    );
    if needs_db {
        out.push_str(
            r#"
// ---- Zero-Dep Turso / LibSQL HTTP v2 Pipeline Cloud Sync (AETHER_DB_URL) ----
const __aeCloudSync = (() => {
  const rawUrl = String(process.env.AETHER_DB_URL || process.env.TURSO_DATABASE_URL || "").trim();
  const token = String(process.env.AETHER_DB_TOKEN || process.env.TURSO_AUTH_TOKEN || "").trim();
  if (db.driver === "postgres" || !rawUrl || process.env.AETHER_DB_MEMORY === "1") {
    return { enabled: false, mode: "local", pushed: 0, errors: 0, hydrate: async () => {}, enqueue() {}, flush: async () => {} };
  }
  const httpBase = rawUrl.replace(/^libsql:\/\//i, "https://").replace(/\/+$/, "");
  const endpoint = `${httpBase}/v2/pipeline`;
  let hydrating = false;
  let readyPromise = null;
  let pushed = 0;
  let errors = 0;
  let queue = Promise.resolve();

  async function execPipeline(stmts) {
    const requests = stmts.map((s) => ({
      type: "execute",
      stmt: s.args ? { sql: s.sql, args: s.args.map((a) => ({ type: "text", value: String(a) })) } : { sql: s.sql },
    }));
    requests.push({ type: "close" });
    const hdrs = { "Content-Type": "application/json" };
    if (token) hdrs["Authorization"] = `Bearer ${token}`;
    const res = await fetch(endpoint, { method: "POST", headers: hdrs, body: JSON.stringify({ requests }) });
    if (!res.ok) throw new Error(`LibSQL HTTP ${res.status}: ${(await res.text()).slice(0, 200)}`);
    return res.json();
  }

  return {
    enabled: true,
    mode: "libsql-http",
    get pushed() { return pushed; },
    get errors() { return errors; },
    get ready() { return readyPromise; },
    hydrate() {
      if (readyPromise) return readyPromise;
      readyPromise = (async () => {
        const models = Object.keys(__aetherSchema || {});
        if (models.length === 0) return;
        hydrating = true;
        try {
          const stmts = [];
          for (const m of models) {
            stmts.push({ sql: `CREATE TABLE IF NOT EXISTS "${m}" (id TEXT PRIMARY KEY, _json TEXT NOT NULL)` });
            stmts.push({ sql: `SELECT id, _json FROM "${m}"` });
          }
          const data = await execPipeline(stmts);
          const results = Array.isArray(data && data.results) ? data.results : [];
          for (let i = 0; i < models.length; i++) {
            const m = models[i];
            const sel = results[i * 2 + 1];
            const rows = sel && sel.response && sel.response.result && Array.isArray(sel.response.result.rows)
              ? sel.response.result.rows
              : [];
            for (const row of rows) {
              const rawJson = row[1] && row[1].value !== undefined ? row[1].value : row[1];
              if (typeof rawJson === "string") {
                try { db.upsert(m, JSON.parse(rawJson)); } catch (_) {}
              }
            }
          }
        } catch (e) {
          errors += 1;
          console.error("[aether] cloud DB hydrate warning:", e && e.message ? e.message : e);
        } finally {
          hydrating = false;
          readyPromise = null;
        }
      })();
      return readyPromise;
    },
    enqueue(models) {
      if (hydrating || !Array.isArray(models) || models.length === 0) return;
      const snapshot = models.map((m) => ({ name: m, rows: db.all(m) }));
      queue = queue.then(async () => {
        try {
          const stmts = [];
          for (const { name, rows } of snapshot) {
            stmts.push({ sql: `CREATE TABLE IF NOT EXISTS "${name}" (id TEXT PRIMARY KEY, _json TEXT NOT NULL)` });
            stmts.push({ sql: `DELETE FROM "${name}"` });
            for (const row of rows) {
              stmts.push({
                sql: `INSERT OR REPLACE INTO "${name}" (id, _json) VALUES (?, ?)`,
                args: [String(row.id), JSON.stringify(row)],
              });
            }
          }
          await execPipeline(stmts);
          pushed += 1;
        } catch (e) {
          errors += 1;
          console.error("[aether] cloud DB sync error:", e && e.message ? e.message : e);
        }
      });
    },
    async flush() { await queue; },
  };
})();
"#,
        );
    } else {
        out.push_str(
            "\nconst __aeCloudSync = { enabled: false, mode: \"none\", pushed: 0, errors: 0, ready: null, hydrate: async () => {}, enqueue() {}, flush: async () => {} };\n",
        );
    }
    out.push_str(
        r#"
const __aeLiveClients = new Set();
let __aeLiveSeq = 0;
if (db && typeof db.__onChange === "function") {
  db.__onChange((models) => {
    __aeDbWriteGen += 1;
    __aeMetrics.dbWrites += 1;
    __aeCache.clear();
    __aeCloudSync.enqueue(models);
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

function __ae_reqCtx(req, pathname) {
  const xff = req.headers["x-forwarded-for"];
  const fwd = xff ? String(xff).split(",")[0].trim() : "";
  const ip = fwd || (req.socket && req.socket.remoteAddress) || "127.0.0.1";
  return { headers: req.headers || {}, method: req.method || "GET", path: pathname || "/", ip };
}
function __ae_mergeReqHeaders(reqCtx, extraHdrs) {
  if (!reqCtx || (!reqCtx.resHeaders && (!reqCtx.setCookies || reqCtx.setCookies.length === 0))) return extraHdrs;
  const merged = extraHdrs ? Object.assign({}, extraHdrs) : {};
  if (reqCtx.resHeaders) Object.assign(merged, reqCtx.resHeaders);
  if (reqCtx.setCookies && reqCtx.setCookies.length > 0) merged["Set-Cookie"] = reqCtx.setCookies;
  return merged;
}

const __aeHandleHttp = async (req, res) => {
  if (__aeCloudSync.ready) { try { await __aeCloudSync.ready; } catch (_) {} }
  const __reqHrStart = performance.now();
  const __reqId = __aeNextReqId(req.headers["x-request-id"]);
  res.__aeAcceptEnc = req.headers["accept-encoding"] || "";
  const rawUrl = req.url || "/";
  const qIdx = rawUrl.indexOf("?");
  let pathname = qIdx === -1 ? rawUrl : rawUrl.slice(0, qIdx);
  const search = qIdx === -1 ? "" : rawUrl.slice(qIdx);
  if (pathname.charCodeAt(1) === 95) {
    if (pathname.startsWith("/_orkalio/")) pathname = "/_aether/" + pathname.slice(10);
    else if (pathname.startsWith("/_onza/")) pathname = "/_aether/" + pathname.slice(7);
  }
  let __cachedUrl = null;
  const getUrl = () => __cachedUrl || (__cachedUrl = new URL(pathname + search, "http://localhost"));
  res.__aeMeta = { req, pathname, start: __reqHrStart, reqId: __reqId };
  const writeHead = (code, hdrs) => __aeWriteHead(req, res, pathname, __reqHrStart, __reqId, code, hdrs);
  if (__aeLogJson) {
    res.on("finish", () => {
      const ctx = __ae_reqCtx(req, pathname);
      console.log(JSON.stringify({
        ts: new Date().toISOString(),
        level: res.statusCode >= 500 ? "error" : res.statusCode >= 400 ? "warn" : "info",
        request_id: __reqId,
        method: ctx.method,
        path: ctx.path,
        status: res.statusCode,
        duration_ms: Number((performance.now() - __reqHrStart).toFixed(2)),
        ip: ctx.ip,
      }));
    });
  }

  if (!__aeOriginAllowed(req.headers.origin)) {
    sendJson(res, 403, {error: "Origin not allowed"});
    return;
  }
  if (req.method === "OPTIONS") {
    writeHead(204, {
      "Access-Control-Allow-Origin": "*",
      "Access-Control-Allow-Headers": "Content-Type, Authorization",
      "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE, OPTIONS",
    });
    res.end();
    return;
  }

  if (__aeDevHook && typeof __aeDevHook.handleRequest === "function") {
    const handled = await __aeDevHook.handleRequest(req, res, getUrl());
    if (handled) return;
  }

  if (pathname.charCodeAt(1) === 95) {
  if (pathname === "/_aether/health") {
    const wsStats = __aeWsStats(null);
    const params = search ? getUrl().searchParams : null;
    const deep = params && (params.get("deep") === "1" || params.get("deep") === "true");
    const stores = typeof db.stores === "function" ? db.stores() : { default: { driver: db.driver } };
    let healthy = true;
    let checks = undefined;
    if (deep) {
      checks = {};
      const tDb = performance.now();
      try {
        if (typeof db.ping === "function") await db.ping();
        checks.db = { ok: true, latency_ms: Number((performance.now() - tDb).toFixed(2)) };
      } catch (e) {
        healthy = false;
        checks.db = { ok: false, error: String((e && e.message) || e) };
      }
      const dnsHost = params.get("dns");
      if (dnsHost && /^[A-Za-z0-9.-]{1,253}$/.test(dnsHost)) {
        const tDns = performance.now();
        try {
          const dns = await import("node:dns/promises");
          const recs = await dns.lookup(dnsHost, { all: true });
          const addrs = [];
          for (const r of recs || []) {
            if (r && r.address && !addrs.includes(r.address)) addrs.push(r.address);
          }
          checks.dns = { ok: true, host: dnsHost, addresses: addrs, latency_ms: Number((performance.now() - tDns).toFixed(2)) };
        } catch (e) {
          healthy = false;
          checks.dns = { ok: false, host: dnsHost, error: String((e && e.message) || e) };
        }
      }
    }
    sendJson(res, healthy ? 200 : 503, {
      ok: healthy,
      runtime: __aeRuntimeVersion,
      db_driver: db.driver,
      stores,
      ...(checks ? { checks } : {}),
      cloud_sync: __aeCloudSync.mode,
      cloud_sync_pushed: __aeCloudSync.pushed,
      cloud_sync_errors: __aeCloudSync.errors,
      live_clients: __aeLiveClients.size,
      ws_clients: wsStats.total,
      services: Object.keys(__aetherServices),
      http_routes: __aetherHttpRoutes.length,
      jobs: __aetherJobs.length,
      workers: __aetherWorkers.length,
      openapi: "/_aether/openapi.json",
      docs: "/_aether/docs",
      metrics: "/_aether/metrics",
      queues: "/_aether/queues",
      mailbox: "/_aether/mailbox",
      ws: "/_aether/ws",
      upload: "/_aether/upload",
    });
    return;
  }

  if (pathname === "/_aether/queues" && req.method === "GET") {
    sendJson(res, 200, await __ae_queue_stats(), { "Cache-Control": "no-store" });
    return;
  }

  if (pathname === "/_aether/mailbox" && req.method === "GET") {
    sendJson(res, 200, { count: __aeMailbox.length, messages: __aeMailbox }, { "Cache-Control": "no-store" });
    return;
  }

  if (pathname === "/_aether/metrics" && req.method === "GET") {
    const wantJson = getUrl().searchParams.get("format") === "json"
      || String(req.headers["accept"] || "").includes("application/json");
    if (wantJson) {
      sendJson(res, 200, __aeMetricsSnapshot(), { "Cache-Control": "no-store" });
    } else {
      const text = __aeMetricsPrometheus();
      writeHead(200, {
        "Content-Type": "text/plain; version=0.0.4; charset=utf-8",
        "Content-Length": String(Buffer.byteLength(text)),
        "Cache-Control": "no-store",
        "Access-Control-Allow-Origin": "*",
      });
      res.end(text);
    }
    return;
  }

  if (pathname === "/_aether/upload" && req.method === "POST") {
    const directory = __aeUploadDirectory(req, res);
    if (!directory) return;
    try {
      const ct = String(req.headers["content-type"] || "application/octet-stream");
      const multipart = ct.toLowerCase().includes("multipart/form-data");
      // Bound the envelope separately so a file of exactly 5 MiB still fits.
      const rawBuf = await readBodyBuffer(req, MAX_UPLOAD_BYTES + (multipart ? 16 * 1024 : 0));
      if (rawBuf.length === 0) {
        sendJson(res, 400, { error: "Empty upload payload" });
        return;
      }
      if (multipart) {
        const part = __aeParseMultipartFile(rawBuf, ct);
        if (!part || !part.data || part.data.length === 0) {
          sendJson(res, 400, { error: "Multipart upload missing file part" });
          return;
        }
        if (part.data.length > MAX_UPLOAD_BYTES) {
          sendJson(res, 413, { error: "Uploaded file exceeds 5 MiB limit" });
          return;
        }
        sendJson(res, 201, __aeSaveUploadedFile(directory, part.filename, part.data, part.contentType));
        return;
      }
      if (ct.toLowerCase().includes("application/json")) {
        const parsed = JSON.parse(rawBuf.toString("utf8"));
        const b64 = String(parsed.data_base64 || parsed.data || "").replace(/^data:[^;]+;base64,/, "");
        if (!b64) {
          sendJson(res, 400, { error: "JSON upload requires 'data_base64'" });
          return;
        }
        const dataBuf = Buffer.from(b64, "base64");
        if (dataBuf.length > MAX_UPLOAD_BYTES) {
          sendJson(res, 413, { error: "Uploaded file exceeds 5 MiB limit" });
          return;
        }
        sendJson(res, 201, __aeSaveUploadedFile(directory, parsed.filename || "upload.bin", dataBuf, parsed.content_type || "application/octet-stream"));
        return;
      }
      const headerName = String(req.headers["x-filename"] || getUrl().searchParams.get("filename") || "upload.bin");
      sendJson(res, 201, __aeSaveUploadedFile(directory, headerName, rawBuf, ct.split(";")[0].trim()));
    } catch (e) {
      if (e && e.statusCode === 413) {
        sendJson(res, 413, { error: "Uploaded file exceeds 5 MiB limit" });
        return;
      }
      sendJson(res, 400, { error: "Upload failed" });
    }
    return;
  }

  if (pathname.startsWith("/_aether/files/") && req.method === "GET") {
    const directory = __aeUploadDirectory(req, res);
    if (!directory) return;
    const rawKey = pathname.slice("/_aether/files/".length);
    if (!/^(?:[a-f0-9]{16}|[a-f0-9]{32})-[a-zA-Z0-9._-]{1,80}$/.test(rawKey) || rawKey.includes("..")) {
      sendJson(res, 400, { error: "Invalid file key" });
      return;
    }
    const target = path.join(directory, rawKey);
    if (!__aeNodeFs.existsSync(target) || __aeNodeFs.statSync(target).isDirectory()) {
      sendJson(res, 404, { error: "File not found" });
      return;
    }
    const buf = __aeNodeFs.readFileSync(target);
    if (UPLOAD_ACCESS === "private") {
      writeHead(200, {
        "Content-Type": "application/octet-stream",
        "Content-Disposition": 'attachment; filename="' + rawKey.slice(rawKey.indexOf("-") + 1) + '"',
        "Content-Length": String(buf.length),
        "X-Content-Type-Options": "nosniff",
        "Access-Control-Allow-Origin": "*"
      });
      res.end(buf);
      return;
    }
    const etag = `W/"f-${rawKey.slice(0, 16)}-${buf.length}"`;
    if (req.headers["if-none-match"] === etag) {
      writeHead(304, { ETag: etag, "Access-Control-Allow-Origin": "*" });
      res.end();
      return;
    }
    const ext = path.extname(rawKey).toLowerCase();
    writeHead(200, {
      "Content-Type": MIME[ext] || "application/octet-stream",
      "Content-Length": String(buf.length),
      "ETag": etag,
      "Cache-Control": "public, max-age=31536000, immutable",
      "X-Content-Type-Options": "nosniff",
      "Access-Control-Allow-Origin": "*",
    });
    res.end(buf);
    return;
  }

  if (pathname === "/_aether/ws/stats" && req.method === "GET") {
    sendJson(res, 200, __aeWsStats(getUrl().searchParams.get("channel")));
    return;
  }

  if (pathname === "/_aether/ws/publish" && req.method === "POST") {
    try {
      const raw = await readBody(req);
      const parsed = raw ? JSON.parse(raw) : {};
      const ch = String(parsed.channel || "default");
      const payload = String(parsed.payload ?? "");
      const recipients = typeof __aeWsBroadcast === "function" ? __aeWsBroadcast(ch, payload) : 0;
      sendJson(res, 200, { ok: true, channel: ch, recipients });
    } catch (e) {
      sendJson(res, 400, { error: String(e && e.message ? e.message : "Invalid JSON") });
    }
    return;
  }

  if (pathname === "/_aether/openapi.json") {
    if (req.headers["if-none-match"] === __aeOpenApiEtag) {
      writeHead(304, { ETag: __aeOpenApiEtag, "Access-Control-Allow-Origin": "*" });
      res.end();
      return;
    }
    const acceptGzip = __aeAcceptsGzip(res.__aeAcceptEnc);
    const body = acceptGzip ? __aeOpenApiGzip : __aeOpenApiBuf;
    const hdrs = {
      "Content-Type": "application/json; charset=utf-8",
      "Content-Length": String(body.length),
      "ETag": __aeOpenApiEtag,
      "Cache-Control": "public, max-age=60",
      "X-Content-Type-Options": "nosniff",
      "Access-Control-Allow-Origin": "*",
    };
    if (acceptGzip) {
      hdrs["Content-Encoding"] = "gzip";
      hdrs["Vary"] = "Accept-Encoding";
    }
    writeHead(200, hdrs);
    res.end(body);
    return;
  }

  if (pathname === "/_aether/docs") {
    writeHead(200, {
      "Content-Type": "text/html; charset=utf-8",
      "Content-Length": String(Buffer.byteLength(__AETHER_DOCS_HTML)),
      "X-Content-Type-Options": "nosniff",
      "Referrer-Policy": "strict-origin-when-cross-origin",
    });
    res.end(__AETHER_DOCS_HTML);
    return;
  }

  if (pathname === "/_aether/events") {
    if (req.method !== "GET") {
      sendJson(res, 405, { error: "Method Not Allowed: /_aether/events requires GET" });
      return;
    }
    const rawModels = getUrl().searchParams.get("models");
    const filter = rawModels
      ? new Set(rawModels.split(",").map((s) => s.trim()).filter(Boolean))
      : null;
    writeHead(200, {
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

  if (pathname.startsWith("/_aether/rpc/")) {
    if (req.method !== "POST") {
      sendJson(res, 405, { error: "Method Not Allowed: RPC endpoints require POST" });
      return;
    }
    const contentType = String(req.headers["content-type"] || "").toLowerCase();
    if (!contentType.includes("application/json")) {
      sendJson(res, 415, { error: "Content-Type must be application/json" });
      return;
    }
    const parts = pathname.slice("/_aether/rpc/".length).split("/");
    const [svcName, methodName] = parts;
    const svc = Object.prototype.hasOwnProperty.call(__aetherServices, svcName)
      ? __aetherServices[svcName]
      : null;
    if (!svc || !Object.prototype.hasOwnProperty.call(svc, methodName) || typeof svc[methodName] !== "function") {
      sendJson(res, 404, { error: `Unknown RPC endpoint ${svcName}.${methodName}` });
      return;
    }
    const reqUser = __aeNeedsReqStore ? extractBearerUser(req) : null;
    const requiredAuth = __aetherAuthMeta[`${svcName}.${methodName}`];
    if (requiredAuth === "user" || requiredAuth === "admin") {
      if (!reqUser) {
        sendJson(res, 401, { error: "Unauthorized: missing or invalid token" });
        return;
      }
      if (requiredAuth === "admin" && reqUser.role !== "admin") {
        sendJson(res, 403, { error: "Forbidden: admin role required" });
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
      const policy = Object.prototype.hasOwnProperty.call(__aetherPolicy, rpcKey) ? __aetherPolicy[rpcKey] : null;
      const reqCtx = (policy && policy.rateLimit > 0) || __aeNeedsReqStore ? __ae_reqCtx(req, pathname) : null;
      let extraHdrs = null;
      if (policy && policy.rateLimit > 0) {
        const rl = __ae_checkRateLimit(`${reqCtx.ip}:rpc:${rpcKey}`, policy.rateLimit);
        if (rl.headers) extraHdrs = Object.assign({}, rl.headers);
        if (!rl.ok) {
          __aeMetrics.rateLimited += 1;
          sendJson(res, 429, { error: "Too Many Requests" }, extraHdrs);
          return;
        }
      }
      const cacheKey = policy && policy.cacheTtl > 0
        ? `rpc:${rpcKey}:${reqUser ? reqUser.id + ":" + reqUser.role : "anon"}:${raw}`
        : null;
      if (cacheKey) {
        const hit = __ae_cacheGet(cacheKey);
        if (hit) {
          __aeMetrics.cacheHits += 1;
          __aeMetrics.rpcCalls += 1;
          if (!extraHdrs) extraHdrs = {};
          extraHdrs["X-Onza-Cache"] = "HIT";
          sendJson(res, hit.status, hit.payload, extraHdrs);
          return;
        }
      }
      const rpcMeta = Object.prototype.hasOwnProperty.call(__aetherRpc, rpcKey) ? __aetherRpc[rpcKey] : null;
      let args;
      try {
        args = __ae_rpcArguments(rpcMeta, parsed);
      } catch (e) {
        const msg = `Invalid RPC arguments for ${rpcKey}: ${e && e.message ? e.message : e}`;
        if (rpcMeta && rpcMeta.result) {
          sendJson(res, 200, { result: err(msg) });
        } else {
          sendJson(res, 400, { error: msg });
        }
        return;
      }
      const genBefore = __aeDbWriteGen;
      __aeMetrics.rpcCalls += 1;
      const runRpc = async () => {
        if (__aeHasHooks) {
          const blocked = await __ae_runBeforeHooks(pathname, rpcKey);
          if (blocked) {
            const errPayload = await __ae_applyOnError(blocked.status, blocked.message, pathname);
            await __ae_runAfterHooks(pathname, blocked.status);
            sendJson(res, blocked.status, errPayload, __ae_mergeReqHeaders(reqCtx, extraHdrs));
            return;
          }
        }
        const result = await svc[methodName](...args);
        const payload = { result: typeof __ae_redactRpc === "function" ? __ae_redactRpc(result) : result };
        if (cacheKey) {
          __aeMetrics.cacheMisses += 1;
          __ae_cacheSet(cacheKey, 200, payload, policy.cacheTtl, genBefore);
          if (!extraHdrs) extraHdrs = {};
          extraHdrs["X-Onza-Cache"] = "MISS";
        }
        if (__aeHasHooks) await __ae_runAfterHooks(pathname, 200);
        sendJson(res, 200, payload, __ae_mergeReqHeaders(reqCtx, extraHdrs));
      };
      if (__aeNeedsReqStore) {
        await __aeAuthStore.run({ user: reqUser, req: reqCtx }, runRpc);
      } else {
        await runRpc();
      }
    } catch (e) {
      let errStatus = 500;
      let errMsg = "Internal RPC error";
      if (e && e.statusCode === 413) { errStatus = 413; errMsg = "Request payload exceeds 1 MiB limit"; }
      else if (e && (e.statusCode === 401 || e.statusCode === 403)) { errStatus = e.statusCode; errMsg = e.message || "Unauthorized"; }
      else {
        const failure = __ae_dataFailure(e);
        if (failure) { errStatus = failure.status; errMsg = failure.message; }
        else console.error("[aether] RPC error:", e);
      }
      if (__aeHasHooks) {
        const errCtx = __ae_reqCtx(req, pathname);
        await __aeAuthStore.run({ user: reqUser, req: errCtx }, async () => {
          const errPayload = await __ae_applyOnError(errStatus, errMsg, pathname);
          await __ae_runAfterHooks(pathname, errStatus);
          sendJson(res, errStatus, errPayload, __ae_mergeReqHeaders(errCtx, null));
        });
      } else {
        sendJson(res, errStatus, { error: errMsg });
      }
    }
    return;
  }
  }

  // Declarative HTTP/REST & Webhook routes (@get, @post, @put, @patch, @delete)
  if (__aetherHttpRoutes.length > 0) {
    const matched = __ae_matchRoute(__ae_httpTable, pathname, req.method || "GET");
    if (matched.route) {
      const r = matched.route;
      const reqUser = (__aeNeedsReqStore || r.auth) ? extractBearerUser(req) : null;
      const reqCtx = (r.rateLimit > 0 || __aeNeedsReqStore) ? __ae_reqCtx(req, pathname) : null;
      const sendRestErr = async (status, message, hdrs = null) => {
        if (__aeHasHooks) {
          const ctxObj = reqCtx || __ae_reqCtx(req, pathname);
          await __aeAuthStore.run({ user: reqUser, req: ctxObj }, async () => {
            const payload = await __ae_applyOnError(status, message, pathname);
            await __ae_runAfterHooks(pathname, status);
            sendJson(res, status, payload, __ae_mergeReqHeaders(ctxObj, hdrs));
          });
        } else {
          sendJson(res, status, { error: message }, __ae_mergeReqHeaders(reqCtx, hdrs));
        }
      };
      if (r.auth === "user" || r.auth === "admin") {
        if (!reqUser) {
          await sendRestErr(401, "Unauthorized: missing or invalid token");
          return;
        }
        if (r.auth === "admin" && reqUser.role !== "admin") {
          await sendRestErr(403, "Forbidden: admin role required");
          return;
        }
      }
      try {
        let extraHdrs = null;
        if (r.rateLimit > 0) {
          const rl = __ae_checkRateLimit(`${reqCtx.ip}:http:${r.method}:${r.path}`, r.rateLimit);
          if (rl.headers) extraHdrs = Object.assign({}, rl.headers);
          if (!rl.ok) {
            __aeMetrics.rateLimited += 1;
            await sendRestErr(429, "Too Many Requests", extraHdrs);
            return;
          }
        }
        const cacheKey = r.cacheTtl > 0 && r.method === "GET"
          ? `http:${pathname}${search}:${reqUser ? reqUser.id + ":" + reqUser.role : "anon"}`
          : null;
        if (cacheKey && !__aeHasHooks) {
          const hit = __ae_cacheGet(cacheKey);
          if (hit) {
            __aeMetrics.cacheHits += 1;
            __aeMetrics.restCalls += 1;
            if (!extraHdrs) extraHdrs = {};
            extraHdrs["X-Onza-Cache"] = "HIT";
            if (typeof hit.payload === "string") sendRawJson(res, hit.status, hit.payload, extraHdrs);
            else sendJson(res, hit.status, hit.payload, extraHdrs);
            return;
          }
        }
        let rawBody = "";
        let parsedJson = undefined;
        if (r.method === "POST" || r.method === "PUT" || r.method === "PATCH") {
          rawBody = await readBody(req);
          if (!r.rawBodyOnly && rawBody.trim().length > 0) {
            try {
              parsedJson = JSON.parse(rawBody);
            } catch (_) {
              await sendRestErr(400, "Invalid JSON body");
              return;
            }
          }
        }
        let args;
        try {
          args = r.extract(matched.params, r.usesQuery ? getUrl() : null, rawBody, parsedJson);
        } catch (e) {
          await sendRestErr(400, String((e && e.message) || e));
          return;
        }
        const genBefore = __aeDbWriteGen;
        __aeMetrics.restCalls += 1;
        const svc = __aetherServices[r.service];
        const routeKey = `${r.service}.${r.fnName}`;
        const runRoute = async () => {
          if (__aeHasHooks) {
            const blocked = await __ae_runBeforeHooks(pathname, routeKey);
            if (blocked) {
              const errPayload = await __ae_applyOnError(blocked.status, blocked.message, pathname);
              await __ae_runAfterHooks(pathname, blocked.status);
              sendJson(res, blocked.status, errPayload, __ae_mergeReqHeaders(reqCtx, extraHdrs));
              return;
            }
          }
          if (cacheKey && __aeHasHooks) {
            const hit = __ae_cacheGet(cacheKey);
            if (hit) {
              __aeMetrics.cacheHits += 1;
              if (!extraHdrs) extraHdrs = {};
              extraHdrs["X-Onza-Cache"] = "HIT";
              await __ae_runAfterHooks(pathname, hit.status);
              const hdrs = __ae_mergeReqHeaders(reqCtx, extraHdrs);
              if (typeof hit.payload === "string") sendRawJson(res, hit.status, hit.payload, hdrs);
              else sendJson(res, hit.status, hit.payload, hdrs);
              return;
            }
          }
          const result = await svc[r.fnName](...args);
          const {status: outStatus, json: outJson} = __ae_httpResponseJson(r, result);
          if (outStatus >= 400 && __aeHasHooks && __aetherOnError) {
            let msg = "Request failed";
            try { const p = JSON.parse(outJson); if (p && typeof p.error === "string") msg = p.error; } catch (_) {}
            const formatted = await __ae_applyOnError(outStatus, msg, pathname);
            await __ae_runAfterHooks(pathname, outStatus);
            sendJson(res, outStatus, formatted, __ae_mergeReqHeaders(reqCtx, extraHdrs));
            return;
          }
          if (cacheKey && outStatus === 200) {
            __aeMetrics.cacheMisses += 1;
            __ae_cacheSet(cacheKey, outStatus, outJson, r.cacheTtl, genBefore);
            if (!extraHdrs) extraHdrs = {};
            extraHdrs["X-Onza-Cache"] = "MISS";
          }
          if (__aeHasHooks) await __ae_runAfterHooks(pathname, outStatus);
          sendRawJson(res, outStatus, outJson, __ae_mergeReqHeaders(reqCtx, extraHdrs));
        };
        if (__aeNeedsReqStore) {
          await __aeAuthStore.run({ user: reqUser, req: reqCtx }, runRoute);
        } else {
          await runRoute();
        }
      } catch (e) {
        if (e && e.statusCode === 413) {
          await sendRestErr(413, "Request payload exceeds 1 MiB limit");
          return;
        }
        if (e && (e.statusCode === 401 || e.statusCode === 403)) {
          await sendRestErr(e.statusCode, e.message || "Unauthorized");
          return;
        }
        const failure = __ae_dataFailure(e);
        if (failure) {
          await sendRestErr(failure.status, failure.message);
          return;
        }
        console.error("[aether] HTTP route error:", e);
        await sendRestErr(500, "Internal server error");
      }
      return;
    } else if (matched.allowedMethods.length > 0) {
      sendJson(
        res,
        405,
        { error: `Method Not Allowed: ${req.method} ${pathname}` },
        { Allow: matched.allowedMethods.join(", ") }
      );
      return;
    }
  }

  // Pages are read with GET. Any other method that reaches this point matched no route.
  if (req.method !== "GET" && req.method !== "HEAD") {
    sendJson(res, 404, {
      error: `No route for ${req.method} ${pathname}`,
      routes: __aetherHttpRoutes.map((r) => `${r.method} ${r.path}`),
    });
    return;
  }

  // Static Web Frontend serving with SPA history fallback, in-memory cache, ETag & Gzip
  let relPath = pathname === "/" ? "index.html" : pathname.replace(/^\/+/, "");
  let filePath = path.resolve(WEB_DIR, relPath);
  const insideWeb = filePath === WEB_DIR || filePath.startsWith(WEB_DIR + path.sep);
  if (!insideWeb || !__aeNodeFs.existsSync(filePath) || __aeNodeFs.statSync(filePath).isDirectory()) {
    filePath = path.join(WEB_DIR, "index.html");
  }
  if (__aeNodeFs.existsSync(filePath)) {
    const ext = path.extname(filePath);
    // A page request: send the route rendered inside the document, not the empty shell.
    let ssrHtml = null;
    if (__aeSsr.on && filePath === __aeWebIndex && __ae_wantsPage(req, pathname)) {
      ssrHtml = await __ae_ssrPage(__aeNodeFs.readFileSync(filePath, "utf8"), pathname);
    }
    if (__aeDevHook) {
      if (ext === ".html" && typeof __aeDevHook.transformHtml === "function") {
        const html = __aeDevHook.transformHtml(ssrHtml ?? __aeNodeFs.readFileSync(filePath, "utf8"));
        writeHead(200, { "Content-Type": MIME[ext] || "text/html; charset=utf-8" });
        res.end(html);
        return;
      }
      if (ssrHtml == null) {
        writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
        __aeNodeFs.createReadStream(filePath).pipe(res);
        return;
      }
    }
    if (ssrHtml != null) {
      const raw = Buffer.from(ssrHtml, "utf8");
      const etag = `W/"ssr-${crypto.createHash("sha1").update(raw).digest("hex").slice(0, 16)}"`;
      if (req.headers["if-none-match"] === etag) {
        writeHead(304, { ETag: etag });
        res.end();
        return;
      }
      const useGzip = raw.length >= 1024 && __aeAcceptsGzip(res.__aeAcceptEnc);
      const body = useGzip ? __aeNodeZlib.gzipSync(raw, { level: 4 }) : raw;
      const hdrs = {
        "Content-Type": MIME[".html"],
        "Content-Length": String(body.length),
        "ETag": etag,
        "Cache-Control": "no-cache",
        "X-Content-Type-Options": "nosniff",
        "Referrer-Policy": "strict-origin-when-cross-origin",
        "X-Onza-Render": "server",
      };
      if (useGzip) {
        hdrs["Content-Encoding"] = "gzip";
        hdrs["Vary"] = "Accept-Encoding";
      }
      writeHead(200, hdrs);
      res.end(body);
      return;
    }
    const asset = __ae_getStaticAsset(filePath);
    if (req.headers["if-none-match"] === asset.etag) {
      writeHead(304, { ETag: asset.etag });
      res.end();
      return;
    }
    const useGzip = Boolean(asset.gzip && __aeAcceptsGzip(res.__aeAcceptEnc));
    const body = useGzip ? asset.gzip : asset.raw;
    const hdrs = {
      "Content-Type": asset.mime,
      "Content-Length": String(body.length),
      "ETag": asset.etag,
      "Cache-Control": asset.ext === ".html" ? "no-cache" : "public, max-age=300",
      "X-Content-Type-Options": "nosniff",
      "Referrer-Policy": "strict-origin-when-cross-origin",
    };
    if (useGzip) {
      hdrs["Content-Encoding"] = "gzip";
      hdrs["Vary"] = "Accept-Encoding";
    }
    writeHead(200, hdrs);
    res.end(body);
  } else {
    writeHead(404, { "Content-Type": "text/plain" });
    res.end("Not found");
  }
};

// Pure RFC 6455 WebSocket frame encoder/decoder for Node.js (0 external packages)
function __aeWsEncodeText(text) {
  const payload = Buffer.from(String(text), "utf8");
  const len = payload.length;
  if (len < 126) return Buffer.concat([Buffer.from([0x81, len]), payload]);
  if (len < 65536) {
    const hdr = Buffer.alloc(4);
    hdr[0] = 0x81; hdr[1] = 126; hdr.writeUInt16BE(len, 2);
    return Buffer.concat([hdr, payload]);
  }
  const hdr = Buffer.alloc(10);
  hdr[0] = 0x81; hdr[1] = 127; hdr.writeBigUInt64BE(BigInt(len), 2);
  return Buffer.concat([hdr, payload]);
}

function __aeNodeWsUpgrade(req, socket) {
  const url = new URL(req.url || "/", "http://localhost");
  if (url.pathname.startsWith("/_orkalio/")) url.pathname = "/_aether/" + url.pathname.slice(10);
  else if (url.pathname.startsWith("/_onza/")) url.pathname = "/_aether/" + url.pathname.slice(7);
  if (url.pathname !== "/_aether/ws" || !__aeOriginAllowed(req.headers.origin)) {
    socket.destroy();
    return;
  }
  const key = req.headers["sec-websocket-key"];
  if (!key) { socket.destroy(); return; }
  const accept = crypto
    .createHash("sha1")
    .update(String(key) + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
    .digest("base64");
  socket.write(
    "HTTP/1.1 101 Switching Protocols\r\n" +
    "Upgrade: websocket\r\n" +
    "Connection: Upgrade\r\n" +
    `Sec-WebSocket-Accept: ${accept}\r\n\r\n`
  );
  const channel = url.searchParams.get("channel") || "default";
  const client = {
    send(text) {
      if (!socket.destroyed) socket.write(__aeWsEncodeText(text));
    },
  };
  __aeWsJoin(channel, client);
  let buf = Buffer.alloc(0);
  socket.on("data", (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.length >= 2) {
      const opcode = buf[0] & 0x0f;
      const masked = (buf[1] & 0x80) !== 0;
      let len = buf[1] & 0x7f;
      let offset = 2;
      if (len === 126) {
        if (buf.length < 4) return;
        len = buf.readUInt16BE(2);
        offset = 4;
      } else if (len === 127) {
        if (buf.length < 10) return;
        len = Number(buf.readBigUInt64BE(2));
        offset = 10;
      }
      const need = offset + (masked ? 4 : 0) + len;
      if (buf.length < need) return;
      let data = buf.subarray(offset + (masked ? 4 : 0), need);
      if (masked) {
        const mask = buf.subarray(offset, offset + 4);
        const unmasked = Buffer.alloc(len);
        for (let i = 0; i < len; i++) unmasked[i] = data[i] ^ mask[i & 3];
        data = unmasked;
      }
      buf = buf.subarray(need);
      if (opcode === 0x8) {
        socket.end();
        return;
      } else if (opcode === 0x9) {
        if (!socket.destroyed) socket.write(Buffer.concat([Buffer.from([0x8a, data.length]), data]));
      } else if (opcode === 0x1) {
        const msg = data.toString("utf8");
        let ch = channel;
        let payload = msg;
        try {
          const parsed = JSON.parse(msg);
          if (parsed && typeof parsed.payload === "string") {
            payload = parsed.payload;
            if (parsed.channel) ch = String(parsed.channel);
          }
        } catch (_) {}
        __aeWsBroadcast(ch, payload);
      }
    }
  });
  const cleanup = () => __aeWsLeave(channel, client);
  socket.on("close", cleanup);
  socket.on("error", cleanup);
}

let server;
const __useBunNative = typeof Bun !== "undefined" && typeof Bun.serve === "function" && !__aeDevHook;
if (__useBunNative) {
  const __aeBunRawJson = (webReq, pathname, method, reqHrStart, reqId, status, jsonStr, extraHdrs) => {
    const useGzip = jsonStr.length >= 1024 && __aeAcceptsGzip(webReq.headers.get("accept-encoding"));
    const body = useGzip ? __aeNodeZlib.gzipSync(Buffer.from(jsonStr, "utf8"), { level: 6 }) : jsonStr;
    const dur = Math.max(0, performance.now() - reqHrStart);
    __aeRecordMetric(method, pathname, status, dur);
    let hdrs;
    if (!useGzip && !extraHdrs && !__aeOrigins) {
      hdrs = {
        "Content-Type": "application/json; charset=utf-8",
        "X-Content-Type-Options": "nosniff",
        "X-Frame-Options": "DENY",
        "Referrer-Policy": "strict-origin-when-cross-origin",
        "Access-Control-Allow-Origin": "*",
        "Access-Control-Allow-Headers": "Content-Type, Authorization",
        "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE, OPTIONS",
        "X-Request-Id": reqId,
        "Server-Timing": `app;dur=${dur.toFixed(2)}`,
      };
    } else {
      hdrs = {
        "Content-Type": "application/json; charset=utf-8",
        "X-Content-Type-Options": "nosniff",
        "X-Frame-Options": "DENY",
        "Referrer-Policy": "strict-origin-when-cross-origin",
        "Access-Control-Allow-Origin": "*",
        "Access-Control-Allow-Headers": "Content-Type, Authorization",
        "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE, OPTIONS",
      };
      if (useGzip) {
        hdrs["Content-Encoding"] = "gzip";
        hdrs["Vary"] = "Accept-Encoding";
      }
      if (extraHdrs) Object.assign(hdrs, extraHdrs);
      __aeApplyMetaHeaders(hdrs, __aeOrigins ? webReq.headers.get("origin") : null, reqId, dur);
    }
    if (__aeLogJson) {
      const fwd = (webReq.headers.get("x-forwarded-for") || "").split(",")[0].trim();
      console.log(JSON.stringify({
        ts: new Date().toISOString(),
        request_id: reqId,
        method,
        path: pathname,
        status,
        duration_ms: Number(dur.toFixed(2)),
        ip: fwd || "127.0.0.1",
      }));
    }
    return new Response(body, { status, headers: hdrs });
  };
  const __aeBunJson = (webReq, pathname, method, reqHrStart, reqId, status, payload, extraHdrs) =>
    __aeBunRawJson(webReq, pathname, method, reqHrStart, reqId, status, JSON.stringify(payload), extraHdrs);

  const __aeBunFinishRoute = (webReq, pathname, method, reqHrStart, reqId, r, cacheKey, extraHdrs, result, genBefore) => {
    const { status: outStatus, json: outJson } = __ae_httpResponseJson(r, result);
    if (cacheKey && outStatus === 200) {
      __aeMetrics.cacheMisses += 1;
      __ae_cacheSet(cacheKey, outStatus, outJson, r.cacheTtl, genBefore);
      if (!extraHdrs) extraHdrs = {};
      extraHdrs["X-Onza-Cache"] = "MISS";
    }
    return __aeBunRawJson(webReq, pathname, method, reqHrStart, reqId, outStatus, outJson, extraHdrs);
  };
  const __aeBunHandleErr = (webReq, pathname, method, reqHrStart, reqId, e) => {
    if (e && e.statusCode === 413) return __aeBunJson(webReq, pathname, method, reqHrStart, reqId, 413, { error: "Request payload exceeds 1 MiB limit" }, null);
    if (e && (e.statusCode === 401 || e.statusCode === 403)) return __aeBunJson(webReq, pathname, method, reqHrStart, reqId, e.statusCode, { error: e.message || "Unauthorized" }, null);
    const failure = __ae_dataFailure(e);
    if (failure) return __aeBunJson(webReq, pathname, method, reqHrStart, reqId, failure.status, { error: failure.message }, null);
    console.error("[aether] HTTP route error:", e);
    return __aeBunJson(webReq, pathname, method, reqHrStart, reqId, 500, { error: "Internal server error" }, null);
  };
  const __aeBunInvoke = (webReq, rawUrl, pathname, method, reqHrStart, reqId, r, params, reqUser, reqCtx, cacheKey, extraHdrs, rawBody, parsedJson) => {
    let args;
    try {
      args = r.extract(params, r.usesQuery ? new URL(rawUrl) : null, rawBody, parsedJson);
    } catch (e) {
      return __aeBunJson(webReq, pathname, method, reqHrStart, reqId, 400, { error: String((e && e.message) || e) }, null);
    }
    const genBefore = __aeDbWriteGen;
    __aeMetrics.restCalls += 1;
    const svc = __aetherServices[r.service];
    try {
      const out = __aeNeedsReqStore
        ? __aeAuthStore.run({ user: reqUser, req: reqCtx }, () => svc[r.fnName](...args))
        : svc[r.fnName](...args);
      if (out && typeof out.then === "function") {
        return out.then(
          (val) => __aeBunFinishRoute(webReq, pathname, method, reqHrStart, reqId, r, cacheKey, extraHdrs, val, genBefore),
          (e) => __aeBunHandleErr(webReq, pathname, method, reqHrStart, reqId, e)
        );
      }
      return __aeBunFinishRoute(webReq, pathname, method, reqHrStart, reqId, r, cacheKey, extraHdrs, out, genBefore);
    } catch (e) {
      return __aeBunHandleErr(webReq, pathname, method, reqHrStart, reqId, e);
    }
  };

  const __bunSrv = Bun.serve({
    port: PORT,
    ...(__aeHost ? {hostname: __aeHost} : {}),
    fetch(webReq, bunServer) {
      if (__aeOrigins && !__aeOriginAllowed(webReq.headers.get("origin"))) {
        return Response.json({error: "Origin not allowed"}, {status: 403, headers: {Vary: "Origin"}});
      }
      const rawUrl = webReq.url;
      const slashIdx = rawUrl.indexOf("/", 8);
      const pathAndQuery = slashIdx === -1 ? "/" : rawUrl.slice(slashIdx);
      const qIdx = pathAndQuery.indexOf("?");
      let pathname = qIdx === -1 ? pathAndQuery : pathAndQuery.slice(0, qIdx);
      const search = qIdx === -1 ? "" : pathAndQuery.slice(qIdx);
      if (pathname.charCodeAt(1) === 95) {
        if (pathname.startsWith("/_orkalio/")) pathname = "/_aether/" + pathname.slice(10);
        else if (pathname.startsWith("/_onza/")) pathname = "/_aether/" + pathname.slice(7);
      }
      if (pathname.charCodeAt(1) === 95 && pathname === "/_aether/ws") {
        const ch = (new URL(rawUrl)).searchParams.get("channel") || "default";
        if (bunServer.upgrade(webReq, { data: { channel: ch } })) return;
        return new Response("WebSocket upgrade failed", { status: 400 });
      }
      // Direct native Bun fast path for declarative HTTP routes (zero EventEmitter/Promise/closure overhead)
      const method = webReq.method;
      if (!__aeUseHookPipeline && pathname.charCodeAt(1) !== 95 && __aetherHttpRoutes.length > 0 && method !== "OPTIONS" && !__aeCloudSync.ready) {
        const matched = __ae_matchRoute(__ae_httpTable, pathname, method);
        if (matched.route) {
          const r = matched.route;
          const __reqHrStart = performance.now();
          const __reqId = __aeNextReqId(webReq.headers.get("x-request-id"));
          let reqUser = null;
          if (__aeNeedsReqStore || r.auth) {
            const authHdr = webReq.headers.get("authorization") || "";
            if (authHdr.length > 7 && authHdr.slice(0, 7).toLowerCase() === "bearer ") {
              const tok = authHdr.slice(7).trim();
              if (tok) reqUser = __aeVerifyToken(tok);
            }
          }
          if (r.auth === "user" || r.auth === "admin") {
            if (!reqUser) return __aeBunJson(webReq, pathname, method, __reqHrStart, __reqId, 401, { error: "Unauthorized: missing or invalid token" }, null);
            if (r.auth === "admin" && reqUser.role !== "admin") return __aeBunJson(webReq, pathname, method, __reqHrStart, __reqId, 403, { error: "Forbidden: admin role required" }, null);
          }
          let reqCtx = null;
          if (r.rateLimit > 0 || __aeNeedsReqStore) {
            const headersObj = {};
            webReq.headers.forEach((v, k) => { headersObj[k.toLowerCase()] = v; });
            const fwd = (headersObj["x-forwarded-for"] || "").split(",")[0].trim();
            const ip = fwd || (bunServer.requestIP && bunServer.requestIP(webReq)?.address) || "127.0.0.1";
            reqCtx = { headers: headersObj, method, path: pathname, ip };
          }
          let extraHdrs = null;
          if (r.rateLimit > 0) {
            const rl = __ae_checkRateLimit(`${reqCtx.ip}:http:${r.method}:${r.path}`, r.rateLimit);
            if (rl.headers) extraHdrs = Object.assign({}, rl.headers);
            if (!rl.ok) {
              __aeMetrics.rateLimited += 1;
              return __aeBunJson(webReq, pathname, method, __reqHrStart, __reqId, 429, { error: "Too Many Requests" }, extraHdrs);
            }
          }
          const cacheKey = r.cacheTtl > 0 && method === "GET"
            ? `http:${pathname}${search}:${reqUser ? reqUser.id + ":" + reqUser.role : "anon"}`
            : null;
          if (cacheKey) {
            const hit = __ae_cacheGet(cacheKey);
            if (hit) {
              __aeMetrics.cacheHits += 1;
              __aeMetrics.restCalls += 1;
              if (!extraHdrs) extraHdrs = {};
              extraHdrs["X-Onza-Cache"] = "HIT";
              return typeof hit.payload === "string"
                ? __aeBunRawJson(webReq, pathname, method, __reqHrStart, __reqId, hit.status, hit.payload, extraHdrs)
                : __aeBunJson(webReq, pathname, method, __reqHrStart, __reqId, hit.status, hit.payload, extraHdrs);
            }
          }
          if (method === "POST" || method === "PUT" || method === "PATCH") {
            return webReq.arrayBuffer().then((ab) => {
              if (ab.byteLength > MAX_BODY_BYTES) {
                return __aeBunJson(webReq, pathname, method, __reqHrStart, __reqId, 413, { error: "Request payload exceeds 1 MiB limit" }, null);
              }
              const rawBody = ab.byteLength ? Buffer.from(ab).toString("utf8") : "";
              let parsedJson = undefined;
              if (!r.rawBodyOnly && rawBody.trim().length > 0) {
                try { parsedJson = JSON.parse(rawBody); } catch (_) {
                  return __aeBunJson(webReq, pathname, method, __reqHrStart, __reqId, 400, { error: "Invalid JSON body" }, null);
                }
              }
              return __aeBunInvoke(webReq, rawUrl, pathname, method, __reqHrStart, __reqId, r, matched.params, reqUser, reqCtx, cacheKey, extraHdrs, rawBody, parsedJson);
            }, (e) => __aeBunHandleErr(webReq, pathname, method, __reqHrStart, __reqId, e));
          }
          return __aeBunInvoke(webReq, rawUrl, pathname, method, __reqHrStart, __reqId, r, matched.params, reqUser, reqCtx, cacheKey, extraHdrs, "", undefined);
        } else if (matched.allowedMethods.length > 0) {
          const __reqHrStart = performance.now();
          const __reqId = __aeNextReqId(webReq.headers.get("x-request-id"));
          return __aeBunJson(webReq, pathname, method, __reqHrStart, __reqId, 405, { error: `Method Not Allowed: ${method} ${pathname}` }, { Allow: matched.allowedMethods.join(", ") });
        }
      }
      const headers = {};
      webReq.headers.forEach((v, k) => { headers[k.toLowerCase()] = v; });
      return (async () => {
        const bodyBuf = (method !== "GET" && method !== "HEAD")
          ? Buffer.from(await webReq.arrayBuffer())
          : Buffer.alloc(0);
        const req = Object.assign(new __AeEventEmitter(), {
          method,
          url: pathname + search,
          headers,
          socket: { remoteAddress: (bunServer.requestIP && bunServer.requestIP(webReq)?.address) || "127.0.0.1" },
          destroy() {},
        });
        return new Promise((resolve) => {
          let status = 200;
          const outHeaders = new Headers();
          let streamCtrl = null;
          let resolved = false;
          const chunks = [];
          const isStream = () => (outHeaders.get("content-type") || "").includes("text/event-stream");
          const res = Object.assign(new __AeEventEmitter(), {
            statusCode: 200,
            headersSent: false,
            setHeader(k, v) { outHeaders.set(k, String(v)); },
            writeHead(code, hdrs = {}) {
              status = code;
              this.statusCode = code;
              for (const [k, v] of Object.entries(hdrs)) {
                if (v === undefined) continue;
                if (Array.isArray(v)) {
                  for (const item of v) outHeaders.append(k, String(item));
                } else {
                  outHeaders.set(k, String(v));
                }
              }
              this.headersSent = true;
              if (isStream() && !resolved) {
                resolved = true;
                const rs = new ReadableStream({
                  start(ctrl) { streamCtrl = ctrl; },
                  cancel() { req.emit("close"); },
                });
                resolve(new Response(rs, { status, headers: outHeaders }));
              }
            },
            write(chunk) {
              const b = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
              if (streamCtrl) { try { streamCtrl.enqueue(b); } catch (_) {} }
              else chunks.push(b);
              return true;
            },
            end(chunk) {
              if (chunk !== undefined) this.write(chunk);
              this.emit("finish");
              if (streamCtrl) { try { streamCtrl.close(); } catch (_) {} return; }
              if (!resolved) {
                resolved = true;
                resolve(new Response(status === 204 || status === 304 ? null : Buffer.concat(chunks), { status, headers: outHeaders }));
              }
            },
          });
          Promise.resolve(__aeHandleHttp(req, res)).catch((e) => {
            if (!resolved) {
              resolved = true;
              resolve(new Response(JSON.stringify({ error: "Internal server error" }), { status: 500, headers: { "Content-Type": "application/json" } }));
            }
          });
          queueMicrotask(() => {
            if (bodyBuf.length) req.emit("data", bodyBuf);
            req.emit("end");
          });
        });
      })();
    },
    websocket: {
      open(ws) {
        const ch = (ws.data && ws.data.channel) || "default";
        const client = { send(text) { ws.send(String(text)); } };
        ws.data = { channel: ch, client };
        __aeWsJoin(ch, client);
      },
      message(ws, raw) {
        const msg = typeof raw === "string" ? raw : Buffer.from(raw).toString("utf8");
        let ch = (ws.data && ws.data.channel) || "default";
        let payload = msg;
        try {
          const parsed = JSON.parse(msg);
          if (parsed && typeof parsed.payload === "string") {
            payload = parsed.payload;
            if (parsed.channel) ch = String(parsed.channel);
          }
        } catch (_) {}
        __aeWsBroadcast(ch, payload);
      },
      close(ws) {
        if (ws.data && ws.data.client) __aeWsLeave(ws.data.channel, ws.data.client);
      },
    },
  });
  server = {
    address() { return { port: __bunSrv.port }; },
    close(cb) { try { __bunSrv.stop(true); } catch (_) {} if (cb) cb(); },
    closeAllConnections() {},
    listen(_p, _host, cb) { if (cb) cb(); },
  };
} else {
  const __aeNodeSendDirect = (req, res, pathname, method, reqHrStart, reqId, status, jsonStr, extraHdrs) => {
    const useGzip = jsonStr.length >= 1024 && __aeAcceptsGzip(req.headers["accept-encoding"]);
    let body;
    let byteLen;
    if (useGzip) {
      body = __aeNodeZlib.gzipSync(Buffer.from(jsonStr, "utf8"), { level: 6 });
      byteLen = body.length;
    } else {
      body = jsonStr;
      byteLen = Buffer.byteLength(jsonStr);
    }
    const dur = Math.max(0, performance.now() - reqHrStart);
    __aeRecordMetric(method, pathname, status, dur);
    let headers;
    if (!useGzip && !extraHdrs && !__aeOrigins) {
      headers = {
        "Content-Type": "application/json; charset=utf-8",
        "Content-Length": String(byteLen),
        "X-Content-Type-Options": "nosniff",
        "X-Frame-Options": "DENY",
        "Referrer-Policy": "strict-origin-when-cross-origin",
        "Access-Control-Allow-Origin": "*",
        "Access-Control-Allow-Headers": "Content-Type, Authorization",
        "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE, OPTIONS",
        "X-Request-Id": reqId,
        "Server-Timing": `app;dur=${dur.toFixed(2)}`,
      };
    } else {
      headers = {
        "Content-Type": "application/json; charset=utf-8",
        "Content-Length": String(byteLen),
        "X-Content-Type-Options": "nosniff",
        "X-Frame-Options": "DENY",
        "Referrer-Policy": "strict-origin-when-cross-origin",
        "Access-Control-Allow-Origin": "*",
        "Access-Control-Allow-Headers": "Content-Type, Authorization",
        "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE, OPTIONS",
      };
      if (useGzip) {
        headers["Content-Encoding"] = "gzip";
        headers["Vary"] = "Accept-Encoding";
      }
      if (extraHdrs) Object.assign(headers, extraHdrs);
      __aeApplyMetaHeaders(headers, req.headers.origin, reqId, dur);
    }
    res.writeHead(status, headers);
    res.end(body);
  };
  const __aeNodeFinish = (req, res, pathname, method, reqHrStart, reqId, r, cacheKey, extraHdrs, result, genBefore) => {
    const { status: outStatus, json: outJson } = __ae_httpResponseJson(r, result);
    if (cacheKey && outStatus === 200) {
      __aeMetrics.cacheMisses += 1;
      __ae_cacheSet(cacheKey, outStatus, outJson, r.cacheTtl, genBefore);
      if (!extraHdrs) extraHdrs = {};
      extraHdrs["X-Onza-Cache"] = "MISS";
    }
    __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, outStatus, outJson, extraHdrs);
  };
  const __aeNodeErr = (req, res, pathname, method, reqHrStart, reqId, e) => {
    if (e && e.statusCode === 413) { __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, 413, '{"error":"Request payload exceeds 1 MiB limit"}', null); return; }
    if (e && (e.statusCode === 401 || e.statusCode === 403)) { __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, e.statusCode, JSON.stringify({ error: e.message || "Unauthorized" }), null); return; }
    const failure = __ae_dataFailure(e);
    if (failure) { __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, failure.status, JSON.stringify({ error: failure.message }), null); return; }
    console.error("[aether] HTTP route error:", e);
    __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, 500, '{"error":"Internal server error"}', null);
  };

  server = __aeNodeHttp.createServer((req, res) => {
    // Synchronous zero-Promise fast path for GET/DELETE/HEAD REST routes
    const method = req.method || "GET";
    if (!__aeUseHookPipeline && !__aeCloudSync.ready && !__aeLogJson && __aetherHttpRoutes.length > 0 && (method === "GET" || method === "DELETE" || method === "HEAD")) {
      const rawUrl = req.url || "/";
      if (rawUrl.charCodeAt(1) !== 95) {
        const qIdx = rawUrl.indexOf("?");
        const pathname = qIdx === -1 ? rawUrl : rawUrl.slice(0, qIdx);
        const search = qIdx === -1 ? "" : rawUrl.slice(qIdx);
        if (!__aeOrigins || __aeOriginAllowed(req.headers.origin)) {
          const matched = __ae_matchRoute(__ae_httpTable, pathname, method);
          if (matched.route) {
            const r = matched.route;
            const reqHrStart = performance.now();
            const reqId = __aeNextReqId(req.headers["x-request-id"]);
            const reqUser = (__aeNeedsReqStore || r.auth) ? extractBearerUser(req) : null;
            if (r.auth === "user" || r.auth === "admin") {
              if (!reqUser) { __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, 401, '{"error":"Unauthorized: missing or invalid token"}', null); return; }
              if (r.auth === "admin" && reqUser.role !== "admin") { __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, 403, '{"error":"Forbidden: admin role required"}', null); return; }
            }
            const reqCtx = (r.rateLimit > 0 || __aeNeedsReqStore) ? __ae_reqCtx(req, pathname) : null;
            let extraHdrs = null;
            if (r.rateLimit > 0) {
              const rl = __ae_checkRateLimit(`${reqCtx.ip}:http:${r.method}:${r.path}`, r.rateLimit);
              if (rl.headers) extraHdrs = Object.assign({}, rl.headers);
              if (!rl.ok) {
                __aeMetrics.rateLimited += 1;
                __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, 429, '{"error":"Too Many Requests"}', extraHdrs);
                return;
              }
            }
            const cacheKey = r.cacheTtl > 0 && method === "GET"
              ? `http:${pathname}${search}:${reqUser ? reqUser.id + ":" + reqUser.role : "anon"}`
              : null;
            if (cacheKey) {
              const hit = __ae_cacheGet(cacheKey);
              if (hit) {
                __aeMetrics.cacheHits += 1;
                __aeMetrics.restCalls += 1;
                if (!extraHdrs) extraHdrs = {};
                extraHdrs["X-Onza-Cache"] = "HIT";
                __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, hit.status, typeof hit.payload === "string" ? hit.payload : JSON.stringify(hit.payload), extraHdrs);
                return;
              }
            }
            let args;
            try {
              args = r.extract(matched.params, r.usesQuery ? new URL(pathname + search, "http://localhost") : null, "", undefined);
            } catch (e) {
              __aeNodeSendDirect(req, res, pathname, method, reqHrStart, reqId, 400, JSON.stringify({ error: String((e && e.message) || e) }), null);
              return;
            }
            const genBefore = __aeDbWriteGen;
            __aeMetrics.restCalls += 1;
            const svc = __aetherServices[r.service];
            try {
              const out = __aeNeedsReqStore
                ? __aeAuthStore.run({ user: reqUser, req: reqCtx }, () => svc[r.fnName](...args))
                : svc[r.fnName](...args);
              if (out && typeof out.then === "function") {
                out.then(
                  (val) => __aeNodeFinish(req, res, pathname, method, reqHrStart, reqId, r, cacheKey, extraHdrs, val, genBefore),
                  (e) => __aeNodeErr(req, res, pathname, method, reqHrStart, reqId, e)
                );
              } else {
                __aeNodeFinish(req, res, pathname, method, reqHrStart, reqId, r, cacheKey, extraHdrs, out, genBefore);
              }
            } catch (e) {
              __aeNodeErr(req, res, pathname, method, reqHrStart, reqId, e);
            }
            return;
          }
        }
      }
    }
    __aeHandleHttp(req, res).catch(() => {
      if (!res.headersSent) sendJson(res, 500, {error: "Internal server error"});
      else res.end();
    });
  });
  server.on("upgrade", __aeNodeWsUpgrade);
}

if (__aeDevHook && typeof __aeDevHook.attachServer === "function") {
  __aeDevHook.attachServer(server, db);
}

const __aeJobTimers = [];
"#,
    );
    if uses_jobs {
        out.push_str(
            r#"if (process.env.AETHER_DISABLE_JOBS !== "1" && __aetherWorkers.length > 0) {
  let reportedQueueFailure = false;
  const qt = setInterval(() => {
    queue.drain().then(() => { reportedQueueFailure = false; }, () => {
      if (!reportedQueueFailure) console.error("Queue storage unavailable. Retrying on next poll.");
      reportedQueueFailure = true;
    });
  }, 250);
  qt.unref();
  __aeJobTimers.push(qt);
}
if (process.env.AETHER_DISABLE_JOBS !== "1" && __aetherJobs.length > 0) {
  for (const job of __aetherJobs) {
    let running = false;
    const runJob = async () => {
      if (running) return;
      running = true;
      try {
        const svc = __aetherServices[job.service];
        await __aeAuthStore.run({ user: null }, () => svc[job.fnName]());
      } catch (e) {
        console.error(`[aether] job '${job.name}' error:`, e);
      } finally {
        running = false;
      }
    };
    if (job.kind === "every") {
      const t = setInterval(runJob, Math.max(1, job.seconds) * 1000);
      t.unref();
      __aeJobTimers.push(t);
    } else if (job.kind === "cron") {
      let lastMinuteKey = "";
      const tick = () => {
        const d = new Date();
        const key = `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}-${d.getHours()}-${d.getMinutes()}`;
        if (key === lastMinuteKey) return;
        if (__ae_cronMatches(job.expr, d)) {
          lastMinuteKey = key;
          runJob();
        }
      };
      const t = setInterval(tick, 15000);
      t.unref();
      __aeJobTimers.push(t);
    }
  }
}
"#,
        );
    }
    out.push_str(
        r#"
const __aeShutdown = async () => {
  for (const t of __aeJobTimers) { try { clearInterval(t); } catch (_) {} }
  try { await __aeCloudSync.flush(); } catch (_) {}
  try { if (typeof server.closeAllConnections === "function") server.closeAllConnections(); } catch (_) {}
  try { server.close(() => { try { if (db && typeof db.close === "function") db.close(); } catch (_) {} process.exit(0); }); } catch (_) { process.exit(0); }
};
process.on("SIGTERM", __aeShutdown);
process.on("SIGINT", __aeShutdown);

Promise.resolve(__aeCloudSync.hydrate()).finally(() => {
  server.listen(PORT, __aeHost, () => {
    const addr = server.address();
    const boundPort = addr && typeof addr === "object" ? addr.port : PORT;
    console.log(`[aether] Full-stack server running at http://localhost:${boundPort} (db=${db.driver}, sync=${__aeCloudSync.mode})`);
  });
});
"#,
    );

    let core = emit_core_runtime_pruned(program, true, &body);
    let mut final_out = String::with_capacity(core.len() + body.len() + 512);
    final_out.push_str(&format!("// Generated by {brand} for Node.js and Bun\n"));
    final_out.push_str("import __aeNodeHttp from \"node:http\";\n");
    final_out.push_str("import { EventEmitter as __AeEventEmitter } from \"node:events\";\n");
    final_out.push_str("import __aeNodeFs from \"node:fs\";\n");
    final_out.push_str("import __aeNodeZlib from \"node:zlib\";\n");
    final_out.push_str("import path from \"node:path\";\n");
    final_out.push_str("import crypto from \"node:crypto\";\n");
    final_out.push_str("import { AsyncLocalStorage } from \"node:async_hooks\";\n");
    final_out.push_str("import { fileURLToPath } from \"node:url\";\n");
    final_out.push_str(super::ENV_ALIAS_JS);
    final_out.push_str(&core);
    final_out.push_str(&body);
    final_out
}
