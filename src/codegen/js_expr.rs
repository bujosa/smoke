use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::json::escape_str;

pub const CORE_BASE_JS: &str = r#"
function ok(value) { return { _tag: "Ok", value }; }
function err(error) { return { _tag: "Err", error }; }
function some(value) { return { _tag: "Some", value }; }
const None = { _tag: "None" };
function none() { return None; }
function Ok(value) { return ok(value); }
function Err(error) { return err(error); }
function Some(value) { return some(value); }
function __ae_to_string(v) {
  return v != null && typeof v === "object" && typeof v._tag === "string" ? v._tag : String(v);
}

function __ae_is_ok(v) { return Boolean(v && v._tag === "Ok"); }
function __ae_is_err(v) { return Boolean(v && v._tag === "Err"); }
function __ae_is_some(v) { return Boolean(v && v._tag === "Some"); }
function __ae_is_none(v) { return Boolean(v && v._tag === "None"); }
// These signal programming failures, not recoverable task outcomes.
class __ae$Panic extends Error {}
function __ae_unwrap(v) {
  if (v && (v._tag === "Ok" || v._tag === "Some")) return v.value;
  throw new __ae$Panic("unwrap failed: the value is " + __ae_show(v, true));
}
function __ae_unwrap_or(v, fallback) {
  if (v && (v._tag === "Ok" || v._tag === "Some")) return v.value;
  return fallback;
}
function __ae_is_empty(v) { return __ae_len(v) === 0; }
function __ae_first(arr) { return Array.isArray(arr) && arr.length > 0 ? some(arr[0]) : None; }
function __ae_last(arr) { return Array.isArray(arr) && arr.length > 0 ? some(arr[arr.length - 1]) : None; }
function __ae_map_get(m, k) {
  return (m && typeof m === "object" && Object.prototype.hasOwnProperty.call(m, k)) ? some(m[k]) : None;
}
function __ae_map_has(m, k) {
  return Boolean(m && typeof m === "object" && Object.prototype.hasOwnProperty.call(m, k));
}
function __ae_try(v) {
  if (v && (v._tag === "Ok" || v._tag === "Some")) return v.value;
  throw { __aeBail: true, v };
}
function __ae_ok_or(v, e) {
  return (v && v._tag === "Some") ? ok(v.value) : err(e);
}
function __ae_eq(a, b) {
  if (a === b) return true;
  if (a == null || b == null || typeof a !== "object" || typeof b !== "object") return false;
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (!__ae_eq(a[i], b[i])) return false;
    }
    return true;
  }
  const ka = Object.keys(a);
  const kb = Object.keys(b);
  if (ka.length !== kb.length) return false;
  for (const k of ka) {
    if (!Object.prototype.hasOwnProperty.call(b, k) || !__ae_eq(a[k], b[k])) return false;
  }
  return true;
}
function __ae_includes(col, item) {
  if (typeof col === "string") return col.includes(item);
  if (Array.isArray(col)) return col.some((x) => __ae_eq(x, item));
  return false;
}
function __ae_index_of(col, item) {
  if (typeof item !== "object" || !Array.isArray(col)) return col.indexOf(item);
  return col.findIndex((x) => __ae_eq(x, item));
}
function __ae_rem(a, b) {
  if (b === 0) throw new __ae$Panic("the remainder of a division by 0 has no value");
  return a % b;
}
function __ae_len(v) {
  if (typeof v === "string" || Array.isArray(v)) return v.length;
  if (v && typeof v === "object") return Object.keys(v).length;
  return 0;
}
function len(v) { return __ae_len(v); }
function uid() {
  // 64-bit random id rendered as 16 hex chars (collision-safe for app-level ids).
  const c = typeof crypto !== "undefined" ? crypto : undefined;
  if (c && typeof c.randomBytes === "function") return c.randomBytes(8).toString("hex");
  if (c && typeof c.getRandomValues === "function") {
    const bytes = new Uint8Array(8);
    c.getRandomValues(bytes);
    let out = "";
    for (const b of bytes) out += b.toString(16).padStart(2, "0");
    return out;
  }
  let out = "";
  for (let i = 0; i < 16; i++) out += Math.floor(Math.random() * 16).toString(16);
  return out;
}
function now() { return Date.now(); }
// Values print the way they are written in source: ok(5), some("x"), none, ["a", "b"].
function __ae_show(v, nested) {
  if (typeof v === "string") return nested ? JSON.stringify(v) : v;
  if (v === null || v === undefined) return "none";
  if (typeof v === "function") return "<fn>";
  if (typeof v !== "object") return String(v);
  if (Array.isArray(v)) return "[" + v.map((x) => __ae_show(x, true)).join(", ") + "]";
  const proto = Object.getPrototypeOf(v);
  if (proto !== Object.prototype && proto !== null) return null;
  if (typeof v._tag === "string") {
    if (v._tag === "None") return "none";
    if (v._tag === "Ok") return "ok(" + __ae_show(v.value, true) + ")";
    if (v._tag === "Err") return "err(" + __ae_show(v.error, true) + ")";
    if (v._tag === "Some") return "some(" + __ae_show(v.value, true) + ")";
    return "value" in v ? v._tag + "(" + __ae_show(v.value, true) + ")" : v._tag;
  }
  const fields = Object.keys(v).map((k) => {
    const shown = __ae_show(v[k], true);
    return (/^[A-Za-z_][A-Za-z0-9_]*$/.test(k) ? k : JSON.stringify(k)) + ": " + (shown === null ? String(v[k]) : shown);
  });
  return "{" + fields.join(", ") + "}";
}
function __ae_text(v) {
  const shown = __ae_show(v, false);
  return shown === null ? String(v) : shown;
}
function __ae_assert_eq(left, right, equal, label) {
  if (__ae_eq(left, right) === equal) return;
  const show = (v) => { const s = __ae_show(v, true); return s === null ? String(v) : s; };
  throw new __ae$Panic(label + "\n  left:  " + show(left) + "\n  right: " + show(right));
}
function print(...args) {
  console.log(...args.map((a) => {
    const shown = __ae_show(a, false);
    return shown === null ? a : shown;
  }));
}
function floor(n) { return Math.floor(Number(n)); }
function ceil(n) { return Math.ceil(Number(n)); }
function round(n) { return Math.round(Number(n)); }
function min(...a) { return Math.min(...a); }
function max(...a) { return Math.max(...a); }
function abs(n) { return Math.abs(Number(n)); }
function __ae_range(start, end, inclusive) {
  const s = Math.trunc(Number(start) || 0);
  const e = Math.trunc(Number(end) || 0);
  const len = inclusive ? (e - s + 1) : (e - s);
  if (len <= 0) return [];
  return Array.from({ length: len }, (_, i) => s + i);
}
function __ae_find(arr, pred) {
  if (!Array.isArray(arr)) return None;
  for (let i = 0; i < arr.length; i++) {
    if (pred(arr[i], i)) return some(arr[i]);
  }
  return None;
}
function __ae_reduce(arr, a, b) {
  if (!Array.isArray(arr)) return a;
  if (typeof b === "function") return arr.reduce(b, a);
  if (typeof a === "function") return b === undefined ? arr.reduce(a) : arr.reduce(a, b);
  return a;
}
function __ae_sum(arr) {
  if (!Array.isArray(arr)) return 0;
  let total = 0;
  for (const x of arr) total += Number(x) || 0;
  return total;
}
function __ae_unique(arr) {
  if (!Array.isArray(arr)) return [];
  const out = [];
  for (const x of arr) {
    if (!out.some((y) => __ae_eq(y, x))) out.push(x);
  }
  return out;
}
function __ae_parse_int(s) {
  const t = String(s ?? "").trim();
  if (!/^-?\d+$/.test(t)) return None;
  const n = Number(t);
  return Number.isSafeInteger(n) ? some(n) : None;
}
function __ae_parse_float(s) {
  const t = String(s ?? "").trim();
  if (!t) return None;
  const n = Number(t);
  return Number.isFinite(n) ? some(n) : None;
}
// `list[i]`, `text[i]` and `map[key]`. A place that does not exist stops the program.
function __ae_item(v, k) {
  if (Array.isArray(v) || typeof v === "string") {
    if (k >= 0 && k < v.length) return v[k];
    throw new __ae$Panic("there is no " + (typeof v === "string" ? "character " + k + " in a text of " : "item " + k + " in a list of ") + v.length);
  }
  if (v != null && Object.getPrototypeOf(v) === Object.prototype && !Object.prototype.hasOwnProperty.call(v, k))
    throw new __ae$Panic("the map has no key " + JSON.stringify(k));
  return v[k];
}
function __ae_put(v, k, value) {
  if (Array.isArray(v) && !(k >= 0 && k < v.length))
    throw new __ae$Panic("there is no item " + k + " in a list of " + v.length);
  v[k] = value;
}
function __ae_map_set(m, k, v) {
  if (m && typeof m === "object") m[String(k)] = v;
}
function __ae_map_remove(m, k) {
  if (!m || typeof m !== "object") return false;
  const key = String(k);
  if (!Object.prototype.hasOwnProperty.call(m, key)) return false;
  delete m[key];
  return true;
}
let __ae_taskContext;
const time = {
  wait(ms) {
    return new Promise((resolve, reject) => {
      const signal = __ae_taskContext?.getStore();
      const timer = setTimeout(() => {
        signal?.removeEventListener("abort", cancel);
        resolve();
      }, Math.max(0, Number(ms) || 0));
      function cancel() {
        clearTimeout(timer);
        reject(new Error("Task cancelled"));
      }
      if (signal?.aborted) cancel();
      else signal?.addEventListener("abort", cancel, {once:true});
    });
  },
  now() { return Date.now(); },
  iso() { return new Date().toISOString(); },
};
const log = {
  info: (...a) => console.log("[smoke]", ...a),
  warn: (...a) => console.warn("[smoke]", ...a),
  error: (...a) => console.error("[smoke]", ...a),
};

// ---- Typed decoders (RPC arguments, json.decode, extern return values) ----
function __ae_kind(v) {
  if (v === null) return "null";
  if (Array.isArray(v)) return "List";
  if (typeof v === "number") return Number.isInteger(v) ? "Int" : "Float";
  if (typeof v === "string") return "String";
  if (typeof v === "boolean") return "Bool";
  return typeof v;
}
function __ae_fail(path, msg) { throw new Error(path + ": " + msg); }
function __ae_own(o, k) { return Object.prototype.hasOwnProperty.call(o, k) ? o[k] : undefined; }
function __ae_dec_any(v, p) { return v; }
function __ae_dec_void(v, p) { return undefined; }
function __ae_dec_string(v, p) {
  if (typeof v !== "string") __ae_fail(p, "expected String, got " + __ae_kind(v));
  return v;
}
function __ae_dec_int(v, p) {
  if (typeof v !== "number" || !Number.isInteger(v)) __ae_fail(p, "expected Int, got " + __ae_kind(v));
  if (!Number.isSafeInteger(v)) __ae_fail(p, "this number is too large for an Int");
  return v;
}
function __ae_dec_float(v, p) {
  if (typeof v !== "number" || !Number.isFinite(v)) __ae_fail(p, "expected Float, got " + __ae_kind(v));
  return v;
}
function __ae_dec_bool(v, p) {
  if (typeof v !== "boolean") __ae_fail(p, "expected Bool, got " + __ae_kind(v));
  return v;
}
function __ae_dec_list(v, p, f) {
  if (!Array.isArray(v)) __ae_fail(p, "expected List, got " + __ae_kind(v));
  return v.map((x, i) => f(x, p + "[" + i + "]"));
}
function __ae_dec_option(v, p, f) {
  if (v === null || v === undefined) return None;
  if (typeof v === "object" && v._tag === "None") return None;
  if (typeof v === "object" && v._tag === "Some") return some(f(v.value, p));
  return some(f(v, p));
}
function __ae_dec_result(v, p, fo, fe) {
  if (v && typeof v === "object" && v._tag === "Ok") return ok(fo(v.value, p));
  if (v && typeof v === "object" && v._tag === "Err") return err(fe(v.error, p));
  return __ae_fail(p, "expected Result (Ok/Err), got " + __ae_kind(v));
}
function __ae_dec_map(v, p, f) {
  if (v === null || typeof v !== "object" || Array.isArray(v)) __ae_fail(p, "expected Map, got " + __ae_kind(v));
  const out = {};
  for (const k of Object.keys(v)) {
    if (k === "__proto__" || k === "constructor" || k === "prototype") continue;
    out[k] = f(v[k], p + "." + k);
  }
  return out;
}
function __ae_dec_enum(v, p, name, units, payloads) {
  if (typeof v === "string") {
    if (units.includes(v)) return v;
    return __ae_fail(p, "'" + v + "' is not a variant of " + name);
  }
  if (v && typeof v === "object" && typeof v._tag === "string"
      && Object.prototype.hasOwnProperty.call(payloads, v._tag)) {
    return { _tag: v._tag, value: payloads[v._tag](v.value, p + "." + v._tag) };
  }
  return __ae_fail(p, "expected " + name + ", got " + __ae_kind(v));
}
function __ae_dec_object(v, p, name) {
  if (v === null || typeof v !== "object" || Array.isArray(v)) {
    __ae_fail(p, "expected " + name + " object, got " + __ae_kind(v));
  }
  return v;
}
function __ae_errmsg(e) { return String(e && e.message ? e.message : e); }
function __ae_json_decode(dec, text) {
  if (typeof text !== "string") return err("json.decode expects a String");
  let raw;
  try {
    raw = JSON.parse(text);
  } catch (e) {
    return err("Invalid JSON: " + __ae_errmsg(e));
  }
  try {
    return ok(dec(raw, "$"));
  } catch (e) {
    return err(__ae_errmsg(e));
  }
}
// Converts a host (extern) return value into a typed Aether value.
function __ae_extern_value(kind, raw, label, d1, d2) {
  if (kind === "result") {
    if (raw && typeof raw === "object" && raw._tag === "Err") return err(d2(raw.error, label));
    if (raw && typeof raw === "object" && raw._tag === "Ok") return ok(d1(raw.value, label));
    return ok(d1(raw, label));
  }
  if (kind === "option") {
    if (raw === null || raw === undefined) return None;
    if (typeof raw === "object" && raw._tag === "None") return None;
    if (typeof raw === "object" && raw._tag === "Some") return some(d1(raw.value, label));
    return some(d1(raw, label));
  }
  return d1(raw, label);
}

// A request deadline is recoverable by its caller. Cancellation of the entire
// task unwinds it instead, even if a transport resolves after its signal fires.
function __ae$requestScope(timeoutMs) {
  const group = __ae_taskContext?.getStore();
  if (group?.aborted) throw new Error("Task cancelled");
  const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
  const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;
  const stop = () => controller?.abort();
  group?.addEventListener("abort", stop, {once:true});
  return { controller, finish() {
    if (timer) clearTimeout(timer);
    group?.removeEventListener("abort", stop);
    if (group?.aborted) throw new Error("Task cancelled");
  } };
}
"#;

pub const RAND_RUNTIME_JS: &str = r#"
const rand = {
  float() {
    const c = typeof crypto !== "undefined" ? crypto : undefined;
    if (c && typeof c.randomBytes === "function") {
      return c.randomBytes(4).readUInt32BE(0) / 0x100000000;
    }
    if (c && typeof c.getRandomValues === "function") {
      const a = new Uint32Array(1);
      c.getRandomValues(a);
      return a[0] / 0x100000000;
    }
    return Math.random();
  },
  int(minVal, maxVal) {
    const lo = Math.ceil(Number(minVal));
    const hi = Math.floor(Number(maxVal));
    if (hi <= lo) return lo;
    return lo + Math.floor(this.float() * (hi - lo + 1));
  },
  bool() { return this.float() >= 0.5; },
  uuid() {
    const c = typeof crypto !== "undefined" ? crypto : undefined;
    if (c && typeof c.randomUUID === "function") return c.randomUUID();
    const h = uid() + uid();
    return `${h.slice(0, 8)}-${h.slice(8, 12)}-4${h.slice(13, 16)}-a${h.slice(17, 20)}-${h.slice(20, 32)}`;
  },
  pick(list) {
    if (!Array.isArray(list) || list.length === 0) return None;
    return some(list[Math.floor(this.float() * list.length)]);
  },
};
"#;

pub const MATH_RUNTIME_JS: &str = r#"
const math = {
  sin(x) { return Math.sin(Number(x)); },
  cos(x) { return Math.cos(Number(x)); },
  sqrt(x) { return Math.sqrt(Number(x)); },
  atan2(y, x) { return Math.atan2(Number(y), Number(x)); },
  pi() { return Math.PI; },
  lerp(a, b, t) {
    const from = Number(a), to = Number(b), at = Number(t);
    return at === 1 ? to : from + (to - from) * at;
  },
};
"#;

pub const PHYSICS_RUNTIME_JS: &str = r#"
const physics = {
  fall(y0, vy, g, t) {
    const at = Number(t);
    return Number(y0) + Number(vy) * at + 0.5 * Number(g) * at * at;
  },
  bounce(y0, vy, g, floor, restitution, t) {
    const ground = Number(floor), a = Math.abs(Number(g)), at = Math.max(0, Number(t));
    const e = Math.min(1, Math.max(0, Number(restitution)));
    const down = Number(g) > 0 || (Number(g) === 0 && ground >= Number(y0)) ? 1 : -1;
    const h0 = Math.max(0, (ground - Number(y0)) * down), u = -Number(vy) * down;
    const place = h => ground - down * Math.max(0, h);
    if (a === 0) {
      if (!(u < 0) || at * -u <= h0) return place(h0 + u * at);
      return place(e * (at * -u - h0));
    }
    const impact = Math.sqrt(u * u + 2 * a * h0), first = (u + impact) / a;
    if (!(at > first)) return place(h0 + u * at - 0.5 * a * at * at);
    let rest = at - first, speed = e * impact, flight = 2 * speed / a;
    if (!(flight > 0)) return ground;
    if (e === 1) rest %= flight;
    for (let i = 0; i < 256 && rest > flight; i++) {
      rest -= flight;
      speed *= e;
      flight = 2 * speed / a;
    }
    if (rest > flight) {
      const left = 1 - rest * (1 - e) / flight;
      if (!(left > 0)) return ground;
      const done = Math.pow(e, Math.floor(Math.log(left) / Math.log(e)));
      rest = Math.max(0, rest - flight * (1 - done) / (1 - e));
      speed *= done;
      flight = 2 * speed / a;
      while (rest > flight && flight > 0) {
        rest -= flight;
        speed *= e;
        flight = 2 * speed / a;
      }
      if (!(flight > 0)) return ground;
    }
    return place(speed * rest - 0.5 * a * rest * rest);
  },
  hit(x1, y1, r1, x2, y2, r2) {
    const dx = Number(x2) - Number(x1), dy = Number(y2) - Number(y1);
    const reach = Math.abs(Number(r1)) + Math.abs(Number(r2));
    return dx * dx + dy * dy <= reach * reach;
  },
};
"#;

pub const NET_RUNTIME_JS: &str = r#"
// ---- net: outbound HTTP (uses [net]) ----
let __aeNetMocks = null; // null = real network; array = test mode (unmocked calls return Err)
function __ae_net_glob(pattern, target) {
  const parts = String(pattern).split("*").map((s) => s.replace(/[.+?^${}()|[\]\\\/-]/g, "\\$&"));
  return new RegExp("^" + parts.join(".*") + "$").test(target);
}
async function __ae_net_request(method, url, body, opts) {
  const o = opts || {};
  const target = String(url);
  const label = "net." + method.toLowerCase();
  if (__aeNetMocks !== null) {
    for (let i = __aeNetMocks.length - 1; i >= 0; i--) {
      const m = __aeNetMocks[i];
      if ((m.method === null || m.method === method) && __ae_net_glob(m.pattern, target)) {
        if (m.status >= 200 && m.status < 300) return ok(m.body);
        return err("HTTP " + m.status + ": " + m.body.slice(0, 300));
      }
    }
    return err(label + " blocked in tests: no net.mock matches '" + target + "'");
  }
  if (typeof fetch !== "function") return err(label + ": fetch is not available in this runtime");
  const timeoutMs = Number(o.timeout_ms) > 0 ? Number(o.timeout_ms) : 10000;
  const {controller, finish} = __ae$requestScope(timeoutMs);
  try {
    const headers = {};
    if (o.headers && typeof o.headers === "object") {
      for (const k of Object.keys(o.headers)) headers[k] = String(o.headers[k]);
    }
    if (o.auth) headers["Authorization"] = String(o.auth);
    const init = { method, headers };
    if (controller) init.signal = controller.signal;
    if (method !== "GET") {
      init.body = typeof body === "string" ? body : JSON.stringify(body === undefined ? null : body);
      if (!Object.keys(headers).some((k) => k.toLowerCase() === "content-type")) {
        headers["Content-Type"] = o.content_type ? String(o.content_type) : "application/json";
      }
    }
    const res = await fetch(target, init);
    const text = await res.text();
    if (!res.ok) return err("HTTP " + res.status + ": " + text.slice(0, 300));
    return ok(text);
  } catch (e) {
    if (e && e.name === "AbortError") return err(label + " timed out after " + timeoutMs + "ms");
    return err("Network error: " + __ae_errmsg(e));
  } finally {
    finish();
  }
}
async function __ae_net_dns(host) {
  const target = String(host || "").trim();
  if (!target) return err("net.dns: host must not be empty");
  if (__aeNetMocks !== null) {
    for (let i = __aeNetMocks.length - 1; i >= 0; i--) {
      const m = __aeNetMocks[i];
      if ((m.method === null || m.method === "DNS") && __ae_net_glob(m.pattern, target)) {
        if (m.status >= 200 && m.status < 300) {
          try {
            const parsed = JSON.parse(m.body);
            if (Array.isArray(parsed)) return ok(parsed.map(String));
          } catch (_) {}
          return ok(String(m.body).split(/[,\s]+/).map((s) => s.trim()).filter(Boolean));
        }
        return err("DNS " + m.status + ": " + m.body.slice(0, 300));
      }
    }
    return err("net.dns blocked in tests: no net.mock matches '" + target + "'");
  }
  try {
    const dns = await import("node:dns/promises");
    const records = await dns.lookup(target, { all: true });
    const addrs = [];
    for (const r of records || []) {
      if (r && r.address && !addrs.includes(r.address)) addrs.push(r.address);
    }
    return ok(addrs);
  } catch (e) {
    return err("DNS lookup failed for '" + target + "': " + __ae_errmsg(e));
  }
}
const net = {
  get(url, opts) { return __ae_net_request("GET", url, undefined, opts); },
  post(url, body, opts) { return __ae_net_request("POST", url, body, opts); },
  dns(host) { return __ae_net_dns(host); },
  mock(pattern, status, body) {
    if (__aeNetMocks === null) __aeNetMocks = [];
    let method = null;
    let pat = String(pattern);
    const m = /^(GET|POST|DNS)\s+(.*)$/.exec(pat);
    if (m) { method = m[1]; pat = m[2]; }
    __aeNetMocks.push({
      method,
      pattern: pat,
      status: Number(status),
      body: typeof body === "string" ? body : JSON.stringify(body === undefined ? null : body),
    });
  },
};
function __ae_net_test_mode() { __aeNetMocks = []; }
"#;

