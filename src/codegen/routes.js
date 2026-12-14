// Build once per application. Static routes dispatch in O(1); dynamic routes use a zero-split segment Trie.
const __aeEmptyParams = Object.freeze(Object.create(null));
const __aeEmptyAllowed = Object.freeze([]);

function __ae_normStaticPath(raw) {
  let s = typeof raw === "string" ? raw : String(raw || "/");
  let end = s.length;
  const q = s.indexOf("?");
  if (q !== -1) end = q;
  const h = s.indexOf("#");
  if (h !== -1 && h < end) end = h;
  while (end > 1 && s.charCodeAt(end - 1) === 47) end--;
  return end === s.length ? s : s.slice(0, end);
}

function __ae_routeParts(path) {
  const clean = __ae_normStaticPath(path);
  return clean.length > 1 ? clean.slice(1).split("/") : [];
}

function __ae_makeTrieNode() {
  return { statics: null, param: null, byMethod: null, methods: null, viewRoute: null };
}

function __ae_insertTrie(root, parts, route) {
  let node = root;
  const paramNames = [];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (part.charCodeAt(0) === 58) { // ':'
      paramNames.push(part.slice(1));
      if (!node.param) node.param = { next: __ae_makeTrieNode() };
      node = node.param.next;
    } else {
      if (!node.statics) node.statics = new Map();
      let next = node.statics.get(part);
      if (!next) {
        next = __ae_makeTrieNode();
        node.statics.set(part, next);
      }
      node = next;
    }
  }
  const entry = { route, paramNames };
  if (route.method) {
    if (!node.byMethod) {
      node.byMethod = new Map();
      node.methods = [];
    }
    if (!node.byMethod.has(route.method)) {
      node.byMethod.set(route.method, entry);
      node.methods.push(route.method);
    }
  } else if (!node.viewRoute) {
    node.viewRoute = entry;
  }
}

function __ae_routeTable(routes) {
  const staticByMethod = new Map();
  const staticByPath = new Map();
  const staticAllowed = new Map();
  const trie = __ae_makeTrieNode();
  let hasDynamic = false;
  let fallback = routes[0];
  for (let i = 0; i < routes.length; i++) {
    const route = routes[i];
    const parts = __ae_routeParts(route.path);
    if (!parts.length) fallback = route;
    let isDynamic = false;
    for (let j = 0; j < parts.length; j++) {
      if (parts[j].charCodeAt(0) === 58) { isDynamic = true; break; }
    }
    if (isDynamic) {
      hasDynamic = true;
      __ae_insertTrie(trie, parts, route);
    } else {
      const keyPath = "/" + parts.join("/");
      if (route.method) {
        const mKey = route.method + " " + keyPath;
        if (!staticByMethod.has(mKey)) staticByMethod.set(mKey, route);
        let allowed = staticAllowed.get(keyPath);
        if (!allowed) {
          allowed = [];
          staticAllowed.set(keyPath, allowed);
        }
        if (!allowed.includes(route.method)) allowed.push(route.method);
      } else if (!staticByPath.has(keyPath)) {
        staticByPath.set(keyPath, route);
      }
      __ae_insertTrie(trie, parts, route);
    }
  }
  return { trie, fallback, staticByMethod, staticByPath, staticAllowed, hasDynamic };
}

function __ae_trieWalk(node, clean, pos, len, hasPct, method, vals, allowedOut) {
  if (pos > len) {
    if (method !== null) {
      if (node.byMethod) {
        const hit = node.byMethod.get(method);
        if (hit) return hit;
        if (allowedOut && node.methods) {
          for (let i = 0; i < node.methods.length; i++) {
            const m = node.methods[i];
            if (!allowedOut.includes(m)) allowedOut.push(m);
          }
        }
      }
      return null;
    }
    return node.viewRoute || null;
  }
  let slash = clean.indexOf("/", pos);
  const segEnd = slash === -1 ? len : slash;
  const nextPos = slash === -1 ? len + 1 : slash + 1;
  let seg = clean.slice(pos, segEnd);
  if (hasPct && seg.indexOf("%") !== -1) {
    try { seg = decodeURIComponent(seg); } catch (_) {}
  }
  if (node.statics) {
    const child = node.statics.get(seg);
    if (child) {
      const hit = __ae_trieWalk(child, clean, nextPos, len, hasPct, method, vals, allowedOut);
      if (hit) return hit;
    }
  }
  if (node.param && seg.length > 0) {
    vals.push(seg);
    const hit = __ae_trieWalk(node.param.next, clean, nextPos, len, hasPct, method, vals, allowedOut);
    if (hit) return hit;
    vals.pop();
  }
  return null;
}

function __ae_matchRoute(table, pathname, method = null) {
  const clean = __ae_normStaticPath(pathname);
  const hasPct = clean.indexOf("%") !== -1;
  if (!hasPct) {
    if (method !== null) {
      const exact = table.staticByMethod.get(method + " " + clean);
      if (exact) return { route: exact, params: __aeEmptyParams, allowedMethods: __aeEmptyAllowed };
      if (!table.hasDynamic) {
        return { route: null, params: __aeEmptyParams, allowedMethods: table.staticAllowed.get(clean) || __aeEmptyAllowed };
      }
    } else {
      const exact = table.staticByPath.get(clean);
      if (exact) return { route: exact, params: __aeEmptyParams };
      if (!table.hasDynamic) return table.fallback ? { route: table.fallback, params: __aeEmptyParams } : null;
    }
  }
  const vals = [];
  const len = clean.length;
  const startPos = len > 1 ? 1 : len + 1;
  const hit = __ae_trieWalk(table.trie, clean, startPos, len, hasPct, method, vals, null);
  if (hit) {
    const params = hit.paramNames.length ? Object.create(null) : __aeEmptyParams;
    for (let i = 0; i < hit.paramNames.length; i++) params[hit.paramNames[i]] = vals[i];
    return method !== null
      ? { route: hit.route, params, allowedMethods: __aeEmptyAllowed }
      : { route: hit.route, params };
  }
  if (method !== null) {
    const allowedMethods = [];
    __ae_trieWalk(table.trie, clean, startPos, len, hasPct, method, [], allowedMethods);
    return { route: null, params: __aeEmptyParams, allowedMethods };
  }
  return table.fallback ? { route: table.fallback, params: __aeEmptyParams } : null;
}
