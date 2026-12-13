// Build once per application. Static routes dispatch in O(1); dynamic routes group by length.
const __aeEmptyParams = Object.freeze(Object.create(null));
const __aeEmptyAllowed = Object.freeze([]);

function __ae_normStaticPath(raw) {
  let s = String(raw || "/");
  const q = s.indexOf("?");
  if (q !== -1) s = s.slice(0, q);
  const h = s.indexOf("#");
  if (h !== -1) s = s.slice(0, h);
  let end = s.length;
  while (end > 1 && s.charCodeAt(end - 1) === 47) end--;
  return end === s.length ? s : s.slice(0, end);
}

function __ae_routeParts(path) {
  const clean = __ae_normStaticPath(path);
  return clean.length > 1 ? clean.slice(1).split("/") : [];
}

function __ae_routeTable(routes) {
  const byLength = new Map();
  const staticByMethod = new Map();
  const staticByPath = new Map();
  const staticAllowed = new Map();
  let hasDynamic = false;
  let fallback = routes[0];
  for (const route of routes) {
    const parts = __ae_routeParts(route.path);
    if (!parts.length) fallback = route;
    if (!byLength.has(parts.length)) byLength.set(parts.length, []);
    byLength.get(parts.length).push({route, parts});
    const isDynamic = parts.some(p => p.startsWith(":"));
    if (isDynamic) {
      hasDynamic = true;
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
    }
  }
  for (const group of byLength.values()) {
    group.sort((a, b) => {
      for (let i = 0; i < a.parts.length; i++) {
        const diff = Number(a.parts[i].startsWith(":")) - Number(b.parts[i].startsWith(":"));
        if (diff) return diff;
      }
      return 0;
    });
  }
  return {byLength, fallback, staticByMethod, staticByPath, staticAllowed, hasDynamic};
}

function __ae_matchRoute(table, pathname, method = null) {
  const clean = __ae_normStaticPath(pathname);
  if (clean.indexOf("%") === -1) {
    if (method !== null) {
      const exact = table.staticByMethod.get(method + " " + clean);
      if (exact) return {route: exact, params: __aeEmptyParams, allowedMethods: __aeEmptyAllowed};
      if (!table.hasDynamic) {
        return {route: null, params: __aeEmptyParams, allowedMethods: table.staticAllowed.get(clean) || __aeEmptyAllowed};
      }
    } else {
      const exact = table.staticByPath.get(clean);
      if (exact) return {route: exact, params: __aeEmptyParams};
    }
  }
  const actual = (clean.length > 1 ? clean.slice(1).split("/") : []).map(part => {
    try { return decodeURIComponent(part); } catch { return part; }
  });
  const allowedMethods = [];
  for (const {route, parts} of table.byLength.get(actual.length) || []) {
    if (!parts.every((part, i) => part.startsWith(":") ? actual[i] !== "" : part === actual[i])) continue;
    if (method !== null && route.method !== method) {
      if (!allowedMethods.includes(route.method)) allowedMethods.push(route.method);
      continue;
    }
    const params = Object.create(null);
    for (let i = 0; i < parts.length; i++) {
      if (parts[i].startsWith(":")) params[parts[i].slice(1)] = actual[i];
    }
    return {route, params, allowedMethods};
  }
  if (method !== null) return {route: null, params: __aeEmptyParams, allowedMethods};
  return table.fallback ? {route: table.fallback, params: __aeEmptyParams} : null;
}
