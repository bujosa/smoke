use crate::ast::*;
use crate::codegen::js_expr::*;
use crate::json::escape_str;

pub const DB_RUNTIME_JS: &str = r#"
function createJsonDb(filePath = null) {
  let tables = new Map();
  if (filePath && typeof fs !== "undefined" && fs.existsSync(filePath)) {
    const raw = JSON.parse(fs.readFileSync(filePath, "utf8"));
    for (const [k, v] of Object.entries(raw)) {
      if (Array.isArray(v)) tables.set(k, v);
    }
  }
  function cloneTables(src) {
    const copy = new Map();
    for (const [k, v] of src.entries()) copy.set(k, [...v]);
    return copy;
  }
  function commitSnapshot(nextTables) {
    if (filePath && typeof fs !== "undefined") {
      const dir = path.dirname(filePath);
      fs.mkdirSync(dir, { recursive: true });
      const obj = {};
      for (const [k, v] of nextTables.entries()) obj[k] = v;
      const tmp = path.join(
        dir,
        `.${path.basename(filePath)}.${process.pid}.${Date.now()}.${Math.random().toString(36).slice(2, 8)}.tmp`
      );
      try {
        fs.writeFileSync(tmp, JSON.stringify(obj, null, 2), "utf8");
        fs.renameSync(tmp, filePath);
      } catch (e) {
        try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch (_) {}
        throw e;
      }
    }
    tables = nextTables;
  }
  function table(name) {
    if (!tables.has(name)) tables.set(name, []);
    return tables.get(name);
  }
  return {
    driver: "json",
    all(name) {
      return [...table(name)];
    },
    find(name, id) {
      const found = table(name).find((row) => row && row.id === id);
      return found !== undefined ? some(found) : None;
    },
    count(name) {
      return table(name).length;
    },
    insert(name, record) {
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      next.get(name).push(record);
      commitSnapshot(next);
      return record;
    },
    update(name, id, record) {
      const next = cloneTables(tables);
      if (!next.has(name)) next.set(name, []);
      const rows = next.get(name);
      const idx = rows.findIndex((row) => row && row.id === id);
      if (idx >= 0) {
        rows[idx] = record;
        commitSnapshot(next);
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
        return true;
      }
      return false;
    },
    reset() {
      commitSnapshot(new Map());
    }
  };
}

function createSqliteDb(SqliteCtor, dbPath) {
  if (dbPath !== ":memory:" && typeof fs !== "undefined" && typeof path !== "undefined") {
    fs.mkdirSync(path.dirname(dbPath), { recursive: true });
  }
  const conn = new SqliteCtor(dbPath);
  if (dbPath !== ":memory:") {
    try {
      conn.exec("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;");
    } catch (_) {}
  }
  conn.exec(`
    CREATE TABLE IF NOT EXISTS aether_records (
      table_name TEXT NOT NULL,
      id TEXT NOT NULL,
      seq INTEGER NOT NULL,
      data TEXT NOT NULL,
      PRIMARY KEY (table_name, id)
    );
    CREATE INDEX IF NOT EXISTS idx_aether_table_seq ON aether_records(table_name, seq);
  `);
  const stmtMaxSeq = conn.prepare("SELECT COALESCE(MAX(seq), 0) AS m FROM aether_records");
  const maxRow = stmtMaxSeq.get();
  let seq = maxRow ? Number(maxRow.m) : 0;

  const stmtAll = conn.prepare("SELECT data FROM aether_records WHERE table_name = ? ORDER BY seq ASC");
  const stmtFind = conn.prepare("SELECT data FROM aether_records WHERE table_name = ? AND id = ?");
  const stmtCount = conn.prepare("SELECT COUNT(*) AS c FROM aether_records WHERE table_name = ?");
  const stmtInsert = conn.prepare("INSERT OR REPLACE INTO aether_records (table_name, id, seq, data) VALUES (?, ?, ?, ?)");
  const stmtUpdate = conn.prepare("UPDATE aether_records SET data = ? WHERE table_name = ? AND id = ?");
  const stmtDelete = conn.prepare("DELETE FROM aether_records WHERE table_name = ? AND id = ?");

  return {
    driver: "sqlite",
    all(name) {
      return stmtAll.all(String(name)).map((r) => JSON.parse(r.data));
    },
    find(name, id) {
      const row = stmtFind.get(String(name), String(id));
      return row ? some(JSON.parse(row.data)) : None;
    },
    count(name) {
      const row = stmtCount.get(String(name));
      return row ? Number(row.c) : 0;
    },
    insert(name, record) {
      const recId = record && record.id != null ? String(record.id) : uid();
      stmtInsert.run(String(name), recId, ++seq, JSON.stringify(record));
      return record;
    },
    update(name, id, record) {
      stmtUpdate.run(JSON.stringify(record), String(name), String(id));
      return record;
    },
    delete(name, id) {
      const res = stmtDelete.run(String(name), String(id));
      return Number(res && res.changes) > 0;
    },
    reset() {
      conn.exec("DELETE FROM aether_records");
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
    : (envPath || (typeof path !== "undefined" && typeof process !== "undefined" && typeof fs !== "undefined"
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
  act_as(id, role = "user") {
    __aeTestAuthUser = { id: String(id), role: String(role) };
  },
  clear() {
    __aeTestAuthUser = null;
  },
};

const log = { info: (...a) => console.log("[aether]", ...a), error: (...a) => console.error("[aether]", ...a) };
"#;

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
                out.push_str(&format!("  {}({}) {{\n", m.name, params.join(", ")));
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

pub fn emit_server(program: &Program) -> String {
    let ctx = EmitCtx::from_program(program);
    let mut out = String::new();

    out.push_str("// Generated by Aether Compiler v0.4 — Backend Target (Node/Bun)\n");
    out.push_str("import http from \"node:http\";\n");
    out.push_str("import fs from \"node:fs\";\n");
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
const PORT = Number(process.env.PORT || 3000);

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
    let data = "";
    let size = 0;
    let aborted = false;
    req.on("data", (chunk) => {
      if (aborted) return;
      size += chunk.length;
      if (size > MAX_BODY_BYTES) {
        aborted = true;
        const err = new Error("Payload too large");
        err.statusCode = 413;
        reject(err);
        req.destroy();
        return;
      }
      data += chunk;
    });
    req.on("end", () => { if (!aborted) resolve(data); });
    req.on("error", (e) => { if (!aborted) reject(e); });
  });
}

function extractBearerUser(req) {
  const header = String(req.headers["authorization"] || "");
  if (!header.toLowerCase().startsWith("bearer ")) return null;
  const token = header.slice(7).trim();
  return token ? __aeVerifyToken(token) : null;
}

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
      runtime: "aether-v0.4",
      db_driver: db.driver,
      services: Object.keys(__aetherServices),
    });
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
      const args = Array.isArray(parsed.args) ? parsed.args : [];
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
  if (!insideWeb || !fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
    filePath = path.join(WEB_DIR, "index.html");
  }
  if (fs.existsSync(filePath)) {
    const ext = path.extname(filePath);
    if (ext === ".html" && __aeDevHook && typeof __aeDevHook.transformHtml === "function") {
      const html = __aeDevHook.transformHtml(fs.readFileSync(filePath, "utf8"));
      res.writeHead(200, { "Content-Type": MIME[ext] || "text/html; charset=utf-8" });
      res.end(html);
      return;
    }
    res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
    fs.createReadStream(filePath).pipe(res);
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
  console.log(`[aether] Full-stack server running at http://localhost:${PORT} (db=${db.driver})`);
});
"#,
    );

    out
}
