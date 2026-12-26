#!/usr/bin/env node
// Zero-dependency benchmark suite for Smoke compile speed, bundle/binary sizes,
// work with numbers, and live HTTP/1.1 keep-alive throughput across C11 native, Node.js, and Bun.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { compilerPath, root } from "./local-compiler.mjs";

const bin = compilerPath();
const wantJson = process.argv.includes("--json");
const skipLive = process.argv.includes("--sizes-only");
const durationMs = Number(process.env.SMOKE_BENCH_MS || 1200);

function kb(bytes) {
  return `${(bytes / 1024).toFixed(1)} KB`;
}

function sizeInfo(filePath) {
  if (!existsSync(filePath)) return null;
  const buf = readFileSync(filePath);
  const gz = zlib.gzipSync(buf, { level: 9 });
  return { raw: buf.length, gzip: gz.length };
}

function timeBuild(args) {
  const t0 = performance.now();
  execFileSync(bin, args, { cwd: root, stdio: "pipe" });
  return Number((performance.now() - t0).toFixed(2));
}

function findFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.listen(0, "127.0.0.1", () => {
      const { port } = srv.address();
      srv.close(() => resolve(port));
    });
    srv.on("error", reject);
  });
}

async function waitReady(port, reqPath) {
  for (let i = 0; i < 80; i++) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}${reqPath}`);
      if (res.status > 0) return true;
    } catch (_) {}
    await new Promise((r) => setTimeout(r, 40));
  }
  return false;
}

function benchKeepAlive(port, reqPath, { connections = 16, pipeline = 8, ms = 1200 } = {}) {
  return new Promise((resolve) => {
    const single = `GET ${reqPath} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: keep-alive\r\n\r\n`;
    const batch = Buffer.from(single.repeat(pipeline), "utf8");
    const deadline = performance.now() + ms;
    const t0 = performance.now();
    let ok = 0;
    let err = 0;
    let active = connections;

    for (let i = 0; i < connections; i++) {
      const sock = net.createConnection({ host: "127.0.0.1", port });
      sock.setNoDelay(true);
      let buf = Buffer.alloc(0);
      let pending = 0;

      const sendNext = () => {
        if (performance.now() >= deadline) {
          sock.end();
          return;
        }
        pending = pipeline;
        sock.write(batch);
      };

      sock.on("connect", sendNext);
      sock.on("data", (chunk) => {
        buf = buf.length ? Buffer.concat([buf, chunk]) : chunk;
        while (pending > 0) {
          const hend = buf.indexOf("\r\n\r\n");
          if (hend < 0) break;
          const head = buf.subarray(0, hend).toString("latin1");
          const clMatch = /content-length:\s*(\d+)/i.exec(head);
          const cl = clMatch ? Number(clMatch[1]) : 0;
          const total = hend + 4 + cl;
          if (buf.length < total) break;
          if (head.startsWith("HTTP/1.1 200")) ok += 1;
          else err += 1;
          buf = buf.subarray(total);
          pending -= 1;
        }
        if (pending === 0) sendNext();
      });
      sock.on("error", () => { err += 1; });
      sock.on("close", () => {
        active -= 1;
        if (active === 0) {
          const sec = Math.max(0.001, (performance.now() - t0) / 1000);
          resolve({ reqPerSec: Math.round(ok / sec), ok, err, seconds: Number(sec.toFixed(2)) });
        }
      });
    }
  });
}

async function benchServer(label, cmd, args, reqPath, opts) {
  const port = await findFreePort();
  const proc = spawn(cmd, args, {
    env: { ...process.env, PORT: String(port), SMOKE_HOST: "127.0.0.1", AETHER_DB_MEMORY: "1" },
    stdio: "ignore",
  });
  try {
    const up = await waitReady(port, reqPath);
    if (!up) return { label, error: "server failed to start" };
    const stats = await benchKeepAlive(port, reqPath, { ...opts, ms: durationMs });
    return { label, ...stats };
  } finally {
    try { proc.kill("SIGTERM"); } catch (_) {}
  }
}

const NUMBERS = `fn fib(n: Int) -> Int {
  if n < 2 { n } else { fib(n - 1) + fib(n - 2) }
}

