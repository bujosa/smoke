//! Web-Standard Edge / Cloudflare Workers Target (`aether build --target edge`).
//!
//! Emits a 100% Web-Standard ES module (`export default { async fetch(request, env, ctx) }`)
//! with ZERO `node:*` imports — ready for Cloudflare Workers, Deno Deploy, Vercel Edge, or Bun.

use crate::ast::*;
use crate::codegen::backend::{
    emit_db_schema_js, emit_http_and_jobs_js, emit_http_hooks_js, emit_rpc_decoders_js,
    emit_services_js, program_has_http_hooks, program_uses_db, program_uses_queue,
};
use crate::codegen::js_expr::*;
use crate::json::escape_str;

pub fn emit_edge_wrangler_toml(program: &Program) -> String {
    let name = program
        .items
        .iter()
        .find_map(|it| match it {
            Item::Service(s) => Some(s.name.to_lowercase()),
            Item::View(v) => Some(v.name.to_lowercase()),
            _ => None,
        })
        .unwrap_or_else(|| "aether-edge".to_string());
    format!(
        r#"name = "aether-{}"
main = "worker.mjs"
compatibility_date = "2025-01-01"

[vars]
AETHER_RUNTIME = "edge"
"#,
        name
    )
}

pub fn emit_edge_worker(program: &Program) -> String {
    let ctx = EmitCtx::from_program(program);
    let compiler = crate::brand::Brand::for_program(program).compiler_label();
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
    let uses_auth = program_uses_ident(program, "auth") || !auth_entries.is_empty();
    let uses_env = program_uses_ident(program, "env");
    let uses_http = program_uses_ident(program, "http");
    let has_hooks = program_has_http_hooks(program);
    let uses_providers = program_uses_ident_in_exprs(program, "ai", true)
        || program_uses_ident_in_exprs(program, "email", true);

    let mut body = String::new();
    if uses_auth {
        body.push_str("\nconst __aeEdgeSessions = new Map();\n");
    }
    if program_uses_ident(program, "fs") {
        body.push_str(EDGE_FS_JS);
    }
    if program_uses_ident(program, "realtime") {
        body.push_str(EDGE_REALTIME_JS);
    }
    if program_uses_db(program) {
        body.push_str(EDGE_DB_JS);
    } else {
        body.push_str("const db = { driver: \"none\", __init() {}, __onChange() {} };\n");
    }
    body.push_str(super::backend::HTTP_RUNTIME_JS);
    if program_uses_queue(program) {
        body.push_str(include_str!("queue.js"));
    } else {
        body.push_str("const __aeVolatileQueue = { snapshot() { return () => {}; } };\nfunction __ae_queue_register() {}\nasync function __ae_queue_stats() { return { storage: \"none\", pending: 0, dead_letters: 0, completed: 0, topics: [] }; }\n");
    }
    body.push_str(&format!(
        "const __aetherDocsHtml = {};\n\n",
        escape_str(EDGE_DOCS_HTML)
    ));
    body.push_str("function __ae_edgeScope(__aeEdgeEnv, __aeEdgeReqCtx, initialize = false) {\n");
    if uses_env {
        body.push_str(EDGE_ENV_JS);
    }
    if uses_http {
        body.push_str(EDGE_HTTP_JS);
    }
    if uses_auth {
        body.push_str(EDGE_AUTH_JS);
    } else {
        body.push_str("const auth = { user: null, admin: null };\n");
    }
    if uses_providers {
        body.push_str(
            "const {ai, email} = __ae_bindProviders(k => String(__aeEdgeEnv[k] ?? \"\"));\n",
        );
    }
    body.push_str(&emit_enums_js(program));
    body.push_str(&emit_models_js(program, &ctx));
    body.push_str(&emit_server_fns_js(program, &ctx));
    body.push_str(&emit_services_js(program, &ctx));
    body.push_str(&format!(
        "const __aetherServices = {{ {} }};\n",
        svc_names.join(", ")
    ));
    if has_hooks {
        body.push_str(&emit_http_hooks_js(program));
        body.push_str("if (!initialize) return {auth, __aetherServices, __ae_hooks: { before: __ae_runBeforeHooks, after: __ae_runAfterHooks, onError: __ae_applyOnError, hasOnError: Boolean(__aetherOnError) }};\n");
    } else {
        // One neutral scope owns schemas, decoders and workers for the isolate.
        // Worker callbacks must not capture the request that caused initialization.
        body.push_str("if (!initialize) return {auth, __aetherServices, __ae_hooks: null};\n");
    }
    body.push_str(&emit_db_schema_js(program, &ctx));
    body.push_str("db.__init(__aetherSchema);\n");
    body.push_str(&emit_rpc_decoders_js(program, &ctx));
    body.push_str(&emit_http_and_jobs_js(program, &ctx));
    body.push_str(
        "return {__ae_httpTable, __aetherHttpRoutes, __aetherOpenApiJson, __aetherRpc};\n}\n",
    );
    if auth_entries.is_empty() {
        body.push_str("const __aetherAuthMeta = {};\n\n");
    } else {
        body.push_str(&format!(
            "const __aetherAuthMeta = {{\n{}\n}};\n\n",
            auth_entries.join(",\n")
        ));
    }

    // Page routes render in the worker. A program with no view has no renderer.
    body.push_str(&super::web::emit_ssr_inline(program));
    body.push_str(EDGE_FETCH_HANDLER_JS);

    let core = emit_core_runtime_pruned(program, true, &body);
    let mut out = String::with_capacity(core.len() + body.len() + 128);
    out.push_str(&format!("// Generated by {compiler} for edge runtimes\n"));
    out.push_str("// Zero node:* imports — pure Web Fetch API runtime.\n");
    out.push_str(&core);
    out.push_str(&body);
    out
}

