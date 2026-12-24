import { compilerPath } from "../scripts/local-compiler.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash,generateKeyPairSync,sign } from "node:crypto";
import fs from "node:fs/promises";
import { once } from "node:events";
import os from "node:os";
import path from "node:path";
import { firmar, servidor, traer } from "../scripts/registro.mjs";

test("firma, descarga, instalación exacta y rechazo de cambios", async t => {
  const tmp=await fs.mkdtemp(path.join(os.tmpdir(),"orkalio-registro-"));
  t.after(() => fs.rm(tmp,{recursive:true,force:true}));
  const bin = compilerPath();
  const cli = (...args) => execFileSync(bin,args,{cwd:tmp,encoding:"utf8"});
  const {privateKey, publicKey}=generateKeyPairSync("ed25519");
  const local=path.join(tmp,"registro"),catalog=path.join(tmp,"catalogo"),cache=path.join(tmp,"cache");
  const id="utiles@0.1.0";
  cli("new","package","utiles");
  cli("new","minimal","demo");
  cli("pkg","publish","utiles","--registry",local);
  await firmar(local,id,privateKey,catalog);
  await assert.rejects(firmar(local,id,privateKey,catalog),/EEXIST/);
  const server=servidor(catalog).listen(0,"127.0.0.1");
  t.after(() => server.close());
  await once(server,"listening");
  const url="http://127.0.0.1:"+server.address().port;
  assert.equal((await fetch(url+"/"+id+".json",{method:"POST"})).status,404);
  await assert.rejects(traer("http://example.org",id,publicKey,cache),/HTTPS/);
  await assert.rejects(traer(url,id,generateKeyPairSync("ed25519").publicKey,cache),/Firma/);
  await assert.rejects(traer(url,"../utiles@0.1.0",publicKey,cache),/nombre/);
  await traer(url,id,publicKey,cache);
  await assert.rejects(traer(url,id,publicKey,cache),/ya existe/);
  cli("add","utiles","--dir","demo","--registry",cache,"--version","0.1.0");
  await fs.writeFile(path.join(tmp,"demo/app.smoke"),'import "utiles"\nprint(slugify("Sol Azul"))');
  assert.equal(cli("run","demo/app.smoke","--strict"),"sol-azul\n");
  cli("pkg","audit","demo","--locked");
  const file=path.join(catalog,id+".json");
  const envelope=JSON.parse(await fs.readFile(file,"utf8"));
  await fs.writeFile(path.join(catalog,"utiles@0.2.0.json"),JSON.stringify(envelope));
  await assert.rejects(traer(url,"utiles@0.2.0",publicKey,cache),/incorrectos/);
  await fs.writeFile(file,JSON.stringify({...envelope,body:envelope.body+" "}));
  await assert.rejects(traer(url,id,publicKey,cache),/Firma/);
  const payload=JSON.parse(envelope.body);
  payload.files.unshift(["../escape.smoke",""]);
  const body=JSON.stringify(payload);
  await fs.writeFile(file,JSON.stringify({body,signature:sign(null,Buffer.from(body),privateKey).toString("base64")}));
  await assert.rejects(traer(url,id,publicKey,cache),/Ruta/);
  await fs.appendFile(path.join(local,"utiles/0.1.0/src/lib.smoke")," ");
  await assert.rejects(firmar(local,id,privateKey,catalog),/integridad/);
});

