// Shader and Particles for Canvas: the math and the drawing contract of the
// engine, without a browser. Run with `node --test tests/film_effects.cjs`.
// Tests that read real pixels need @napi-rs/canvas and are skipped without it,
// for example NODE_PATH=target/render/node_modules after the README install.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

let native = null;
try {
  native = require("@napi-rs/canvas");
} catch {}
const pixels = { skip: !native && "needs @napi-rs/canvas" };

const read = (file) => fs.readFileSync(path.join(__dirname, "..", "src", "codegen", file), "utf8");
// Each load is a fresh copy of the runtime with its own caches, in strict mode
// like the video encoder, with the surface factory as the only host function.
const load = (file, exports, surface) =>
  vm.compileFunction('"use strict";\n' + read(file) + "\nreturn {" + exports + "};", ["__ae_filmSurface"])(surface);
const shader = (surface) =>
  load(
    "film_shader.js",
    "draw: __ae_filmShader, options: __ae_filmShaderOptions, compile: __ae_filmShaderCompile," +
      "raster: __ae_filmShaderRaster, grid: __ae_filmShaderGrid, kinds: __ae_filmShaderKinds, state: __ae_filmShaderState",
    surface,
  );
const particles = (surface) =>
  load(
    "film_particles.js",
    "draw: __ae_filmParticles, options: __ae_filmParticleOptions, random: __ae_filmParticleRandom," +
      "hop: __ae_filmParticleHop, frame: __ae_filmParticleFrame, data: __ae_filmParticleData",
    surface,
  );

// A 2D context that records calls and keeps the state that save() must protect.
function recorder(scale = 1) {
  const calls = [];
  const stack = [];
  const kept = ["globalAlpha", "globalCompositeOperation", "fillStyle", "strokeStyle", "lineWidth", "lineCap"].concat([
    "imageSmoothingEnabled",
    "imageSmoothingQuality",
    "dash",
  ]);
  const ctx = {
    calls,
    globalAlpha: 0.5,
    globalCompositeOperation: "multiply",
    fillStyle: "#123456",
    strokeStyle: "#654321",
    lineWidth: 7,
    lineCap: "butt",
    imageSmoothingEnabled: false,
    imageSmoothingQuality: "medium",
    dash: [4, 2],
    save: () => stack.push(kept.map((name) => ctx[name])),
    restore: () => stack.pop().forEach((value, i) => (ctx[kept[i]] = value)),
    depth: () => stack.length,
    setLineDash: (dash) => (ctx.dash = dash),
    getTransform: () => ({ a: scale, b: 0, c: 0, d: scale, e: 0, f: 0 }),
    createRadialGradient: () => ({ addColorStop() {} }),
    createImageData: (width, height) => ({ width, height, data: new Uint8ClampedArray(width * height * 4) }),
  };
  const drawing = ["beginPath", "rect", "clip", "moveTo", "lineTo", "arc", "fill", "stroke", "fillRect", "clearRect"];
  for (const name of drawing.concat(["drawImage", "putImageData"])) ctx[name] = (...args) => calls.push([name, ...args]);
  ctx.state = () => kept.map((name) => ctx[name]);
  ctx.count = (name) => calls.filter((call) => call[0] === name).length;
  return ctx;
}

// Surfaces without pixels. `gl` stands in for a WebGL context when given.
function surfaces(gl) {
  const made = [];
  const create = (width, height) => {
    const pen = recorder();
    const canvas = {
      width,
      height,
      pen,
      listeners: {},
      addEventListener: (name, fn) => (canvas.listeners[name] = fn),
      getContext: (type) => (type === "2d" ? pen : gl || null),
    };
    made.push(canvas);
    return canvas;
  };
  create.made = made;
  return create;
}

function fakeGl({ links = true, precision = 23 } = {}) {
  const log = { sources: [], draws: 0, created: 0, deleted: 0, uniforms: {}, viewport: null, lost: false };
  const gl = {
    log,
    getShaderPrecisionFormat: () => ({ precision }),
    isContextLost: () => log.lost,
    createProgram: () => ({ id: ++log.created }),
    createShader: () => ({}),
    createBuffer: () => ({}),
    shaderSource: (_, text) => log.sources.push(text),
    getProgramParameter: () => links,
    deleteProgram: () => log.deleted++,
    getUniformLocation: (_, name) => name,
    uniform3f: (name, ...values) => (log.uniforms[name] = values),
    viewport: (...box) => (log.viewport = box),
    drawArrays: () => log.draws++,
  };
  const quiet = ["bindBuffer", "bufferData", "enableVertexAttribArray", "vertexAttribPointer", "compileShader"];
  for (const name of quiet.concat(["attachShader", "deleteShader", "bindAttribLocation", "linkProgram", "useProgram"])) {
    gl[name] = () => {};
  }
  return gl;
}

// What a real context reports of its saved state and transform. Fill and
// stroke colors are checked by drawing: @napi-rs/canvas restores them but
// keeps reporting the inner value after restore().
function settings(ctx) {
  const { a, b, c, d, e, f } = ctx.getTransform();
  const kept = [ctx.globalAlpha, ctx.globalCompositeOperation, ctx.lineWidth, ctx.lineCap, ctx.imageSmoothingEnabled];
  return kept.concat([ctx.imageSmoothingQuality, ctx.getLineDash().join(), a, b, c, d, e, f]);
}