const EDGE_DOCS_HTML: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Aether Edge API Explorer</title><style>body{font-family:system-ui,sans-serif;background:#070910;color:#e2e8f0;max-width:860px;margin:32px auto;padding:0 18px}pre{background:#0d1220;padding:14px;border-radius:10px;overflow:auto}</style></head><body><h1>✦ Aether Edge API Explorer</h1><p>Live OpenAPI 3.1.0 schema at <a style="color:#38bdf8" href="/_aether/openapi.json">/_aether/openapi.json</a></p><pre id="out">Loading…</pre><script>fetch("/_aether/openapi.json").then(r=>r.json()).then(j=>{document.getElementById("out").textContent=JSON.stringify(j,null,2)});</script></body></html>"##;

// Generated service functions close over this scope. An await must never
// switch a pending call to another request's headers, bindings or session.
const EDGE_ENV_JS: &str = r##"
const env = {
  get(key) {
    const k = String(key);
    const v = __aeEdgeEnv && __aeEdgeEnv[k] !== undefined ? __aeEdgeEnv[k] : undefined;
    return v !== undefined ? some(String(v)) : None;
  },
  require(key) {
    const found = env.get(key);
    return found._tag === "Some" ? ok(found.value) : err(`Missing required environment variable '${key}'`);
  },
  set(key, value) { __aeEdgeEnv[String(key)] = String(value); },
};
"##;

const EDGE_HTTP_JS: &str = r##"
const http = {
  header(name) {
    const k = String(name || "").toLowerCase();
    const v = __aeEdgeReqCtx.headers[k];
    return v !== undefined && v !== null ? some(String(v)) : None;
  },
  cookie(name) {
    const target = String(name || "").trim();
    if (!target) return None;
    const raw = __aeEdgeReqCtx.headers["cookie"];
    if (!raw) return None;
    for (const part of String(raw).split(";")) {
      const eq = part.indexOf("=");
      if (eq < 0) continue;
      if (part.slice(0, eq).trim() === target) return some(part.slice(eq + 1).trim());
    }
    return None;
  },
  method() { return String(__aeEdgeReqCtx.method || "GET"); },
  path() { return String(__aeEdgeReqCtx.path || "/"); },
  ip() { return String(__aeEdgeReqCtx.ip || "edge"); },
  ctx(key) {
    const k = String(key || "");
    return __aeEdgeReqCtx.ctx && __aeEdgeReqCtx.ctx.has(k) ? some(__aeEdgeReqCtx.ctx.get(k)) : None;
  },
  set_ctx(key, val) {
    if (!__aeEdgeReqCtx.ctx) __aeEdgeReqCtx.ctx = new Map();
    __aeEdgeReqCtx.ctx.set(String(key || ""), String(val ?? ""));
  },
  set_response_header(name, val) {
    if (!__aeEdgeReqCtx.resHeaders) __aeEdgeReqCtx.resHeaders = Object.create(null);
    __aeEdgeReqCtx.resHeaders[String(name)] = String(val ?? "");
  },
  set_cookie(name, val) {
    if (!__aeEdgeReqCtx.setCookies) __aeEdgeReqCtx.setCookies = [];
    __aeEdgeReqCtx.setCookies.push(`${String(name)}=${encodeURIComponent(String(val ?? ""))}; Path=/; HttpOnly; SameSite=Lax`);
  },
};
"##;

const EDGE_AUTH_JS: &str = r##"
let __aeEdgeAuthUser = null;
const auth = {
  get user() { return __aeEdgeAuthUser; },
  get admin() { return __aeEdgeAuthUser && __aeEdgeAuthUser.role === "admin" ? __aeEdgeAuthUser : null; },
  timing_safe_eq(a, b) {
    const sa = String(a ?? ""), sb = String(b ?? "");
    if (sa.length !== sb.length) return false;
    let diff = 0;
    for (let i = 0; i < sa.length; i++) diff |= sa.charCodeAt(i) ^ sb.charCodeAt(i);
    return diff === 0;
  },
  issue_token(id, role = "user") {
    const now = Date.now();
    for (const [key, session] of __aeEdgeSessions) {
      if (session.expires > now) break;
      __aeEdgeSessions.delete(key);
    }
    if (__aeEdgeSessions.size >= 10000) throw new Error("Edge session capacity reached");
    const token = crypto.randomUUID();
    __aeEdgeSessions.set(token, {id: String(id), role: String(role), expires: now + 86400000});
    return token;
  },
  verify_token(token) {
    const session = __aeEdgeSessions.get(token);
    if (!session || session.expires <= Date.now()) return None;
    return some({id: session.id, role: session.role});
  },
  requireUser() {
    if (!__aeEdgeAuthUser) { const e = new Error("Unauthorized"); e.__aeHttpStatus = 401; throw e; }
    return __aeEdgeAuthUser;
  },
  requireAdmin() {
    const u = this.requireUser();
    if (u.role !== "admin") { const e = new Error("Forbidden"); e.__aeHttpStatus = 403; throw e; }
    return u;
  },
};
const authHdr = __aeEdgeReqCtx.headers.authorization || "";
if (authHdr.startsWith("Bearer ")) {
  const verified = auth.verify_token(authHdr.slice(7).trim());
  if (verified._tag === "Some") __aeEdgeAuthUser = verified.value;
}
"##;

const EDGE_FS_JS: &str = r##"
// ---- Edge Web-Standard Runtime (0 node:* imports) ----
const fs = {
  __mem: new Map(),
  read_text(p) { return this.__mem.has(String(p)) ? ok(this.__mem.get(String(p))) : err(`File not found: ${p}`); },
  write_text(p, s) { this.__mem.set(String(p), String(s)); return ok(true); },
  exists(p) { return this.__mem.has(String(p)); },
  delete(p) { return ok(this.__mem.delete(String(p))); },
};
"##;

const EDGE_REALTIME_JS: &str = r##"
const realtime = {
  async publish(_ch, _payload) { return true; },
  async presence(_ch) { return 0; },
};
"##;

const EDGE_DB_JS: &str = r##"
// Relational in-memory DB with @ref FK enforcement, rich filters & ACID rollback for Edge isolates
const db = (() => {
  let state = {};
  let schema = {};
  let onChange = null;
  let txDepth = 0;
  const table = (n) => { if (!state[n]) state[n] = []; return state[n]; };
  const clone = (o) => JSON.parse(JSON.stringify(o));
  const validateRow = (name, row) => {
    const s = schema[name];
    if (!s) return;
    s.validate?.(row);
    for (const f of s.fields) {
      if (f.unique && row[f.name] != null && row[f.name]?._tag !== "None" &&
          table(name).some(r => r.id !== row.id && __ae_eq(r[f.name], row[f.name]))) {
        throw Object.assign(new Error("Duplicate field value"), {__aeConflict: true});
      }
      if (!f.ref) continue;
      const val = row[f.name];
      if (val === null || val === undefined || (val && val._tag === "None")) continue;
      const key = val && val._tag === "Some" ? val.value : val;
      if (!table(f.ref.model).some((r) => r && r.id === key)) {
        throw new Error(`Foreign key violation: ${name}.${f.name} -> ${f.ref.model}(${key}) does not exist`);
      }
    }
  };
  const enforceDeleteFks = (targetModel, deletedId) => {
    for (const [mName, mSchema] of Object.entries(schema)) {
      for (const f of mSchema.fields) {
        if (!f.ref || f.ref.model !== targetModel) continue;
        const rows = table(mName);
        const matches = rows.filter((r) => {
          const v = r && r[f.name];
          const k = v && v._tag === "Some" ? v.value : v;
          return k === deletedId;
        });
        if (matches.length === 0) continue;
        if (f.ref.onDelete === "restrict") {
          throw new Error(`Foreign key constraint prevents deleting ${targetModel}(${deletedId})`);
        } else if (f.ref.onDelete === "cascade") {
          for (const child of matches) api.delete(mName, child.id);
        } else if (f.ref.onDelete === "set_null") {
          for (const child of matches) child[f.name] = None;
        }
      }
    }
  };
  const matchFilter = (row, filters) => {
    if (!filters || typeof filters !== "object") return true;
    for (const [k, expected] of Object.entries(filters)) {
      if (k === "order_by" || k === "limit" || k === "offset") continue;
      if (k.endsWith("_contains")) {
        const f = k.slice(0, -9);
        if (!String(row[f] ?? "").toLowerCase().includes(String(expected ?? "").toLowerCase())) return false;
      } else if (k.endsWith("_gte")) {
        if (!(row[k.slice(0, -4)] >= expected)) return false;
      } else if (k.endsWith("_lte")) {
        if (!(row[k.slice(0, -4)] <= expected)) return false;
      } else if (k.endsWith("_gt")) {
        if (!(row[k.slice(0, -3)] > expected)) return false;
      } else if (k.endsWith("_lt")) {
        if (!(row[k.slice(0, -3)] < expected)) return false;
      } else if (k.endsWith("_ne")) {
        if (row[k.slice(0, -3)] === expected) return false;
      } else if (k.endsWith("_in")) {
        const arr = Array.isArray(expected) ? expected : [];
        if (!arr.includes(row[k.slice(0, -3)])) return false;
      } else if (row[k] !== expected) {
        return false;
      }
    }
    return true;
  };
  const notify = (name) => { if (txDepth === 0 && typeof onChange === "function") onChange(name); };
  const api = {
    driver: "edge-memory",
    __init(s) { schema = s || {}; },
    __onChange(fn) { onChange = fn; },
    all(name) { return table(name).slice(); },
    find(name, id) {
      const f = table(name).find((r) => r && r.id === id);
      return f !== undefined ? some(f) : None;
    },
    exists(name, id) { return table(name).some((r) => r && r.id === id); },
    children(name, fk, parentId) { return table(name).filter((r) => r && r[fk] === parentId); },
    parent(name, fkId) {
      if (fkId === null || fkId === undefined || (fkId && fkId._tag === "None")) return None;
      const k = fkId && fkId._tag === "Some" ? fkId.value : fkId;
      return k ? this.find(name, k) : None;
    },
    where(name, filters) {
      let out = table(name).filter((r) => matchFilter(r, filters));
      if (filters && filters.order_by) {
        const desc = String(filters.order_by).startsWith("-");
        const col = desc ? String(filters.order_by).slice(1) : String(filters.order_by);
        out = out.slice().sort((a, b) => (a[col] < b[col] ? (desc ? 1 : -1) : a[col] > b[col] ? (desc ? -1 : 1) : 0));
      }
      const off = filters && filters.offset ? Number(filters.offset) : 0;
      if (off > 0) out = out.slice(off);
      if (filters && filters.limit != null) out = out.slice(0, Number(filters.limit));
      return out;
    },
    first(name, filters) {
      const xs = this.where(name, filters);
      return xs.length > 0 ? some(xs[0]) : None;
    },
    count(name, filters) { return this.where(name, filters).length; },
    search(name, query, opts) {
      const q = String(query ?? "").trim().toLowerCase();
      const o = opts || {};
      let rows = table(name).slice();
      if (q.length > 0) {
        rows = rows.filter((r) => r && Object.values(r).some((v) => typeof v === "string" && v.toLowerCase().includes(q)));
      }
      const off = o.offset != null ? Math.max(0, Number(o.offset) || 0) : 0;
      if (off > 0) rows = rows.slice(off);
      if (o.limit != null) rows = rows.slice(0, Math.max(0, Number(o.limit) || 0));
      return rows;
    },
    insert(name, record) {
      const rows = table(name);
      if (record && record.id && rows.some((r) => r && r.id === record.id)) {
        throw Object.assign(new Error('Duplicate id'), {__aeConflict: true});
      }
      validateRow(name, record);
      rows.push(record);
      notify(name);
      return record;
    },
    upsert(name, record) {
      validateRow(name, record);
      const rows = table(name);
      const idx = rows.findIndex((r) => r && record && r.id === record.id);
      if (idx >= 0) rows[idx] = record;
      else rows.push(record);
      notify(name);
      return record;
    },
    update(name, id, record) { return this.upsert(name, { ...record, id }); },
    patch(name, id, fields) {
      const rows = table(name);
      const idx = rows.findIndex((r) => r && r.id === id);
      if (idx < 0) return None;
      const next = { ...rows[idx], ...(fields || {}), id };
      validateRow(name, next);
      rows[idx] = next;
      notify(name);
      return some(next);
    },
    delete(name, id) {
      const rows = table(name);
      const idx = rows.findIndex((r) => r && r.id === id);
      if (idx < 0) return false;
      enforceDeleteFks(name, id);
      rows.splice(idx, 1);
      notify(name);
      return true;
    },
    delete_where(name, filters) {
      const targets = this.where(name, filters);
      let n = 0;
      for (const r of targets) if (this.delete(name, r.id)) n++;
      return n;
    },
    transaction(fn) {
      const snap = clone(state);
      const undoJobs = __aeVolatileQueue.snapshot();
      txDepth++;
      try {
        const res = fn();
        if (res && typeof res.then === "function") throw new Error("db.transaction callback must be synchronous");
        txDepth--;
        if (res && typeof res === "object" && res._tag === "Err") {
          undoJobs();
          state = snap;
          return res;
        }
        notify("*");
        return res;
      } catch (e) {
        txDepth--;
        undoJobs();
        state = snap;
        if (e && e.__aeBail === true) return e.v;
        throw e;
      }
    },
    reset() { state = {}; },
  };
  return api;
})();
"##;

const EDGE_FETCH_HANDLER_JS: &str = r##"
let __aeEdgeApp;
const __aeEdgeCache = new Map();
const __aeEdgeRates = new Map();
const __aeEdgeMetrics = { startedAt: Date.now(), requests: 0, errors: 0, rpcCalls: 0, restCalls: 0, cacheHits: 0, cacheMisses: 0, rateLimited: 0 };
db.__onChange(() => { __aeEdgeCache.clear(); });

function __aeEdgeRawJson(status, jsonStr, extra = {}) {
  return new Response(jsonStr, {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Access-Control-Allow-Origin": "*",
      "X-Content-Type-Options": "nosniff",
      "X-Frame-Options": "DENY",
      ...extra,
    },
  });
}
function __aeEdgeJson(status, data, extra = {}) {
  return __aeEdgeRawJson(status, JSON.stringify(data), extra);
}

