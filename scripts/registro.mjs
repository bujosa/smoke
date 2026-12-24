// Distribute library snapshots without archive extraction or install scripts.
// A library names each dependency by exact version and content digest, so one
// trusted signature covers everything it brings along.
import { createHash, createPrivateKey, createPublicKey, sign, verify } from "node:crypto";
import fs from "node:fs/promises";
import http from "node:http";
import path from "node:path";
import { pathToFileURL } from "node:url";

const MAX = 4 * 1024 * 1024;
const MAX_PACKAGES = 64;
const NAME = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const PART = /^[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,119}$/;
const DEVICE = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i;
const MANIFEST = /^(smoke|onza|orkalio|aether|toco|orca)\.json$/;

function requireThat(ok, reason) {
  if (!ok) throw new Error(reason);
}
function coordinate(id) {
  const [name, version, ...extra] = id.split("@");
  requireThat(!extra.length && NAME.test(name) && !DEVICE.test(name) &&
    version?.split(".").length === 3 && version.split(".").every(n =>
      /^(0|[1-9][0-9]{0,9})$/.test(n) && Number(n) <= 4294967295), "Usa nombre@1.2.3");
  return { name, version };
}
function checkPath(rel) {
  const parts = rel.split("/");
  requireThat(rel.length <= 240 && parts.length <= 12 && parts.every(p =>
    PART.test(p) && !DEVICE.test(p) && !p.endsWith(".")), "Ruta de paquete inválida");
  const base = parts.at(-1);
  requireThat(MANIFEST.test(base) || ["README.md","LICENSE"].includes(base) ||
    /\.(smoke|oz|onza|oki|ae|toco|orca|mjs)$/.test(base), "Archivo fuera del formato de biblioteca");
}
function unpack(data, id) {
  const {name,version} = coordinate(id);
  requireThat(data?.format === "orkalio/1" && data.id === id && Array.isArray(data.files)
    && data.files.length > 0 && data.files.length <= 256, "Paquete o versión incorrectos");
  const digest = createHash("sha256");
  const files = new Map(), seen = new Set();
  let previous = "", manifest;
  for (const [rel, text] of data.files) {
    checkPath(rel);
    requireThat(previous < rel && !seen.has(rel.toLowerCase()), "Rutas repetidas o desordenadas");
    seen.add(rel.toLowerCase());
    previous = rel;
    const bytes = Buffer.from(text, "base64");
    requireThat(bytes.toString("base64") === text, "Contenido inválido");
    digest.update(rel).update("\0").update(bytes).update(Buffer.from([255]));
    files.set(rel, bytes);
    if (MANIFEST.test(rel)) {
      requireThat(!manifest, "Se requiere un único manifiesto");
      manifest = JSON.parse(bytes);
    }
  }
  requireThat(manifest?.name === name && manifest.version === version && manifest.kind === "package" &&
    permissionList(manifest.permissions) && files.has(manifest.entry),
    "El manifiesto no corresponde a la biblioteca solicitada");
  const sum = "sha256:" + digest.digest("hex");
  requireThat(sum === data.integrity, "La integridad del paquete cambió");
  files.set("integrity.sha256", Buffer.from(sum));
  return { files, integrity: sum, permissions: manifest.permissions, deps: pinned(manifest.dependencies ?? {}) };
}
function permissionList(list) {
  return Array.isArray(list) && list.every(p => typeof p === "string");
}
// Accept only dependencies fixed to a version of the same registry.
function pinned(dependencies) {
  requireThat(typeof dependencies === "object" && !Array.isArray(dependencies), "Dependencias inválidas");
  return Object.entries(dependencies).map(([name, dep]) => {
    const ok = dep && typeof dep === "object" && !Array.isArray(dep) && typeof dep.version === "string" &&
      Object.keys(dep).every(key => ["path","version","integrity","permissions"].includes(key)) &&
      dep.path === `../../${name}/${dep.version}` && /^sha256:[0-9a-f]{64}$/.test(dep.integrity) &&
      (dep.permissions === undefined || permissionList(dep.permissions));
    requireThat(ok, "Dependencia sin versión e integridad fijadas");
    const id = name + "@" + dep.version;
    coordinate(id);
    return { id, integrity: dep.integrity, cap: dep.permissions };
  });
}
// Walk a library and its dependencies, each one once and dependencies first.
// `load(id, pin)` returns the unsigned package data and where it came from.
async function closure(id, load) {
  const seen = new Map(), order = [];
  async function visit(id, pin, parents) {
    const {name} = coordinate(id);
    requireThat(!parents.includes(name), "Dependencia circular en " + name);
    const known = seen.get(name);
    if (known) {
      requireThat(known.id === id, "Versiones en conflicto de " + name);
      requireThat(!pin || known.integrity === pin, "La integridad de la dependencia no coincide en " + id);
      return known;
    }
    requireThat(seen.size + parents.length < MAX_PACKAGES, "Demasiadas dependencias");
    const loaded = await load(id, pin);
    const item = { id, ...loaded, ...unpack(loaded.data, id) };
    requireThat(!pin || item.integrity === pin, "La integridad de la dependencia no coincide en " + id);
    for (const dep of item.deps) {
      const child = await visit(dep.id, dep.integrity, [...parents, name]);
      const extra = child.permissions.find(p => (!dep.cap || dep.cap.includes(p)) && !item.permissions.includes(p));
      requireThat(extra === undefined, `${name} debe declarar el permiso ${extra} que usa su dependencia ${dep.id}`);
    }
    seen.set(name, item);
    order.push(item);
    return item;
  }
  await visit(id, null, []);
  return order;
}
async function directory(parent, name, create = false) {
  const dir = path.join(parent, name);
  if (create) {
    try { await fs.mkdir(dir); } catch (error) { if (error.code !== "EEXIST") throw error; }
  }
  requireThat((await fs.lstat(dir)).isDirectory(), "Evita enlaces en el registro");
  return dir;
}
async function smallFile(file) {
  const stat = await fs.lstat(file);
  requireThat(stat.isFile() && stat.size <= MAX, "Archivo no permitido o demasiado grande");
  return fs.readFile(file);
}
// Read a snapshot from a registry directory as unsigned package data.
async function read(root, id) {
  const {name,version} = coordinate(id);
  const folder = await directory(await directory(root,name),version);
  const files = [];
  let size = 0;
  async function walk(dir, prefix = "") {
    for (const item of await fs.readdir(dir,{withFileTypes:true})) {
      const rel = prefix + item.name;
      if (rel === "package.tar.gz" || rel === "integrity.sha256") continue;
      const file = path.join(dir,item.name);
      if (item.isDirectory()) {
        requireThat(rel.length < 240 && PART.test(item.name), "Directorio inválido");
        await walk(file,rel+"/");
      } else {
        checkPath(rel);
        const bytes = await smallFile(file);
        size += bytes.length;
        requireThat(size <= MAX && files.length < 256, "Biblioteca demasiado grande");
        files.push([rel,bytes.toString("base64")]);
      }
    }
  }
  await walk(folder);
  files.sort(([a],[b]) => a < b ? -1 : a > b ? 1 : 0);
  const integrity = (await smallFile(path.join(folder,"integrity.sha256"))).toString();
  return {format:"orkalio/1",id,files,integrity};
}
function open(bytes, publicKey) {
  const {body,signature} = JSON.parse(bytes);
  requireThat(typeof body === "string" && typeof signature === "string" &&
    verify(null,Buffer.from(body),publicKey,Buffer.from(signature,"base64")), "Firma incorrecta");
  return JSON.parse(body);
}