const near = (a, b, tolerance) => Math.abs(a - b) <= tolerance;
const kinds = ["aurora", "ocean", "plasma"];
const weather = ["snow", "rain", "sparks", "stars"];

test("shader options clamp every prop and fall back per kind", () => {
  const { options } = shader();
  assert.deepEqual(options(undefined), {
    kind: "aurora",
    color: [0x35 / 255, 0xe0 / 255, 0xa1 / 255],
    accent: [0x8a / 255, 0x5c / 255, 0xf6 / 255],
    speed: 100,
    intensity: 80,
    glsl: "",
  });
  const o = options({ kind: "ocean", color: "#FF0080", accent: "#00ff00", speed: 900, intensity: -4 });
  assert.deepEqual([o.kind, o.color, o.accent, o.speed, o.intensity], ["ocean", [1, 0, 128 / 255], [0, 1, 0], 300, 0]);
  const odd = options({ kind: "typo", color: "red", accent: 7, speed: NaN, intensity: 33.6, glsl: 5 });
  assert.deepEqual([odd.kind, odd.speed, odd.intensity, odd.glsl], ["aurora", 100, 34, ""]);
  assert.deepEqual(odd.color, options({}).color);
  assert.equal(options({ glsl: "x".repeat(601) }).glsl, "");
  assert.equal(options({ kind: "toString" }).kind, "aurora");
});

test("only the expression language reaches GLSL, in canonical form", () => {
  const { compile, kinds: programs } = shader();
  assert.equal(
    compile(" sin( x*3 )+.5 ", true).glsl,
    "float f = (sin((x * 3.0)) + 0.5);\nfloat v = (clamp(f, 0.0, 1.0) * k);\n" +
      "float p = (1.0 - v);\nfloat q = v;\nfloat l = 0.0;",
  );
  assert.match(compile("-x - -y * 0.0000001", true).glsl, /^float f = \(\(-x\) - \(\(-y\) \* 1e-7\)\);/);
  const rejected = [
    "",
    "x +",
    "alert(1)",
    "x; y",
    "x = 1",
    "constructor",
    "__proto__",
    "toString",
    "this",
    "x.y",
    "x[0]",
    "`x`",
    "'x'",
    '"x"',
    "sin",
    "sin()",
    "sin(x, y)",
    "mix(x, y)",
    "x ** 2",
    "x ^ 2",
    "x % 2",
    "x > y",
    "x ? y : t",
    "1e5",
    "0x10",
    "1.2.3",
    "12345678901234567",
    "x // note",
    "x /* note */",
    "gl_FragColor",
    "texture2D(x, y)",
    "k",
    "p",
    "(x",
    "x)",
    "()",
    "sin(x))",
    "1.0; } void main() { discard",
    "x" + " + x".repeat(130),
  ];
  for (const source of rejected) assert.equal(compile(source, true), null, JSON.stringify(source));
  assert.ok(compile("(".repeat(100) + "x" + ")".repeat(100), true));
  // Whatever is accepted is emitted from the fixed vocabulary alone.
  const words = new Set(["float", "f", "v", "p", "q", "l", "k", "x", "y", "t", "aspect"]);
  for (const name of ["sin", "cos", "tan", "abs", "sign", "floor", "ceil", "sqrt", "exp", "fract"]) words.add(name);
  for (const name of ["min", "max", "pow", "atan", "mod", "step", "mix", "clamp", "smoothstep"]) words.add(name);
  const pieces = ["x", "y", "t", "pi", "aspect", "1", "2.5", ".25", "(", ")", ",", "+", "-", "*", "/", " "];
  pieces.push("sin", "mix", "clamp", "pow", "k", "window", "=", ";", "{", "$", "\\", "\n", "e3", "#");
  let state = 12345;
  const next = (n) => (state = (Math.imul(state, 1664525) + 1013904223) >>> 0) % n;
  let accepted = 0;
  for (let round = 0; round < 4000; ++round) {
    const source = Array.from({ length: 1 + next(9) }, () => pieces[next(pieces.length)]).join("");
    const program = compile(source, true);
    if (!program) continue;
    accepted++;
    assert.match(program.glsl, /^[A-Za-z0-9 .,()+*\/=;\n-]+$/);
    for (const word of program.glsl.match(/[A-Za-z_]\w*/g)) assert.ok(words.has(word) || /^e\d+$/.test(word), word);
  }
  assert.ok(accepted > 100);
  for (const kind of kinds) {
    const program = compile(programs[kind].source, false);
    assert.match(program.glsl, /^(float [a-z]+ = [a-z0-9 .,()+*\/-]+;\n?)+$/);
    for (const output of ["p", "q", "l"]) assert.match(program.glsl, new RegExp("float " + output + " = "));
  }
});

