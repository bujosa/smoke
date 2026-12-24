import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHmac, randomBytes } from "node:crypto";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");
test("private uploads isolate owners, including after a server restart", { timeout: 20000 }, async t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-private-"));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  fs.copyFileSync(path.resolve("examples/archivos.smoke"), path.join(cwd, "app.oki"));
  execFileSync(compiler, ["build", "--strict", "--target", "server", "--minify"], { cwd });
  const secret = randomBytes(32).toString("hex");
  const auth = (id, lifetime = 60000) => {
    const body = Buffer.from(JSON.stringify({ id, role: "user", exp: Date.now() + lifetime })).toString("base64url");
    return { Authorization: "Bearer " + body + "." + createHmac("sha256", secret).update(body).digest("base64url") };
  };
  const alice = auth("usuario/a"), bob = auth("usuario_b");
  let child, base;
  async function stop() {
    if (child && child.exitCode == null && child.signalCode == null) {
      const done = once(child, "exit");
      child.kill();
      await done;
    }
  }
  t.after(stop);
  async function start(mode) {
    await stop();
    child = spawn(process.execPath, ["dist/server/server.mjs"], {
      cwd, env: { PORT: "0", ORKALIO_HOST: "127.0.0.1", AETHER_DB_MEMORY: "1", AETHER_AUTH_SECRET: secret,
        AETHER_UPLOADS_DIR: path.join(cwd, "uploads"), ORKALIO_UPLOAD_ACCESS: mode },
      stdio: ["ignore", "pipe", "pipe"]
    });
    if (mode === "typo") {
      let errors = "";
      child.stderr.on("data", chunk => { errors += chunk; });
      const [code] = await once(child, "close");
      assert.notEqual(code, 0);
      assert.match(errors, /ORKALIO_UPLOAD_ACCESS/);
      return;
    }
    const [line] = await once(child.stdout, "data");
    const port = String(line).match(/localhost:(\d+)/)?.[1];
    assert.ok(port, String(line));
    base = "http://127.0.0.1:" + port;
  }
  const upload = headers => fetch(base + "/_aether/upload?filename=hola.html", { method: "POST", body: "hola", headers });
  const read = (url, headers) => fetch(base + url, { headers });
  await start("private");
  for (const headers of [{}, auth("expired", -1), { Authorization: "Bearer invalid" }]) {
    assert.equal((await upload(headers)).status, 401);
  }
  const file = await (await upload(alice)).json();
  assert.ok(file.ok);
  assert.equal((await read(file.url)).status, 401);
  assert.equal((await read(file.url, bob)).status, 404);
  const second = await (await upload(bob)).json();
  assert.notEqual(file.url, second.url);
  assert.equal((await read(second.url, alice)).status, 404);
  assert.equal((await read("/_aether/files/%ZZ", alice)).status, 400);
  await start("private");
  const response = await read(file.url, alice);
  assert.equal(response.status, 200);
  assert.equal(await response.text(), "hola");
  assert.equal(response.headers.get("cache-control"), "private, no-store");
  assert.match(response.headers.get("content-disposition"), /^attachment/);
  await start("public");
  assert.equal((await read(file.url)).status, 404);
  assert.equal((await upload()).status, 201);
  await start("typo");
});
