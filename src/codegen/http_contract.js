// Shared by the Node/Bun server and the web-standard Edge handler.
function __ae_parseScalar(raw, kind, name) {
  if (raw == null) throw new Error(`missing required parameter '${name}'`);
  const s = typeof raw === "string" ? raw : String(raw);
  if (kind === "Int") {
    let start = 0;
    let end = s.length;
    while (start < end && s.charCodeAt(start) <= 32) start++;
    while (end > start && s.charCodeAt(end - 1) <= 32) end--;
    let i = start;
    if (i < end && s.charCodeAt(i) === 45) i++;
    if (i >= end) throw new Error(`parameter '${name}' must be a safe integer`);
    for (; i < end; i++) {
      const c = s.charCodeAt(i);
      if (c < 48 || c > 57) throw new Error(`parameter '${name}' must be a safe integer`);
    }
    const n = Number(start === 0 && end === s.length ? s : s.slice(start, end));
    if (!Number.isSafeInteger(n)) {
      throw new Error(`parameter '${name}' must be a safe integer`);
    }
    return n;
  }
  if (kind === "Float") {
    const trimmed = s.trim();
    const n = Number(trimmed);
    if (!trimmed || !Number.isFinite(n)) throw new Error(`parameter '${name}' must be a number`);
    return n;
  }
  if (kind === "Bool") {
    const l = s.trim().toLowerCase();
    if (l === "true" || l === "1") return true;
    if (l === "false" || l === "0") return false;
    throw new Error(`parameter '${name}' must be a boolean`);
  }
  return s;
}

function __ae_restJson(value) {
  if (value == null || typeof value !== "object") return value;
  if (Array.isArray(value)) return value.map(__ae_restJson);
  const keys = Object.keys(value);
  if (value._tag === "None" && keys.length === 1) return null;
  if (value._tag === "Some" && keys.length === 2 && Object.prototype.hasOwnProperty.call(value, "value")) {
    return __ae_restJson(value.value);
  }
  const redact = typeof __ae_secretKeysFor === "function" ? __ae_secretKeysFor(value) : null;
  const out = {};
  for (const k of keys) {
    if (redact && redact.has(k)) continue;
    out[k] = __ae_restJson(value[k]);
  }
  return out;
}

function __ae_errStatusFromMsg(error) {
  const m = /^([45]\d\d)\s*:\s*(.*)$/.exec(error);
  if (m) return {status: Number(m[1]), error: m[2] || error};
  const status = /not found|no encontrad/i.test(error) ? 404
    : /unauthorized|no autorizado/i.test(error) ? 401
    : /forbidden|denegado/i.test(error) ? 403
    : /conflict/i.test(error) ? 409
    : /too many/i.test(error) ? 429 : 400;
  return {status, error};
}

function __ae_httpResponse(route, result) {
  if (route.returnsResult && result?._tag === "Err") {
    const parsed = __ae_errStatusFromMsg(String(result.error || "Request failed"));
    return {status: parsed.status, payload: {error: parsed.error}};
  }
  if (route.returnsOption && result?._tag === "None") {
    return {status: 404, payload: {error: "Not found"}};
  }
  const wrapped = (route.returnsResult && result?._tag === "Ok")
    || (route.returnsOption && result?._tag === "Some");
  return {status: 200, payload: __ae_restJson((wrapped ? result.value : result) ?? null)};
}

function __ae_json_list(arr, itemFn) {
  if (!Array.isArray(arr)) return "[]";
  const len = arr.length;
  if (len === 0) return "[]";
  let out = "[" + itemFn(arr[0]);
  for (let i = 1; i < len; i++) out += "," + itemFn(arr[i]);
  return out + "]";
}

function __ae_httpResponseJson(route, result) {
  if (route.returnsResult && result?._tag === "Err") {
    const parsed = __ae_errStatusFromMsg(String(result.error || "Request failed"));
    return {status: parsed.status, json: '{"error":' + JSON.stringify(parsed.error) + '}'};
  }
  if (route.returnsOption && result?._tag === "None") {
    return {status: 404, json: '{"error":"Not found"}'};
  }
  const wrapped = (route.returnsResult && result?._tag === "Ok")
    || (route.returnsOption && result?._tag === "Some");
  const val = (wrapped ? result.value : result) ?? null;
  if (route.serialize) return {status: 200, json: route.serialize(val)};
  return {status: 200, json: JSON.stringify(__ae_restJson(val))};
}

// An enum alone in a body may come as it is or under the name of the parameter.
function __ae_enumBody(body, name) {
  const own = (key) => Object.prototype.hasOwnProperty.call(body, key);
  return body && typeof body === "object" && !Array.isArray(body) && !own("_tag") && own(name) ? body[name] : body;
}

function __ae_rpcArguments(meta, body) {
  if (!body || typeof body !== "object" || Array.isArray(body)) {
    throw new Error('body must be a JSON object like { "args": [...] }');
  }
  const args = body.args === undefined ? [] : body.args;
  if (!Array.isArray(args)) throw new Error("'args' must be an array");
  if (!meta) throw new Error("Unknown RPC method");
  if (args.length !== meta.arity) throw new Error(`expected ${meta.arity} argument(s), got ${args.length}`);
  return meta.decode(args);
}

// Return only compiler-authored validation messages. Driver errors may include
// queries or values, which must never be copied into a response.
function __ae_dataFailure(error) {
  if (error?.__aeValidation || error?.__aeImmutable) return {status: 400, message: error.message};
  if (error?.__aeConflict || error?.code === "23505" ||
      error?.code === "ER_DUP_ENTRY" || error?.errno === 1062 ||
      error?.code === 11000 ||
      error?.code === "SQLITE_CONSTRAINT_UNIQUE" || error?.code === "SQLITE_CONSTRAINT_PRIMARYKEY" ||
      error?.errcode === 2067 || error?.errcode === 1555 ||
      /^UNIQUE constraint failed:/.test(error?.message || "")) {
    return {status: 409, message: "A record with this unique value already exists"};
  }
  // A write that points at a missing record, or a delete of one still in use.
  if (error?.code === "23503" || error?.code === "23001" ||
      error?.errno === 1451 || error?.errno === 1452 ||
      error?.code === "SQLITE_CONSTRAINT_FOREIGNKEY" || error?.errcode === 787 ||
      /^FOREIGN KEY constraint failed/.test(error?.message || "")) {
    return {status: 409, message: "A linked record is missing or still in use"};
  }
  return null;
}