test("a custom expression has GLSL meaning at the centre of every cell", () => {
  const { raster } = shader();
  const mod = (a, b) => a - b * Math.floor(a / b);
  const smooth = (lo, hi, a) => {
    const k = Math.min(1, Math.max(0, (a - lo) / (hi - lo)));
    return k * k * (3 - 2 * k);
  };
  const cases = [
    ["x", (x) => x],
    ["y", (x, y) => y],
    ["t / 4", (x, y, t) => t / 4],
    ["aspect / 2", (x, y, t, aspect) => aspect / 2],
    ["2 - 1 - 0.5 + x * 0", () => 0.5],
    ["1 / 2 / 2", () => 0.25],
    ["0.1 + 2 * 0.25", () => 0.6],
    ["(0.1 + 2) * 0.25", () => 0.525],
    ["-x + 1", (x) => 1 - x],
    ["- -x", (x) => x],
    ["+x * y", (x, y) => x * y],
    ["0.5 + 0.5 * sin(x * 12.0 + t) * cos(y * 9.0 - t * 0.5)", (x, y, t) => 0.5 + 0.5 * Math.sin(x * 12 + t) * Math.cos(y * 9 - t * 0.5)],
    ["tan(x) / 2", (x) => Math.tan(x) / 2],
    ["abs(x - 0.5) * 2", (x) => Math.abs(x - 0.5) * 2],
    ["sign(x - 0.5) * 0.5 + 0.5", (x) => Math.sign(x - 0.5) * 0.5 + 0.5],
    ["floor(x * 4) / 4", (x) => Math.floor(x * 4) / 4],
    ["ceil(y * 4) / 4", (x, y) => Math.ceil(y * 4) / 4],
    ["sqrt(y)", (x, y) => Math.sqrt(y)],
    ["exp(-x * 3)", (x) => Math.exp(-x * 3)],
    ["fract(x * 5 + t)", (x, y, t) => x * 5 + t - Math.floor(x * 5 + t)],
    ["min(x, y)", (x, y) => Math.min(x, y)],
    ["max(x, y)", (x, y) => Math.max(x, y)],
    ["pow(x, 2.5)", (x) => x ** 2.5],
    ["atan(y - 0.5, x - 0.5) / (2 * pi) + 0.5", (x, y) => Math.atan2(y - 0.5, x - 0.5) / (2 * Math.PI) + 0.5],
    ["mod(x * 7 - 3, 0.3) / 0.3", (x) => mod(x * 7 - 3, 0.3) / 0.3],
    ["step(0.5, x) * 0.8", (x) => (x < 0.5 ? 0 : 0.8)],
    ["mix(0.1, 0.9, x)", (x) => 0.1 + 0.8 * x],
    ["clamp(x * 3 - 1, 0.2, 0.7)", (x) => Math.min(0.7, Math.max(0.2, x * 3 - 1))],
    ["smoothstep(0.2, 0.8, y)", (x, y) => smooth(0.2, 0.8, y)],
    ["x * 5 - 2", (x) => x * 5 - 2],
    ["sqrt(x - 0.5)", (x) => (x < 0.5 ? 0 : Math.sqrt(x - 0.5))],
    ["1 / (x - x)", () => 1],
  ];
  const [w, h, seconds, speed] = [300, 200, 1.5, 150];
  for (const [glsl, expect] of cases) {
    const { width, height, data } = raster(w, h, seconds, { glsl, speed, intensity: 100, color: "#000000", accent: "#FFFFFF" });
    for (let j = 0; j < height; ++j) {
      for (let i = 0; i < width; ++i) {
        const wanted = expect((i + 0.5) / width, (j + 0.5) / height, (seconds * speed) / 100, w / h);
        const at = (j * width + i) * 4;
        assert.ok(near(data[at], 255 * Math.min(1, Math.max(0, wanted)), 0.51), glsl + " at " + i + "," + j);
        assert.deepEqual([data[at + 1], data[at + 2], data[at + 3]], [data[at], data[at], 255]);
      }
    }
  }
  // Intensity is how far the color moves towards the accent.
  const half = raster(w, h, 0, { glsl: "1", intensity: 50, color: "#204060", accent: "#60C0FF" }).data;
  assert.deepEqual([half[0], half[1], half[2]], [64, 128, 176]);
  const none = raster(w, h, 0, { glsl: "x", intensity: 0, color: "#204060" }).data;
  assert.deepEqual([none[0], none[1], none[2]], [32, 64, 96]);
});

test("built-in fields are bounded, seekable and driven by every prop", () => {
  const { raster, grid } = shader();
  assert.deepEqual(grid(960, 540), [171, 96]);
  assert.deepEqual(grid(1920, 1080), grid(960, 540));
  assert.deepEqual(grid(100, 100), [128, 128]);
  for (const [w, h] of [[4096, 1], [1, 4096], [1, 1], [7, 3]]) {
    const [width, height] = grid(w, h);
    assert.ok(width >= 8 && width <= 256 && height >= 8 && height <= 256);
  }
  for (const kind of kinds) {
    const at = (seconds, extra) => Buffer.from(raster(960, 540, seconds, { kind, ...extra }).data);
    const first = at(1.25);
    assert.equal(first.length, 171 * 96 * 4);
    for (let i = 3; i < first.length; i += 4) assert.equal(first[i], 255);
    const later = at(7);
    assert.ok(!first.equals(later), kind + " moves");
    assert.ok(first.equals(at(1.25)), kind + " repeats after seeking back");
    assert.ok(first.equals(at(2.5, { speed: 50 })), kind + " speed scales the clock");
    assert.ok(at(0).equals(at(99, { speed: 0 })), kind + " speed 0 freezes");
    assert.ok(at(0).equals(at(NaN)), kind + " tolerates a missing clock");
    assert.ok(!first.equals(at(1.25, { intensity: 20 })));
    assert.ok(!first.equals(at(1.25, { color: "#FF0000" })));
    assert.ok(!first.equals(at(1.25, { accent: "#FF0000" })));
    assert.ok(first.equals(at(1.25, { glsl: "alert(1)" })), kind + " ignores a rejected expression");
    // The picture is neither flat nor burnt out, and no channel leaves its range.
    const levels = new Set();
    let burnt = 0;
    for (let i = 0; i < first.length; i += 4) {
      levels.add(first[i + 1]);
      if (first[i] === 255 && first[i + 1] === 255 && first[i + 2] === 255) burnt++;
    }
    assert.ok(levels.size > 40, kind + " has detail");
    assert.ok(burnt < first.length / 4 / 20, kind + " keeps its color");
    // Twice the resolution with the same shape samples the very same grid.
    const wide = raster(1920, 1080, 1.25, { kind }).data;
    assert.ok(first.equals(Buffer.from(wide)), kind + " ignores the resolution");
    // Smooth in time: one frame at 30 fps changes little.
    const next = at(1.25 + 1 / 30);
    let change = 0;
    for (let i = 0; i < first.length; ++i) change += Math.abs(first[i] - next[i]);
    assert.ok(change / first.length < 4, kind + " has no jumps between frames");
  }
});

