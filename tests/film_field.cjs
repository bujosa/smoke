// CPU execution and GLSL lowering use the same small instruction set.
const test = require("node:test");
const assert = require("node:assert/strict");
const { compileFunction } = require("node:vm");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { createRequire } = require("node:module");
const { createCanvas } = createRequire(join(__dirname, "../target/render/package.json"))("@napi-rs/canvas");
const source = ["film.js", "film_field.js"]
  .map((name) => readFileSync(join(__dirname, "../src/codegen", name), "utf8"))
  .join("\n");
const { paint, glsl } = compileFunction(source + "\nreturn {paint:__ae_filmField,glsl:__ae_fieldGLSL}", [
  "__ae_filmSurface",
])(createCanvas);
const options = (ops, values = []) => ({ field: { ops, values }, color: "#000000", accent: "#ffffff" });

test("field pixels use top-left coordinates, clipping, safe arithmetic and updated uniforms", () => {
  const ctx = createCanvas(10, 10).getContext("2d");
  function check(ops, values, expected) {
    paint(ctx, 10, 10, options(ops, values));
    const { data } = ctx.getImageData(0, 0, 10, 10);
    for (let i = 0; i < 100; i++) {
      const u = ((i % 10) + 0.5) / 10,
        v = (Math.floor(i / 10) + 0.5) / 10;
      const value = 255 * Math.max(0, Math.min(1, expected(u, v)));
      assert.ok(Math.abs(data[i * 4] - value) < 1, ops + " pixel " + i);
      assert.equal(data[i * 4 + 3], 255);
    }
  }
  check("u", [], (u) => u);
  check("v", [], (_, v) => v);
  check("uv-ar", [], (u, v) => Math.sqrt(Math.abs(u - v)));
  check("uip**svi*c+", [2], (u, v) => Math.sin(u * Math.PI * 2) + Math.cos(v * Math.PI));
  check("p~r", [1], () => 0);
  check("uvt", [], (u, v) => Math.atan2(u, v));
  check("puvl", [0.2], (u, v) => 0.2 + (u - 0.2) * v);
  check("up/", [1e-7], () => 0);
  check("up/", [0.5], (u) => u / 0.5);
  check("uvmpM", [0.25], (u, v) => Math.max(0.25, Math.min(u, v)));
});

test("GLSL uses uniform slots and rejects unrecognized operations", () => {
  assert.equal(glsl("p" + "p+".repeat(23)).endsWith("+params[5].w)"), true);
  assert.throws(() => glsl("p" + "p+".repeat(24)));
  assert.throws(() => glsl("u;"));
  assert.throws(() => glsl("uv"));
  assert.throws(() => glsl("u+"));
  assert.throws(() => glsl("s"));
  assert.throws(() => glsl("u" + "s".repeat(64)));
});