test("una biblioteca firmada trae sus dependencias fijadas y rechaza sustituciones", async t => {
  const tmp=await fs.mkdtemp(path.join(os.tmpdir(),"orkalio-cierre-"));
  t.after(() => fs.rm(tmp,{recursive:true,force:true}));
  const bin = compilerPath();
  const cli = (...args) => execFileSync(bin,args,{cwd:tmp,encoding:"utf8",stdio:"pipe"});
  const {privateKey, publicKey}=generateKeyPairSync("ed25519");
  const local=path.join(tmp,"registro"),catalog=path.join(tmp,"catalogo");
  const firmado = data => {
    const body=JSON.stringify(data);
    return JSON.stringify({body,signature:sign(null,Buffer.from(body),privateKey).toString("base64")});
  };
  const biblioteca = async (name, source) => {
    cli("new","package",name);
    await fs.writeFile(path.join(tmp,name,"src/lib.smoke"),source);
  };
  await biblioteca("base","fn limpia(text: String) -> String {\n  text.trim().to_lower()\n}\n");
  await biblioteca("medio",'import "base"\n\nfn marca(text: String) -> String {\n  "<" + limpia(text) + ">"\n}\n');
  cli("pkg","publish","base","--registry",local);
  cli("add","base","--registry",local,"--version","0.1.0","--dir","medio");
  cli("pkg","publish","medio","--registry",local);
  const id="medio@0.1.0", dep="base@0.1.0";
  await firmar(local,id,privateKey,catalog);
  assert.deepEqual((await fs.readdir(catalog)).sort(),[dep+".json",id+".json"]);
  const server=servidor(catalog).listen(0,"127.0.0.1");
  t.after(() => server.close());
  await once(server,"listening");
  const url="http://127.0.0.1:"+server.address().port;

  const cache=path.join(tmp,"cache");
  await traer(url,id,publicKey,cache);
  const pinned=JSON.parse(await fs.readFile(path.join(cache,"medio/0.1.0/smoke.json"),"utf8")).dependencies.base;
  assert.equal(pinned.integrity,await fs.readFile(path.join(cache,"base/0.1.0/integrity.sha256"),"utf8"));
  cli("new","minimal","demo");
  cli("add","medio","--dir","demo","--registry",cache,"--version","0.1.0");
  await fs.writeFile(path.join(tmp,"demo/app.smoke"),'import "medio"\nprint(marca(" Sol Azul "))');
  assert.equal(cli("run","demo/app.smoke","--strict"),"<sol azul>\n");
  cli("pkg","audit","demo","--locked");

  // Una dependencia ya descargada se vuelve a leer y debe coincidir con la huella fijada.
  const previa=path.join(tmp,"previa");
  await traer(url,dep,publicKey,previa);
  await traer(url,id,publicKey,previa);
  const sucia=path.join(tmp,"sucia");
  await traer(url,dep,publicKey,sucia);
  await fs.appendFile(path.join(sucia,"base/0.1.0/src/lib.smoke")," ");
  await assert.rejects(traer(url,id,publicKey,sucia),/integridad/);
  await assert.rejects(fs.stat(path.join(sucia,"medio")),/ENOENT/);

  // Otra base 0.1.0 con firma válida no sustituye a la que fijó medio.
  await fs.writeFile(path.join(tmp,"base/src/lib.smoke"),"fn limpia(text: String) -> String {\n  text\n}\n");
  const otro=path.join(tmp,"otro"),ajeno=path.join(tmp,"ajeno");
  cli("pkg","publish","base","--registry",otro);
  await firmar(otro,dep,privateKey,ajeno);
  const original=await fs.readFile(path.join(catalog,dep+".json"));
  await fs.copyFile(path.join(ajeno,dep+".json"),path.join(catalog,dep+".json"));
  const vacia=path.join(tmp,"vacia");
  await assert.rejects(traer(url,id,publicKey,vacia),/integridad de la dependencia no coincide en base@0.1.0/);
  await assert.rejects(fs.stat(path.join(vacia,"base")),/ENOENT/);
  await fs.rm(path.join(catalog,id+".json"));
  await assert.rejects(firmar(local,id,privateKey,catalog),/otro contenido para base@0.1.0/);
  await fs.rm(path.join(catalog,dep+".json"));
  await assert.rejects(traer(url,dep,publicKey,vacia),/No se encontró/);
  await firmar(local,id,privateKey,catalog);
  assert.deepEqual(await fs.readFile(path.join(catalog,dep+".json")),original);

  // Una dependencia firmada por otra clave tampoco se acepta.
  const extra=generateKeyPairSync("ed25519").privateKey;
  await fs.rm(path.join(ajeno,dep+".json"));
  await firmar(local,dep,extra,ajeno);
  await fs.copyFile(path.join(ajeno,dep+".json"),path.join(catalog,dep+".json"));
  await assert.rejects(traer(url,id,publicKey,vacia),/Firma/);
  await fs.writeFile(path.join(catalog,dep+".json"),original);

  // Un manifiesto firmado sin versión e integridad fijadas se rechaza.
  const payload=JSON.parse(JSON.parse(await fs.readFile(path.join(catalog,id+".json"),"utf8")).body);
  const resumen = files => {
    const hash=createHash("sha256");
    for (const [rel,text] of files) hash.update(rel).update("\0").update(Buffer.from(text,"base64")).update(Buffer.from([255]));
    return "sha256:"+hash.digest("hex");
  };
  const cambia = async edit => {
    const files=payload.files.map(([rel,text]) => {
      if (rel!=="smoke.json") return [rel,text];
      const manifest=JSON.parse(Buffer.from(text,"base64"));
      edit(manifest);
      return [rel,Buffer.from(JSON.stringify(manifest)).toString("base64")];
    });
    await fs.writeFile(path.join(catalog,id+".json"),firmado({...payload,files,integrity:resumen(files)}));
  };
  await cambia(m => { delete m.dependencies.base.integrity; });
  await assert.rejects(traer(url,id,publicKey,vacia),/fijadas/);
  await cambia(m => { m.dependencies.base.path="../../../base/0.1.0"; });
  await assert.rejects(traer(url,id,publicKey,vacia),/fijadas/);
  await cambia(m => { m.dependencies.medio={...m.dependencies.base,path:"../../medio/0.1.0"}; });
  await assert.rejects(traer(url,id,publicKey,vacia),/circular/);
  await cambia(m => { m.dependencies.base.integrity="sha256:"+"0".repeat(64); });
  await assert.rejects(traer(url,id,publicKey,vacia),/integridad de la dependencia/);
  assert.deepEqual(await fs.readdir(vacia),[]);

  // Tras instalar, un cambio en la dependencia indirecta aparece en la auditoría.
  await fs.appendFile(path.join(cache,"base/0.1.0/src/lib.smoke")," ");
  assert.throws(() => cli("pkg","audit","demo","--locked"),error => /pinned by 'medio'/.test(error.stdout));
});