test("the CPU path draws once per frame, restores the context and never grows", () => {
  const create = surfaces();
  const { draw, state } = shader(create);
  const ctx = recorder();
  const before = ctx.state();
  for (let frame = 0; frame < 120; ++frame) draw(ctx, 960, 540, frame / 30, { kind: kinds[frame % 3] });
  assert.deepEqual(ctx.state(), before);
  assert.equal(ctx.depth(), 0);
  assert.equal(ctx.calls.length, 120);
  // One probe for WebGL and one scratch buffer, however long it runs.
  assert.deepEqual(create.made.map((canvas) => [canvas.width, canvas.height]), [[1, 1], [171, 96]]);
  const scratch = create.made[1];
  assert.deepEqual(ctx.calls[119], ["drawImage", scratch, 0, 0, 960, 540]);
  assert.equal(scratch.pen.count("putImageData"), 120);
  // Thirty custom programs later the cache still holds eight.
  for (let n = 0; n < 30; ++n) draw(ctx, 960, 540, 0, { glsl: "sin(x * " + n + ")" });
  assert.equal(state.programs.size, 8);
  assert.equal(create.made.length, 2);
  // A new shape replaces the scratch buffer instead of adding one.
  draw(ctx, 300, 300, 0, {});
  assert.equal(state.cpu.width, 128);
  for (const [w, h] of [[0, 10], [10, 0], [-5, 5], [NaN, 5], [Infinity, 5]]) {
    const idle = recorder();
    draw(idle, w, h, 0, {});
    assert.equal(idle.calls.length, 0);
  }
});

test("WebGL compiles each program once, feeds the clock and survives failure", () => {
  const gl = fakeGl();
  const create = surfaces(gl);
  const { draw, state } = shader(create);
  const ctx = recorder(2);
  const before = ctx.state();
  const options = { kind: "plasma", speed: 200, intensity: 40, color: "#FF0000", accent: "#0000FF" };
  for (let frame = 0; frame < 5; ++frame) draw(ctx, 480, 270, frame, options);
  assert.equal(gl.log.sources.length, 2);
  assert.equal(gl.log.draws, 5);
  assert.deepEqual(gl.log.uniforms, { u_f: [8, 480 / 270, 0.4], u_c: [1, 0, 0], u_a: [0, 0, 1] });
  // The target is twice as dense as the logical size.
  const [target] = create.made;
  assert.deepEqual([create.made.length, target.width, target.height, gl.log.viewport], [1, 960, 540, [0, 0, 960, 540]]);
  assert.deepEqual(ctx.calls, Array(5).fill(["drawImage", target, 0, 0, 480, 270]));
  assert.deepEqual(ctx.state(), before);
  assert.ok(gl.log.sources[1].includes(state.programs.get("plasma").glsl));
  // The GPU never renders more than 1280 pixels across.
  draw(recorder(4), 960, 540, 0, options);
  assert.deepEqual([target.width, target.height], [1280, 720]);
  // An author's text reaches the shader only after it has been rewritten.
  draw(ctx, 480, 270, 0, { glsl: "  sin(x*3)   " });
  assert.ok(gl.log.sources[3].includes("float f = sin((x * 3.0));"));
  draw(ctx, 480, 270, 0, { kind: "ocean", glsl: "1.0; } void main() { discard" });
  assert.ok(gl.log.sources[5].includes(state.programs.get("ocean").glsl));
  assert.ok(!gl.log.sources.join("\n").includes("discard"));
  // Programs are deleted when they leave the cache.
  for (let n = 0; n < 30; ++n) draw(ctx, 480, 270, 0, { glsl: "cos(y * " + n + ")" });
  assert.ok(gl.log.created - gl.log.deleted <= 8);
  // A lost context falls back to the CPU and recompiles when it returns.
  const event = { prevented: false, preventDefault: () => (event.prevented = true) };
  target.listeners.webglcontextlost(event);
  gl.log.lost = true;
  const compiled = gl.log.sources.length;
  const frames = gl.log.draws;
  draw(ctx, 480, 270, 1, options);
  assert.ok(event.prevented);
  assert.deepEqual([gl.log.draws, create.made.length], [frames, 2]);
  assert.equal(ctx.calls.at(-1)[1], create.made[1]);
  gl.log.lost = false;
  draw(ctx, 480, 270, 2, options);
  assert.deepEqual([gl.log.draws, gl.log.sources.length], [frames + 1, compiled + 2]);
  assert.equal(ctx.calls.at(-1)[1], target);

  for (const broken of [fakeGl({ links: false }), fakeGl({ precision: 0 })]) {
    const made = surfaces(broken);
    const fallback = shader(made);
    const pen = recorder();
    for (let frame = 0; frame < 4; ++frame) fallback.draw(pen, 480, 270, frame, {});
    // Neither a failed link nor a coarse GPU is retried on every frame.
    assert.ok(broken.log.sources.length <= 2);
    assert.equal(broken.log.draws, 0);
    assert.equal(pen.calls.length, 4);
    assert.equal(pen.calls[3][1], made.made[1]);
  }
  const throwing = fakeGl();
  throwing.drawArrays = () => {
    throw Error("driver");
  };
  const made = surfaces(throwing);
  const pen = recorder();
  const guarded = shader(made);
  guarded.draw(pen, 480, 270, 0, {});
  guarded.draw(pen, 480, 270, 1, {});
  assert.deepEqual([pen.calls.length, pen.depth(), guarded.state.gl], [2, 0, null]);
});

