// Shared by the Node/Bun server and the web-standard Edge handler.
function __ae_parseScalar(raw, kind, name) {
  if (raw == null) throw new Error(`missing required parameter '${name}'`);
  const s = String(raw);
  if (kind === "Int") {
    const n = Number(s);
    if (!/^-?\d+$/.test(s.trim()) || !Number.isSafeInteger(n)) {
      throw new Error(`parameter '${name}' must be a safe integer`);
    }
    return n;
  }
  if (kind === "Float") {
    const n = Number(s);
    if (!s.trim() || !Number.isFinite(n)) throw new Error(`parameter '${name}' must be a number`);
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
  const out = {};
  for (const k of keys) out[k] = __ae_restJson(value[k]);
  return out;
}

function __ae_httpResponse(route, result) {
  if (route.returnsResult && result?._tag === "Err") {
    const error = String(result.error || "Request failed");
    const status = /not found|no encontrad/i.test(error) ? 404
      : /unauthorized|no autorizado/i.test(error) ? 401
      : /forbidden|denegado/i.test(error) ? 403 : 400;
    return {status, payload: {error}};
  }
  if (route.returnsOption && result?._tag === "None") {
    return {status: 404, payload: {error: "Not found"}};
  }
  const wrapped = (route.returnsResult && result?._tag === "Ok")
    || (route.returnsOption && result?._tag === "Some");
  return {status: 200, payload: __ae_restJson((wrapped ? result.value : result) ?? null)};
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
  if (error?.__aeValidation) return {status: 400, message: error.message};
  if (error?.__aeConflict || error?.code === "23505" ||
      error?.code === "SQLITE_CONSTRAINT_UNIQUE" || error?.code === "SQLITE_CONSTRAINT_PRIMARYKEY" ||
      error?.errcode === 2067 || error?.errcode === 1555 ||
      /^UNIQUE constraint failed:/.test(error?.message || "")) {
    return {status: 409, message: "A record with this unique value already exists"};
  }
  return null;
}