// Sign a version and the dependencies it pins that the catalogue lacks.
export async function firmar(root, id, privateKey, output) {
  coordinate(id);
  requireThat(privateKey.type === "private" && privateKey.asymmetricKeyType === "ed25519", "Se requiere una clave privada Ed25519");
  const items = await closure(id, async each => ({ data: await read(root, each) }));
  const publicKey = createPublicKey(privateKey);
  await fs.mkdir(output,{recursive:true});
  for (const item of items) {
    const file = path.join(output,item.id+".json");
    if (item.id !== id) {
      // A dependency signed earlier must be the content this version pins.
      const earlier = await smallFile(file).catch(error => {
        if (error.code !== "ENOENT") throw error;
      });
      if (earlier) {
        requireThat(unpack(open(earlier, publicKey), item.id).integrity === item.integrity,
          "El catálogo contiene otro contenido para " + item.id);
        continue;
      }
    }
    const body = JSON.stringify(item.data);
    const signature = sign(null, Buffer.from(body),privateKey).toString("base64");
    const envelope = JSON.stringify({body,signature});
    requireThat(Buffer.byteLength(envelope) <= MAX, "Biblioteca demasiado grande");
    await fs.writeFile(file,envelope,{flag:"wx"});
  }
}

export function servidor(folder) {
  return http.createServer(async (req,res) => {
    try {
      requireThat(req.method === "GET" && req.url.endsWith(".json"),"Solo lectura");
      const id = req.url.slice(1,-5);
      coordinate(id);
      const bytes = await smallFile(path.join(folder,id+".json"));
      res.writeHead(200,{"content-type":"application/json","content-length":bytes.length});
      res.end(bytes);
    } catch { res.writeHead(404).end(); }
  });
}