pub const AI_EMAIL_RUNTIME_JS: &str = r#"
// ---- ai: zero-dependency native LLM completion, structured model extraction & embeddings (uses [ai]) ----
let __aeAiMocks = null; // null = live provider; array = test mode (unmocked calls return Err)
function __ae_ai_test_mode() { __aeAiMocks = []; }
function __ae_ai_env(k) {
  try {
    if (typeof env !== "undefined" && env && typeof env.get === "function") {
      const r = env.get(k);
      if (r && r._tag === "Some" && r.value) return String(r.value);
    }
  } catch (_) {}
  if (typeof process !== "undefined" && process.env && process.env[k]) {
    return String(process.env[k]);
  }
  return "";
}
const __aeMailbox = [];
let __aeEmailTestMode = false;
function __ae_email_reset() { __aeMailbox.length = 0; __aeEmailTestMode = true; }

// Providers resolve configuration through their own execution context.
function __ae_bindProviders(__ae_ai_env) {
function __ae_ai_match_mock(target) {
  if (__aeAiMocks === null) return null;
  const hay = String(target || "");
  for (let i = __aeAiMocks.length - 1; i >= 0; i--) {
    const m = __aeAiMocks[i];
    const pat = m.pattern;
    const hit = pat.includes("*")
      ? __ae_net_glob(pat, hay)
      : hay.toLowerCase().includes(pat.toLowerCase());
    if (hit) return m.response;
  }
  return undefined;
}
function __ae_ai_strip_fences(raw) {
  const s = String(raw || "").trim();
  const fenced = /^```(?:json)?\s*\n?([\s\S]*?)\n?```$/i.exec(s);
  return fenced ? fenced[1].trim() : s;
}
function __ae_ai_provider(model) {
  const m = String(model || __ae_ai_env("AI_MODEL") || "");
  const lower = m.toLowerCase();
  if (lower.startsWith("claude")) return { kind: "anthropic", model: m || "claude-3-5-sonnet-latest" };
  if (lower.startsWith("gemini")) return { kind: "gemini", model: m || "gemini-2.0-flash" };
  const baseUrl = __ae_ai_env("AI_BASE_URL") || __ae_ai_env("OPENAI_BASE_URL");
  if (baseUrl || __ae_ai_env("AI_API_KEY") || __ae_ai_env("OPENAI_API_KEY")) {
    return { kind: "openai", model: m || "gpt-4o-mini" };
  }
  if (__ae_ai_env("ANTHROPIC_API_KEY")) return { kind: "anthropic", model: m || "claude-3-5-sonnet-latest" };
  if (__ae_ai_env("GEMINI_API_KEY")) return { kind: "gemini", model: m || "gemini-2.0-flash" };
  return { kind: "openai", model: m || "gpt-4o-mini" };
}
async function __ae_ai_complete_raw(prompt, opts, jsonMode) {
  const o = opts || {};
  const promptStr = String(prompt ?? "");
  if (__aeAiMocks !== null) {
    const hit = __ae_ai_match_mock(promptStr);
    if (hit !== undefined) return ok(hit);
    return err("ai.complete blocked in tests: no ai.mock matches '" + promptStr.slice(0, 80) + "'");
  }
  if (typeof fetch !== "function") return err("ai: fetch is not available in this runtime");
  const { kind, model } = __ae_ai_provider(o.model);
  const timeoutMs = Number(o.timeout_ms) > 0 ? Number(o.timeout_ms) : 30000;
  const {controller, finish} = __ae$requestScope(timeoutMs);
  try {
    const sys = o.system ? String(o.system) : "";
    const temp = o.temperature !== undefined && o.temperature !== null ? Number(o.temperature) : undefined;
    const maxTok = o.max_tokens !== undefined && o.max_tokens !== null ? Number(o.max_tokens) : 1024;
    let url = "";
    let headers = { "Content-Type": "application/json" };
    let bodyObj = {};
    if (kind === "anthropic") {
      const key = __ae_ai_env("ANTHROPIC_API_KEY") || __ae_ai_env("AI_API_KEY");
      if (!key) return err("ai: missing ANTHROPIC_API_KEY for model '" + model + "'");
      url = (__ae_ai_env("AI_BASE_URL") || "https://api.anthropic.com/v1").replace(/\/+$/, "") + "/messages";
      headers["x-api-key"] = key;
      headers["anthropic-version"] = "2023-06-01";
      bodyObj = { model, max_tokens: maxTok, messages: [{ role: "user", content: promptStr }] };
      if (sys) bodyObj.system = sys;
      if (temp !== undefined) bodyObj.temperature = temp;
    } else if (kind === "gemini") {
      const key = __ae_ai_env("GEMINI_API_KEY") || __ae_ai_env("AI_API_KEY");
      if (!key) return err("ai: missing GEMINI_API_KEY for model '" + model + "'");
      const base = (__ae_ai_env("AI_BASE_URL") || "https://generativelanguage.googleapis.com/v1beta").replace(/\/+$/, "");
      url = `${base}/models/${encodeURIComponent(model)}:generateContent?key=${encodeURIComponent(key)}`;
      bodyObj = { contents: [{ role: "user", parts: [{ text: promptStr }] }], generationConfig: { maxOutputTokens: maxTok } };
      if (sys) bodyObj.systemInstruction = { parts: [{ text: sys }] };
      if (temp !== undefined) bodyObj.generationConfig.temperature = temp;
      if (jsonMode) bodyObj.generationConfig.responseMimeType = "application/json";
    } else {
      const key = __ae_ai_env("AI_API_KEY") || __ae_ai_env("OPENAI_API_KEY");
      const base = (__ae_ai_env("AI_BASE_URL") || __ae_ai_env("OPENAI_BASE_URL") || "https://api.openai.com/v1").replace(/\/+$/, "");
      if (!key && !base.includes("localhost") && !base.includes("127.0.0.1")) {
        return err("ai: missing OPENAI_API_KEY or AI_API_KEY (or set AI_BASE_URL for local Ollama)");
      }
      url = base + "/chat/completions";
      if (key) headers["Authorization"] = "Bearer " + key;
      const messages = [];
      if (sys) messages.push({ role: "system", content: sys });
      messages.push({ role: "user", content: promptStr });
      bodyObj = { model, messages, max_tokens: maxTok };
      if (temp !== undefined) bodyObj.temperature = temp;
      if (jsonMode) bodyObj.response_format = { type: "json_object" };
    }
    const init = { method: "POST", headers, body: JSON.stringify(bodyObj) };
    if (controller) init.signal = controller.signal;
    const res = await fetch(url, init);
    const text = await res.text();
    if (!res.ok) return err("ai HTTP " + res.status + ": " + text.slice(0, 300));
    const parsed = JSON.parse(text);
    let content = "";
    if (kind === "anthropic") {
      content = Array.isArray(parsed.content) ? parsed.content.map((c) => c.text || "").join("") : "";
    } else if (kind === "gemini") {
      const parts = parsed.candidates?.[0]?.content?.parts || [];
      content = parts.map((p) => p.text || "").join("");
    } else {
      content = parsed.choices?.[0]?.message?.content ?? "";
    }
    return ok(String(content));
  } catch (e) {
    if (e && e.name === "AbortError") return err("ai request timed out after " + timeoutMs + "ms");
    return err("ai error: " + __ae_errmsg(e));
  } finally {
    finish();
  }
}
const ai = {
  complete(prompt, opts) { return __ae_ai_complete_raw(prompt, opts, false); },
  async stream(prompt, opts) {
    const o = opts || {};
    const promptStr = String(prompt ?? "");
    const emitChunk = (chunk) => {
      if (!chunk) return;
      if (typeof o.on_token === "function") { try { o.on_token(chunk); } catch (_) {} }
      if (o.channel && typeof realtime !== "undefined" && realtime && typeof realtime.publish === "function") {
        try { realtime.publish(String(o.channel), chunk); } catch (_) {}
      }
    };
    if (__aeAiMocks !== null) {
      const hit = __ae_ai_match_mock(promptStr);
      if (hit === undefined) return err("ai.stream blocked in tests: no ai.mock matches '" + promptStr.slice(0, 80) + "'");
      const parts = String(hit).match(/\S+\s*|\s+/g) || [String(hit)];
      let acc = "";
      for (const p of parts) { acc += p; emitChunk(p); }
      return ok(acc);
    }
    if (typeof fetch !== "function") return err("ai.stream: fetch is not available in this runtime");
    const { kind, model } = __ae_ai_provider(o.model);
    const timeoutMs = Number(o.timeout_ms) > 0 ? Number(o.timeout_ms) : 60000;
    const {controller, finish} = __ae$requestScope(timeoutMs);
    try {
      const sys = o.system ? String(o.system) : "";
      const temp = o.temperature !== undefined && o.temperature !== null ? Number(o.temperature) : undefined;
      const maxTok = o.max_tokens !== undefined && o.max_tokens !== null ? Number(o.max_tokens) : 1024;
      let url = "";
      let headers = { "Content-Type": "application/json", "Accept": "text/event-stream" };
      let bodyObj = {};
      if (kind === "anthropic") {
        const key = __ae_ai_env("ANTHROPIC_API_KEY") || __ae_ai_env("AI_API_KEY");
        if (!key) return err("ai.stream: missing ANTHROPIC_API_KEY for model '" + model + "'");
        url = (__ae_ai_env("AI_BASE_URL") || "https://api.anthropic.com/v1").replace(/\/+$/, "") + "/messages";
        headers["x-api-key"] = key;
        headers["anthropic-version"] = "2023-06-01";
        bodyObj = { model, max_tokens: maxTok, stream: true, messages: [{ role: "user", content: promptStr }] };
        if (sys) bodyObj.system = sys;
        if (temp !== undefined) bodyObj.temperature = temp;
      } else if (kind === "gemini") {
        const key = __ae_ai_env("GEMINI_API_KEY") || __ae_ai_env("AI_API_KEY");
        if (!key) return err("ai.stream: missing GEMINI_API_KEY for model '" + model + "'");
        const base = (__ae_ai_env("AI_BASE_URL") || "https://generativelanguage.googleapis.com/v1beta").replace(/\/+$/, "");
        url = `${base}/models/${encodeURIComponent(model)}:streamGenerateContent?alt=sse&key=${encodeURIComponent(key)}`;
        bodyObj = { contents: [{ role: "user", parts: [{ text: promptStr }] }], generationConfig: { maxOutputTokens: maxTok } };
        if (sys) bodyObj.systemInstruction = { parts: [{ text: sys }] };
        if (temp !== undefined) bodyObj.generationConfig.temperature = temp;
      } else {
        const key = __ae_ai_env("AI_API_KEY") || __ae_ai_env("OPENAI_API_KEY");
        const base = (__ae_ai_env("AI_BASE_URL") || __ae_ai_env("OPENAI_BASE_URL") || "https://api.openai.com/v1").replace(/\/+$/, "");
        if (!key && !base.includes("localhost") && !base.includes("127.0.0.1")) {
          return err("ai.stream: missing OPENAI_API_KEY or AI_API_KEY");
        }
        url = base + "/chat/completions";
        if (key) headers["Authorization"] = "Bearer " + key;
        const messages = [];
        if (sys) messages.push({ role: "system", content: sys });
        messages.push({ role: "user", content: promptStr });
        bodyObj = { model, messages, max_tokens: maxTok, stream: true };
        if (temp !== undefined) bodyObj.temperature = temp;
      }
      const init = { method: "POST", headers, body: JSON.stringify(bodyObj) };
      if (controller) init.signal = controller.signal;
      const res = await fetch(url, init);
      if (!res.ok) return err("ai.stream HTTP " + res.status + ": " + (await res.text()).slice(0, 300));
      if (!res.body || typeof res.body.getReader !== "function") {
        const txt = await res.text();
        emitChunk(txt);
        return ok(txt);
      }
      const reader = res.body.getReader();
      const dec = new TextDecoder("utf-8");
      let buf = "";
      let full = "";
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += dec.decode(value, { stream: true });
        let nl;
        while ((nl = buf.indexOf("\n")) >= 0) {
          const line = buf.slice(0, nl).trim();
          buf = buf.slice(nl + 1);
          if (!line.startsWith("data:")) continue;
          const payload = line.slice(5).trim();
          if (!payload || payload === "[DONE]") continue;
          try {
            const ev = JSON.parse(payload);
            let delta = "";
            if (kind === "anthropic") {
              if (ev.type === "content_block_delta" && ev.delta && typeof ev.delta.text === "string") delta = ev.delta.text;
            } else if (kind === "gemini") {
              const parts = ev.candidates?.[0]?.content?.parts || [];
              delta = parts.map((p) => p.text || "").join("");
            } else {
              delta = ev.choices?.[0]?.delta?.content ?? "";
            }
            if (delta) { full += delta; emitChunk(delta); }
          } catch (_) {}
        }
      }
      return ok(full);
    } catch (e) {
      if (e && e.name === "AbortError") return err("ai.stream timed out after " + timeoutMs + "ms");
      return err("ai.stream error: " + __ae_errmsg(e));
    } finally {
      finish();
    }
  },
  async extract(dec, modelName, schemaJson, prompt, opts) {
    const o = Object.assign({}, opts || {});
    const contract = `Return ONLY a single valid JSON object matching Aether model ${modelName} with schema ${schemaJson}. No markdown fences, no commentary.`;
    o.system = o.system ? `${o.system}\n\n${contract}` : contract;
    const rawRes = await __ae_ai_complete_raw(prompt, o, true);
    if (rawRes._tag === "Err") return rawRes;
    const cleaned = __ae_ai_strip_fences(rawRes.value);
    return __ae_json_decode(dec, cleaned);
  },
  async embed(text, opts) {
    const o = opts || {};
    const input = String(text ?? "");
    if (__aeAiMocks !== null) {
      const hit = __ae_ai_match_mock(input);
      if (hit === undefined) return err("ai.embed blocked in tests: no ai.mock matches '" + input.slice(0, 80) + "'");
      try {
        const arr = JSON.parse(__ae_ai_strip_fences(hit));
        if (!Array.isArray(arr) || !arr.every((n) => typeof n === "number" && Number.isFinite(n))) {
          return err("ai.embed mock must be a JSON array of numbers");
        }
        return ok(arr);
      } catch (e) {
        return err("ai.embed invalid mock JSON: " + __ae_errmsg(e));
      }
    }
    if (typeof fetch !== "function") return err("ai.embed: fetch is not available in this runtime");
    const model = String(o.model || __ae_ai_env("AI_EMBED_MODEL") || "text-embedding-3-small");
    const timeoutMs = Number(o.timeout_ms) > 0 ? Number(o.timeout_ms) : 30000;
    const {controller, finish} = __ae$requestScope(timeoutMs);
    try {
      const isGemini = model.toLowerCase().includes("gemini") || (!__ae_ai_env("OPENAI_API_KEY") && !__ae_ai_env("AI_API_KEY") && Boolean(__ae_ai_env("GEMINI_API_KEY")));
      let url = "";
      let headers = { "Content-Type": "application/json" };
      let bodyObj = {};
      if (isGemini) {
        const key = __ae_ai_env("GEMINI_API_KEY") || __ae_ai_env("AI_API_KEY");
        if (!key) return err("ai.embed: missing GEMINI_API_KEY");
        const gModel = model.includes("embedding") ? model : "text-embedding-004";
        const base = (__ae_ai_env("AI_BASE_URL") || "https://generativelanguage.googleapis.com/v1beta").replace(/\/+$/, "");
        url = `${base}/models/${encodeURIComponent(gModel)}:embedContent?key=${encodeURIComponent(key)}`;
        bodyObj = { content: { parts: [{ text: input }] } };
      } else {
        const key = __ae_ai_env("AI_API_KEY") || __ae_ai_env("OPENAI_API_KEY");
        const base = (__ae_ai_env("AI_BASE_URL") || __ae_ai_env("OPENAI_BASE_URL") || "https://api.openai.com/v1").replace(/\/+$/, "");
        if (!key && !base.includes("localhost") && !base.includes("127.0.0.1")) {
          return err("ai.embed: missing OPENAI_API_KEY or AI_API_KEY");
        }
        url = base + "/embeddings";
        if (key) headers["Authorization"] = "Bearer " + key;
        bodyObj = { model, input };
      }
      const init = { method: "POST", headers, body: JSON.stringify(bodyObj) };
      if (controller) init.signal = controller.signal;
      const res = await fetch(url, init);
      const body = await res.text();
      if (!res.ok) return err("ai.embed HTTP " + res.status + ": " + body.slice(0, 300));
      const parsed = JSON.parse(body);
      const vec = isGemini ? parsed.embedding?.values : parsed.data?.[0]?.embedding;
      if (!Array.isArray(vec)) return err("ai.embed: provider returned no embedding vector");
      return ok(vec.map(Number));
    } catch (e) {
      if (e && e.name === "AbortError") return err("ai.embed timed out after " + timeoutMs + "ms");
      return err("ai.embed error: " + __ae_errmsg(e));
    } finally {
      finish();
    }
  },
  cosine(a, b) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length === 0 || a.length !== b.length) return 0;
    let dot = 0, na = 0, nb = 0;
    for (let i = 0; i < a.length; i++) {
      const x = Number(a[i]) || 0;
      const y = Number(b[i]) || 0;
      dot += x * y; na += x * x; nb += y * y;
    }
    const denom = Math.sqrt(na) * Math.sqrt(nb);
    return denom > 0 ? dot / denom : 0;
  },
  mock(pattern, response) {
    if (__aeAiMocks === null) __aeAiMocks = [];
    __aeAiMocks.push({
      pattern: String(pattern),
      response: typeof response === "string" ? response : JSON.stringify(response === undefined ? "" : response),
    });
  },
};

// ---- email: zero-dep transactional email (Resend / SendGrid / Postmark / local mailbox) ----
const email = {
  async send(a, b, c, d) {
    const opts = (a && typeof a === "object" && !Array.isArray(a))
      ? a
      : Object.assign({ to: a, subject: b, body: c }, d || {});
    const to = String(opts.to || "").trim();
    const subject = String(opts.subject || "").trim();
    const body = String(opts.body ?? "");
    const html = opts.html ? String(opts.html) : "";
    const from = String(opts.from || __ae_ai_env("AETHER_EMAIL_FROM") || "noreply@aether.local");
    if (!to) return err("email.send: 'to' address is required");
    const msgId = "msg-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 8);
    const record = { id: msgId, to, from, subject, body, html, sent_at: new Date().toISOString() };
    const resendKey = !__aeEmailTestMode ? __ae_ai_env("RESEND_API_KEY") : "";
    const sgKey = !__aeEmailTestMode ? __ae_ai_env("SENDGRID_API_KEY") : "";
    const pmKey = !__aeEmailTestMode ? __ae_ai_env("POSTMARK_TOKEN") : "";
    try {
      if (resendKey && typeof fetch === "function") {
        const res = await fetch("https://api.resend.com/emails", {
          method: "POST",
          headers: { "Content-Type": "application/json", "Authorization": "Bearer " + resendKey },
          body: JSON.stringify({ from, to: [to], subject, text: body, ...(html ? { html } : {}) }),
        });
        if (!res.ok) return err("Resend HTTP " + res.status + ": " + (await res.text()).slice(0, 200));
        const j = await res.json();
        return ok(String(j.id || msgId));
      }
      if (sgKey && typeof fetch === "function") {
        const content = [{ type: "text/plain", value: body }];
        if (html) content.push({ type: "text/html", value: html });
        const res = await fetch("https://api.sendgrid.com/v3/mail/send", {
          method: "POST",
          headers: { "Content-Type": "application/json", "Authorization": "Bearer " + sgKey },
          body: JSON.stringify({ personalizations: [{ to: [{ email: to }] }], from: { email: from }, subject, content }),
        });
        if (!res.ok) return err("SendGrid HTTP " + res.status + ": " + (await res.text()).slice(0, 200));
        return ok(msgId);
      }
      if (pmKey && typeof fetch === "function") {
        const res = await fetch("https://api.postmarkapp.com/email", {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-Postmark-Server-Token": pmKey },
          body: JSON.stringify({ From: from, To: to, Subject: subject, TextBody: body, ...(html ? { HtmlBody: html } : {}) }),
        });
        if (!res.ok) return err("Postmark HTTP " + res.status + ": " + (await res.text()).slice(0, 200));
        return ok(msgId);
      }
      __aeMailbox.push(record);
      if (__aeMailbox.length > 200) __aeMailbox.shift();
      return ok(msgId);
    } catch (e) {
      return err("email.send error: " + __ae_errmsg(e));
    }
  },
  sent() { return __aeMailbox.length; },
  last_to() { return __aeMailbox.length ? some(__aeMailbox[__aeMailbox.length - 1].to) : None; },
  last_subject() { return __aeMailbox.length ? some(__aeMailbox[__aeMailbox.length - 1].subject) : None; },
};

