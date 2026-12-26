// Runs the same service in several ways and sends each one the same requests.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { Agent, request } from "node:http";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { compiler } from "./targets.mjs";

/** Sends one request and gives back its status and its text. */
function send(agent, port, { path, method, headers = {}, body }) {
  return new Promise((done, failed) => {
    const sent = request({ host: "127.0.0.1", port, path, method, headers, agent, timeout: 10000 }, reply => {
      const parts = [];
      reply.on("data", part => parts.push(part)).on("error", failed)
        .on("end", () => done(`${reply.statusCode} ${Buffer.concat(parts)}`));
    });
    sent.on("timeout", () => sent.destroy(new Error("no answer in 10 seconds")));
    // A server can close an idle connection while the next request is on its way.
    sent.on("error", error => sent.reusedSocket && error.code === "ECONNRESET"
      ? send(agent, port, { path, method, headers, body }).then(done, failed) : failed(error));
    sent.end(body);
  });
}

async function listen(command, args, cwd, settings = {}) {
  const probe = createServer().listen(0, "127.0.0.1");
  await new Promise(done => probe.once("listening", done));
  const { port } = probe.address();
  await new Promise(done => probe.close(done));
  const env = { PATH: process.env.PATH, PORT: String(port), SMOKE_AUTH_SECRET: "a".repeat(32), ...settings };
  const child = spawn(command, args, { cwd, stdio: ["ignore", "ignore", "pipe"], env });
  const agent = new Agent({ keepAlive: true, maxSockets: 1 });
  let said = "";
  child.stderr.on("data", text => { said += text; });
  const state = () => `exit ${child.exitCode ?? child.signalCode ?? "none"}\n${said.slice(-2000)}`;
  for (let turn = 0; turn < 400; turn++) {
    if (await send(agent, port, { path: "/_smoke/health", method: "GET" }).then(reply => reply.startsWith("200"), () => false)) break;
    assert.equal(child.exitCode, null, `${command} stopped before it answered: ${state()}`);
    await new Promise(done => setTimeout(done, 25));
  }
  return {
    ask: asked => send(agent, port, asked).catch(error => {
      throw new Error(`${command} did not answer ${asked.method} ${asked.path} ${asked.body ?? ""}: ${error.code ?? ""} ${error.message}, ${state()}`);
    }),
    stop: () => new Promise(done => {
      agent.destroy();
      if (child.exitCode !== null || child.signalCode !== null) return done();
      child.once("exit", done);
      child.kill("SIGKILL");
    }),
  };
}

/** Each way to run a service: the target to build, and how to start it. The first one is the reference. */
export const ENGINES = {
  node: ["server", cwd => listen(process.execPath, ["server/server.mjs"], cwd)],
  c: ["c", cwd => listen("./c/main", [], cwd)],
};

/** Sends the requests to every engine, in order, and stops at the first different answer. */
export async function compare(source, requests, engines, name) {
  const cwd = mkdtempSync(join(tmpdir(), "smoke-same-")), running = [];
  let compared = 0;
  try {
    writeFileSync(join(cwd, "p.smoke"), source);
    for (const target of new Set(engines.map(engine => ENGINES[engine][0])))
      execFileSync(compiler, ["build", "p.smoke", "--target", target, "--out", "."], { cwd, stdio: "pipe" });
    for (const engine of engines) running.push(await ENGINES[engine][1](cwd));
    for (const asked of requests) {
      const [wanted, ...others] = await Promise.all(running.map(({ ask }) => ask(asked)));
      others.forEach((got, index) => assert.equal(got, wanted,
        `${name}, ${engines[index + 1]}: ${asked.method} ${asked.path} ${asked.body ?? ""}\n${source}`));
      compared++;
    }
  } finally {
    await Promise.all(running.map(engine => engine.stop()));
    rmSync(cwd, { recursive: true, force: true });
  }
  return compared;
}