test("shader fallback paints real pixels in logical units", pixels, () => {
  const { draw } = shader(native.createCanvas);
  const paint = (scale, seconds, options) => {
    const canvas = native.createCanvas(240 * scale, 135 * scale);
    const ctx = canvas.getContext("2d");
    ctx.scale(scale, scale);
    ctx.globalAlpha = 0.2;
    ctx.globalCompositeOperation = "screen";
    ctx.imageSmoothingEnabled = false;
    ctx.fillStyle = "#010203";
    const before = settings(ctx);
    draw(ctx, 240, 135, seconds, options);
    assert.deepEqual(settings(ctx), before);
    return Buffer.from(canvas.data());
  };
  for (const kind of kinds) {
    const once = paint(1, 2, { kind });
    assert.ok(!once.equals(paint(1, 3, { kind })));
    paint(1, 9, { kind: "plasma" });
    assert.ok(once.equals(paint(1, 2, { kind })), kind + " repeats a frame exactly");
    // Opaque to the last pixel, and the same picture at twice the density.
    const dense = paint(2, 2, { kind });
    let error = 0;
    for (let y = 0; y < 135; ++y) {
      for (let x = 0; x < 240; ++x) {
        const at = (y * 240 + x) * 4;
        assert.equal(once[at + 3], 255);
        const twice = (y * 2 * 480 + x * 2) * 4;
        for (let c = 0; c < 3; ++c) error += Math.abs(once[at + c] - dense[twice + c]);
      }
    }
    assert.ok(error / (240 * 135 * 3) < 3, kind + " is independent of pixel density");
  }
});

test("particle options clamp every prop and default per kind", () => {
  const { options } = particles();
  assert.deepEqual(options(undefined), {
    kind: "snow",
    count: 140,
    seed: 1,
    wind: 0,
    gravity: 100,
    speed: 100,
    size: 5,
    color: "#FFFFFF",
    opacity: 100,
  });
  assert.deepEqual(
    options({ kind: "sparks", count: 9e9, seed: -3, wind: 5000, gravity: -5000, speed: 301, size: 0, color: "#abcdef", opacity: 250 }),
    { kind: "sparks", count: 2000, seed: 0, wind: 1000, gravity: -1000, speed: 300, size: 1, color: "#abcdef", opacity: 100 },
  );
  const odd = options({ kind: "haze", count: "12", seed: 70000, size: 2.4, color: "blue", opacity: null });
  assert.deepEqual([odd.kind, odd.count, odd.seed, odd.size, odd.color, odd.opacity], ["snow", 140, 65535, 2, "#FFFFFF", 100]);
  assert.equal(options({ kind: "stars" }).gravity, 0);
});

test("the seeded generator is uniform and independent of history", () => {
  const { random } = particles();
  let sum = 0;
  const cells = new Array(10).fill(0);
  for (let i = 0; i < 20000; ++i) {
    const value = random(7, i, 3);
    assert.ok(value >= 0 && value < 1);
    sum += value;
    cells[Math.floor(value * 10)]++;
  }
  assert.ok(near(sum / 20000, 0.5, 0.01));
  for (const hits of cells) assert.ok(near(hits, 2000, 200));
  assert.equal(random(7, 42, 3), particles().random(7, 42, 3));
  assert.notEqual(random(7, 42, 3), random(8, 42, 3));
  assert.notEqual(random(7, 42, 3), random(7, 43, 3));
  assert.notEqual(random(7, 42, 3), random(7, 42, 4));
});

