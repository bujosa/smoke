// Build once per application. Only routes of the requested length can match.
function __ae_routeParts(path) {
  const clean = String(path || "/").split(/[?#]/, 1)[0].replace(/\/+$/, "");
  return clean ? clean.slice(1).split("/") : [];
}

function __ae_routeTable(routes) {
  const byLength = new Map();
  let fallback = routes[0];
  for (const route of routes) {
    const parts = __ae_routeParts(route.path);
    if (!parts.length) fallback = route;
    if (!byLength.has(parts.length)) byLength.set(parts.length, []);
    byLength.get(parts.length).push({route, parts});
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
  return {byLength, fallback};
}

function __ae_matchRoute(table, pathname, method = null) {
  const actual = __ae_routeParts(pathname).map(part => {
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
  if (method !== null) return {route: null, params: {}, allowedMethods};
  return table.fallback ? {route: table.fallback, params: {}} : null;
}