function __aeEdgeFinish(resp, reqId, t0, pathname) {
  const dur = Math.max(0, (typeof performance !== "undefined" ? performance.now() : Date.now()) - t0);
  if (pathname !== "/_aether/metrics") {
    __aeEdgeMetrics.requests += 1;
    if (resp.status >= 400) __aeEdgeMetrics.errors += 1;
  }
  const hdrs = new Headers(resp.headers);
  if (!hdrs.has("X-Request-Id")) hdrs.set("X-Request-Id", reqId);
  if (!hdrs.has("Server-Timing")) hdrs.set("Server-Timing", `app;dur=${dur.toFixed(2)}`);
  return new Response(resp.body, { status: resp.status, statusText: resp.statusText, headers: hdrs });
}

export default {
  async fetch(request, cfEnv = {}, _ctx = null) {
    const __t0 = typeof performance !== "undefined" ? performance.now() : Date.now();
    const url = new URL(request.url);
    if (url.pathname.startsWith("/_orkalio/")) url.pathname = "/_aether/" + url.pathname.slice(10);
    else if (url.pathname.startsWith("/_onza/")) url.pathname = "/_aether/" + url.pathname.slice(7);
    const headers = {};
    request.headers.forEach((v, k) => { headers[k.toLowerCase()] = v; });
    const __reqId = (headers["x-request-id"] || "").trim()
      || ("ae-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 8));
    const ip = headers["cf-connecting-ip"] || headers["x-forwarded-for"] || "edge";
    const bindings = cfEnv || {};
    if (!__aeEdgeApp) {
      __aeEdgeApp = __ae_edgeScope(bindings, {headers: {}, method: "", path: "", ip: ""}, true);
    }
    const {__ae_httpTable, __aetherHttpRoutes, __aetherOpenApiJson, __aetherRpc} = __aeEdgeApp;
    const reqCtx = {headers, method: request.method, path: url.pathname, ip};
    const {auth, __aetherServices, __ae_hooks} = __ae_edgeScope(bindings, reqCtx);
    const done = (r) => {
      if (reqCtx.resHeaders || (reqCtx.setCookies && reqCtx.setCookies.length)) {
        const hdrs = new Headers(r.headers);
        if (reqCtx.resHeaders) {
          for (const [k, v] of Object.entries(reqCtx.resHeaders)) hdrs.set(k, String(v));
        }
        if (reqCtx.setCookies) {
          for (const c of reqCtx.setCookies) hdrs.append("Set-Cookie", c);
        }
        r = new Response(r.body, { status: r.status, statusText: r.statusText, headers: hdrs });
      }
      return __aeEdgeFinish(r, __reqId, __t0, url.pathname);
    };
    const finishEdgeErr = async (code, message, extra = {}) => {
      if (__ae_hooks) {
        const payload = await __ae_hooks.onError(code, message, url.pathname);
        await __ae_hooks.after(url.pathname, code);
        return done(__aeEdgeJson(code, payload, extra));
      }
      return done(__aeEdgeJson(code, { error: message }, extra));
    };

    if (request.method === "OPTIONS") {
      return done(new Response(null, {
        status: 204,
        headers: {
          "Access-Control-Allow-Origin": "*",
          "Access-Control-Allow-Headers": "Content-Type, Authorization",
          "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE, OPTIONS",
        },
      }));
    }

    if (url.pathname === "/_aether/health") {
      return done(__aeEdgeJson(200, {
        ok: true,
        runtime: __aeRuntimeVersion + "-edge",
        db_driver: db.driver,
        services: Object.keys(__aetherServices),
        http_routes: __aetherHttpRoutes.length,
        openapi: "/_aether/openapi.json",
        docs: "/_aether/docs",
        metrics: "/_aether/metrics",
      }));
    }

    if (url.pathname === "/_aether/metrics" && request.method === "GET") {
      const snap = {
        runtime: __aeRuntimeVersion + "-edge",
        uptime_seconds: Number(((Date.now() - __aeEdgeMetrics.startedAt) / 1000).toFixed(2)),
        http_requests_total: __aeEdgeMetrics.requests,
        http_errors_total: __aeEdgeMetrics.errors,
        rpc_calls_total: __aeEdgeMetrics.rpcCalls,
        rest_calls_total: __aeEdgeMetrics.restCalls,
        cache_hits_total: __aeEdgeMetrics.cacheHits,
        cache_misses_total: __aeEdgeMetrics.cacheMisses,
        rate_limited_total: __aeEdgeMetrics.rateLimited,
      };
      if (url.searchParams.get("format") === "json" || (headers["accept"] || "").includes("application/json")) {
        return done(__aeEdgeJson(200, snap, { "Cache-Control": "no-store" }));
      }
      const prom = [
        `aether_uptime_seconds ${snap.uptime_seconds}`,
        `aether_http_requests_total ${snap.http_requests_total}`,
        `aether_http_errors_total ${snap.http_errors_total}`,
        `aether_rpc_calls_total ${snap.rpc_calls_total}`,
        `aether_rest_calls_total ${snap.rest_calls_total}`,
        `aether_cache_hits_total ${snap.cache_hits_total}`,
        `aether_cache_misses_total ${snap.cache_misses_total}`,
        `aether_rate_limited_total ${snap.rate_limited_total}`,
        "",
      ].join("\n");
      return done(new Response(prom, {
        status: 200,
        headers: { "Content-Type": "text/plain; version=0.0.4; charset=utf-8", "Cache-Control": "no-store" },
      }));
    }

    if (url.pathname === "/_aether/openapi.json") {
      return done(new Response(__aetherOpenApiJson, {
        status: 200,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Access-Control-Allow-Origin": "*",
          "Cache-Control": "public, max-age=300",
        },
      }));
    }

    if (url.pathname === "/_aether/docs") {
      return done(new Response(__aetherDocsHtml, {
        status: 200,
        headers: { "Content-Type": "text/html; charset=utf-8" },
      }));
    }

    // Declarative HTTP REST / Webhook routes
    const matched = __ae_matchRoute(__ae_httpTable, url.pathname, request.method);
    if (matched.route) {
      const r = matched.route;
      try {
        if (r.auth === "admin") auth.requireAdmin();
        else if (r.auth === "user") auth.requireUser();
      } catch (e) {
        return finishEdgeErr(e.__aeHttpStatus || 401, e.message);
      }
      const extraHdrs = {};
      if (r.rateLimit > 0) {
        const now = Date.now();
        const key = `${ip}:${r.method}:${r.path}`;
        const bucket = (__aeEdgeRates.get(key) || []).filter((ts) => now - ts < 60000);
        if (bucket.length >= r.rateLimit) {
          __aeEdgeMetrics.rateLimited += 1;
          return finishEdgeErr(429, "Too Many Requests", { "Retry-After": "60" });
        }
        bucket.push(now);
        __aeEdgeRates.set(key, bucket);
        extraHdrs["X-RateLimit-Limit"] = String(r.rateLimit);
        extraHdrs["X-RateLimit-Remaining"] = String(Math.max(0, r.rateLimit - bucket.length));
      }
      if (__ae_hooks) {
        const blocked = await __ae_hooks.before(url.pathname, `${r.service}.${r.fnName}`);
        if (blocked) return finishEdgeErr(blocked.status, blocked.message, extraHdrs);
      }
      const cacheKey = JSON.stringify([r.method, url.pathname, url.search, auth.user?.id, auth.user?.role]);
      if (r.method === "GET" && r.cacheTtl > 0) {
        const hit = __aeEdgeCache.get(cacheKey);
        if (hit && hit.exp > Date.now()) {
          __aeEdgeMetrics.cacheHits += 1;
          __aeEdgeMetrics.restCalls += 1;
          if (__ae_hooks) await __ae_hooks.after(url.pathname, hit.status);
          return done(typeof hit.body === "string"
            ? __aeEdgeRawJson(hit.status, hit.body, { ...extraHdrs, "X-Aether-Cache": "HIT" })
            : __aeEdgeJson(hit.status, hit.body, { ...extraHdrs, "X-Aether-Cache": "HIT" }));
        }
        extraHdrs["X-Aether-Cache"] = "MISS";
      }
      let rawBody = "";
      if (["POST", "PUT", "PATCH"].includes(request.method)) {
        try { rawBody = await request.text(); }
        catch { return finishEdgeErr(400, "Cannot read request body", extraHdrs); }
      }
      let parsedJson;
      if (!r.rawBodyOnly && rawBody.trim()) {
        try { parsedJson = JSON.parse(rawBody); }
        catch { return finishEdgeErr(400, "Invalid JSON body", extraHdrs); }
      }
      let callArgs;
      try { callArgs = r.extract(matched.params, url, rawBody, parsedJson); }
      catch (e) { return finishEdgeErr(400, String(e.message || e), extraHdrs); }
      try {
        __aeEdgeMetrics.restCalls += 1;
        const result = await __aetherServices[r.service][r.fnName](...callArgs);
        const {status, json} = __ae_httpResponseJson(r, result);
        if (status >= 400 && __ae_hooks && __ae_hooks.hasOnError) {
          let msg = "Request failed";
          try { const p = JSON.parse(json); if (p && typeof p.error === "string") msg = p.error; } catch (_) {}
          return finishEdgeErr(status, msg, extraHdrs);
        }
        if (status === 200 && r.method === "GET" && r.cacheTtl > 0) {
          __aeEdgeMetrics.cacheMisses += 1;
          __aeEdgeCache.set(cacheKey, { status, body: json, exp: Date.now() + r.cacheTtl * 1000 });
        }
        if (__ae_hooks) await __ae_hooks.after(url.pathname, status);
        return done(__aeEdgeRawJson(status, json, extraHdrs));
      } catch (e) {
        const failure = __ae_dataFailure(e);
        const code = failure?.status || e?.__aeHttpStatus || 500;
        const error = failure?.message || (code === 500 ? "Internal server error" : e.message);
        return finishEdgeErr(code, error, extraHdrs);
      }
    } else if (matched.allowedMethods.length) {
      return done(__aeEdgeJson(405, { error: `Method Not Allowed: ${request.method} ${url.pathname}` },
        { Allow: matched.allowedMethods.join(", ") }));
    }

    // Typed RPC: POST /_aether/rpc/<Service>/<method>
    if (url.pathname.startsWith("/_aether/rpc/")) {
      if (request.method !== "POST") return done(__aeEdgeJson(405, { error: "Method Not Allowed" }));
      const parts = url.pathname.slice("/_aether/rpc/".length).split("/");
      if (!(request.headers.get("content-type") || "").toLowerCase().includes("application/json")) {
        return done(__aeEdgeJson(415, { error: "Content-Type must be application/json" }));
      }
      const key = parts.join(".");
      const meta = parts.length === 2 && __ae_own(__aetherRpc, key);
      const svc = meta && __ae_own(__aetherServices, parts[0]);
      const fn = svc && __ae_own(svc, parts[1]);
      if (typeof fn !== "function") return done(__aeEdgeJson(404, { error: "RPC method not found" }));
      try {
        if (__aetherAuthMeta[key] === "admin") auth.requireAdmin();
        else if (__aetherAuthMeta[key] === "user") auth.requireUser();
      } catch (e) {
        return finishEdgeErr(e.__aeHttpStatus || 401, e.message);
      }
      if (__ae_hooks) {
        const blocked = await __ae_hooks.before(url.pathname, key);
        if (blocked) return finishEdgeErr(blocked.status, blocked.message);
      }
      let parsed;
      try {
        const raw = await request.text();
        parsed = raw ? JSON.parse(raw) : {args: []};
      } catch {
        return finishEdgeErr(400, "Invalid JSON body");
      }
      let args;
      try { args = __ae_rpcArguments(meta, parsed); }
      catch (e) {
        const msg = `Invalid RPC arguments for ${key}: ${e.message || e}`;
        return done(meta.result ? __aeEdgeJson(200, {result: err(msg)}) : __aeEdgeJson(400, {error: msg}));
      }
      try {
        __aeEdgeMetrics.rpcCalls += 1;
        const result = await fn(...args);
        if (__ae_hooks) await __ae_hooks.after(url.pathname, 200);
        return done(__aeEdgeJson(200, { result }));
      } catch (e) {
        const failure = __ae_dataFailure(e);
        const code = failure?.status || e?.__aeHttpStatus || 500;
        const error = failure?.message || (code === 500 ? "Internal RPC error" : e.message);
        return finishEdgeErr(code, error);
      }
    }

    // Page routes: the view rendered into the document. A worker has no files, so the
    // stylesheet and the script it links are served by the static host beside it.
    if (__ae_ssr && (request.method === "GET" || request.method === "HEAD") && !url.pathname.startsWith("/_aether/")
        && ((headers["accept"] || "").includes("text/html") || __ae_ssr.declares(url.pathname))) {
      const html = __ae_ssr.pageAsync
        ? await __ae_ssr.pageAsync(url.pathname, __aetherServices)
        : __ae_ssr.page(url.pathname);
      return done(new Response(request.method === "HEAD" ? null : (html ?? __ae_ssr.document), {
        status: 200,
        headers: {
          "Content-Type": "text/html; charset=utf-8",
          "Cache-Control": "no-cache",
          "X-Content-Type-Options": "nosniff",
          "Referrer-Policy": "strict-origin-when-cross-origin",
          "X-Aether-Render": html == null ? "shell" : "server",
        },
      }));
    }

    return done(__aeEdgeJson(404, { error: "Not Found" }));
  },
};
"##;
