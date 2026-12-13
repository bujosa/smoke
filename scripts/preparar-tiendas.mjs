// Prepare a separate project for signing. Do not copy a developer's credentials,
// generated bundles or node_modules. No remote build or submission is performed.
import fs from "node:fs/promises";
import path from "node:path";
import { pathToFileURL } from "node:url";

async function archivo(dir, name) {
  const file = path.join(dir,name);
  const stat = await fs.lstat(file);
  if (!stat.isFile() || !stat.size) throw new Error("Archivo vacío o no admitido " + name);
  return file;
}

async function leer(dir, name) {
  return JSON.parse(await fs.readFile(await archivo(dir,name),"utf8"));
}

function validar(id, build) {
  if (!/^[a-z][a-z0-9]*(\.[a-z][a-z0-9]*)+$/.test(id) || id.length > 150) {
    throw new Error("Usa un identificador como com.empresa.producto");
  }
  if (!/^[1-9][0-9]{0,8}$/.test(build)) throw new Error("El número de compilación debe ser un entero positivo");
}

const archivos = ["App.tsx","aether-runtime.js","package.json","tsconfig.json"];

export async function comprobar(dir) {
  const {expo} = await leer(dir,"app.json");
  const {cli,build} = await leer(dir,"eas.json");
  const id = expo?.ios?.bundleIdentifier;
  const number = expo?.ios?.buildNumber;
  validar(id,number);
  if (!expo.name || !/^\d+\.\d+\.\d+$/.test(expo.version) || typeof number !== "string" ||
      id !== expo.android?.package || Number(number) !== expo.android?.versionCode) {
    throw new Error("Revisa los identificadores y las versiones de iOS y Android");
  }
  if (cli?.appVersionSource !== "local" || build?.production?.distribution !== "store" ||
      build.production.ios?.simulator === true || build.production.android?.buildType !== "app-bundle" ||
      build.simulator?.ios?.simulator !== true || build.simulator.android?.buildType !== "apk") {
    throw new Error("Revisa los perfiles simulator y production en eas.json");
  }
  for (const name of archivos) await archivo(dir,name);
  return {id, version:expo.version, build:number};
}

export async function preparar(source, output, id, build) {
  validar(id,build);
  const app = await leer(source,"app.json");
  if (!app.expo?.name || !app.expo.ios || !app.expo.android) throw new Error("Falta la configuración de Expo");
  const info = app.expo;
  if ((info.ios.bundleIdentifier && info.ios.bundleIdentifier !== id) ||
      (info.android.package && info.android.package !== id)) throw new Error("Ya existe otro identificador");
  Object.assign(info.ios, {bundleIdentifier:id,buildNumber:build});
  Object.assign(info.android, {package:id,versionCode:Number(build)});
  const eas = { cli: {appVersionSource:"local"}, build: {
    simulator:{ios:{simulator:true},android:{buildType:"apk"}},
    production:{distribution:"store",android:{buildType:"app-bundle"}}
  }};
  const files = [...archivos];
  const names = await fs.readdir(source);
  if (names.includes("package-lock.json")) files.push("package-lock.json");
  if (names.includes("extern")) {
    const dir=path.join(source,"extern");
    if (!(await fs.lstat(dir)).isDirectory()) throw new Error("Se requiere un directorio extern local");
    for (const name of await fs.readdir(dir)) {
      if (!/^[a-zA-Z0-9_.-]+\.mjs$/.test(name)) throw new Error("Revisa el módulo externo " + name);
      files.push("extern/"+name);
    }
  }
  for (const name of files) await archivo(source,name);
  await fs.mkdir(output);
  try {
    if (names.includes("extern")) await fs.mkdir(path.join(output,"extern"));
    for (const name of files) await fs.copyFile(path.join(source,name),path.join(output,name));
    for (const [name, json] of [["app.json",app],["eas.json",eas]]) {
      await fs.writeFile(path.join(output,name), JSON.stringify(json,null,2)+"\n", {flag:"wx"});
    }
    await comprobar(output);
  } catch (e) {
    await fs.rm(output,{recursive:true,force:true});
    throw e;
  }
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    if (process.argv[2] === "--check" && process.argv.length === 4) {
      console.log(JSON.stringify(await comprobar(process.argv[3])));
    } else {
      if (process.argv.length !== 6) throw new Error("Usa preparar-tiendas.mjs dist/mobile salida com.empresa.producto 1 o --check salida");
      await preparar(...process.argv.slice(2));
      console.log("Proyecto local preparado. Revisa permisos y versiones antes de firmar.");
    }
  } catch (e) { console.error(e.message); process.exitCode=1; }
}