test("every kind is a pure function of time, seed and props", () => {
  const { options, frame, data } = particles();
  const [w, h] = [960, 540];
  const at = (seconds, extra, engine) => {
    const o = options(extra);
    const count = (engine || frame)(o, w, h, seconds);
    assert.equal(count, o.count);
    return Array.from((engine ? engine.data : data).subarray(0, count * 6));
  };
  for (const kind of weather) {
    const base = { kind, count: 300, seed: 9, wind: 20 };
    const first = at(3.2, base);
    assert.equal(first.length, 1800);
    assert.ok(first.every(Number.isFinite));
    for (let i = 0; i < 300; ++i) {
      const [radius, alpha] = [first[i * 6 + 4], first[i * 6 + 5]];
      assert.ok(radius > 0 && radius <= options(base).size && alpha >= 0 && alpha <= 1, kind);
    }
    assert.notDeepEqual(first, at(9.7, base), kind + " moves");
    assert.deepEqual(at(3.2, base), first, kind + " repeats after seeking back");
    assert.deepEqual(at(6.4, { ...base, speed: 50 }), first, kind + " speed scales the clock");
    assert.deepEqual(at(50, { ...base, speed: 0 }), at(0, base), kind + " speed 0 freezes");
    assert.notDeepEqual(at(3.2, { ...base, seed: 10 }), first, kind + " follows the seed");
    assert.deepEqual(at(3.2, { ...base, count: 120 }), first.slice(0, 720), kind + " count does not reshuffle");
    // A second copy of the runtime that never saw other frames agrees.
    const fresh = particles();
    const engine = Object.assign((o, ...rest) => fresh.frame(o, ...rest), { data: fresh.data });
    assert.deepEqual(at(3.2, base, engine), first, kind + " keeps no history");
  }
});

test("snow, rain and stars follow wind and gravity and wrap out of sight", () => {
  const { options, frame, data } = particles();
  const [w, h] = [960, 540];
  // Mean velocity in pixels per second, ignoring the instant a particle wraps.
  const velocity = (extra) => {
    const o = options({ count: 400, ...extra });
    frame(o, w, h, 2);
    const before = Array.from(data.subarray(0, o.count * 6));
    frame(o, w, h, 2.05);
    let vx = 0,
      vy = 0,
      n = 0;
    for (let i = 0; i < o.count; ++i) {
      const dx = data[i * 6] - before[i * 6],
        dy = data[i * 6 + 1] - before[i * 6 + 1];
      if (Math.abs(dx) > w / 2 || Math.abs(dy) > h / 2) continue;
      vx += dx / 0.05;
      vy += dy / 0.05;
      n++;
    }
    return [vx / n, vy / n];
  };
  for (const kind of ["snow", "rain"]) {
    const [, down] = velocity({ kind });
    assert.ok(down > 0, kind + " falls");
    assert.ok(velocity({ kind, gravity: -100 })[1] < 0, kind + " rises with negative gravity");
    assert.ok(near(velocity({ kind, gravity: 200 })[1], 2 * down, down * 0.2), kind + " gravity is a percentage");
    assert.ok(velocity({ kind, wind: 60 })[0] > 0 && velocity({ kind, wind: -60 })[0] < 0, kind + " follows the wind");
  }
  // Rain crosses the picture in about a second and wind 100 leans it 45 degrees.
  const [across, down] = velocity({ kind: "rain", wind: 100 });
  assert.ok(down > 0.6 * h && down < 1.6 * h);
  assert.ok(near(across, down, 1));
  assert.ok(velocity({ kind: "snow" })[1] < 0.2 * h);
  const o = options({ kind: "rain", wind: 100, count: 50 });
  frame(o, w, h, 1);
  for (let i = 0; i < 50; ++i) {
    const [x, y, tx, ty] = data.subarray(i * 6, i * 6 + 4);
    assert.ok(tx < x && ty < y, "the streak trails behind the drop");
    assert.ok(near(x - tx, y - ty, 0.01));
  }
  // Stars stay put unless asked to drift, and they twinkle.
  assert.deepEqual(velocity({ kind: "stars" }), [0, 0]);
  assert.ok(velocity({ kind: "stars", wind: 100 })[0] > 0);
  assert.ok(velocity({ kind: "stars", gravity: 100 })[1] > 0);
  const stars = options({ kind: "stars", count: 100 });
  frame(stars, w, h, 0);
  const dim = Array.from(data.subarray(0, 600));
  frame(stars, w, h, 1.3);
  assert.ok(dim.some((value, i) => i % 6 === 5 && Math.abs(value - data[i]) > 0.05));
  // A jump from one edge to the other only happens where nothing is drawn.
  // Steps are short enough that a particle moves less than a pixel between samples.
  const journeys = [
    [{ kind: "snow", wind: 80 }, 1 / 100, 1500],
    [{ kind: "rain", wind: -150, gravity: 300 }, 1 / 4000, 2400],
    [{ kind: "stars", wind: 400, gravity: -400 }, 1 / 50, 2000],
  ];
  for (const [extra, tick, steps] of journeys) {
    const moving = options({ count: 120, size: 12, ...extra });
    const hidden = (p) => {
      const reach = p[4] * 1.9 - 1;
      const out = (x, y) => x < -reach || x > w + reach || y < -reach || y > h + reach;
      return out(p[0], p[1]) && out(p[2], p[3]);
    };
    let jumps = 0;
    let last = null;
    for (let step = 0; step < steps; ++step) {
      frame(moving, w, h, step * tick);
      const now = Array.from(data.subarray(0, moving.count * 6));
      for (let i = 0; last && i < moving.count; ++i) {
        const a = last.slice(i * 6, i * 6 + 6),
          b = now.slice(i * 6, i * 6 + 6);
        if (Math.hypot(a[0] - b[0], a[1] - b[1]) < 2) continue;
        jumps++;
        assert.ok(hidden(a) && hidden(b), extra.kind + " wraps out of sight");
      }
      last = now;
    }
    assert.ok(jumps > 20, extra.kind + " wraps");
  }
});