fn prime(n: Int) -> Bool {
  if n < 2 { return false }
  let mut d = 2
  while d * d <= n {
    if n % d == 0 { return false }
    d += 1
  }
  true
}

print(fib(40))
let mut count = 0
for n in 0..500000 {
  if prime(n) { count += 1 }
}
print(count)
`;

/** The best of five runs of the same program on each target that runs it. */
function benchNumbers(dir) {
  const file = path.join(dir, "numbers.smoke");
  writeFileSync(file, NUMBERS);
  const results = [];
  const time = (label, command, args, size) => {
    let best = Infinity;
    for (let i = 0; i < 5; i++) {
      const t0 = performance.now();
      const text = execFileSync(command, args, { encoding: "utf8" });
      best = Math.min(best, performance.now() - t0);
      if (text !== "102334155\n41538\n") throw new Error(`${label} printed ${JSON.stringify(text)}`);
    }
    results.push({ label, ms: Number(best.toFixed(1)), bytes: size });
  };
  for (const target of ["c", "native", "bin"]) {
    try {
      execFileSync(bin, ["build", file, "--target", target, "--out", dir], { stdio: "pipe" });
    } catch (_) {
      continue;
    }
    const binary = path.join(dir, target, process.platform === "win32" ? "main.exe" : "main");
    time(`--target ${target}`, binary, [], statSync(binary).size);
  }
  execFileSync(bin, ["build", file, "--target", "console", "--out", dir], { stdio: "pipe" });
  const script = path.join(dir, "console", "main.mjs");
  time(`Node.js ${process.version}`, process.execPath, [script], statSync(script).size);
  try {
    execFileSync("bun", ["--version"], { stdio: "ignore" });
    time("Bun", "bun", [script], statSync(script).size);
  } catch (_) {}
  return results;
}

const tmp = mkdtempSync(path.join(os.tmpdir(), "smoke-bench-"));
try {
  const projects = [
    { name: "hello", file: "examples/hello.smoke", route: "/hello" },
    { name: "tareas", file: "examples/tareas.smoke", route: "/_aether/health" },
  ];
  if (existsSync(path.join(root, "repos/smoke-todo/todo.smoke"))) {
    projects.push({ name: "todo", file: "repos/smoke-todo/todo.smoke", route: "/_smoke/health" });
  }

  const report = {
    compiler: { path: bin, bytes: statSync(bin).size },
    projects: {},
    numbers: benchNumbers(tmp),
    throughput: [],
  };

  for (const p of projects) {
    const outAll = path.join(tmp, `${p.name}-all`);
    const outEdge = path.join(tmp, `${p.name}-edge`);
    const outC = path.join(tmp, `${p.name}-c`);
    const buildAllMs = timeBuild(["build", p.file, "--out", outAll, "--minify"]);
    const buildEdgeMs = timeBuild(["build", p.file, "--out", outEdge, "--target", "edge", "--minify"]);
    let cInfo = null;
    try {
      const buildCMs = timeBuild(["build", p.file, "--out", outC, "--target", "c"]);
      const cBin = path.join(outC, "c", process.platform === "win32" ? "main.exe" : "main");
      cInfo = {
        buildMs: buildCMs,
        sourceBytes: existsSync(path.join(outC, "c", "main.c")) ? statSync(path.join(outC, "c", "main.c")).size : null,
        binaryBytes: existsSync(cBin) ? statSync(cBin).size : null,
        binPath: cBin,
      };
    } catch (_) {}

    report.projects[p.name] = {
      buildAllMs,
      buildEdgeMs,
      webJs: sizeInfo(path.join(outAll, "web", "app.js")),
      webCss: sizeInfo(path.join(outAll, "web", "styles.css")),
      serverJs: sizeInfo(path.join(outAll, "server", "server.mjs")),
      edgeJs: sizeInfo(path.join(outEdge, "edge", "worker.mjs")),
      nativeC: cInfo ? { buildMs: cInfo.buildMs, sourceBytes: cInfo.sourceBytes, binaryBytes: cInfo.binaryBytes } : null,
      _paths: { server: path.join(outAll, "server", "server.mjs"), cBin: cInfo?.binPath },
    };
  }

  if (!skipLive) {
    const hello = report.projects.hello;
    if (hello._paths.cBin && existsSync(hello._paths.cBin)) {
      report.throughput.push(
        await benchServer("C11 native (--target c) /hello [keep-alive 32c]", hello._paths.cBin, [], "/hello", { connections: 32, pipeline: 1 })
      );
      report.throughput.push(
        await benchServer("C11 native (--target c) /hello [pipelined 16c×8]", hello._paths.cBin, [], "/hello", { connections: 16, pipeline: 8 })
      );
    }
    report.throughput.push(
      await benchServer("Node.js (server.mjs) /hello [keep-alive 32c]", process.execPath, [hello._paths.server], "/hello", { connections: 32, pipeline: 1 })
    );
    report.throughput.push(
      await benchServer("Node.js (server.mjs) /hello [pipelined 16c×8]", process.execPath, [hello._paths.server], "/hello", { connections: 16, pipeline: 8 })
    );
    try {
      execFileSync("bun", ["--version"], { stdio: "ignore" });
      report.throughput.push(
        await benchServer("Bun (server.mjs) /hello [keep-alive 32c]", "bun", [hello._paths.server], "/hello", { connections: 32, pipeline: 1 })
      );
    } catch (_) {}
  }

  for (const p of Object.values(report.projects)) delete p._paths;

  if (wantJson) {
    console.log(JSON.stringify(report, null, 2));
  } else {
    console.log(`Smoke Compiler: ${kb(report.compiler.bytes)} (${report.compiler.path})\n`);
    console.log("| Project | app.js (raw / gz) | styles.css (raw / gz) | server.mjs | worker.mjs | C11 Binary | C11 main.c |");
    console.log("|---|---:|---:|---:|---:|---:|---:|");
    for (const [name, p] of Object.entries(report.projects)) {
      const wj = p.webJs ? `${kb(p.webJs.raw)} / ${kb(p.webJs.gzip)}` : "—";
      const wc = p.webCss ? `${kb(p.webCss.raw)} / ${kb(p.webCss.gzip)}` : "—";
      const sj = p.serverJs ? kb(p.serverJs.raw) : "—";
      const ej = p.edgeJs ? kb(p.edgeJs.raw) : "—";
      const cb = p.nativeC?.binaryBytes ? kb(p.nativeC.binaryBytes) : "—";
      const cs = p.nativeC?.sourceBytes ? kb(p.nativeC.sourceBytes) : "—";
      console.log(`| ${name} | ${wj} | ${wc} | ${sj} | ${ej} | ${cb} | ${cs} |`);
    }
    console.log("\n| fib(40) and the primes below 500,000 | Time | Size |");
    console.log("|---|---:|---:|");
    for (const n of report.numbers) console.log(`| ${n.label} | ${n.ms} ms | ${kb(n.bytes)} |`);
    if (report.throughput.length > 0) {
      console.log("\n| Runtime | Throughput | OK | Errors |");
      console.log("|---|---:|---:|---:|");
      for (const t of report.throughput) {
        if (t.error) console.log(`| ${t.label} | ERROR: ${t.error} | 0 | 0 |`);
        else console.log(`| ${t.label} | ${t.reqPerSec.toLocaleString()} req/s | ${t.ok.toLocaleString()} | ${t.err} |`);
      }
    }
  }
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