return {ai, email};
}
const {ai, email} = __ae_bindProviders(__ae_ai_env);
"#;

/// SHA-256 without a host library, as hex.
pub const PURE_SHA256_JS: &str = r#"
function __ae_pure_sha256_bytes(bytes) {
  const K = [
    0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
    0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
    0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
    0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
    0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
    0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
    0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
    0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2
  ];
  const H = [0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19];
  const l = bytes.length;
  const padLen = ((l + 9 + 63) & ~63);
  const m = new Uint8Array(padLen);
  m.set(bytes);
  m[l] = 0x80;
  const view = new DataView(m.buffer);
  view.setUint32(padLen - 8, Math.floor((l * 8) / 0x100000000), false);
  view.setUint32(padLen - 4, (l * 8) >>> 0, false);
  const w = new Uint32Array(64);
  for (let off = 0; off < padLen; off += 64) {
    for (let i = 0; i < 16; i++) w[i] = view.getUint32(off + i * 4, false);
    for (let i = 16; i < 64; i++) {
      const s0 = ((w[i-15]>>>7)|(w[i-15]<<25)) ^ ((w[i-15]>>>18)|(w[i-15]<<14)) ^ (w[i-15]>>>3);
      const s1 = ((w[i-2]>>>17)|(w[i-2]<<15)) ^ ((w[i-2]>>>19)|(w[i-2]<<13)) ^ (w[i-2]>>>10);
      w[i] = (w[i-16] + s0 + w[i-7] + s1) >>> 0;
    }
    let [a,b,c,d,e,f,g,h] = H;
    for (let i = 0; i < 64; i++) {
      const S1 = ((e>>>6)|(e<<26)) ^ ((e>>>11)|(e<<21)) ^ ((e>>>25)|(e<<7));
      const ch = (e & f) ^ ((~e) & g);
      const t1 = (h + S1 + ch + K[i] + w[i]) >>> 0;
      const S0 = ((a>>>2)|(a<<30)) ^ ((a>>>13)|(a<<19)) ^ ((a>>>22)|(a<<10));
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const t2 = (S0 + maj) >>> 0;
      h = g; g = f; f = e; e = (d + t1) >>> 0; d = c; c = b; b = a; a = (t1 + t2) >>> 0;
    }
    H[0]=(H[0]+a)>>>0; H[1]=(H[1]+b)>>>0; H[2]=(H[2]+c)>>>0; H[3]=(H[3]+d)>>>0;
    H[4]=(H[4]+e)>>>0; H[5]=(H[5]+f)>>>0; H[6]=(H[6]+g)>>>0; H[7]=(H[7]+h)>>>0;
  }
  return H.map((x) => x.toString(16).padStart(8, "0")).join("");
}
"#;

pub const CRYPTO_RUNTIME_JS: &str = r#"
// ---- crypto: universal pure SHA-256, Base64, UUID + server AES-256-GCM (uses [secrets]) ----
const __ae_crypto = {
  sha256(text) {
    const s = String(text ?? "");
    if (typeof crypto !== "undefined" && crypto && typeof crypto.createHash === "function") {
      return crypto.createHash("sha256").update(s, "utf8").digest("hex");
    }
    return __ae_pure_sha256_bytes(new TextEncoder().encode(s));
  },
  base64_encode(text) {
    const s = String(text ?? "");
    if (typeof Buffer !== "undefined") return Buffer.from(s, "utf8").toString("base64");
    let bin = "";
    for (const b of new TextEncoder().encode(s)) bin += String.fromCharCode(b);
    return btoa(bin);
  },
  base64_decode(b64) {
    try {
      const s = String(b64 ?? "").trim();
      if (!/^[A-Za-z0-9+/]*={0,2}$/.test(s)) return err("Invalid base64 string");
      if (typeof Buffer !== "undefined") return ok(Buffer.from(s, "base64").toString("utf8"));
      const bin = atob(s);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return ok(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
    } catch (e) {
      return err("Invalid base64: " + __ae_errmsg(e));
    }
  },
  uuid() { return rand.uuid(); },
  encrypt(plaintext) {
    if (typeof crypto === "undefined" || typeof crypto.createCipheriv !== "function") {
      return err("crypto.encrypt requires Node/Bun server runtime");
    }
    try {
      const secret = __ae_ai_env("AETHER_AUTH_SECRET") || "aether-dev-secret-change-me";
      const key = crypto.createHash("sha256").update(secret, "utf8").digest();
      const iv = crypto.randomBytes(12);
      const cipher = crypto.createCipheriv("aes-256-gcm", key, iv);
      const ct = Buffer.concat([cipher.update(String(plaintext ?? ""), "utf8"), cipher.final()]);
      const tag = cipher.getAuthTag();
      return ok(`v1.${iv.toString("base64")}.${tag.toString("base64")}.${ct.toString("base64")}`);
    } catch (e) {
      return err("crypto.encrypt failed: " + __ae_errmsg(e));
    }
  },
  decrypt(payload) {
    if (typeof crypto === "undefined" || typeof crypto.createDecipheriv !== "function") {
      return err("crypto.decrypt requires Node/Bun server runtime");
    }
    try {
      const parts = String(payload ?? "").split(".");
      if (parts.length !== 4 || parts[0] !== "v1") return err("Invalid ciphertext format");
      const secret = __ae_ai_env("AETHER_AUTH_SECRET") || "aether-dev-secret-change-me";
      const key = crypto.createHash("sha256").update(secret, "utf8").digest();
      const iv = Buffer.from(parts[1], "base64");
      const tag = Buffer.from(parts[2], "base64");
      const ct = Buffer.from(parts[3], "base64");
      const decipher = crypto.createDecipheriv("aes-256-gcm", key, iv);
      decipher.setAuthTag(tag);
      const plain = Buffer.concat([decipher.update(ct), decipher.final()]).toString("utf8");
      return ok(plain);
    } catch (e) {
      return err("crypto.decrypt failed: " + __ae_errmsg(e));
    }
  },
};
"#;

pub const CLIENT_AI_STUB_JS: &str = r#"
const ai = {
  cosine(a, b) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length === 0 || a.length !== b.length) return 0;
    let dot = 0, na = 0, nb = 0;
    for (let i = 0; i < a.length; i++) { const x = Number(a[i]) || 0, y = Number(b[i]) || 0; dot += x * y; na += x * x; nb += y * y; }
    const d = Math.sqrt(na) * Math.sqrt(nb);
    return d === 0 ? 0 : dot / d;
  },
};
const email = {};
"#;

pub(crate) fn expr_uses_ident(expr: &Expr, target: &str) -> bool {
    match &expr.kind {
        ExprKind::Ident(n) => n == target,
        ExprKind::Field { object, field } => {
            expr_uses_ident(object, target)
                || target.split_once('.').is_some_and(|(module, member)| {
                    member == field
                        && matches!(&object.kind, ExprKind::Ident(name) if name == module)
                })
        }
        ExprKind::Index { object, index } => {
            expr_uses_ident(object, target) || expr_uses_ident(index, target)
        }
        ExprKind::Call { callee, args } => {
            expr_uses_ident(callee, target)
                || args.iter().any(|a| expr_uses_ident(&a.value, target))
        }
        ExprKind::Unary { expr: e, .. } | ExprKind::Try(e) => expr_uses_ident(e, target),
        ExprKind::Binary { left, right, .. } => {
            expr_uses_ident(left, target) || expr_uses_ident(right, target)
        }
        ExprKind::List(xs) => xs.iter().any(|x| expr_uses_ident(x, target)),
        ExprKind::Map(ps) => ps
            .iter()
            .any(|(k, v)| expr_uses_ident(k, target) || expr_uses_ident(v, target)),
        ExprKind::Template(parts) => parts.iter().any(|p| match p {
            TemplatePart::Expr(e) => expr_uses_ident(e, target),
            TemplatePart::Literal(_) => false,
        }),
        ExprKind::Lambda { body, .. } => expr_uses_ident(body, target),
        ExprKind::Block(b) | ExprKind::Optimistic(b) => block_uses_ident(b, target),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_uses_ident(cond, target)
                || block_uses_ident(then_block, target)
                || else_block
                    .as_ref()
                    .is_some_and(|b| block_uses_ident(b, target))
        }
        ExprKind::Match { subject, arms } => {
            expr_uses_ident(subject, target)
                || arms.iter().any(|a| expr_uses_ident(&a.body, target))
        }
        _ => false,
    }
}

fn block_uses_ident(block: &Block, target: &str) -> bool {
    block.stmts.iter().any(|s| stmt_uses_ident(s, target))
}

pub(crate) fn stmt_uses_ident(stmt: &Stmt, target: &str) -> bool {
    match stmt {
        Stmt::Let { value, .. } => expr_uses_ident(value, target),
        Stmt::Assign {
            target: t, value, ..
        } => expr_uses_ident(t, target) || expr_uses_ident(value, target),
        Stmt::Return { value, .. } => value.as_ref().is_some_and(|e| expr_uses_ident(e, target)),
        Stmt::Expr(e) => expr_uses_ident(e, target),
        Stmt::Assert { cond, message, .. } => {
            expr_uses_ident(cond, target)
                || message.as_ref().is_some_and(|m| expr_uses_ident(m, target))
        }
        Stmt::For { iter, body, .. } => {
            expr_uses_ident(iter, target) || block_uses_ident(body, target)
        }
        Stmt::While { cond, body, .. } => {
            expr_uses_ident(cond, target) || block_uses_ident(body, target)
        }
        Stmt::Break(_) | Stmt::Continue(_) => false,
    }
}

fn ui_nodes_use_ident(nodes: &[UiNode], target: &str) -> bool {
    nodes.iter().any(|n| match n {
        UiNode::Element {
            props, children, ..
        } => {
            props.iter().any(|p| expr_uses_ident(&p.value, target))
                || ui_nodes_use_ident(children, target)
        }
        UiNode::If {
            cond,
            then_nodes,
            else_nodes,
            ..
        } => {
            expr_uses_ident(cond, target)
                || ui_nodes_use_ident(then_nodes, target)
                || ui_nodes_use_ident(else_nodes, target)
        }
        UiNode::IfLet {
            expr,
            then_nodes,
            else_nodes,
            ..
        } => {
            expr_uses_ident(expr, target)
                || ui_nodes_use_ident(then_nodes, target)
                || ui_nodes_use_ident(else_nodes, target)
        }
        UiNode::For { iter, body, .. } => {
            expr_uses_ident(iter, target) || ui_nodes_use_ident(body, target)
        }
        UiNode::Match { subject, arms, .. } => {
            expr_uses_ident(subject, target)
                || arms.iter().any(|a| ui_nodes_use_ident(&a.body, target))
        }
    })
}

/// `target` is a name such as `auth`, or a member of a module such as `auth.hash_password`.
pub fn program_uses_ident(program: &Program, target: &str) -> bool {
    program.items.iter().any(|item| match item {
        Item::Fn(f) => {
            f.uses.iter().any(|u| u.name == target)
                || block_uses_ident(&f.body, target)
                || f.requires.iter().any(|e| expr_uses_ident(e, target))
                || f.ensures.iter().any(|e| expr_uses_ident(e, target))
        }
        Item::Service(s) => s.methods.iter().any(|m| {
            m.uses.iter().any(|u| u.name == target)
                || block_uses_ident(&m.body, target)
                || m.requires.iter().any(|e| expr_uses_ident(e, target))
                || m.ensures.iter().any(|e| expr_uses_ident(e, target))
        }),
        Item::View(v) => {
            v.uses.iter().any(|u| u.name == target)
                || v.states.iter().any(|st| expr_uses_ident(&st.init, target))
                || v.deriveds.iter().any(|d| expr_uses_ident(&d.expr, target))
                || v.on_mount
                    .as_ref()
                    .is_some_and(|b| block_uses_ident(b, target))
                || v.on_live
                    .iter()
                    .any(|hook| block_uses_ident(&hook.body, target))
                || v.on_channel
                    .iter()
                    .any(|ch| block_uses_ident(&ch.body, target))
                || v.methods.iter().any(|m| {
                    m.uses.iter().any(|u| u.name == target) || block_uses_ident(&m.body, target)
                })
                || ui_nodes_use_ident(&v.render, target)
        }
        Item::Model(m) => m.fields.iter().any(|f| {
            f.default
                .as_ref()
                .is_some_and(|e| expr_uses_ident(e, target))
                || f.constraint
                    .as_ref()
                    .is_some_and(|e| expr_uses_ident(e, target))
        }),
        Item::Const(c) => expr_uses_ident(&c.value, target),
        Item::Test(_)
        | Item::Enum(_)
        | Item::TypeAlias(_)
        | Item::Trait(_)
        | Item::TraitImpl(_)
        | Item::Route(_)
        | Item::Import(_) => false,
    })
}

/// The first server function whose body uses `target`, as `name` or `Service.name`.
pub fn server_fn_using(program: &Program, target: &str) -> Option<String> {
    program.items.iter().find_map(|item| match item {
        Item::Fn(f) => block_uses_ident(&f.body, target).then(|| f.name.clone()),
        Item::Service(s) => s
            .methods
            .iter()
            .find(|m| block_uses_ident(&m.body, target))
            .map(|m| format!("{}.{}", s.name, m.name)),
        _ => None,
    })
}

pub fn program_uses_ident_in_exprs(
    program: &Program,
    target: &str,
    include_services: bool,
) -> bool {
    program.items.iter().any(|item| match item {
        Item::Fn(f) => {
            if !include_services && f.http_hook.is_some() {
                return false;
            }
            block_uses_ident(&f.body, target)
                || f.requires.iter().any(|e| expr_uses_ident(e, target))
                || f.ensures.iter().any(|e| expr_uses_ident(e, target))
        }
        Item::Service(s) if include_services => s.methods.iter().any(|m| {
            block_uses_ident(&m.body, target)
                || m.requires.iter().any(|e| expr_uses_ident(e, target))
                || m.ensures.iter().any(|e| expr_uses_ident(e, target))
        }),
        Item::View(v) => {
            v.states.iter().any(|st| expr_uses_ident(&st.init, target))
                || v.deriveds.iter().any(|d| expr_uses_ident(&d.expr, target))
                || v.on_mount
                    .as_ref()
                    .is_some_and(|b| block_uses_ident(b, target))
                || v.on_live
                    .iter()
                    .any(|hook| block_uses_ident(&hook.body, target))
                || v.on_channel
                    .iter()
                    .any(|ch| block_uses_ident(&ch.body, target))
                || v.methods.iter().any(|m| block_uses_ident(&m.body, target))
                || ui_nodes_use_ident(&v.render, target)
        }
        Item::Model(m) => m.fields.iter().any(|f| {
            f.default
                .as_ref()
                .is_some_and(|e| expr_uses_ident(e, target))
                || f.constraint
                    .as_ref()
                    .is_some_and(|e| expr_uses_ident(e, target))
        }),
        Item::Const(c) => expr_uses_ident(&c.value, target),
        Item::Service(_)
        | Item::Test(_)
        | Item::Enum(_)
        | Item::TypeAlias(_)
        | Item::Trait(_)
        | Item::TraitImpl(_)
        | Item::Route(_)
        | Item::Import(_) => false,
    })
}