test("a spark flies a parabola, bounces lower each time and comes to rest", () => {
  const { hop } = particles();
  const [rise, pull, bounce] = [400, 900, 0.5];
  const first = (2 * rise) / pull;
  const state = (age) => {
    const out = [0, 0, 0];
    hop(age, rise, pull, bounce, out);
    return out;
  };
  assert.deepEqual(state(0), [0, 0, 0]);
  // Free flight until the first contact.
  for (const age of [0.1, 0.3, 0.44, 0.8]) {
    assert.ok(near(state(age)[0], rise * age - (pull * age * age) / 2, 1e-9));
    assert.equal(state(age)[2], 0);
    assert.equal(state(age)[1], age);
  }
  // Flight n starts when the ones before it end and peaks bounce squared lower.
  let start = 0;
  for (let n = 0; n <= 3; ++n) {
    const length = first * bounce ** n;
    const peak = (rise * bounce ** n) ** 2 / (2 * pull);
    assert.ok(near(state(start + length / 2)[0], peak, 1e-9), "peak of flight " + n);
    assert.ok(state(start + 1e-6)[0] < 1e-3 && state(start + length - 1e-6)[0] < 1e-3);
    if (n) assert.ok(near(state(start + 1e-4)[2], 1, 2e-3) && state(start + 0.1)[2] < 0.5, "it flashes on contact");
    start += length;
  }
  // After the third bounce it lies on the floor and slides slowly.
  assert.equal(state(start + 0.01)[0], 0);
  assert.equal(state(start + 5)[0], 0);
  // It never sinks, never teleports, and friction only ever slows it along the floor.
  let last = state(0);
  let speed = Infinity;
  for (let age = 0.001; age < 4; age += 0.001) {
    const now = state(age);
    assert.ok(now[0] >= 0);
    assert.ok(Math.abs(now[0] - last[0]) <= rise * 0.001 + 1e-9);
    const step = (now[1] - last[1]) / 0.001;
    assert.ok(step > 0 && step <= speed + 1e-9);
    speed = step;
    last = now;
  }
  assert.ok(near(speed, 0.6 ** 3, 1e-9));
  // Without gravity it flies straight and never touches anything.
  hop(2, rise, 0, bounce, last);
  assert.deepEqual(last, [800, 2, 0]);
});

test("sparks rise from the floor, stay above it and mirror under negative gravity", () => {
  const { options, frame, data } = particles();
  const [w, h] = [960, 540];
  const o = options({ kind: "sparks", count: 200, seed: 5, size: 4 });
  const floor = h - 2;
  let highest = h,
    bounced = 0,
    flown = 0,
    reborn = 0,
    last = null;
  for (let step = 0; step <= 720; ++step) {
    frame(o, w, h, step / 120);
    const now = Array.from(data.subarray(0, o.count * 6));
    for (let i = 0; i < o.count; ++i) {
      const [x, y, tx, ty, radius, alpha] = now.slice(i * 6, i * 6 + 6);
      assert.ok(y <= floor + 1e-3 && ty <= floor + 1e-3, "nothing sinks into the floor");
      assert.ok(radius <= 2 && alpha >= 0 && alpha <= 1);
      highest = Math.min(highest, y);
      if (!last) continue;
      const [px, py, , , , faded] = last.slice(i * 6, i * 6 + 6);
      // A spark is reborn at the source once it has faded out. Otherwise it moves smoothly.
      if (Math.hypot(x - px, y - py) > 30) {
        reborn++;
        assert.ok(faded < 0.02 && near(tx, w / 2, 1e-3) && near(ty, floor, 1e-3), "rebirth is invisible");
      }
      if (py < floor - 20) flown++;
      // It was falling and now it climbs again: a bounce.
      const before = last[i * 6 + 3];
      if (py > before && y < py && py > floor - 12 && Math.hypot(x - px, y - py) <= 30) bounced++;
    }
    last = now;
  }
  assert.ok(highest < h * 0.55 && highest > -h, "the fountain reaches into the picture");
  assert.ok(reborn > 100 && flown > 1000 && bounced > 100, "sparks are reborn, fly and bounce");
  // Heavier sparks stay lower. Without gravity nothing comes back down.
  const top = (extra) => {
    let min = Infinity;
    for (let step = 0; step < 200; ++step) {
      frame(options({ kind: "sparks", count: 100, seed: 5, ...extra }), w, h, step / 20);
      for (let i = 0; i < 100; ++i) min = Math.min(min, data[i * 6 + 1]);
    }
    return min;
  };
  assert.ok(top({ gravity: 400 }) > top({ gravity: 100 }) + 100);
  assert.ok(top({ gravity: 0 }) < -h);
  // Negative gravity is the same fountain hanging from the ceiling.
  frame(o, w, h, 2.75);
  const upright = Array.from(data.subarray(0, 1200));
  frame(options({ kind: "sparks", count: 200, seed: 5, size: 4, gravity: -100 }), w, h, 2.75);
  for (let i = 0; i < 1200; ++i) {
    assert.ok(near(data[i], i % 6 === 1 || i % 6 === 3 ? h - upright[i] : upright[i], 1e-3));
  }
  // Wind pushes the whole fountain sideways.
  const lean = (wind) => {
    let sum = 0;
    for (let step = 0; step < 100; ++step) {
      frame(options({ kind: "sparks", count: 100, wind }), w, h, step / 10);
      for (let i = 0; i < 100; ++i) sum += data[i * 6] - w / 2;
    }
    return sum;
  };
  assert.ok(lean(300) > lean(0) + 1e4 && lean(-300) < lean(0) - 1e4);
});