export async function traer(base, id, publicKey, root) {
  coordinate(id);
  const url = new URL(base);
  const local = ["127.0.0.1","[::1]"].includes(url.hostname);
  requireThat((url.protocol === "https:" || (local && url.protocol === "http:")) &&
    !url.username && !url.password && !url.search && !url.hash, "Usa HTTPS o HTTP local");
  requireThat(publicKey.type === "public" && publicKey.asymmetricKeyType === "ed25519","Se requiere una clave pública Ed25519");
  const folder = url.pathname.replace(/\/?$/, "/");
  async function download(each) {
    url.pathname = folder + each + ".json";
    const res = await fetch(url,{redirect:"error",signal:AbortSignal.timeout(10000)});
    requireThat(res.status === 200 && res.body, "No se encontró la versión " + each);
    const chunks = [];
    let length = 0;
    for await (const chunk of res.body) {
      length += chunk.length;
      requireThat(length <= MAX, "Biblioteca demasiado grande");
      chunks.push(chunk);
    }
    return open(Buffer.concat(chunks), publicKey);
  }
  const present = async each => {
    const {name: n, version: v} = coordinate(each);
    return fs.lstat(path.join(root,n,v)).then(() => true, error => {
      if (error.code !== "ENOENT") throw error;
      return false;
    });
  };
  await fs.mkdir(root,{recursive:true});
  // Verify the whole set before writing. A dependency already in the cache is
  // read again and must match the digest pinned by the signed library.
  const items = await closure(id, async (each, pin) => pin && await present(each)
    ? { data: await read(root, each), cached: true }
    : { data: await download(each) });
  let dest;
  for (const item of items) {
    if (item.cached) continue;
    const at = coordinate(item.id);
    const parent = await directory(root,at.name,true);
    const stage = await fs.mkdtemp(path.join(parent,".incoming-"));
    dest = path.join(parent,at.version);
    try {
      for (const [rel,bytes] of item.files) {
        const file = path.join(stage,rel);
        await fs.mkdir(path.dirname(file),{recursive:true});
        await fs.writeFile(file,bytes,{flag:"wx"});
      }
      requireThat(!(await fs.readdir(parent)).includes(at.version), "La versión ya existe");
      await fs.rename(stage,dest);
    } finally { await fs.rm(stage,{recursive:true,force:true}); }
  }
  return dest;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [command, source, id, key, output] = process.argv.slice(2);
  try {
    if (command === "servir" && source && !key) {
      const server = servidor(source);
      server.on("error", () => { console.error("No se pudo iniciar el registro"); process.exitCode=1; });
      server.listen(Number(id || 8787),"127.0.0.1", () => console.log("http://127.0.0.1:" + server.address().port));
    } else if (command === "firmar" && output) {
      await firmar(source,id,createPrivateKey(await fs.readFile(key)),output);
      console.log("Biblioteca firmada",id);
    } else if (command === "traer" && output) {
      const pem = await fs.readFile(key,"utf8");
      requireThat(pem.startsWith("-----BEGIN PUBLIC KEY-----"), "Usa la clave pública del autor");
      await traer(source,id,createPublicKey(pem),output);
      const {name,version} = coordinate(id);
      console.log("Firma verificada",id);
      console.log("smoke add",name,"--version",version,"--registry",JSON.stringify(output));
    } else throw new Error("Usa firmar <registro> nombre@1.2.3 <privada.pem> <catalogo>, servir <catalogo> [puerto] o traer <URL> nombre@1.2.3 <publica.pem> <cache>");
  } catch (e) {
    console.error(e instanceof SyntaxError ? "Respuesta o manifiesto inválido" : e.message);
    process.exitCode=1;
  }
}