/// Individual core runtime helper definitions for fixpoint dead-code elimination.
/// Each tuple is `(symbol_name, transitive_dependencies, js_source)`.
const CORE_HELPER_DEFS: &[(&str, &[&str], &str)] = &[
    ("ok", &[], "function ok(value) { return { _tag: \"Ok\", value }; }\n"),
    ("err", &[], "function err(error) { return { _tag: \"Err\", error }; }\n"),
    ("some", &[], "function some(value) { return { _tag: \"Some\", value }; }\n"),
    ("None", &[], "const None = { _tag: \"None\" };\n"),
    ("none", &["None"], "function none() { return None; }\n"),
    ("Ok", &["ok"], "function Ok(value) { return ok(value); }\n"),
    ("Err", &["err"], "function Err(error) { return err(error); }\n"),
    ("Some", &["some"], "function Some(value) { return some(value); }\n"),
    (
        "__ae_to_string",
        &[],
        "function __ae_to_string(v) {\n  return v != null && typeof v === \"object\" && typeof v._tag === \"string\" ? v._tag : String(v);\n}\n",
    ),
    ("__ae_is_ok", &[], "function __ae_is_ok(v) { return Boolean(v && v._tag === \"Ok\"); }\n"),
    ("__ae_is_err", &[], "function __ae_is_err(v) { return Boolean(v && v._tag === \"Err\"); }\n"),
    ("__ae_is_some", &[], "function __ae_is_some(v) { return Boolean(v && v._tag === \"Some\"); }\n"),
    ("__ae_is_none", &[], "function __ae_is_none(v) { return Boolean(v && v._tag === \"None\"); }\n"),
    ("__ae$Panic", &[], "class __ae$Panic extends Error {}\n"),
    (
        "__ae_unwrap",
        &["__ae$Panic", "__ae_show"],
        "function __ae_unwrap(v) {\n  if (v && (v._tag === \"Ok\" || v._tag === \"Some\")) return v.value;\n  throw new __ae$Panic(\"unwrap failed: the value is \" + __ae_show(v, true));\n}\n",
    ),
    (
        "__ae_index_of",
        &["__ae_eq"],
        "function __ae_index_of(col, item) {\n  if (typeof item !== \"object\" || !Array.isArray(col)) return col.indexOf(item);\n  return col.findIndex((x) => __ae_eq(x, item));\n}\n",
    ),
    (
        "__ae_rem",
        &["__ae$Panic"],
        "function __ae_rem(a, b) {\n  if (b === 0) throw new __ae$Panic(\"the remainder of a division by 0 has no value\");\n  return a % b;\n}\n",
    ),
    (
        "__ae_item",
        &["__ae$Panic"],
        "function __ae_item(v, k) {\n  if (Array.isArray(v) || typeof v === \"string\") {\n    if (k >= 0 && k < v.length) return v[k];\n    throw new __ae$Panic(\"there is no \" + (typeof v === \"string\" ? \"character \" + k + \" in a text of \" : \"item \" + k + \" in a list of \") + v.length);\n  }\n  if (v != null && Object.getPrototypeOf(v) === Object.prototype && !Object.prototype.hasOwnProperty.call(v, k))\n    throw new __ae$Panic(\"the map has no key \" + JSON.stringify(k));\n  return v[k];\n}\n",
    ),
    (
        "__ae_put",
        &["__ae$Panic"],
        "function __ae_put(v, k, value) {\n  if (Array.isArray(v) && !(k >= 0 && k < v.length))\n    throw new __ae$Panic(\"there is no item \" + k + \" in a list of \" + v.length);\n  v[k] = value;\n}\n",
    ),
    (
        "__ae_unwrap_or",
        &[],
        "function __ae_unwrap_or(v, fallback) {\n  if (v && (v._tag === \"Ok\" || v._tag === \"Some\")) return v.value;\n  return fallback;\n}\n",
    ),
    ("__ae_is_empty", &["__ae_len"], "function __ae_is_empty(v) { return __ae_len(v) === 0; }\n"),
    (
        "__ae_first",
        &["some", "None"],
        "function __ae_first(arr) { return Array.isArray(arr) && arr.length > 0 ? some(arr[0]) : None; }\n",
    ),
    (
        "__ae_last",
        &["some", "None"],
        "function __ae_last(arr) { return Array.isArray(arr) && arr.length > 0 ? some(arr[arr.length - 1]) : None; }\n",
    ),
    (
        "__ae_map_get",
        &["some", "None"],
        "function __ae_map_get(m, k) {\n  return (m && typeof m === \"object\" && Object.prototype.hasOwnProperty.call(m, k)) ? some(m[k]) : None;\n}\n",
    ),
    (
        "__ae_map_has",
        &[],
        "function __ae_map_has(m, k) {\n  return Boolean(m && typeof m === \"object\" && Object.prototype.hasOwnProperty.call(m, k));\n}\n",
    ),
    (
        "__ae_try",
        &[],
        "function __ae_try(v) {\n  if (v && (v._tag === \"Ok\" || v._tag === \"Some\")) return v.value;\n  throw { __aeBail: true, v };\n}\n",
    ),
    (
        "__ae_ok_or",
        &["ok", "err"],
        "function __ae_ok_or(v, e) {\n  return (v && v._tag === \"Some\") ? ok(v.value) : err(e);\n}\n",
    ),
    (
        "__ae_eq",
        &[],
        "function __ae_eq(a, b) {\n  if (a === b) return true;\n  if (a == null || b == null || typeof a !== \"object\" || typeof b !== \"object\") return false;\n  if (Array.isArray(a) || Array.isArray(b)) {\n    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;\n    for (let i = 0; i < a.length; i++) {\n      if (!__ae_eq(a[i], b[i])) return false;\n    }\n    return true;\n  }\n  const ka = Object.keys(a);\n  const kb = Object.keys(b);\n  if (ka.length !== kb.length) return false;\n  for (const k of ka) {\n    if (!Object.prototype.hasOwnProperty.call(b, k) || !__ae_eq(a[k], b[k])) return false;\n  }\n  return true;\n}\n",
    ),
    (
        "__ae_includes",
        &["__ae_eq"],
        "function __ae_includes(col, item) {\n  if (typeof col === \"string\") return col.includes(item);\n  if (Array.isArray(col)) return col.some((x) => __ae_eq(x, item));\n  return false;\n}\n",
    ),
    (
        "__ae_len",
        &[],
        "function __ae_len(v) {\n  if (typeof v === \"string\" || Array.isArray(v)) return v.length;\n  if (v && typeof v === \"object\") return Object.keys(v).length;\n  return 0;\n}\n",
    ),
    ("len", &["__ae_len"], "function len(v) { return __ae_len(v); }\n"),
    (
        "uid",
        &[],
        "function uid() {\n  const c = typeof crypto !== \"undefined\" ? crypto : undefined;\n  if (c && typeof c.randomBytes === \"function\") return c.randomBytes(8).toString(\"hex\");\n  if (c && typeof c.getRandomValues === \"function\") {\n    const bytes = new Uint8Array(8);\n    c.getRandomValues(bytes);\n    let out = \"\";\n    for (const b of bytes) out += b.toString(16).padStart(2, \"0\");\n    return out;\n  }\n  let out = \"\";\n  for (let i = 0; i < 16; i++) out += Math.floor(Math.random() * 16).toString(16);\n  return out;\n}\n",
    ),
    ("now", &[], "function now() { return Date.now(); }\n"),
    (
        "__ae_show",
        &[],
        "function __ae_show(v, nested) {\n  if (typeof v === \"string\") return nested ? JSON.stringify(v) : v;\n  if (v === null || v === undefined) return \"none\";\n  if (typeof v === \"function\") return \"<fn>\";\n  if (typeof v !== \"object\") return String(v);\n  if (Array.isArray(v)) return \"[\" + v.map((x) => __ae_show(x, true)).join(\", \") + \"]\";\n  const proto = Object.getPrototypeOf(v);\n  if (proto !== Object.prototype && proto !== null) return null;\n  if (typeof v._tag === \"string\") {\n    if (v._tag === \"None\") return \"none\";\n    if (v._tag === \"Ok\") return \"ok(\" + __ae_show(v.value, true) + \")\";\n    if (v._tag === \"Err\") return \"err(\" + __ae_show(v.error, true) + \")\";\n    if (v._tag === \"Some\") return \"some(\" + __ae_show(v.value, true) + \")\";\n    return \"value\" in v ? v._tag + \"(\" + __ae_show(v.value, true) + \")\" : v._tag;\n  }\n  const fields = Object.keys(v).map((k) => {\n    const shown = __ae_show(v[k], true);\n    return (/^[A-Za-z_][A-Za-z0-9_]*$/.test(k) ? k : JSON.stringify(k)) + \": \" + (shown === null ? String(v[k]) : shown);\n  });\n  return \"{\" + fields.join(\", \") + \"}\";\n}\n",
    ),
    (
        "__ae_text",
        &["__ae_show"],
        "function __ae_text(v) {\n  const shown = __ae_show(v, false);\n  return shown === null ? String(v) : shown;\n}\n",
    ),
    (
        "__ae_assert_eq",
        &["__ae_eq", "__ae_show", "__ae$Panic"],
        "function __ae_assert_eq(left, right, equal, label) {\n  if (__ae_eq(left, right) === equal) return;\n  const show = (v) => { const s = __ae_show(v, true); return s === null ? String(v) : s; };\n  throw new __ae$Panic(label + \"\\n  left:  \" + show(left) + \"\\n  right: \" + show(right));\n}\n",
    ),
    (
        "print",
        &["__ae_show"],
        "function print(...args) {\n  console.log(...args.map((a) => {\n    const shown = __ae_show(a, false);\n    return shown === null ? a : shown;\n  }));\n}\n",
    ),
    ("floor", &[], "function floor(n) { return Math.floor(Number(n)); }\n"),
    ("ceil", &[], "function ceil(n) { return Math.ceil(Number(n)); }\n"),
    ("round", &[], "function round(n) { return Math.round(Number(n)); }\n"),
    ("min", &[], "function min(...a) { return Math.min(...a); }\n"),
    ("max", &[], "function max(...a) { return Math.max(...a); }\n"),
    ("abs", &[], "function abs(n) { return Math.abs(Number(n)); }\n"),
    (
        "__ae_range",
        &[],
        "function __ae_range(start, end, inclusive) {\n  const s = Math.trunc(Number(start) || 0);\n  const e = Math.trunc(Number(end) || 0);\n  const len = inclusive ? (e - s + 1) : (e - s);\n  if (len <= 0) return [];\n  return Array.from({ length: len }, (_, i) => s + i);\n}\n",
    ),
    (
        "__ae_find",
        &["some", "None"],
        "function __ae_find(arr, pred) {\n  if (!Array.isArray(arr)) return None;\n  for (let i = 0; i < arr.length; i++) {\n    if (pred(arr[i], i)) return some(arr[i]);\n  }\n  return None;\n}\n",
    ),
    (
        "__ae_reduce",
        &[],
        "function __ae_reduce(arr, a, b) {\n  if (!Array.isArray(arr)) return a;\n  if (typeof b === \"function\") return arr.reduce(b, a);\n  if (typeof a === \"function\") return b === undefined ? arr.reduce(a) : arr.reduce(a, b);\n  return a;\n}\n",
    ),
    (
        "__ae_sum",
        &[],
        "function __ae_sum(arr) {\n  if (!Array.isArray(arr)) return 0;\n  let total = 0;\n  for (const x of arr) total += Number(x) || 0;\n  return total;\n}\n",
    ),
    (
        "__ae_unique",
        &["__ae_eq"],
        "function __ae_unique(arr) {\n  if (!Array.isArray(arr)) return [];\n  const out = [];\n  for (const x of arr) {\n    if (!out.some((y) => __ae_eq(y, x))) out.push(x);\n  }\n  return out;\n}\n",
    ),
    (
        "__ae_parse_int",
        &["some", "None"],
        "function __ae_parse_int(s) {\n  const t = String(s ?? \"\").trim();\n  if (!/^-?\\d+$/.test(t)) return None;\n  const n = Number(t);\n  return Number.isSafeInteger(n) ? some(n) : None;\n}\n",
    ),
    (
        "__ae_parse_float",
        &["some", "None"],
        "function __ae_parse_float(s) {\n  const t = String(s ?? \"\").trim();\n  if (!t) return None;\n  const n = Number(t);\n  return Number.isFinite(n) ? some(n) : None;\n}\n",
    ),
    ("__ae_map_set", &[], "function __ae_map_set(m, k, v) {\n  if (m && typeof m === \"object\") m[String(k)] = v;\n}\n"),
    (
        "__ae_map_remove",
        &[],
        "function __ae_map_remove(m, k) {\n  if (!m || typeof m !== \"object\") return false;\n  const key = String(k);\n  if (!Object.prototype.hasOwnProperty.call(m, key)) return false;\n  delete m[key];\n  return true;\n}\n",
    ),
    ("__ae_taskContext", &[], "let __ae_taskContext;\n"),
    (
        "time",
        &["__ae_taskContext"],
        "const time = {\n  wait(ms) {\n    return new Promise((resolve, reject) => {\n      const signal = __ae_taskContext?.getStore();\n      const timer = setTimeout(() => {\n        signal?.removeEventListener(\"abort\", cancel);\n        resolve();\n      }, Math.max(0, Number(ms) || 0));\n      function cancel() {\n        clearTimeout(timer);\n        reject(new Error(\"Task cancelled\"));\n      }\n      if (signal?.aborted) cancel();\n      else signal?.addEventListener(\"abort\", cancel, {once:true});\n    });\n  },\n  now() { return Date.now(); },\n  iso() { return new Date().toISOString(); },\n};\n",
    ),
    (
        "log",
        &[],
        "const log = {\n  info: (...a) => console.log(\"[smoke]\", ...a),\n  warn: (...a) => console.warn(\"[smoke]\", ...a),\n  error: (...a) => console.error(\"[smoke]\", ...a),\n};\n",
    ),
    (
        "__ae_kind",
        &[],
        "function __ae_kind(v) {\n  if (v === null) return \"null\";\n  if (Array.isArray(v)) return \"List\";\n  if (typeof v === \"number\") return Number.isInteger(v) ? \"Int\" : \"Float\";\n  if (typeof v === \"string\") return \"String\";\n  if (typeof v === \"boolean\") return \"Bool\";\n  return typeof v;\n}\n",
    ),
    ("__ae_fail", &[], "function __ae_fail(path, msg) { throw new Error(path + \": \" + msg); }\n"),
    ("__ae_own", &[], "function __ae_own(o, k) { return Object.prototype.hasOwnProperty.call(o, k) ? o[k] : undefined; }\n"),
    ("__ae_dec_any", &[], "function __ae_dec_any(v, p) { return v; }\n"),
    ("__ae_dec_void", &[], "function __ae_dec_void(v, p) { return undefined; }\n"),
    (
        "__ae_dec_string",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_string(v, p) {\n  if (typeof v !== \"string\") __ae_fail(p, \"expected String, got \" + __ae_kind(v));\n  return v;\n}\n",
    ),
    (
        "__ae_dec_int",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_int(v, p) {\n  if (typeof v !== \"number\" || !Number.isInteger(v)) __ae_fail(p, \"expected Int, got \" + __ae_kind(v));\n  if (!Number.isSafeInteger(v)) __ae_fail(p, \"this number is too large for an Int\");\n  return v;\n}\n",
    ),
    (
        "__ae_dec_float",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_float(v, p) {\n  if (typeof v !== \"number\" || !Number.isFinite(v)) __ae_fail(p, \"expected Float, got \" + __ae_kind(v));\n  return v;\n}\n",
    ),
    (
        "__ae_dec_bool",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_bool(v, p) {\n  if (typeof v !== \"boolean\") __ae_fail(p, \"expected Bool, got \" + __ae_kind(v));\n  return v;\n}\n",
    ),
    (
        "__ae_dec_list",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_list(v, p, f) {\n  if (!Array.isArray(v)) __ae_fail(p, \"expected List, got \" + __ae_kind(v));\n  return v.map((x, i) => f(x, p + \"[\" + i + \"]\"));\n}\n",
    ),
    (
        "__ae_dec_option",
        &["None", "some"],
        "function __ae_dec_option(v, p, f) {\n  if (v === null || v === undefined) return None;\n  if (typeof v === \"object\" && v._tag === \"None\") return None;\n  if (typeof v === \"object\" && v._tag === \"Some\") return some(f(v.value, p));\n  return some(f(v, p));\n}\n",
    ),
    (
        "__ae_dec_result",
        &["ok", "err", "__ae_fail", "__ae_kind"],
        "function __ae_dec_result(v, p, fo, fe) {\n  if (v && typeof v === \"object\" && v._tag === \"Ok\") return ok(fo(v.value, p));\n  if (v && typeof v === \"object\" && v._tag === \"Err\") return err(fe(v.error, p));\n  return __ae_fail(p, \"expected Result (Ok/Err), got \" + __ae_kind(v));\n}\n",
    ),
    (
        "__ae_dec_map",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_map(v, p, f) {\n  if (v === null || typeof v !== \"object\" || Array.isArray(v)) __ae_fail(p, \"expected Map, got \" + __ae_kind(v));\n  const out = {};\n  for (const k of Object.keys(v)) {\n    if (k === \"__proto__\" || k === \"constructor\" || k === \"prototype\") continue;\n    out[k] = f(v[k], p + \".\" + k);\n  }\n  return out;\n}\n",
    ),
    (
        "__ae_dec_enum",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_enum(v, p, name, units, payloads) {\n  if (typeof v === \"string\") {\n    if (units.includes(v)) return v;\n    return __ae_fail(p, \"'\" + v + \"' is not a variant of \" + name);\n  }\n  if (v && typeof v === \"object\" && typeof v._tag === \"string\"\n      && Object.prototype.hasOwnProperty.call(payloads, v._tag)) {\n    return { _tag: v._tag, value: payloads[v._tag](v.value, p + \".\" + v._tag) };\n  }\n  return __ae_fail(p, \"expected \" + name + \", got \" + __ae_kind(v));\n}\n",
    ),
    (
        "__ae_dec_object",
        &["__ae_fail", "__ae_kind"],
        "function __ae_dec_object(v, p, name) {\n  if (v === null || typeof v !== \"object\" || Array.isArray(v)) {\n    __ae_fail(p, \"expected \" + name + \" object, got \" + __ae_kind(v));\n  }\n  return v;\n}\n",
    ),
    ("__ae_errmsg", &[], "function __ae_errmsg(e) { return String(e && e.message ? e.message : e); }\n"),
    (
        "__ae_json_decode",
        &["ok", "err", "__ae_errmsg"],
        "function __ae_json_decode(dec, text) {\n  if (typeof text !== \"string\") return err(\"json.decode expects a String\");\n  let raw;\n  try {\n    raw = JSON.parse(text);\n  } catch (e) {\n    return err(\"Invalid JSON: \" + __ae_errmsg(e));\n  }\n  try {\n    return ok(dec(raw, \"$\"));\n  } catch (e) {\n    return err(__ae_errmsg(e));\n  }\n}\n",
    ),
    (
        "__ae_extern_value",
        &["ok", "err", "some", "None"],
        "function __ae_extern_value(kind, raw, label, d1, d2) {\n  if (kind === \"result\") {\n    if (raw && typeof raw === \"object\" && raw._tag === \"Err\") return err(d2(raw.error, label));\n    if (raw && typeof raw === \"object\" && raw._tag === \"Ok\") return ok(d1(raw.value, label));\n    return ok(d1(raw, label));\n  }\n  if (kind === \"option\") {\n    if (raw === null || raw === undefined) return None;\n    if (typeof raw === \"object\" && raw._tag === \"None\") return None;\n    if (typeof raw === \"object\" && raw._tag === \"Some\") return some(d1(raw.value, label));\n    return some(d1(raw, label));\n  }\n  return d1(raw, label);\n}\n",
    ),
    (
        "__ae$requestScope",
        &["__ae_taskContext"],
        "function __ae$requestScope(timeoutMs) {\n  const group = __ae_taskContext?.getStore();\n  if (group?.aborted) throw new Error(\"Task cancelled\");\n  const controller = typeof AbortController !== \"undefined\" ? new AbortController() : null;\n  const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;\n  const stop = () => controller?.abort();\n  group?.addEventListener(\"abort\", stop, {once:true});\n  return { controller, finish() {\n    if (timer) clearTimeout(timer);\n    group?.removeEventListener(\"abort\", stop);\n    if (group?.aborted) throw new Error(\"Task cancelled\");\n  } };\n}\n",
    ),
];

fn collect_js_idents<'a>(src: &'a str, out: &mut HashSet<&'a str>) {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            out.insert(&src[start..i]);
        } else {
            i += 1;
        }
    }
}

fn emit_providers_for(program: &Program, allow_server_providers: bool) -> String {
    let mut out = String::new();
    let needs_ai = program_uses_ident_in_exprs(program, "ai", allow_server_providers);
    let needs_email = program_uses_ident_in_exprs(program, "email", allow_server_providers);
    let needs_crypto = program_uses_ident_in_exprs(program, "crypto", allow_server_providers);
    if needs_crypto || program_uses_ident_in_exprs(program, "rand", allow_server_providers) {
        out.push_str(RAND_RUNTIME_JS);
    }
    if program_uses_ident_in_exprs(program, "math", allow_server_providers) {
        out.push_str(MATH_RUNTIME_JS);
    }
    if program_uses_ident_in_exprs(program, "physics", allow_server_providers) {
        out.push_str(PHYSICS_RUNTIME_JS);
    }
    if program_uses_ident_in_exprs(program, "net", allow_server_providers) {
        out.push_str(NET_RUNTIME_JS);
    }
    if allow_server_providers {
        if needs_ai || needs_email {
            out.push_str(AI_EMAIL_RUNTIME_JS);
        } else {
            out.push_str("\nconst __aeMailbox = [];\nfunction __ae_bindProviders() { return { ai: {}, email: {} }; }\n");
            if needs_crypto {
                out.push_str("function __ae_ai_env(k) { return (typeof process !== \"undefined\" && process.env && process.env[k]) ? String(process.env[k]) : \"\"; }\n");
            }
        }
    } else if needs_ai {
        out.push_str(CLIENT_AI_STUB_JS);
    }
    if needs_crypto {
        out.push_str(PURE_SHA256_JS);
        out.push_str(CRYPTO_RUNTIME_JS);
    }
    out
}

/// Tree-shaken core JS runtime: omits unused `rand`, `math`, `physics`, `net` HTTP/DNS client,
/// AI/Email providers, and `crypto` whenever the program does not reference them in that realm.
pub fn emit_core_runtime_for(program: &Program, allow_server_providers: bool) -> String {
    let providers = emit_providers_for(program, allow_server_providers);
    let mut out = String::with_capacity(CORE_BASE_JS.len() + providers.len());
    out.push_str(CORE_BASE_JS);
    out.push_str(&providers);
    out
}

/// Exact fixpoint-pruned core JS runtime: emits ONLY the `CORE_BASE_JS` helpers transitively
/// referenced by `body` or the selected provider modules.
pub fn emit_core_runtime_pruned(
    program: &Program,
    allow_server_providers: bool,
    body: &str,
) -> String {
    let providers = emit_providers_for(program, allow_server_providers);
    let mut referenced: HashSet<&str> = HashSet::new();
    collect_js_idents(body, &mut referenced);
    collect_js_idents(&providers, &mut referenced);

    let mut needed = vec![false; CORE_HELPER_DEFS.len()];
    let mut changed = false;
    for (idx, (name, _, _)) in CORE_HELPER_DEFS.iter().enumerate() {
        if referenced.contains(name) {
            needed[idx] = true;
            changed = true;
        }
    }
    while changed {
        changed = false;
        for idx in 0..CORE_HELPER_DEFS.len() {
            if !needed[idx] {
                continue;
            }
            for &dep in CORE_HELPER_DEFS[idx].1 {
                if let Some(didx) = CORE_HELPER_DEFS.iter().position(|(n, _, _)| *n == dep) {
                    if !needed[didx] {
                        needed[didx] = true;
                        changed = true;
                    }
                }
            }
        }
    }

    let mut out = String::with_capacity(providers.len() + 2048);
    for (idx, (_, _, code)) in CORE_HELPER_DEFS.iter().enumerate() {
        if needed[idx] {
            out.push_str(code);
        }
    }
    out.push_str(&providers);
    out
}

pub fn emit_full_core_runtime() -> String {
    format!("{CORE_BASE_JS}{RAND_RUNTIME_JS}{MATH_RUNTIME_JS}{PHYSICS_RUNTIME_JS}{NET_RUNTIME_JS}{AI_EMAIL_RUNTIME_JS}{PURE_SHA256_JS}{CRYPTO_RUNTIME_JS}")
}

#[derive(Clone, Default)]
pub struct EmitCtx {
    pub postgres: bool,
    pub callback_aliases: std::sync::Arc<HashMap<crate::span::Span, String>>,
    pub local_calls: std::sync::Arc<HashMap<crate::span::Span, std::sync::Arc<Expr>>>,
    pub async_locals: HashSet<crate::span::Span>,
    pub client_async_locals: HashSet<crate::span::Span>,
    pub binding_calls: std::sync::Arc<HashSet<crate::span::Span>>,
    pub local_receivers: std::sync::Arc<LocalReceivers>,
    pub task_ops: std::sync::Arc<HashMap<crate::span::Span, TaskOp>>,
    pub task_calls: std::sync::Arc<HashSet<crate::span::Span>>,
    pub clipboard_calls: std::sync::Arc<HashSet<crate::span::Span>>,
    pub impl_calls: std::sync::Arc<HashMap<crate::span::Span, (String, bool)>>,
    pub model_updates: std::sync::Arc<HashMap<crate::span::Span, String>>,
    pub shown_parts: std::sync::Arc<HashSet<crate::span::Span>>,
    pub models: HashMap<String, Vec<String>>,
    /// Compact JSON schema descriptors per model for `ai.extract`.
    pub model_schemas: std::sync::Arc<crate::schema::ModelSchemas>,
    pub enums: HashMap<String, HashMap<String, bool>>,
    pub services: HashSet<String>,
    pub views: HashSet<String>,
    pub state_vars: HashSet<String>,
    pub derived_vars: HashSet<String>,
    /// Functions that are async in *every* realm: top-level fns / extern fns that transitively
    /// reach `time.wait`, `net.get`/`net.post` or an `extern fn` (computed by `from_program`),
    /// plus view methods inserted by the web/mobile emitters.
    pub async_fns: HashSet<String>,
    /// Top-level fns that are additionally async on the client (they reach a service RPC call).
    pub client_async_fns: HashSet<String>,
    /// `"Service.method"` keys that are async on the server.
    pub async_methods: HashSet<String>,
    /// Parameter names of top-level fns (incl. extern) for named-argument reordering.
    pub fn_params: HashMap<String, Vec<String>>,
    /// Parameter names of service methods keyed by `"Service.method"`.
    pub method_params: HashMap<String, Vec<String>>,
    /// View-local methods by name (one entry per declaring view).
    pub view_methods: HashMap<String, Vec<ViewMethodSig>>,
    pub extern_fns: HashSet<String>,
    /// Test harness mode: import extern modules by absolute `file://` URL.
    pub extern_file_urls: bool,
    /// Sources of a test run, so that a failed assertion says where it is.
    pub places: Option<std::sync::Arc<crate::span::FileMap>>,
    pub state_prefix: String,
    pub schedule_fn: String,
    pub state_setter_mode: StateMode,
    /// Client realm: every `Service.method(...)` call is an awaited RPC.
    pub async_service_calls: bool,
    /// Name position of the program's starting point, where a failed `?` stops the program.
    pub entry: Option<crate::span::Span>,
}

#[derive(Debug, Clone)]
pub struct ViewMethodSig {
    pub params: Vec<String>,
    pub view_methods: Vec<String>,
    pub view_states: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StateMode {
    #[default]
    Direct,
    SyncState,
}

impl EmitCtx {
    /// File (as a string literal), line and column of a span, in a test run.
    pub fn place(&self, span: crate::span::Span) -> Option<(String, usize, usize)> {
        let (file, local) = self.places.as_ref()?.resolve(span);
        let at = file.line_col(local.start);
        Some((escape_str(&file.name), at.line, at.col))
    }

    pub fn for_async_db(program: &Program) -> Self {
        let mut ctx = Self::from_program(program);
        ctx.postgres = true;
        ctx.infer_async(program);
        ctx
    }

    pub fn for_postgres(program: &Program) -> Self {
        Self::for_async_db(program)
    }

    pub fn from_program(program: &Program) -> Self {
        let mut ctx = Self {
            local_calls: program.local_calls.clone(),
            callback_aliases: program.callback_aliases.clone(),
            binding_calls: program.binding_calls.clone(),
            local_receivers: program.local_receivers.clone(),
            task_ops: program.task_ops.clone(),
            task_calls: program.task_calls.clone(),
            clipboard_calls: program.clipboard_calls.clone(),
            impl_calls: program.impl_calls.clone(),
            model_updates: program.model_updates.clone(),
            shown_parts: program.shown_parts.clone(),
            model_schemas: std::sync::Arc::new(crate::schema::ModelSchemas::new(program)),
            entry: super::console::entry(program).map(|f| f.name_span),
            ..Self::default()
        };
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    ctx.models.insert(
                        m.name.clone(),
                        m.fields.iter().map(|f| f.name.clone()).collect(),
                    );
                }
                Item::Enum(e) => {
                    let variants = e
                        .variants
                        .iter()
                        .map(|v| (v.name.clone(), v.payload.is_some()))
                        .collect();
                    ctx.enums.insert(e.name.clone(), variants);
                }
                Item::Service(s) => {
                    ctx.services.insert(s.name.clone());
                    for m in &s.methods {
                        ctx.method_params.insert(
                            format!("{}.{}", s.name, m.name),
                            m.params.iter().map(|p| p.name.clone()).collect(),
                        );
                    }
                }
                Item::View(v) => {
                    ctx.views.insert(v.name.clone());
                    let method_names: Vec<String> =
                        v.methods.iter().map(|m| m.name.clone()).collect();
                    let state_names: Vec<String> =
                        v.states.iter().map(|s| s.name.clone()).collect();
                    for m in &v.methods {
                        ctx.view_methods
                            .entry(m.name.clone())
                            .or_default()
                            .push(ViewMethodSig {
                                params: m.params.iter().map(|p| p.name.clone()).collect(),
                                view_methods: method_names.clone(),
                                view_states: state_names.clone(),
                            });
                    }
                }
                Item::Fn(f) => {
                    ctx.fn_params.insert(
                        f.name.clone(),
                        f.params.iter().map(|p| p.name.clone()).collect(),
                    );
                    if f.extern_from.is_some() {
                        ctx.extern_fns.insert(f.name.clone());
                        ctx.async_fns.insert(f.name.clone());
                    }
                }
                _ => {}
            }
        }
        ctx.infer_async(program);
        ctx
    }

    /// Fixpoint async inference over the call graph.
    ///
    /// Server realm: a top-level fn / service method is async when it (transitively) calls
    /// `time.wait`, `net.get`/`net.post`, an `extern fn`, or another async fn / service method.
    /// Client realm: additionally, any call to a `Service.method` (RPC) is async.
    fn infer_async(&mut self, program: &Program) {
        // --- server realm ---
        loop {
            let mut changed = self.infer_local_calls(program);
            for item in &program.items {
                match item {
                    Item::Fn(f) if f.extern_from.is_none() => {
                        if !self.async_fns.contains(&f.name) && fn_contains_async_call(f, self) {
                            self.async_fns.insert(f.name.clone());
                            changed = true;
                        }
                    }
                    Item::Service(s) => {
                        for m in &s.methods {
                            let key = format!("{}.{}", s.name, m.name);
                            if !self.async_methods.contains(&key) && fn_contains_async_call(m, self)
                            {
                                self.async_methods.insert(key);
                                changed = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            if !changed {
                break;
            }
        }
        // --- client realm ---
        let mut client = self.clone();
        client.async_service_calls = true;
        loop {
            let mut changed = client.infer_local_calls(program);
            for item in &program.items {
                if let Item::Fn(f) = item {
                    if f.extern_from.is_none()
                        && !client.fn_is_async(&f.name)
                        && fn_contains_async_call(f, &client)
                    {
                        client.client_async_fns.insert(f.name.clone());
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.client_async_fns = client.client_async_fns;
        self.client_async_locals = client.async_locals;
    }

    fn infer_local_calls(&mut self, program: &Program) -> bool {
        let mut changed = false;
        for (span, body) in program.local_calls.iter() {
            if !self.async_locals.contains(span) && expr_contains_async_call(body, self) {
                self.async_locals.insert(*span);
                changed = true;
            }
        }
        changed
    }

    pub fn local_is_async(&self, span: crate::span::Span, client: bool) -> bool {
        self.async_locals.contains(&span) || (client && self.client_async_locals.contains(&span))
    }

    /// Is a call to the function / view method `name` awaited in the current realm?
    pub fn fn_is_async(&self, name: &str) -> bool {
        self.async_fns.contains(name)
            || (self.async_service_calls && self.client_async_fns.contains(name))
    }

    /// Is a call to `Service.method` awaited in the current realm?
    pub fn service_call_is_async(&self, service: &str, method: &str) -> bool {
        self.async_service_calls
            || self
                .async_methods
                .contains(&format!("{}.{}", service, method))
    }

    /// Parameter names for a call to `name(...)` (view method in scope first, then top-level fn).
    fn callee_params(&self, name: &str) -> Option<Vec<String>> {
        if self.async_service_calls {
            if let Some(cands) = self.view_methods.get(name) {
                let best = cands
                    .iter()
                    .filter(|c| c.view_methods.iter().all(|m| self.async_fns.contains(m)))
                    .max_by_key(|c| {
                        c.view_states
                            .iter()
                            .filter(|st| self.state_vars.contains(*st))
                            .count()
                    });
                if let Some(sig) = best {
                    return Some(sig.params.clone());
                }
            }
        }
        self.fn_params.get(name).cloned()
    }
}

pub fn emit_enums_js(program: &Program) -> String {
    emit_enums_js_opt(program, true)
}

pub fn emit_enums_js_opt(program: &Program, include_decoders: bool) -> String {
    let names = DeclNames::from_program(program);
    let mut out = String::new();
    for item in &program.items {
        if let Item::Enum(e) = item {
            let mut entries = Vec::new();
            let mut unit_vals = Vec::new();
            for v in &e.variants {
                if v.payload.is_some() {
                    entries.push(format!(
                        "  {}: (value) => ({{ _tag: {}, value }})",
                        v.name,
                        escape_str(&v.name)
                    ));
                } else {
                    entries.push(format!("  {}: {}", v.name, escape_str(&v.name)));
                    unit_vals.push(escape_str(&v.name));
                }
            }
            entries.push(format!("  values: () => [{}]", unit_vals.join(", ")));
            if e.variants.iter().all(|v| v.payload.is_none()) {
                entries.push(format!(
                    "  parse: (raw) => {{ const __s = String(raw); return [{}].includes(__s) ? {{ _tag: \"Some\", value: __s }} : {{ _tag: \"None\" }}; }}",
                    unit_vals.join(", ")
                ));
            }
            out.push_str(&format!(
                "const {} = Object.freeze({{\n{}\n}});\n",
                e.name,
                entries.join(",\n")
            ));
            if include_decoders {
                let params = if e.type_params.is_empty() {
                    ""
                } else {
                    ", __types = []"
                };
                let payload_decs: Vec<String> = e
                    .variants
                    .iter()
                    .filter_map(|v| {
                        v.payload.as_ref().map(|ty| {
                            format!(
                                "{}: {}",
                                v.name,
                                scoped_decoder(
                                    ty,
                                    &|n| names.models.contains(n),
                                    &|n| names.enums.contains(n),
                                    &e.type_params
                                )
                            )
                        })
                    })
                    .collect();
                out.push_str(&format!(
                    "function __ae_decode_{}(v, p = {}{params}) {{\n  return __ae_dec_enum(v, p, {}, [{}], {{ {} }});\n}}\n\n",
                    e.name,
                    escape_str(&e.name),
                    escape_str(&e.name),
                    unit_vals.join(", "),
                    payload_decs.join(", ")
                ));
            }
        }
    }
    out
}

struct DeclNames {
    models: HashSet<String>,
    enums: HashSet<String>,
}

impl DeclNames {
    fn from_program(program: &Program) -> Self {
        let mut models = HashSet::new();
        let mut enums = HashSet::new();
        for item in &program.items {
            match item {
                Item::Model(m) => {
                    models.insert(m.name.clone());
                }
                Item::Enum(e) => {
                    enums.insert(e.name.clone());
                }
                _ => {}
            }
        }
        Self { models, enums }
    }
}

/// JS expression `(value, path) => decoded` that validates/normalizes a value of type `ty`.
pub fn decoder_expr(ty: &TypeExpr, ctx: &EmitCtx) -> String {
    decoder_expr_with(ty, &|n| ctx.models.contains_key(n), &|n| {
        ctx.enums.contains_key(n)
    })
}

fn decoder_expr_with(
    ty: &TypeExpr,
    is_model: &dyn Fn(&str) -> bool,
    is_enum: &dyn Fn(&str) -> bool,
) -> String {
    scoped_decoder(ty, is_model, is_enum, &[])
}

fn scoped_decoder(
    ty: &TypeExpr,
    is_model: &dyn Fn(&str) -> bool,
    is_enum: &dyn Fn(&str) -> bool,
    params: &[TypeParam],
) -> String {
    if let Some(i) = params.iter().position(|p| p.name == ty.name) {
        return format!("(__types[{i}] || __ae_dec_any)");
    }
    let arg = |idx: usize| -> String {
        ty.args
            .get(idx)
            .map(|a| scoped_decoder(a, is_model, is_enum, params))
            .unwrap_or_else(|| "__ae_dec_any".to_string())
    };
    match ty.name.as_str() {
        "String" | "Id" => "__ae_dec_string".to_string(),
        "Int" => "__ae_dec_int".to_string(),
        "Float" => "__ae_dec_float".to_string(),
        "Bool" => "__ae_dec_bool".to_string(),
        "Void" => "__ae_dec_void".to_string(),
        "List" => format!("((v, p) => __ae_dec_list(v, p, {}))", arg(0)),
        "Option" => format!("((v, p) => __ae_dec_option(v, p, {}))", arg(0)),
        "Result" => format!("((v, p) => __ae_dec_result(v, p, {}, {}))", arg(0), arg(1)),
        "Map" => format!(
            "((v, p) => __ae_dec_map(v, p, {}))",
            arg(ty.args.len().saturating_sub(1))
        ),
        name if (is_model(name) || is_enum(name)) && !ty.args.is_empty() => format!(
            "((v,p)=>__ae_decode_{name}(v,p,[{}]))",
            (0..ty.args.len()).map(arg).collect::<Vec<_>>().join(", ")
        ),
        name if is_model(name) || is_enum(name) => format!("__ae_decode_{}", name),
        _ => "__ae_dec_any".to_string(),
    }
}

pub fn emit_models_js(program: &Program, ctx: &EmitCtx) -> String {
    emit_models(program, ctx, "", true)
}

pub fn emit_models_js_opt(program: &Program, ctx: &EmitCtx, include_decoders: bool) -> String {
    emit_models(program, ctx, "", include_decoders)
}

pub fn emit_models_ts(program: &Program, ctx: &EmitCtx) -> String {
    // The decoder fills a dynamic field bag before invoking the constructor.
    emit_models(program, ctx, ": Record<string, any>", true)
}

fn emit_models(
    program: &Program,
    ctx: &EmitCtx,
    input_type: &str,
    include_decoders: bool,
) -> String {
    let mut out = String::new();
    for item in &program.items {
        if let Item::Model(m) = item {
            out.push_str(&format!(
                "function {}(input{input_type} = {{}}) {{\n",
                m.name
            ));
            for f in &m.fields {
                if let Some(def) = &f.default {
                    out.push_str(&format!(
                        "  const {} = (input.{} !== undefined && input.{} !== null) ? input.{} : {};\n",
                        f.name,
                        f.name,
                        f.name,
                        f.name,
                        emit_expr(def, ctx)
                    ));
                } else {
                    out.push_str(&format!("  const {} = input.{};\n", f.name, f.name));
                }
            }
            let names: Vec<String> = m.fields.iter().map(|f| f.name.clone()).collect();
            let object = format!("{{ {} }}", names.join(", "));
            if m.fields.iter().any(|f| f.constraint.is_some()) {
                out.push_str(&format!(
                    "  return __ae_validate_{}({object});\n}}\n",
                    m.name
                ));
                // A where clause only sees its own field, so a partial patch can
                // be checked without a read/modify/write race or an extra query.
                out.push_str(&format!(
                    "function __ae_validate_{}(__aeRow{input_type}) {{\n",
                    m.name
                ));
                for f in &m.fields {
                    if let Some(constraint) = &f.constraint {
                        let key = &f.name;
                        out.push_str(&format!(
                            "  if (Object.prototype.hasOwnProperty.call(__aeRow, \"{key}\")) {{\n    const {key} = __aeRow.{key};\n    if (!({})) throw Object.assign(new Error(\"Model constraint failed on {}.{key}\"), {{ __aeValidation: true }});\n  }}\n",
                            emit_expr(constraint,ctx),m.name
                        ));
                    }
                }
                out.push_str("  return __aeRow;\n}\n");
            } else {
                out.push_str(&format!("  return {object};\n}}\n"));
            }

            if include_decoders {
                // Typed decoder: validates shape + primitives, applies defaults and `where`
                // constraints (through the constructor) and strips unknown keys.
                let params = if m.type_params.is_empty() {
                    ""
                } else if input_type.is_empty() {
                    ", __types = []"
                } else {
                    ", __types: any[] = []"
                };
                out.push_str(&format!(
                    "function __ae_decode_{}(v, p = {}{params}) {{\n  const o = __ae_dec_object(v, p, {});\n  const input{input_type} = {{}};\n  let f;\n",
                    m.name,
                    escape_str(&m.name),
                    escape_str(&m.name)
                ));
                for f in &m.fields {
                    let key = escape_str(&f.name);
                    let path = format!("p + {}", escape_str(&format!(".{}", f.name)));
                    let dec = scoped_decoder(
                        &f.ty,
                        &|n| ctx.models.contains_key(n),
                        &|n| ctx.enums.contains_key(n),
                        &m.type_params,
                    );
                    out.push_str(&format!("  f = __ae_own(o, {});\n", key));
                    if f.default.is_some() {
                        out.push_str(&format!(
                            "  if (f !== undefined && f !== null) input.{} = {}(f, {});\n",
                            f.name, dec, path
                        ));
                    } else if f.ty.name == "Option" {
                        out.push_str(&format!("  input.{} = {}(f, {});\n", f.name, dec, path));
                    } else {
                        out.push_str(&format!(
                            "  if (f === undefined || f === null) __ae_fail({}, \"missing required field\");\n  input.{} = {}(f, {});\n",
                            path, f.name, dec, path
                        ));
                    }
                }
                out.push_str(&format!(
                    "  try {{\n    return {}(input);\n  }} catch (e) {{\n    return __ae_fail(p, __ae_errmsg(e));\n  }}\n}}\n\n",
                    m.name
                ));
            }
        }
    }
    out
}

/// Every name an expression mentions, including the functions and models it calls.
pub(crate) fn collect_refs_in_expr(expr: &Expr, out: &mut HashSet<String>) {
    collect_refs_expr(expr, None, out);
}

fn collect_refs_expr(
    expr: &Expr,
    impl_calls: Option<&HashMap<crate::span::Span, (String, bool)>>,
    out: &mut HashSet<String>,
) {
    match &expr.kind {
        ExprKind::Ident(n) => {
            out.insert(n.clone());
        }
        ExprKind::Template(parts) => {
            for p in parts {
                if let TemplatePart::Expr(e) = p {
                    collect_refs_expr(e, impl_calls, out);
                }
            }
        }
        ExprKind::List(items) => {
            for e in items {
                collect_refs_expr(e, impl_calls, out);
            }
        }
        ExprKind::Map(entries) => {
            for (k, v) in entries {
                collect_refs_expr(k, impl_calls, out);
                collect_refs_expr(v, impl_calls, out);
            }
        }
        ExprKind::Unary { expr: e, .. } | ExprKind::Try(e) => collect_refs_expr(e, impl_calls, out),
        ExprKind::Binary { left, right, .. } => {
            collect_refs_expr(left, impl_calls, out);
            collect_refs_expr(right, impl_calls, out);
        }
        ExprKind::Call { callee, args } => {
            if let Some(ic) = impl_calls {
                if let Some((mangled, _)) = ic.get(&callee.span) {
                    out.insert(mangled.clone());
                }
            }
            collect_refs_expr(callee, impl_calls, out);
            for a in args {
                collect_refs_expr(&a.value, impl_calls, out);
            }
        }
        ExprKind::Field { object, .. } => collect_refs_expr(object, impl_calls, out),
        ExprKind::Index { object, index } => {
            collect_refs_expr(object, impl_calls, out);
            collect_refs_expr(index, impl_calls, out);
        }
        ExprKind::Lambda { body, .. } => collect_refs_expr(body, impl_calls, out),
        ExprKind::Block(blk) | ExprKind::Optimistic(blk) => {
            collect_refs_block(blk, impl_calls, out)
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            collect_refs_expr(cond, impl_calls, out);
            collect_refs_block(then_block, impl_calls, out);
            if let Some(eb) = else_block {
                collect_refs_block(eb, impl_calls, out);
            }
        }
        ExprKind::Match { subject, arms } => {
            collect_refs_expr(subject, impl_calls, out);
            for arm in arms {
                collect_refs_expr(&arm.body, impl_calls, out);
            }
        }
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Bind(_) => {}
    }
}

fn collect_refs_stmt(
    stmt: &Stmt,
    impl_calls: Option<&HashMap<crate::span::Span, (String, bool)>>,
    out: &mut HashSet<String>,
) {
    match stmt {
        Stmt::Let { value, .. } => collect_refs_expr(value, impl_calls, out),
        Stmt::Assign { target, value, .. } => {
            collect_refs_expr(target, impl_calls, out);
            collect_refs_expr(value, impl_calls, out);
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                collect_refs_expr(v, impl_calls, out);
            }
        }
        Stmt::Assert { cond, .. } => collect_refs_expr(cond, impl_calls, out),
        Stmt::For { iter, body, .. } => {
            collect_refs_expr(iter, impl_calls, out);
            collect_refs_block(body, impl_calls, out);
        }
        Stmt::While { cond, body, .. } => {
            collect_refs_expr(cond, impl_calls, out);
            collect_refs_block(body, impl_calls, out);
        }
        Stmt::Expr(e) => collect_refs_expr(e, impl_calls, out),
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

fn collect_refs_block(
    blk: &Block,
    impl_calls: Option<&HashMap<crate::span::Span, (String, bool)>>,
    out: &mut HashSet<String>,
) {
    for s in &blk.stmts {
        collect_refs_stmt(s, impl_calls, out);
    }
}

fn collect_refs_ui_node(
    node: &UiNode,
    impl_calls: Option<&HashMap<crate::span::Span, (String, bool)>>,
    out: &mut HashSet<String>,
) {
    match node {
        UiNode::Element {
            props, children, ..
        } => {
            for p in props {
                collect_refs_expr(&p.value, impl_calls, out);
            }
            for c in children {
                collect_refs_ui_node(c, impl_calls, out);
            }
        }
        UiNode::If {
            cond,
            then_nodes,
            else_nodes,
            ..
        } => {
            collect_refs_expr(cond, impl_calls, out);
            for n in then_nodes {
                collect_refs_ui_node(n, impl_calls, out);
            }
            for n in else_nodes {
                collect_refs_ui_node(n, impl_calls, out);
            }
        }
        UiNode::IfLet {
            expr: e,
            then_nodes,
            else_nodes,
            ..
        } => {
            collect_refs_expr(e, impl_calls, out);
            for n in then_nodes {
                collect_refs_ui_node(n, impl_calls, out);
            }
            for n in else_nodes {
                collect_refs_ui_node(n, impl_calls, out);
            }
        }
        UiNode::Match { subject, arms, .. } => {
            collect_refs_expr(subject, impl_calls, out);
            for arm in arms {
                for n in &arm.body {
                    collect_refs_ui_node(n, impl_calls, out);
                }
            }
        }
        UiNode::For { iter, body, .. } => {
            collect_refs_expr(iter, impl_calls, out);
            for n in body {
                collect_refs_ui_node(n, impl_calls, out);
            }
        }
    }
}

fn collect_fn_refs(
    f: &FnDecl,
    impl_calls: Option<&HashMap<crate::span::Span, (String, bool)>>,
    out: &mut HashSet<String>,
) {
    for r in &f.requires {
        collect_refs_expr(r, impl_calls, out);
    }
    for e in &f.ensures {
        collect_refs_expr(e, impl_calls, out);
    }
    collect_refs_block(&f.body, impl_calls, out);
}

fn expand_reachable_fns(program: &Program, seeds: HashSet<String>) -> HashSet<String> {
    let fn_map: HashMap<&str, &FnDecl> = program
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Fn(f) => Some((f.name.as_str(), f.as_ref())),
            _ => None,
        })
        .collect();
    let ic = Some(program.impl_calls.as_ref());
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: Vec<String> = seeds.into_iter().collect();
    while let Some(name) = queue.pop() {
        if !visited.insert(name.clone()) {
            continue;
        }
        if let Some(f) = fn_map.get(name.as_str()) {
            let mut next = HashSet::new();
            collect_fn_refs(f, ic, &mut next);
            for n in next {
                if !visited.contains(&n) {
                    queue.push(n);
                }
            }
        }
    }
    visited
}

/// Top-level constants as `const` declarations, each after the ones it reads.
/// `reachable` limits the output to the names the emitted code mentions, so a client
/// bundle never carries a constant that only the server uses.
fn emit_consts_js(program: &Program, ctx: &EmitCtx, reachable: Option<&HashSet<String>>) -> String {
    let consts: Vec<&ConstDecl> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) => Some(c),
            _ => None,
        })
        .collect();
    let mut keep = reachable.cloned();
    if let Some(keep) = &mut keep {
        // A constant in use keeps the earlier constants its value reads.
        for c in consts.iter().rev() {
            if keep.contains(&c.name) {
                collect_refs_in_expr(&c.value, keep);
            }
        }
    }
    let mut out = String::new();
    for c in consts {
        if keep.as_ref().is_some_and(|k| !k.contains(&c.name)) {
            continue;
        }
        out.push_str(&format!(
            "const {} = {};\n",
            c.name,
            emit_expr(&c.value, ctx)
        ));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

fn collect_model_refs(program: &Program, out: &mut HashSet<String>) {
    let ic = Some(program.impl_calls.as_ref());
    for item in &program.items {
        if let Item::Model(m) = item {
            for f in &m.fields {
                if let Some(d) = &f.default {
                    collect_refs_expr(d, ic, out);
                }
                if let Some(c) = &f.constraint {
                    collect_refs_expr(c, ic, out);
                }
            }
        }
    }
}

/// Tree-shaken server function emitter: omits client-only UI helpers unreachable from any service
/// or model constraint/default. Top-level constants come first.
pub fn emit_server_fns_js(program: &Program, ctx: &EmitCtx) -> String {
    use crate::checker::{effect_realm, EffectRealm};
    let has_services = program
        .items
        .iter()
        .any(|it| matches!(it, Item::Service(_)));
    let reachable = if has_services {
        let mut seeds = HashSet::new();
        let ic = Some(program.impl_calls.as_ref());
        collect_model_refs(program, &mut seeds);
        for item in &program.items {
            match item {
                Item::Service(s) => {
                    for (mw, _) in &s.middlewares {
                        seeds.insert(mw.clone());
                    }
                    for m in &s.methods {
                        for (mw, _) in &m.middlewares {
                            seeds.insert(mw.clone());
                        }
                        collect_fn_refs(m, ic, &mut seeds);
                    }
                }
                Item::Fn(f) if f.http_hook.is_some() => {
                    seeds.insert(f.name.clone());
                }
                _ => {}
            }
        }
        Some(expand_reachable_fns(program, seeds))
    } else {
        None
    };

    let mut out = emit_consts_js(program, ctx, None);
    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.type_params.iter().any(|tp| !tp.bounds.is_empty()) {
                continue;
            }
            let client_only = f.uses.iter().any(|e| {
                matches!(
                    effect_realm(&e.name),
                    EffectRealm::ClientOnly | EffectRealm::MobileOnly
                )
            });
            if client_only && !ctx.extern_file_urls {
                continue;
            }
            if let Some(ref reach) = reachable {
                let is_server_extern = f.extern_from.is_some() && !client_only;
                if !is_server_extern && !reach.contains(&f.name) {
                    continue;
                }
            }
            if f.extern_from.is_some() {
                out.push_str(&emit_extern_fn_js(f, ctx));
            } else {
                out.push_str(&emit_fn_js(f, ctx, ctx.fn_is_async(&f.name)));
            }
            out.push('\n');
        }
    }
    out
}

pub fn emit_shared_fns_js(program: &Program, ctx: &EmitCtx) -> String {
    use crate::checker::{effect_realm, EffectRealm};
    let mut out = emit_consts_js(program, ctx, None);
    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.type_params.iter().any(|tp| !tp.bounds.is_empty()) {
                continue;
            }
            if f.extern_from.is_some() {
                // Client-realm host modules are never loaded on the server (tests load everything).
                let client_only = f.uses.iter().any(|e| {
                    matches!(
                        effect_realm(&e.name),
                        EffectRealm::ClientOnly | EffectRealm::MobileOnly
                    )
                });
                if client_only && !ctx.extern_file_urls {
                    continue;
                }
                out.push_str(&emit_extern_fn_js(f, ctx));
            } else {
                out.push_str(&emit_fn_js(f, ctx, ctx.fn_is_async(&f.name)));
            }
            out.push('\n');
        }
    }
    out
}

/// Tree-shaken client function emitter (Web & Mobile): strips server-only functions AND any pure
/// server helpers (e.g. DB seeders) unreachable from client views or model defaults.
/// The constants that this code reads come first.
pub fn emit_client_fns_js(program: &Program, ctx: &EmitCtx) -> String {
    let has_views = program.items.iter().any(|it| matches!(it, Item::View(_)));
    let reachable = if has_views {
        let mut seeds = HashSet::new();
        let ic = Some(program.impl_calls.as_ref());
        collect_model_refs(program, &mut seeds);
        for item in &program.items {
            if let Item::View(v) = item {
                for s in &v.states {
                    collect_refs_expr(&s.init, ic, &mut seeds);
                }
                for d in &v.deriveds {
                    collect_refs_expr(&d.expr, ic, &mut seeds);
                }
                if let Some(om) = &v.on_mount {
                    collect_refs_block(om, ic, &mut seeds);
                }
                for ol in &v.on_live {
                    collect_refs_block(&ol.body, ic, &mut seeds);
                }
                for oc in &v.on_channel {
                    collect_refs_block(&oc.body, ic, &mut seeds);
                }
                for m in &v.methods {
                    collect_fn_refs(m, ic, &mut seeds);
                }
                for node in &v.render {
                    collect_refs_ui_node(node, ic, &mut seeds);
                }
            }
        }
        Some(expand_reachable_fns(program, seeds))
    } else {
        None
    };

    let mut out = emit_consts_js(program, ctx, reachable.as_ref());
    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.type_params.iter().any(|tp| !tp.bounds.is_empty()) {
                continue;
            }
            let is_server_only = f.http_hook.is_some()
                || f.uses.iter().any(|e| {
                    crate::checker::effect_realm(&e.name) == crate::checker::EffectRealm::ServerOnly
                });
            if is_server_only {
                continue;
            }
            if let Some(ref reach) = reachable {
                if f.extern_from.is_none() && !reach.contains(&f.name) {
                    continue;
                }
            }
            if f.extern_from.is_some() {
                out.push_str(&emit_extern_fn_js(f, ctx));
            } else {
                out.push_str(&emit_fn_js(f, ctx, ctx.fn_is_async(&f.name)));
            }
            out.push('\n');
        }
    }
    out
}

/// Import specifier for an extern host module in generated code.
pub fn extern_import_spec(ext: &ExternSource, ctx: &EmitCtx) -> String {
    if crate::checker::extern_is_package_spec(&ext.path) {
        let spec = ext.path.strip_prefix("npm:").unwrap_or(&ext.path);
        return escape_str(spec);
    }
    if ctx.extern_file_urls {
        match &ext.abs_path {
            Some(abs) => escape_str(&file_url(abs)),
            // In-memory source: resolve relative to the working directory at runtime.
            None => format!(
                "new URL({}, \"file://\" + process.cwd() + \"/\").href",
                escape_str(&ext.path)
            ),
        }
    } else {
        escape_str(&format!("./extern/{}", ext.out_rel))
    }
}

fn file_url(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !raw.starts_with('/') {
        out.push('/');
    }
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(b as char)
            }
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

/// `extern fn` wrapper: lazily imports the host module, always awaits the host call, decodes the
/// returned value against the declared type and turns thrown errors into `Err(...)` when the
/// declared return type is `Result`.
pub fn emit_extern_fn_js(f: &FnDecl, ctx: &EmitCtx) -> String {
    let Some(ext) = &f.extern_from else {
        return String::new();
    };
    let params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let label = escape_str(&format!("extern {}()", f.name));
    let (kind, d1, d2) = match &f.return_type {
        Some(t) if t.name == "Result" => (
            "result",
            t.args
                .first()
                .map(|a| decoder_expr(a, ctx))
                .unwrap_or_else(|| "__ae_dec_any".to_string()),
            t.args
                .get(1)
                .map(|a| decoder_expr(a, ctx))
                .unwrap_or_else(|| "__ae_dec_any".to_string()),
        ),
        Some(t) if t.name == "Option" => (
            "option",
            t.args
                .first()
                .map(|a| decoder_expr(a, ctx))
                .unwrap_or_else(|| "__ae_dec_any".to_string()),
            "__ae_dec_any".to_string(),
        ),
        Some(t) => ("value", decoder_expr(t, ctx), "__ae_dec_any".to_string()),
        None => (
            "value",
            "__ae_dec_void".to_string(),
            "__ae_dec_any".to_string(),
        ),
    };
    let returns_result = kind == "result";
    let mut out = String::new();
    out.push_str(&format!(
        "async function {}({}) {{\n",
        f.name,
        params.join(", ")
    ));
    let ind = if returns_result { "    " } else { "  " };
    if returns_result {
        out.push_str("  try {\n");
    }
    out.push_str(&format!(
        "{}const __mod = await import({});\n",
        ind,
        extern_import_spec(ext, ctx)
    ));
    out.push_str(&format!(
        "{}const __fn = typeof __mod.{} === \"function\" ? __mod.{} : (__mod.default && typeof __mod.default.{} === \"function\" ? __mod.default.{} : null);\n",
        ind, f.name, f.name, f.name, f.name
    ));
    out.push_str(&format!(
        "{}if (!__fn) throw new Error({});\n",
        ind,
        escape_str(&format!(
            "extern module '{}' does not export function '{}'",
            ext.path, f.name
        ))
    ));
    out.push_str(&format!(
        "{}const __raw = await __fn({});\n",
        ind,
        params.join(", ")
    ));
    out.push_str(&format!(
        "{}return __ae_extern_value({}, __raw, {}, {}, {});\n",
        ind,
        escape_str(kind),
        label,
        d1,
        d2
    ));
    if returns_result {
        out.push_str("  } catch (__e) {\n    return err(__ae_errmsg(__e));\n  }\n");
    }
    out.push_str("}\n");
    out
}

#[derive(Debug, Clone)]
pub enum Dest {
    Return,
    Discard,
    Assign(String),
    SyncStateAssign {
        prefix: String,
        var: String,
        sched: String,
    },
}

pub fn emit_fn_body(f: &FnDecl, ctx: &EmitCtx, indent: &str, owner: Option<&str>) -> String {
    let mut out = String::new();
    let returns_result = f.return_type.as_ref().is_some_and(|t| t.name == "Result");

    for req in &f.requires {
        let cond = emit_expr(req, ctx);
        if returns_result {
            out.push_str(&format!(
                "{}if (!({})) return err(\"Validation failed: precondition not satisfied\");\n",
                indent, cond
            ));
        } else {
            let fn_label = match owner {
                Some(o) => format!("{}.{}", o, f.name),
                None => f.name.clone(),
            };
            out.push_str(&format!(
                "{}if (!({})) throw new Error(\"Contract violation in {}\");\n",
                indent, cond, fn_label
            ));
        }
    }

    // The starting point lets a failed '?' through: the program stops with that error.
    if block_contains_try(&f.body) && ctx.entry != Some(f.name_span) {
        let inner_indent = format!("{}  ", indent);
        out.push_str(&format!("{}try {{\n", indent));
        out.push_str(&emit_block_body_dest(
            &f.body,
            ctx,
            &Dest::Return,
            &inner_indent,
        ));
        out.push_str(&format!("{}}} catch (__e) {{\n", indent));
        out.push_str(&format!(
            "{}  if (__e && __e.__aeBail === true) return __e.v;\n",
            indent
        ));
        out.push_str(&format!("{}  throw __e;\n", indent));
        out.push_str(&format!("{}}}\n", indent));
    } else {
        out.push_str(&emit_block_body_dest(&f.body, ctx, &Dest::Return, indent));
    }
    out
}

pub fn emit_fn_js(f: &FnDecl, ctx: &EmitCtx, is_async: bool) -> String {
    let mut out = String::new();
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| match &p.default {
            Some(def) => format!("{} = {}", p.name, emit_expr(def, ctx)),
            None => p.name.clone(),
        })
        .collect();
    let kw = if is_async {
        "async function"
    } else {
        "function"
    };
    out.push_str(&format!("{} {}({}) {{\n", kw, f.name, params.join(", ")));
    out.push_str(&emit_fn_body(f, ctx, "  ", None));
    out.push_str("}\n");
    out
}

pub fn emit_block_body(block: &Block, ctx: &EmitCtx, return_last: bool, indent: &str) -> String {
    let dest = if return_last {
        Dest::Return
    } else {
        Dest::Discard
    };
    emit_block_body_dest(block, ctx, &dest, indent)
}

pub fn emit_block_body_dest(block: &Block, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
    let scoped = block.stmts.iter().any(|stmt| match stmt {
        Stmt::Let{value,..} | Stmt::Expr(value) => matches!(&value.kind,ExprKind::Call{callee,..} if ctx.task_ops.get(&callee.span)==Some(&TaskOp::Spawn)),
        _ => false,
    });
    let mut out = String::new();
    if scoped {
        out.push_str(&format!(
            "{indent}const __ae$children = __ae$scope();\n{indent}try {{\n"
        ));
    }
    let count = block.stmts.len();
    for (idx, stmt) in block.stmts.iter().enumerate() {
        let is_last = idx + 1 == count;
        if is_last && !matches!(dest, Dest::Discard) {
            if let Stmt::Expr(e) = stmt {
                out.push_str(&emit_dest_expr(e, ctx, dest, indent));
                continue;
            }
        }
        out.push_str(&emit_stmt(stmt, ctx, indent));
    }
    if scoped {
        out.push_str(&format!(
            "{indent}}} finally {{ await __ae$drain(__ae$children); }}\n"
        ));
    }
    out
}

fn emit_dest_expr(expr: &Expr, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
    match &expr.kind {
        ExprKind::If { .. } => emit_if_stmt(expr, ctx, dest, indent),
        ExprKind::Match { .. } => emit_match_stmt(expr, ctx, dest, indent),
        ExprKind::Block(blk) => {
            let next_indent = format!("{}  ", indent);
            format!(
                "{}{{\n{}{}}}\n",
                indent,
                emit_block_body_dest(blk, ctx, dest, &next_indent),
                indent
            )
        }
        _ => match dest {
            Dest::Return => format!("{}return {};\n", indent, emit_expr(expr, ctx)),
            Dest::Discard => format!("{}{};\n", indent, emit_expr(expr, ctx)),
            Dest::Assign(lhs) => format!("{}{} = {};\n", indent, lhs, emit_expr(expr, ctx)),
            Dest::SyncStateAssign { prefix, var, sched } => format!(
                "{}{}.{} = {}; {}();\n",
                indent,
                prefix,
                var,
                emit_expr(expr, ctx),
                sched
            ),
        },
    }
}

fn emit_if_stmt(expr: &Expr, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
    let ExprKind::If {
        cond,
        then_block,
        else_block,
    } = &expr.kind
    else {
        unreachable!()
    };
    let next_indent = format!("{}  ", indent);
    let mut out = format!("{}if ({}) {{\n", indent, emit_expr(cond, ctx));
    out.push_str(&emit_block_body_dest(then_block, ctx, dest, &next_indent));
    out.push_str(&format!("{}}}", indent));
    if let Some(eb) = else_block {
        if eb.stmts.len() == 1 {
            if let Stmt::Expr(nested) = &eb.stmts[0] {
                if matches!(nested.kind, ExprKind::If { .. }) {
                    out.push_str(" else ");
                    let nested_str = emit_if_stmt(nested, ctx, dest, indent);
                    out.push_str(nested_str.trim_start());
                    return out;
                }
            }
        }
        out.push_str(" else {\n");
        out.push_str(&emit_block_body_dest(eb, ctx, dest, &next_indent));
        out.push_str(&format!("{}}}\n", indent));
    } else {
        out.push('\n');
    }
    out
}

fn emit_match_stmt(expr: &Expr, ctx: &EmitCtx, dest: &Dest, indent: &str) -> String {
    let ExprKind::Match { subject, arms } = &expr.kind else {
        unreachable!()
    };
    let mvar = format!("__m_{}", expr.span.start);
    let inner = format!("{}  ", indent);
    let arm_indent = format!("{}    ", indent);
    let mut out = format!(
        "{}{{\n{}const {} = {};\n",
        indent,
        inner,
        mvar,
        emit_expr(subject, ctx)
    );
    for (idx, arm) in arms.iter().enumerate() {
        let kw = if idx == 0 { "if" } else { "else if" };
        let (cond, binding_stmt, bound_var) = pattern_match_parts(&arm.pattern, &mvar, ctx);
        let mut arm_ctx = ctx.clone();
        if let Some(bv) = bound_var {
            arm_ctx.state_vars.remove(&bv);
            arm_ctx.derived_vars.remove(&bv);
        }
        out.push_str(&format!("{}{} ({}) {{\n", inner, kw, cond));
        if !binding_stmt.is_empty() {
            out.push_str(&format!("{}{}\n", arm_indent, binding_stmt));
        }
        match &arm.body.kind {
            ExprKind::Block(blk) => {
                out.push_str(&emit_block_body_dest(blk, &arm_ctx, dest, &arm_indent));
            }
            _ => {
                out.push_str(&emit_dest_expr(&arm.body, &arm_ctx, dest, &arm_indent));
            }
        }
        out.push_str(&format!("{}}}\n", inner));
    }
    if !arms.is_empty() {
        out.push_str(&format!(
            "{}else {{ throw new Error(\"Non-exhaustive match\"); }}\n",
            inner
        ));
    }
    out.push_str(&format!("{}}}\n", indent));
    out
}

pub(crate) fn pattern_match_parts(
    pattern: &Pattern,
    mvar: &str,
    ctx: &EmitCtx,
) -> (String, String, Option<String>) {
    match pattern {
        Pattern::Wildcard(_) => ("true".to_string(), String::new(), None),
        Pattern::None(_) => (
            format!("{} && {}._tag === \"None\"", mvar, mvar),
            String::new(),
            None,
        ),
        Pattern::Variant { tag, binding, .. } => {
            let cond = format!("{} && {}._tag === {}", mvar, mvar, escape_str(tag));
            let field = if tag == "Err" { "error" } else { "value" };
            let stmt = match binding {
                Some(b) => format!("const {} = {}.{};", b, mvar, field),
                None => String::new(),
            };
            (cond, stmt, binding.clone())
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            binding,
            has_parens,
            ..
        } => {
            let has_payload = ctx
                .enums
                .get(enum_name)
                .and_then(|vs| vs.get(variant))
                .copied()
                .unwrap_or(*has_parens);
            if has_payload {
                let cond = format!(
                    "{} && typeof {} === \"object\" && {}._tag === {}",
                    mvar,
                    mvar,
                    mvar,
                    escape_str(variant)
                );
                let stmt = match binding {
                    Some(b) => format!("const {} = {}.value;", b, mvar),
                    None => String::new(),
                };
                (cond, stmt, binding.clone())
            } else {
                (
                    format!("{} === {}", mvar, escape_str(variant)),
                    String::new(),
                    None,
                )
            }
        }
        Pattern::Ident(b, _) => (
            "true".to_string(),
            format!("const {} = {};", b, mvar),
            Some(b.clone()),
        ),
        Pattern::Int(n, _) => (format!("{} === {}", mvar, n), String::new(), None),
        Pattern::Bool(b, _) => (
            format!("{} === {}", mvar, if *b { "true" } else { "false" }),
            String::new(),
            None,
        ),
        Pattern::Str(s, _) => (
            format!("{} === {}", mvar, escape_str(s)),
            String::new(),
            None,
        ),
    }
}

pub fn emit_stmt(stmt: &Stmt, ctx: &EmitCtx, indent: &str) -> String {
    match stmt {
        Stmt::Let {
            mutable,
            name,
            value,
            span,
            ..
        } => {
            let kw = if *mutable { "let" } else { "const" };
            // `let _ = value` runs the value and keeps nothing.
            let discard = name == "_";
            if matches!(
                value.kind,
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
            ) {
                let tmp = format!("__d_{}", span.start);
                let mut out = format!("{}let {};\n", indent, tmp);
                out.push_str(&emit_dest_expr(
                    value,
                    ctx,
                    &Dest::Assign(tmp.clone()),
                    indent,
                ));
                if !discard {
                    out.push_str(&format!("{}{} {} = {};\n", indent, kw, name, tmp));
                }
                return out;
            }
            if discard {
                return format!("{}void ({});\n", indent, emit_expr(value, ctx));
            }
            format!("{}{} {} = {};\n", indent, kw, name, emit_expr(value, ctx))
        }
        Stmt::Assign {
            target,
            value,
            span,
        } if matches!(target.kind, ExprKind::Index { .. }) => {
            let ExprKind::Index { object, index } = &target.kind else {
                unreachable!()
            };
            let (before, value) = if matches!(
                value.kind,
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
            ) {
                let tmp = format!("__ae_new{}", span.start);
                let steps = emit_dest_expr(value, ctx, &Dest::Assign(tmp.clone()), indent);
                (format!("{indent}let {tmp};\n{steps}"), tmp)
            } else {
                (String::new(), emit_expr(value, ctx))
            };
            format!(
                "{before}{indent}__ae_put({}, {}, {value});\n",
                emit_expr(object, ctx),
                emit_expr(index, ctx)
            )
        }
        Stmt::Assign { target, value, .. } => {
            let sync_dest = if let ExprKind::Ident(var) = &target.kind {
                if ctx.state_vars.contains(var) && ctx.state_setter_mode == StateMode::SyncState {
                    let sched = if ctx.schedule_fn.is_empty() {
                        "__ae_schedule".to_string()
                    } else {
                        ctx.schedule_fn.clone()
                    };
                    Some(Dest::SyncStateAssign {
                        prefix: ctx.state_prefix.clone(),
                        var: var.clone(),
                        sched,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            if matches!(
                value.kind,
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
            ) {
                let dest = sync_dest.unwrap_or_else(|| Dest::Assign(emit_expr(target, ctx)));
                return emit_dest_expr(value, ctx, &dest, indent);
            }
            let rhs = emit_expr(value, ctx);
            if let Some(Dest::SyncStateAssign { prefix, var, sched }) = sync_dest {
                return format!("{}{}.{} = {}; {}();\n", indent, prefix, var, rhs, sched);
            }
            format!("{}{} = {};\n", indent, emit_expr(target, ctx), rhs)
        }
        Stmt::Return { value, .. } => match value {
            Some(v)
                if matches!(
                    v.kind,
                    ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
                ) =>
            {
                emit_dest_expr(v, ctx, &Dest::Return, indent)
            }
            Some(v) => format!("{}return {};\n", indent, emit_expr(v, ctx)),
            None => format!("{}return;\n", indent),
        },
        Stmt::Assert {
            cond,
            message,
            text,
            span,
        } => {
            let c = emit_expr(cond, ctx);
            let shown = if text.is_empty() { &c } else { text };
            let label = escape_str(&format!("Assertion failed: {}", shown));
            let check = match (message, &cond.kind) {
                (Some(m), _) => format!(
                    "{}if (!({})) throw new __ae$Panic({});\n",
                    indent,
                    c,
                    emit_expr(m, ctx)
                ),
                // A failed comparison reports both values.
                (
                    None,
                    ExprKind::Binary {
                        op: op @ (BinaryOp::Eq | BinaryOp::Neq),
                        left,
                        right,
                    },
                ) => format!(
                    "{}__ae_assert_eq({}, {}, {}, {});\n",
                    indent,
                    emit_expr(left, ctx),
                    emit_expr(right, ctx),
                    *op == BinaryOp::Eq,
                    label
                ),
                (None, _) => format!("{}if (!({})) throw new __ae$Panic({});\n", indent, c, label),
            };
            match ctx.place(*span) {
                Some((file, line, column)) => format!(
                    "{indent}try {{\n{check}{indent}}} catch (e) {{ throw __ae_at(e, {file}, {line}, {column}); }}\n"
                ),
                None => check,
            }
        }
        Stmt::For {
            var, iter, body, ..
        } => {
            let mut s = format!(
                "{}for (const {} of {}) {{\n",
                indent,
                var,
                emit_expr(iter, ctx)
            );
            let next_indent = format!("{}  ", indent);
            s.push_str(&emit_block_body(body, ctx, false, &next_indent));
            s.push_str(&format!("{}}}\n", indent));
            s
        }
        Stmt::While { cond, body, .. } => {
            let mut s = format!("{}while ({}) {{\n", indent, emit_expr(cond, ctx));
            let next_indent = format!("{}  ", indent);
            s.push_str(&emit_block_body(body, ctx, false, &next_indent));
            s.push_str(&format!("{}}}\n", indent));
            s
        }
        Stmt::Break(_) => format!("{}break;\n", indent),
        Stmt::Continue(_) => format!("{}continue;\n", indent),
        Stmt::Expr(e) => {
            // Emit statement-level `if`, `match`, and blocks as native JS statements so early `return` works!
            if matches!(
                e.kind,
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
            ) {
                return emit_dest_expr(e, ctx, &Dest::Discard, indent);
            }
            // Handle state.push(...) mutation cleanly for SyncState
            if let ExprKind::Call { callee, args } = &e.kind {
                if let ExprKind::Field { object, field } = &callee.kind {
                    if let ExprKind::Ident(var) = &object.kind {
                        if ctx.state_vars.contains(var)
                            && field == "push"
                            && args.len() == 1
                            && ctx.state_setter_mode == StateMode::SyncState
                        {
                            let arg_js = emit_expr(&args[0].value, ctx);
                            let sched = if ctx.schedule_fn.is_empty() {
                                "__ae_schedule"
                            } else {
                                ctx.schedule_fn.as_str()
                            };
                            return format!(
                                "{}{}.{} = [...{}.{}, {}]; {}();\n",
                                indent, ctx.state_prefix, var, ctx.state_prefix, var, arg_js, sched
                            );
                        }
                    }
                }
            }
            format!("{}{};\n", indent, emit_expr(e, ctx))
        }
    }
}

/// How many items `take` and `skip` cover. Less than none is none.
fn count(expr: &Expr, ctx: &EmitCtx) -> String {
    let n = emit_expr(expr, ctx);
    match expr.kind {
        ExprKind::Int(value) if value >= 0 => n,
        _ => format!("Math.max(0, {n})"),
    }
}

pub fn emit_expr(expr: &Expr, ctx: &EmitCtx) -> String {
    match &expr.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Float(f) => f.to_string(),
        ExprKind::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        ExprKind::Str(s) => escape_str(s),
        ExprKind::Template(parts) => {
            let mut out = String::from("`");
            for p in parts {
                match p {
                    TemplatePart::Literal(l) => {
                        for ch in l.chars() {
                            match ch {
                                '`' => out.push_str("\\`"),
                                '\\' => out.push_str("\\\\"),
                                '$' => out.push_str("\\$"),
                                c => out.push(c),
                            }
                        }
                    }
                    TemplatePart::Expr(e) if ctx.shown_parts.contains(&e.span) => {
                        out.push_str("${__ae_text(");
                        out.push_str(&emit_expr(e, ctx));
                        out.push_str(")}");
                    }
                    TemplatePart::Expr(e) => {
                        out.push_str("${");
                        out.push_str(&emit_expr(e, ctx));
                        out.push('}');
                    }
                }
            }
            out.push('`');
            out
        }
        ExprKind::Ident(name) => {
            if ctx.state_vars.contains(name) && ctx.state_setter_mode == StateMode::SyncState {
                format!("{}.{}", ctx.state_prefix, name)
            } else if ctx.derived_vars.contains(name)
                && ctx.state_setter_mode == StateMode::SyncState
            {
                format!("derived_{}()", name)
            } else if name == "none" {
                // Bare `none` is the Option sentinel (same value as `None` / `none()`).
                "None".to_string()
            } else {
                name.clone()
            }
        }
        ExprKind::Bind(name) => name.clone(),
        ExprKind::List(items) => {
            let inner: Vec<String> = items.iter().map(|i| emit_expr(i, ctx)).collect();
            format!("[{}]", inner.join(", "))
        }
        ExprKind::Map(entries) => {
            let pairs: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("[{}]: {}", emit_expr(k, ctx), emit_expr(v, ctx)))
                .collect();
            format!("({{ {} }})", pairs.join(", "))
        }
        ExprKind::Unary { op, expr } => {
            let op_str = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
            };
            format!("({}{})", op_str, emit_expr(expr, ctx))
        }
        ExprKind::Binary { left, op, right } => {
            let side = |side: &Expr| {
                let code = emit_expr(side, ctx);
                if *op == BinaryOp::Add && ctx.shown_parts.contains(&side.span) {
                    format!("__ae_text({code})")
                } else {
                    code
                }
            };
            let (l, mut r) = (side(left), side(right));
            // A whole number has no -0, but `0 * -1` leaves one in JavaScript and dividing
            // by it changes the sign of Infinity. `-0 + 0` is 0.
            if *op == BinaryOp::Div
                && !matches!(&right.kind, ExprKind::Int(n) if *n != 0)
                && !matches!(&right.kind, ExprKind::Float(n) if *n != 0.0)
            {
                r = format!("({r} + 0)");
            }
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                // Only a written number is known not to be 0.
                BinaryOp::Mod if !matches!(right.kind, ExprKind::Int(n) if n != 0) => {
                    return format!("__ae_rem({l}, {r})");
                }
                BinaryOp::Mod => "%",
                BinaryOp::Eq => return format!("__ae_eq({}, {})", l, r),
                BinaryOp::Neq => return format!("(!__ae_eq({}, {}))", l, r),
                BinaryOp::Lt => "<",
                BinaryOp::LtEq => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::GtEq => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::Range => {
                    return format!("__ae_range({}, {}, false)", l, r);
                }
                BinaryOp::RangeInclusive => {
                    return format!("__ae_range({}, {}, true)", l, r);
                }
            };
            format!("({} {} {})", l, op_str, r)
        }
        ExprKind::Field { object, field } => {
            let value = emit_expr(object, ctx);
            // Float literals such as 4.0 also render as integer tokens in JS.
            if matches!(object.kind, ExprKind::Int(_) | ExprKind::Float(_)) {
                format!("({value}).{field}")
            } else {
                format!("{value}.{field}")
            }
        }
        ExprKind::Index { object, index } => {
            format!(
                "__ae_item({}, {})",
                emit_expr(object, ctx),
                emit_expr(index, ctx)
            )
        }
        ExprKind::Try(inner) => {
            format!("__ae_try({})", emit_expr(inner, ctx))
        }
        ExprKind::Lambda { params, body } => {
            let mut inner_ctx = ctx.clone();
            if inner_ctx.state_prefix == "snap" {
                inner_ctx.state_prefix = "state".to_string();
            }
            for p in params {
                inner_ctx.state_vars.remove(p);
                inner_ctx.derived_vars.remove(p);
            }
            let is_async = expr_contains_async_call(body, ctx);
            let prefix = if is_async { "async " } else { "" };
            if ctx.local_calls.contains_key(&expr.span) && expr_contains_try(body) {
                let code = match &body.kind {
                    ExprKind::Block(block) => emit_block_body(block, &inner_ctx, true, "    "),
                    _ => format!("    return {};\n", emit_expr(body, &inner_ctx)),
                };
                return format!(
                    "{prefix}({}) => {{\n  try {{\n{code}  }} catch (__e) {{\n    if (__e && __e.__aeBail === true) return __e.v;\n    throw __e;\n  }}\n}}",
                    params.join(", ")
                );
            }
            match &body.kind {
                ExprKind::Block(blk) => {
                    format!(
                        "{}({}) => {{\n{}}}",
                        prefix,
                        params.join(", "),
                        emit_block_body(blk, &inner_ctx, true, "  ")
                    )
                }
                _ => {
                    format!(
                        "{}({}) => ({})",
                        prefix,
                        params.join(", "),
                        emit_expr(body, &inner_ctx)
                    )
                }
            }
        }
        ExprKind::Block(blk) => {
            let is_async = block_contains_async_call(blk, ctx);
            let aw = if is_async {
                "await (async () => {\n"
            } else {
                "(() => {\n"
            };
            format!("{}{}}})()", aw, emit_block_body(blk, ctx, true, "  "))
        }
        ExprKind::Optimistic(blk) => {
            let is_async = block_contains_async_call(blk, ctx);
            let aw = if is_async {
                "await (async () => {\n"
            } else {
                "(() => {\n"
            };
            let inner = emit_block_body(blk, ctx, true, "      ");
            // '?' unwinds with __aeBail. Restore before propagating it to the
            // enclosing function, as well as on an explicit Err or exception.
            format!(
                r#"{aw}  const __aeSnap = typeof __ae_snapshotState === "function" ? __ae_snapshotState() : null;
  let __aeCommit = false;
  try {{
    const __aeOptRes = {aw}{inner}    }})();
    __aeCommit = __aeOptRes?._tag !== "Err" && __aeOptRes?._tag !== "None";
    return __aeOptRes;
  }} finally {{
    if (!__aeCommit && __aeSnap && typeof __ae_restoreState === "function") __ae_restoreState(__aeSnap);
  }}
}})()"#
            )
        }
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            let is_async = expr_contains_async_call(cond, ctx)
                || block_contains_async_call(then_block, ctx)
                || else_block
                    .as_ref()
                    .is_some_and(|b| block_contains_async_call(b, ctx));
            let head = if is_async {
                "await (async () => { if ("
            } else {
                "(() => { if ("
            };
            let mut out = format!(
                "{}{}) {{\n{}}}",
                head,
                emit_expr(cond, ctx),
                emit_block_body(then_block, ctx, true, "  ")
            );
            if let Some(eb) = else_block {
                out.push_str(&format!(
                    " else {{\n{}}}",
                    emit_block_body(eb, ctx, true, "  ")
                ));
            }
            out.push_str(" })()");
            out
        }
        ExprKind::Match { subject, arms } => {
            let is_async = expr_contains_async_call(subject, ctx)
                || arms.iter().any(|a| expr_contains_async_call(&a.body, ctx));
            let head = if is_async {
                "await (async () => {\n"
            } else {
                "(() => {\n"
            };
            let mut out = String::from(head);
            out.push_str(&format!("  const __m = {};\n", emit_expr(subject, ctx)));
            for (idx, arm) in arms.iter().enumerate() {
                let kw = if idx == 0 { "if" } else { "else if" };
                let (cond, binding_stmt, bound_var) = pattern_match_parts(&arm.pattern, "__m", ctx);

                let mut arm_ctx = ctx.clone();
                if let Some(bv) = bound_var {
                    arm_ctx.state_vars.remove(&bv);
                    arm_ctx.derived_vars.remove(&bv);
                }

                let body_js = match &arm.body.kind {
                    ExprKind::Block(blk) => emit_block_body(blk, &arm_ctx, true, "    "),
                    _ => format!("    return {};\n", emit_expr(&arm.body, &arm_ctx)),
                };
                out.push_str(&format!(
                    "  {} ({}) {{\n    {}\n{}  }}\n",
                    kw, cond, binding_stmt, body_js
                ));
            }
            if !arms.is_empty() {
                out.push_str("  else { throw new Error(\"Non-exhaustive match\"); }\n");
            }
            out.push_str("})()");
            out
        }
        ExprKind::Call { callee, args } => {
            if args.is_empty() && matches!(&callee.kind, ExprKind::Ident(n) if n == "none") {
                return "None".to_string();
            }
            // Parenthesize arrow functions before applying their arguments.
            if matches!(callee.kind, ExprKind::Lambda { .. })
                || ctx.binding_calls.contains(&callee.span)
            {
                let values = args
                    .iter()
                    .map(|arg| emit_expr(&arg.value, ctx))
                    .collect::<Vec<_>>()
                    .join(", ");
                let call = format!("({})({values})", emit_expr(callee, ctx));
                return if call_is_async(callee, ctx) {
                    format!("(await {call})")
                } else {
                    call
                };
            }
            if let Some(op) = ctx.task_ops.get(&callee.span) {
                let values = args
                    .iter()
                    .map(|arg| emit_expr(&arg.value, ctx))
                    .collect::<Vec<_>>()
                    .join(", ");
                match op {
                    TaskOp::Channel => return format!("__ae$channel({values})"),
                    TaskOp::Spawn => return format!("__ae$spawn(__ae$children, {values})"),
                    TaskOp::Select if args.len() == 1 => {
                        return format!(
                            "(await __ae$select({values}, {}))",
                            crate::tasks::DEFAULT_TIMEOUT_MS
                        )
                    }
                    TaskOp::Select => return format!("(await __ae$select({values}))"),
                    _ => {
                        if let ExprKind::Field { object, field } = &callee.kind {
                            let call = format!("({}).{field}({values})", emit_expr(object, ctx));
                            return if op.is_async() {
                                format!("(await {call})")
                            } else {
                                call
                            };
                        }
                    }
                }
            }
            if ctx.task_calls.contains(&callee.span) {
                if let ExprKind::Field { field, .. } = &callee.kind {
                    if crate::tasks::pool(field) && args.len() == 4 {
                        let values = args
                            .iter()
                            .map(|arg| emit_expr(&arg.value, ctx))
                            .collect::<Vec<_>>()
                            .join(", ");
                        return format!("(await __ae_parallel(\"{field}\", {values}))");
                    }
                    if let (true, [items, apply]) = (crate::tasks::pool(field), args.as_slice()) {
                        return format!(
                            "(await __ae_parallel(\"{field}\", {}, {}, {}, {}))",
                            emit_expr(&items.value, ctx),
                            crate::tasks::DEFAULT_ACTIVE,
                            crate::tasks::DEFAULT_TIMEOUT_MS,
                            emit_expr(&apply.value, ctx)
                        );
                    }
                    if let [tasks, deadline @ ..] = args.as_slice() {
                        let timeout = match deadline {
                            [] => crate::tasks::DEFAULT_TIMEOUT_MS.to_string(),
                            [value] => emit_expr(&value.value, ctx),
                            _ => String::new(),
                        };
                        if let (false, ExprKind::List(calls)) =
                            (timeout.is_empty(), &tasks.value.kind)
                        {
                            let children = calls
                                .iter()
                                .map(|call| match call.kind {
                                    ExprKind::Lambda { .. } | ExprKind::Ident(_) => {
                                        emit_expr(call, ctx)
                                    }
                                    _ => format!("async () => ({})", emit_expr(call, ctx)),
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            return format!(
                                "(await __ae_parallel(\"{field}\", [{children}], {}, {}))",
                                crate::tasks::MAX_ACTIVE,
                                timeout
                            );
                        }
                    }
                }
            }
            // Static or instance `impl` method calls (`Type.method(...)` or `value.method(...)`)
            if let Some((mangled, has_self)) = ctx.impl_calls.get(&callee.span).cloned() {
                let mut combined_args: Vec<CallArg> = Vec::with_capacity(args.len() + 1);
                if has_self {
                    if let ExprKind::Field { object, .. } = &callee.kind {
                        combined_args.push(CallArg {
                            name: None,
                            name_span: None,
                            value: (**object).clone(),
                            span: object.span,
                        });
                    }
                }
                combined_args.extend(args.iter().cloned());
                let params = ctx.fn_params.get(&mangled).map(|v| v.as_slice());
                let call = emit_call_ordered(&mangled, params, &combined_args, ctx);
                return if ctx.fn_is_async(&mangled) {
                    format!("(await {call})")
                } else {
                    call
                };
            }
            // Helper methods on Result/Option/List/String/Map (skip capability namespaces)
            if let ExprKind::Field { object, field } = &callee.kind {
                let is_ns = object.module_name(&ctx.local_receivers).is_some_and(|n| {
                    matches!(
                        n.as_str(),
                        "db" | "env"
                            | "net"
                            | "storage"
                            | "auth"
                            | "ui"
                            | "json"
                            | "fs"
                            | "time"
                            | "device"
                            | "log"
                            | "rand"
                            | "http"
                    ) || ctx.enums.contains_key(n)
                        || ctx.services.contains(n)
                });
                let obj_js = emit_expr(object, ctx);
                if !is_ns {
                    match field.as_str() {
                        "is_ok" if args.is_empty() => return format!("__ae_is_ok({})", obj_js),
                        "is_err" if args.is_empty() => return format!("__ae_is_err({})", obj_js),
                        "is_some" if args.is_empty() => return format!("__ae_is_some({})", obj_js),
                        "is_none" if args.is_empty() => return format!("__ae_is_none({})", obj_js),
                        "unwrap" if args.is_empty() => return format!("__ae_unwrap({})", obj_js),
                        "unwrap_or" if args.len() == 1 => {
                            return format!(
                                "__ae_unwrap_or({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "ok_or" if args.len() == 1 => {
                            return format!(
                                "__ae_ok_or({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "len" if args.is_empty() => return format!("__ae_len({})", obj_js),
                        "is_empty" if args.is_empty() => {
                            return format!("__ae_is_empty({})", obj_js)
                        }
                        "first" if args.is_empty() => return format!("__ae_first({})", obj_js),
                        "last" if args.is_empty() => return format!("__ae_last({})", obj_js),
                        "includes" | "contains" if args.len() == 1 => {
                            return format!(
                                "__ae_includes({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "starts_with" if args.len() == 1 => {
                            return format!(
                                "String({}).startsWith({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "ends_with" if args.len() == 1 => {
                            return format!(
                                "String({}).endsWith({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "to_lower" if args.is_empty() => {
                            return format!("String({}).toLowerCase()", obj_js);
                        }
                        "to_upper" if args.is_empty() => {
                            return format!("String({}).toUpperCase()", obj_js);
                        }
                        "to_string" if args.is_empty() => {
                            return format!("__ae_to_string({})", obj_js);
                        }
                        "replace" | "replace_all" if args.len() == 2 => {
                            return format!(
                                "String({}).replaceAll({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx),
                                emit_expr(&args[1].value, ctx)
                            );
                        }
                        "pad_start" if args.len() == 1 || args.len() == 2 => {
                            let fill = args
                                .get(1)
                                .map(|a| format!(", {}", emit_expr(&a.value, ctx)))
                                .unwrap_or_default();
                            return format!(
                                "String({}).padStart({}{})",
                                obj_js,
                                emit_expr(&args[0].value, ctx),
                                fill
                            );
                        }
                        "pad_end" if args.len() == 1 || args.len() == 2 => {
                            let fill = args
                                .get(1)
                                .map(|a| format!(", {}", emit_expr(&a.value, ctx)))
                                .unwrap_or_default();
                            return format!(
                                "String({}).padEnd({}{})",
                                obj_js,
                                emit_expr(&args[0].value, ctx),
                                fill
                            );
                        }
                        "index_of" if args.len() == 1 => {
                            return format!(
                                "__ae_index_of({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "char_at" if args.len() == 1 => {
                            return format!(
                                "String({}).charAt({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "find_index" if args.len() == 1 => {
                            return format!(
                                "({}).findIndex({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "for_each" if args.len() == 1 => {
                            return format!(
                                "({}).forEach({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "appended" if args.len() == 1 => {
                            return format!(
                                "[...({}), {}]",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "to_fixed" if args.len() <= 1 => {
                            let digits = args
                                .first()
                                .map(|a| emit_expr(&a.value, ctx))
                                .unwrap_or_default();
                            return format!("Number({}).toFixed({})", obj_js, digits);
                        }
                        "any" if args.len() == 1 => {
                            return format!(
                                "({}).some({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "all" if args.len() == 1 => {
                            return format!(
                                "({}).every({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "take" if args.len() == 1 => {
                            return format!(
                                "({}).slice(0, {})",
                                obj_js,
                                count(&args[0].value, ctx)
                            );
                        }
                        "skip" if args.len() == 1 => {
                            return format!("({}).slice({})", obj_js, count(&args[0].value, ctx));
                        }
                        "reverse" if args.is_empty() => {
                            return format!("[...({})].reverse()", obj_js);
                        }
                        "get" if args.len() == 1 => {
                            return format!(
                                "__ae_map_get({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "has" if args.len() == 1 => {
                            return format!(
                                "__ae_map_has({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "keys" if args.is_empty() => {
                            return format!("Object.keys({})", obj_js);
                        }
                        "values" if args.is_empty() => {
                            return format!("Object.values({})", obj_js);
                        }
                        "set" if args.len() == 2 => {
                            return format!(
                                "__ae_map_set({}, {}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx),
                                emit_expr(&args[1].value, ctx)
                            );
                        }
                        "remove" if args.len() == 1 => {
                            return format!(
                                "__ae_map_remove({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "find" if args.len() == 1 => {
                            return format!(
                                "__ae_find({}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "reduce" if args.len() == 2 => {
                            return format!(
                                "__ae_reduce({}, {}, {})",
                                obj_js,
                                emit_expr(&args[0].value, ctx),
                                emit_expr(&args[1].value, ctx)
                            );
                        }
                        "flat_map" if args.len() == 1 => {
                            return format!(
                                "({}).flatMap({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "sum" if args.is_empty() => {
                            return format!("__ae_sum({})", obj_js);
                        }
                        "unique" if args.is_empty() => {
                            return format!("__ae_unique({})", obj_js);
                        }
                        "parse_int" if args.is_empty() => {
                            return format!("__ae_parse_int({})", obj_js);
                        }
                        "parse_float" if args.is_empty() => {
                            return format!("__ae_parse_float({})", obj_js);
                        }
                        "chars" if args.is_empty() => {
                            return format!("Array.from(String({}))", obj_js);
                        }
                        // A count below zero is 0, as in `take`.
                        "repeat"
                            if args.len() == 1
                                && !matches!(args[0].value.kind, ExprKind::Int(0..)) =>
                        {
                            let count = emit_expr(&args[0].value, ctx);
                            return format!("({obj_js}).repeat(Math.max(0, {count}))");
                        }
                        "sorted" if args.is_empty() => {
                            return format!(
                                "[...({obj_js})].sort((a, b) => a < b ? -1 : a > b ? 1 : 0)"
                            );
                        }
                        "sorted" if args.len() == 1 => {
                            return format!(
                                "[...({})].sort({})",
                                obj_js,
                                emit_expr(&args[0].value, ctx)
                            );
                        }
                        "with" => {
                            let mut pairs = Vec::new();
                            for arg in args {
                                if let Some(name) = &arg.name {
                                    pairs.push(format!("{}: {}", name, emit_expr(&arg.value, ctx)));
                                }
                            }
                            let update = format!("{{ ...({}), {} }}", obj_js, pairs.join(", "));
                            return if let Some(model) = ctx.model_updates.get(&expr.span) {
                                format!("{model}({update})")
                            } else {
                                format!("({update})")
                            };
                        }
                        _ => {}
                    }
                }

                // Capability namespaces, service calls and async intrinsics
                if let Some(root) = object.module_name(&ctx.local_receivers) {
                    if ctx.postgres && matches!(root.as_str(), "db" | "queue") {
                        let values = if matches!(
                            field.as_str(),
                            "where" | "first" | "count" | "search" | "patch" | "delete_where"
                        ) {
                            emit_positional_then_options(args, ctx)
                        } else {
                            args.iter()
                                .map(|a| emit_expr(&a.value, ctx))
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        return format!("(await {root}.{field}({values}))");
                    }
                    if ctx.clipboard_calls.contains(&callee.span)
                        || (root == "time" && field == "wait")
                    {
                        let rendered_args: Vec<String> =
                            args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
                        return format!("(await {root}.{field}({}))", rendered_args.join(", "));
                    }
                    if root == "net" && (field == "get" || field == "post" || field == "dns") {
                        return format!(
                            "(await net.{}({}))",
                            field,
                            emit_positional_then_options(args, ctx)
                        );
                    }
                    if root == "realtime" && (field == "publish" || field == "presence") {
                        let rendered_args: Vec<String> =
                            args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
                        return format!("(await realtime.{}({}))", field, rendered_args.join(", "));
                    }
                    if root == "ai"
                        && (field == "complete" || field == "stream" || field == "embed")
                    {
                        return format!(
                            "(await ai.{}({}))",
                            field,
                            emit_positional_then_options(args, ctx)
                        );
                    }
                    if root == "queue" && field == "drain" {
                        return "(await queue.drain())".to_string();
                    }
                    if root == "email" && field == "send" {
                        return format!(
                            "(await email.send({}))",
                            emit_positional_then_options(args, ctx)
                        );
                    }
                    if root == "crypto" {
                        let rendered_args: Vec<String> =
                            args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
                        return format!("__ae_crypto.{}({})", field, rendered_args.join(", "));
                    }
                    if root == "ai" && field == "extract" {
                        let pos: Vec<&CallArg> = args.iter().filter(|a| a.name.is_none()).collect();
                        let named: Vec<String> = args
                            .iter()
                            .filter_map(|a| {
                                a.name
                                    .as_ref()
                                    .map(|k| format!("{}: {}", k, emit_expr(&a.value, ctx)))
                            })
                            .collect();
                        let model_name = match pos.first().map(|a| &a.value.kind) {
                            Some(ExprKind::Str(name)) if ctx.models.contains_key(name) => name,
                            _ => return r#"err("ai.extract requires a declared model")"#.into(),
                        };
                        let schema_json = ctx
                            .model_schemas
                            .document(model_name)
                            .expect("validated extraction model")
                            .to_compact();
                        let prompt_js = pos
                            .get(1)
                            .map(|a| emit_expr(&a.value, ctx))
                            .unwrap_or_else(|| "\"\"".to_string());
                        let opts_js = if named.is_empty() {
                            "{}".to_string()
                        } else {
                            format!("{{ {} }}", named.join(", "))
                        };
                        return format!(
                            "(await ai.extract(__ae_decode_{}, {}, {}, {}, {}))",
                            model_name,
                            escape_str(model_name),
                            escape_str(&schema_json),
                            prompt_js,
                            opts_js
                        );
                    }
                    if root == "db"
                        && matches!(
                            field.as_str(),
                            "where" | "first" | "count" | "search" | "patch" | "delete_where"
                        )
                    {
                        return format!(
                            "db.{}({})",
                            field,
                            emit_positional_then_options(args, ctx)
                        );
                    }
                    if root == "json" && field == "encode" && args.len() == 1 {
                        return format!("JSON.stringify({})", emit_expr(&args[0].value, ctx));
                    }
                    if root == "json" && field == "decode" && args.len() == 2 {
                        let dec = match &args[0].value.kind {
                            ExprKind::Str(name)
                                if ctx.models.contains_key(name)
                                    || ctx.enums.contains_key(name) =>
                            {
                                format!("__ae_decode_{}", name)
                            }
                            _ => "__ae_dec_any".to_string(),
                        };
                        return format!(
                            "__ae_json_decode({}, {})",
                            dec,
                            emit_expr(&args[1].value, ctx)
                        );
                    }
                    if ctx.services.contains(root) {
                        let key = format!("{}.{}", root, field);
                        let call = emit_call_ordered(
                            &format!("{}.{}", root, field),
                            ctx.method_params.get(&key).map(|v| v.as_slice()),
                            args,
                            ctx,
                        );
                        return if ctx.service_call_is_async(root, field) {
                            format!("(await {})", call)
                        } else {
                            call
                        };
                    }
                }
                // Async nested device.<cap>.<method>() calls
                if let ExprKind::Field {
                    object: inner_obj,
                    field: cap,
                } = &object.kind
                {
                    if let Some(root) = inner_obj.module_name(&ctx.local_receivers) {
                        if root == "device"
                            && matches!(
                                (cap.as_str(), field.as_str()),
                                ("camera", "capture")
                                    | ("gps", "current")
                                    | ("biometrics", "authenticate")
                                    | ("push", "request_permission")
                            )
                        {
                            let rendered_args: Vec<String> =
                                args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
                            return format!(
                                "(await device.{}.{}({}))",
                                cap,
                                field,
                                rendered_args.join(", ")
                            );
                        }
                    }
                }
            }

            // Model constructor with named or positional args
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(fields) = ctx.models.get(name) {
                    let mut pairs = Vec::new();
                    for (idx, arg) in args.iter().enumerate() {
                        let key = match &arg.name {
                            Some(n) => n.clone(),
                            None => fields
                                .get(idx)
                                .cloned()
                                .unwrap_or_else(|| format!("_{}", idx)),
                        };
                        pairs.push(format!("{}: {}", key, emit_expr(&arg.value, ctx)));
                    }
                    return format!("{}({{ {} }})", name, pairs.join(", "));
                }
                // Top-level fn / extern fn / view method: reorder named args, await when async
                let original = ctx.callback_aliases.get(&callee.span).unwrap_or(name);
                let params = ctx.callee_params(original);
                let call = emit_call_ordered(name, params.as_deref(), args, ctx);
                return if call_is_async(callee, ctx) {
                    format!("(await {})", call)
                } else {
                    call
                };
            }

            let rendered_args: Vec<String> =
                args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
            format!("{}({})", emit_expr(callee, ctx), rendered_args.join(", "))
        }
    }
}

/// `f(a, b, opt: x, other: y)` -> `a, b, { opt: x, other: y }` (named args become one options /
/// filter object). Used by `net.get`/`net.post` options and `db.where`/`db.first`/`db.count` filters.
fn emit_positional_then_options(args: &[CallArg], ctx: &EmitCtx) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut named: Vec<String> = Vec::new();
    for arg in args {
        match &arg.name {
            Some(n) => named.push(format!("{}: {}", n, emit_expr(&arg.value, ctx))),
            None => parts.push(emit_expr(&arg.value, ctx)),
        }
    }
    if !named.is_empty() {
        parts.push(format!("{{ {} }}", named.join(", ")));
    }
    parts.join(", ")
}

fn expr_is_trivially_pure(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Ident(_)
    )
}

/// Emits `callee(args...)`, placing named arguments into their declared parameter slots so
/// `sub(b: 1, a: 10)` calls `sub(10, 1)`. Source evaluation order is preserved when reordering
/// would move an argument with possible side effects.
fn emit_call_ordered(
    callee_js: &str,
    params: Option<&[String]>,
    args: &[CallArg],
    ctx: &EmitCtx,
) -> String {
    let rendered: Vec<String> = args.iter().map(|a| emit_expr(&a.value, ctx)).collect();
    let has_named = args.iter().any(|a| a.name.is_some());
    let Some(params) = params.filter(|_| has_named) else {
        return format!("{}({})", callee_js, rendered.join(", "));
    };

    let mut slots: Vec<Option<usize>> = vec![None; params.len().max(args.len())];
    let mut overflow: Vec<usize> = Vec::new();
    for (idx, arg) in args.iter().enumerate() {
        let slot = match &arg.name {
            Some(n) => params.iter().position(|p| p == n),
            None => Some(idx),
        };
        match slot {
            Some(sl) if sl < slots.len() && slots[sl].is_none() => slots[sl] = Some(idx),
            _ => overflow.push(idx),
        }
    }
    let mut order: Vec<Option<usize>> = slots;
    while matches!(order.last(), Some(None)) {
        order.pop();
    }
    order.extend(overflow.into_iter().map(Some));

    let identity =
        order.len() == args.len() && order.iter().enumerate().all(|(i, s)| *s == Some(i));
    if identity {
        return format!("{}({})", callee_js, rendered.join(", "));
    }
    if args.iter().all(|a| expr_is_trivially_pure(&a.value)) {
        let ordered: Vec<String> = order
            .iter()
            .map(|s| match s {
                Some(i) => rendered[*i].clone(),
                None => "undefined".to_string(),
            })
            .collect();
        return format!("{}({})", callee_js, ordered.join(", "));
    }
    // Evaluate in source order, then pass in parameter order.
    let temps: Vec<String> = (0..args.len()).map(|i| format!("__a{}", i)).collect();
    let ordered: Vec<String> = order
        .iter()
        .map(|s| match s {
            Some(i) => temps[*i].clone(),
            None => "undefined".to_string(),
        })
        .collect();
    format!(
        "(({}) => {}({}))({})",
        temps.join(", "),
        callee_js,
        ordered.join(", "),
        rendered.join(", ")
    )
}

/// Does calling `callee` produce a promise that generated code awaits?
pub fn call_is_async(callee: &Expr, ctx: &EmitCtx) -> bool {
    if let Some(op) = ctx.task_ops.get(&callee.span) {
        return op.is_async();
    }
    if ctx.local_is_async(callee.span, ctx.async_service_calls) {
        return true;
    }
    if ctx.binding_calls.contains(&callee.span) {
        return false;
    }
    if let Some((mangled, _)) = ctx.impl_calls.get(&callee.span) {
        return ctx.fn_is_async(mangled);
    }
    match &callee.kind {
        ExprKind::Field { object, field } => {
            if let Some(root) = object.module_name(&ctx.local_receivers) {
                if ctx.postgres && matches!(root.as_str(), "db" | "queue") {
                    return true;
                }
                if root == "parallel" && ctx.task_calls.contains(&callee.span) {
                    return true;
                }
                if ctx.clipboard_calls.contains(&callee.span) || (root == "time" && field == "wait")
                {
                    return true;
                }
                if root == "net" && (field == "get" || field == "post" || field == "dns") {
                    return true;
                }
                if root == "realtime" && (field == "publish" || field == "presence") {
                    return true;
                }
                if root == "ai"
                    && matches!(field.as_str(), "complete" | "stream" | "extract" | "embed")
                {
                    return true;
                }
                if root == "queue" && field == "drain" {
                    return true;
                }
                if root == "email" && field == "send" {
                    return true;
                }
                if ctx.services.contains(root) {
                    return ctx.service_call_is_async(root, field);
                }
            }
            if let ExprKind::Field {
                object: inner_obj,
                field: cap,
            } = &object.kind
            {
                if let Some(root) = inner_obj.module_name(&ctx.local_receivers) {
                    if root == "device"
                        && matches!(
                            (cap.as_str(), field.as_str()),
                            ("camera", "capture")
                                | ("gps", "current")
                                | ("biometrics", "authenticate")
                                | ("push", "request_permission")
                        )
                    {
                        return true;
                    }
                }
            }
            false
        }
        ExprKind::Ident(name) => {
            !ctx.models.contains_key(name)
                && ctx.fn_is_async(ctx.callback_aliases.get(&callee.span).unwrap_or(name))
        }
        _ => false,
    }
}

/// True when the function body (or its `requires` clauses) contains an awaited call.
pub fn fn_contains_async_call(f: &FnDecl, ctx: &EmitCtx) -> bool {
    f.requires.iter().any(|r| expr_contains_async_call(r, ctx))
        || block_contains_async_call(&f.body, ctx)
}

pub fn block_contains_async_call(block: &Block, ctx: &EmitCtx) -> bool {
    block.stmts.iter().any(|s| match s {
        Stmt::Let { value, .. } => expr_contains_async_call(value, ctx),
        Stmt::Assign { target, value, .. } => {
            expr_contains_async_call(target, ctx) || expr_contains_async_call(value, ctx)
        }
        Stmt::Return { value, .. } => value
            .as_ref()
            .is_some_and(|v| expr_contains_async_call(v, ctx)),
        Stmt::Assert { cond, message, .. } => {
            expr_contains_async_call(cond, ctx)
                || message
                    .as_ref()
                    .is_some_and(|m| expr_contains_async_call(m, ctx))
        }
        Stmt::For { iter, body, .. } => {
            expr_contains_async_call(iter, ctx) || block_contains_async_call(body, ctx)
        }
        Stmt::While { cond, body, .. } => {
            expr_contains_async_call(cond, ctx) || block_contains_async_call(body, ctx)
        }
        Stmt::Break(_) | Stmt::Continue(_) => false,
        Stmt::Expr(e) => expr_contains_async_call(e, ctx),
    })
}

pub fn expr_contains_async_call(expr: &Expr, ctx: &EmitCtx) -> bool {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            if call_is_async(callee, ctx) {
                return true;
            }
            expr_contains_async_call(callee, ctx)
                || args.iter().any(|a| expr_contains_async_call(&a.value, ctx))
        }
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) => expr_contains_async_call(expr, ctx),
        ExprKind::Binary { left, right, .. } => {
            expr_contains_async_call(left, ctx) || expr_contains_async_call(right, ctx)
        }
        ExprKind::Field { object, .. } => expr_contains_async_call(object, ctx),
        ExprKind::Index { object, index } => {
            expr_contains_async_call(object, ctx) || expr_contains_async_call(index, ctx)
        }
        ExprKind::List(items) => items.iter().any(|i| expr_contains_async_call(i, ctx)),
        ExprKind::Map(entries) => entries
            .iter()
            .any(|(k, v)| expr_contains_async_call(k, ctx) || expr_contains_async_call(v, ctx)),
        ExprKind::Block(blk) | ExprKind::Optimistic(blk) => block_contains_async_call(blk, ctx),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_contains_async_call(cond, ctx)
                || block_contains_async_call(then_block, ctx)
                || else_block
                    .as_ref()
                    .is_some_and(|b| block_contains_async_call(b, ctx))
        }
        ExprKind::Match { subject, arms } => {
            expr_contains_async_call(subject, ctx)
                || arms.iter().any(|a| expr_contains_async_call(&a.body, ctx))
        }
        ExprKind::Template(parts) => parts.iter().any(|p| match p {
            TemplatePart::Expr(e) => expr_contains_async_call(e, ctx),
            TemplatePart::Literal(_) => false,
        }),
        ExprKind::Lambda { .. }
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Ident(_)
        | ExprKind::Bind(_) => false,
    }
}

pub fn block_contains_try(block: &Block) -> bool {
    block.stmts.iter().any(|s| match s {
        Stmt::Let { value, .. } => expr_contains_try(value),
        Stmt::Assign { target, value, .. } => expr_contains_try(target) || expr_contains_try(value),
        Stmt::Return { value, .. } => value.as_ref().is_some_and(expr_contains_try),
        Stmt::Assert { cond, message, .. } => {
            expr_contains_try(cond) || message.as_ref().is_some_and(expr_contains_try)
        }
        Stmt::For { iter, body, .. } => expr_contains_try(iter) || block_contains_try(body),
        Stmt::While { cond, body, .. } => expr_contains_try(cond) || block_contains_try(body),
        Stmt::Break(_) | Stmt::Continue(_) => false,
        Stmt::Expr(e) => expr_contains_try(e),
    })
}

pub fn expr_contains_try(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Try(_) => true,
        ExprKind::Call { callee, args } => {
            expr_contains_try(callee) || args.iter().any(|a| expr_contains_try(&a.value))
        }
        ExprKind::Unary { expr, .. } => expr_contains_try(expr),
        ExprKind::Binary { left, right, .. } => expr_contains_try(left) || expr_contains_try(right),
        ExprKind::Field { object, .. } => expr_contains_try(object),
        ExprKind::Index { object, index } => expr_contains_try(object) || expr_contains_try(index),
        ExprKind::List(items) => items.iter().any(expr_contains_try),
        ExprKind::Map(entries) => entries
            .iter()
            .any(|(k, v)| expr_contains_try(k) || expr_contains_try(v)),
        ExprKind::Block(blk) | ExprKind::Optimistic(blk) => block_contains_try(blk),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_contains_try(cond)
                || block_contains_try(then_block)
                || else_block.as_ref().is_some_and(block_contains_try)
        }
        ExprKind::Match { subject, arms } => {
            expr_contains_try(subject) || arms.iter().any(|a| expr_contains_try(&a.body))
        }
        ExprKind::Template(parts) => parts.iter().any(|p| match p {
            TemplatePart::Expr(e) => expr_contains_try(e),
            TemplatePart::Literal(_) => false,
        }),
        ExprKind::Lambda { .. }
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Ident(_)
        | ExprKind::Bind(_) => false,
    }
}
