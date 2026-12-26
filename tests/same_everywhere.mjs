// The same program gives the same result on every target, or the target refuses it.
//
//   node --test tests/same_everywhere.mjs                 what CI runs
//   SAME_COUNT=5000 SAME_SEED=1 node --test tests/…       a long search with other programs
//   SAME_UPDATE=1 node --test tests/…                     records what the fixtures print now
//
// The console target runs on Node.js and is the reference: its output is recorded in
// tests/same/lines.txt (one expression each) and tests/same/programs.txt.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import test from "node:test";
import { Expressions } from "./same/expressions.mjs";
import { Places } from "./same/places.mjs";
import { differences, each, everywhere, TARGETS } from "./same/targets.mjs";

const update = process.env.SAME_UPDATE === "1";
const count = Number(process.env.SAME_COUNT ?? 40), seed = Number(process.env.SAME_SEED ?? 1);
const path = name => new URL(`./same/${name}`, import.meta.url);

function compare(name, before, after) {
  if (update) return writeFileSync(path(name), after);
  const old = before.split("\n"), now = after.split("\n"), at = now.findIndex((line, index) => line !== old[index]);
  assert.ok(before === after, `tests/same/${name}:${at + 1} changed\n  was: ${old[at]}\n  now: ${now[at]}\n` +
    "Run this test with SAME_UPDATE=1 if the change is right.");
}
/** Collects what does not agree, so one run shows every problem. */
function agreement() {
  const wrong = [];
  return {
    check(title, source, result) {
      if (result.invalid) return wrong.push(`${title}\n${source}\n${result.invalid}`);
      for (const [target, did] of differences(result))
        wrong.push(`${title}\n${source}\n--- console\n${result.console}\n--- ${target}\n${did.broken ?? did.output}`);
    },
    done: () => assert.ok(!wrong.length, `${wrong.length} do not agree\n\n${wrong.slice(0, 8).join("\n\n")}`),
  };
}

// `setup ; setup ;; expression`: each `;` is a line. The result of the expression is printed.
function program(line) {
  const [setup, value] = line.includes(" ;; ") ? line.split(" ;; ") : ["", line];
  const lines = setup.split(" ; ").join("\n"), print = `print(${value})`;
  return setup.startsWith("let") ? `fn main() {\n${lines}\n${print}\n}\n` : `${lines}\nfn main() {\n${print}\n}\n`;
}

test("one-line programs", async () => {
  const before = readFileSync(path("lines.txt"), "utf8");
  // An indented line is a result; every other line is a title, a comment or a program.
  const lines = before.split("\n").filter(line => !line.startsWith("  "));
  const all = agreement();
  const after = await each(lines, async line => {
    if (!line || line.startsWith("#")) return line;
    const source = program(line), result = await everywhere(source);
    all.check(line, source, result);
    if (result.invalid) return line;
    const refused = TARGETS.filter(target => result[target].refused);
    return [line, ...result.console.replace(/\n$/, "").split("\n").map(text => `    ${text}`),
      ...(refused.length ? [`  not on ${refused.join(", ")}`] : [])].join("\n");
  });
  all.done();
  compare("lines.txt", before, after.join("\n"));
});

test("programs with a recorded output", async () => {
  const before = readFileSync(path("programs.txt"), "utf8");
  const [head, ...cases] = before.split(/^=== /m);
  const all = agreement();
  const after = await each(cases, async text => {
    const body = text.split(/^--- /m)[0], at = body.indexOf("\n");
    const title = body.slice(0, at), source = body.slice(at + 1), result = await everywhere(source);
    all.check(title, source, result);
    if (result.invalid) return text;
    const refused = TARGETS.filter(target => result[target].refused)
      .map(target => `--- not on ${target}, ${result[target].refused}\n`);
    return `=== ${title}\n${source}--- prints\n${result.console}${refused.join("")}`;
  });
  all.done();
  compare("programs.txt", before, head + after.join("\n"));
});

const searches = [
  ["numbers and conditions", id => new Expressions(id, 0), TARGETS],
  ["texts and lists", id => new Expressions(id, 1), ["c", "native"]],
  ["records, enums, maps and options", id => new Expressions(id, 2), ["c"]],
  ["lists that change under two names", id => new Places(id, true), ["c", "native"]],
  ["maps and records that change under two names", id => new Places(id), ["c"]],
];
for (const [title, make, targets] of searches) test(`random programs: ${title}`, async t => {
  const tally = {}, all = agreement();
  const add = name => { tally[name] = (tally[name] ?? 0) + 1; };
  await each(Array.from({ length: count }, (_, index) => seed + index), async id => {
    const source = make(id).program(), result = await everywhere(source, targets);
    if (result.invalid) return add("invalid");
    all.check(`seed ${id}`, source, result);
    const wrong = new Set(differences(result).map(([target]) => target));
    for (const target of targets) add(`${target} ${wrong.has(target) ? "different" : result[target].refused ? "refused" : "same"}`);
  });
  t.diagnostic(JSON.stringify(tally));
  all.done();
  assert.ok((tally.invalid ?? 0) < count / 4, "too many random programs are not valid");
  for (const target of targets) assert.ok(tally[`${target} same`] > 0, `${target} compiled none of the programs`);
});
