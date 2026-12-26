// Builds a program for several targets, runs it, and says what each one did.
import { execFile } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism, tmpdir } from "node:os";
import { join } from "node:path";
import { compilerPath } from "../../scripts/local-compiler.mjs";

export const compiler = compilerPath();
/** The compiled targets. The console target runs on Node.js and is the reference. */
export const TARGETS = ["c", "native", "bin"];
const REFUSED = /\nThe console and server targets run on Node\.js and support the whole language\.$/;

const run = (command, args, options = {}) => new Promise(done => {
  execFile(command, args, { timeout: 60000, killSignal: "SIGKILL", maxBuffer: 1 << 26, ...options }, (error, stdout, stderr) =>
    done({ code: error ? error.killed ? "timeout" : error.code ?? error.signal : 0, stdout, stderr }));
});

/** What the program printed, how it ended, and its message when it stopped. */
async function finish(command, args) {
  const { code, stdout, stderr } = await run(command, args, { timeout: 20000 });
  // Only JavaScript can hold half of an emoji. Inside a list it shows its number.
  const shown = stdout.replace(/\\ud[89a-f][0-9a-f]{2}/g, "\ufffd");
  return code === 0 ? shown : `${shown}[exit ${code}] ${stderr.trim()}\n`;
}

/**
 * `invalid`: the program is wrong. Otherwise `console` is the reference output and
 * each target has `output`, or `refused` with its reason, or `broken` when the build failed.
 */
export async function everywhere(source, targets = TARGETS) {
  const dir = mkdtempSync(join(tmpdir(), "smoke-same-")), file = join(dir, "p.smoke"), result = {};
  try {
    writeFileSync(file, source);
    const build = target => run(compiler, ["build", file, "--target", target, "--out", dir]);
    const reference = await build("console");
    if (reference.code !== 0) return { invalid: (reference.stdout + reference.stderr).replaceAll(dir, "").trim() };
    result.console = await finish(process.execPath, [join(dir, "console/main.mjs")]);
    for (const target of targets) {
      const built = await build(target), text = (built.stdout + built.stderr).trim();
      if (built.code === 0) result[target] = { output: await finish(join(dir, target, "main"), []) };
      else if (REFUSED.test(text)) {
        const [, line, reason] = text.match(/p\.smoke:(\d+):\d+: (.*)/) ?? [, "", text];
        result[target] = { refused: `line ${line}: ${reason}` };
      } else result[target] = { broken: text.slice(0, 2000) };
    }
    return result;
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

/** The targets that do not agree with the console target, with what they did. */
export function differences(result) {
  return Object.entries(result).filter(([target, did]) =>
    target !== "console" && (did.broken || (did.output !== undefined && did.output !== result.console)));
}

/** Runs `work` on every item, a few at a time, and keeps the order. */
export async function each(items, work) {
  const results = [], next = items.entries();
  await Promise.all(Array.from({ length: availableParallelism() }, async () => {
    for (const [index, item] of next) results[index] = await work(item, index);
  }));
  return results;
}