test("particles draw a bounded number of shapes and leave the context as it was", () => {
  const create = surfaces();
  const { draw } = particles(create);
  for (const kind of weather) {
    const ctx = recorder();
    const before = ctx.state();
    for (let frame = 0; frame < 40; ++frame) draw(ctx, 960, 540, frame / 30, { kind, count: 250, wind: 30 });
    assert.deepEqual(ctx.state(), before, kind);
    assert.equal(ctx.depth(), 0);
    assert.deepEqual(ctx.calls.at(-1), ["beginPath"], kind + " leaves no path behind");
    assert.equal(ctx.count("clip"), 40);
    const shapes = ctx.count("fill") + ctx.count("stroke") + ctx.count("fillRect") + ctx.count("drawImage");
    assert.ok(shapes > 40 * 100 && shapes <= 40 * (2 * 250 + 1), kind + " draws " + shapes);
    for (const call of ctx.calls) assert.ok(call.slice(1).every((v) => typeof v !== "number" || Number.isFinite(v)));
  }
  // One sprite for the three kinds that glow, and none for rain.
  assert.deepEqual(create.made.map((canvas) => [canvas.width, canvas.height]), [[64, 64], [64, 64]]);
  const ctx = recorder();
  for (const options of [{ count: 0 }, { opacity: 0 }]) draw(ctx, 960, 540, 1, options);
  for (const [w, h] of [[0, 540], [960, -1], [NaN, 540], [960, Infinity]]) draw(ctx, w, h, 1, {});
  assert.equal(ctx.calls.length, 0);
  draw(ctx, 960, 540, NaN, { kind: "sparks" });
  assert.ok(ctx.calls.length > 0);
  // Colors that change every frame reuse four sprites.
  for (let frame = 0; frame < 300; ++frame) {
    draw(ctx, 960, 540, frame / 30, { color: "#" + (0x100000 + frame * 4099).toString(16) });
  }
  assert.equal(create.made.length, 4);
  assert.equal(ctx.depth(), 0);
});

test("particles paint real pixels inside the logical area only", pixels, () => {
  const { draw } = particles(native.createCanvas);
  for (const kind of weather) {
    const paint = (seconds, extra) => {
      const canvas = native.createCanvas(300, 240);
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "#000000";
      ctx.fillRect(0, 0, 300, 240);
      // The picture is 200 by 160 logical units at an offset.
      ctx.translate(50, 40);
      ctx.globalAlpha = 0.2;
      ctx.globalCompositeOperation = "screen";
      ctx.lineWidth = 9;
      ctx.lineCap = "square";
      ctx.setLineDash([5, 3]);
      ctx.fillStyle = "#FF0010";
      ctx.strokeStyle = "#00FF20";
      const before = settings(ctx);
      draw(ctx, 200, 160, seconds, { kind, count: 400, size: 6, wind: 40, ...extra });
      assert.deepEqual(settings(ctx), before);
      const picture = Buffer.from(canvas.data());
      // The colors chosen outside still paint, and the clip is gone.
      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = "source-over";
      ctx.fillRect(-50, -40, 4, 4);
      ctx.strokeRect(-30, -30, 20, 20);
      const probe = canvas.data();
      assert.deepEqual([probe[0], probe[1], probe[2]], [255, 0, 16]);
      assert.deepEqual([probe[(10 * 300 + 20) * 4], probe[(10 * 300 + 20) * 4 + 1], probe[(10 * 300 + 20) * 4 + 2]], [0, 255, 32]);
      return picture;
    };
    const once = paint(1.5);
    let inside = 0;
    for (let y = 0; y < 240; ++y) {
      for (let x = 0; x < 300; ++x) {
        const lit = once[(y * 300 + x) * 4] + once[(y * 300 + x) * 4 + 1] + once[(y * 300 + x) * 4 + 2] > 0;
        if (x >= 50 && x < 250 && y >= 40 && y < 200) inside += lit;
        else assert.ok(!lit, kind + " stays inside its area");
      }
    }
    assert.ok(inside > 200, kind + " is visible");
    assert.ok(!once.equals(paint(2.5)), kind + " moves");
    assert.ok(once.equals(paint(1.5)), kind + " repeats a frame exactly");
    assert.ok(paint(1.5, { opacity: 0 }).every((byte, i) => i % 4 === 3 || byte === 0));
  }
});

test("both files can sit inside an inline script without eval", () => {
  for (const file of ["film_shader.js", "film_particles.js"]) {
    const source = read(file);
    assert.doesNotMatch(source, /<\/script|<!--|\beval\s*\(|\bFunction\s*\(|\bimport\s*\(|setTimeout|setInterval/i);
    assert.doesNotMatch(source, /[^\x00-\x7f]/);
  }
});
