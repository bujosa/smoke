
// Shader backgrounds for Canvas. Every effect is a short program in one small
// expression language. It compiles to a GLSL fragment shader for WebGL and to
// a row evaluator for Canvas 2D, so the GPU and the CPU compute the same field.
// Source is parsed against a fixed vocabulary and emitted again token by token:
// nothing an author writes runs as JavaScript or is pasted into GLSL.

// Inputs are x and y from 0 to 1 with the origin at the top left, t in seconds,
// aspect = width / height and the intensity k from 0 to 1. A program ends by
// naming the weights of the color (p), of the accent (q) and of white (l).
const __ae_filmShaderKinds = {
  aurora: {
    color: "#35E0A1",
    accent: "#8A5CF6",
    source: `
      u = (x - 0.5) * aspect;
      sky = 0.05 + 0.08 * y * y;
      wa = u * 1.5 + 0.4 * sin(u * 1.9 + t * 0.19) + t * 0.05;
      ea = 0.5 + 0.1 * sin(wa * 2.1) + 0.02 * sin(wa * 5.7 + 1.3);
      ra = (0.76 + 0.24 * sin(u * 31.0 + 3.0 * sin(u * 2.7 - t * 0.31) + t * 0.43))
        * (0.82 + 0.18 * sin(u * 11.0 - t * 0.27 + 1.0));
      ba = 0.62 + 0.38 * sin(u * 1.3 - t * 0.17 + 0.8);
      da = ea - y;
      ca = exp(min(da, 0.0) * 16.0 - max(da, 0.0) * 4.6) * ra * ba;
      wb = u * 1.2 - 0.45 * sin(u * 1.6 - t * 0.15) - t * 0.04 + 2.0;
      eb = 0.29 + 0.07 * sin(wb * 2.6) + 0.02 * sin(wb * 4.9 + 0.6);
      rb = (0.74 + 0.26 * sin(u * 43.0 - 2.2 * sin(u * 3.1 + t * 0.27) - t * 0.37))
        * (0.82 + 0.18 * sin(u * 8.0 + t * 0.21));
      bb = 0.55 + 0.45 * sin(u * 0.9 + t * 0.13 + 3.1);
      db = eb - y;
      cb = exp(min(db, 0.0) * 20.0 - max(db, 0.0) * 6.5) * rb * bb;
      veil = exp(-(y - 0.34) * (y - 0.34) * 9.0) * (0.6 + 0.4 * sin(u * 0.8 + t * 0.11));
      ma = smoothstep(0.0, 0.34, da);
      mb = smoothstep(0.0, 0.26, db);
      p = sky * 0.6 + k * (ca * (1.0 - 0.85 * ma) + 0.7 * cb * (1.0 - 0.85 * mb) + 0.16 * veil);
      q = sky + k * (0.95 * ca * ma + 0.7 * cb * mb + 0.07 * veil);
      l = k * 0.2 * (ca * ca * (1.0 - ma) + 0.5 * cb * cb * (1.0 - mb))
    `,
  },
  ocean: {
    color: "#0B6FB8",
    accent: "#63E6E2",
    source: `
      u = (x - 0.5) * aspect;
      sx = u + 0.09 * sin(y * 3.3 + t * 0.31) + 0.045 * sin(u * 4.7 - t * 0.23);
      sy = y + 0.07 * sin(u * 2.9 - t * 0.27) + 0.035 * sin(y * 5.3 + t * 0.19);
      aa = sx * 9.0 + sy * 4.0 + 1.3 * sin(sy * 7.0 - t * 0.6) + t * 0.4;
      ab = sy * 11.0 - sx * 5.0 + 1.2 * sin(sx * 6.0 + t * 0.5) - t * 0.5;
      ac = (sx + sy) * 7.0 + 1.1 * sin((sx - sy) * 5.0 - t * 0.45) + t * 0.3;
      ra = pow(0.5 + 0.5 * sin(aa), 5.0);
      rb = pow(0.5 + 0.5 * sin(ab), 5.0);
      rc = pow(0.5 + 0.5 * sin(ac), 5.0);
      swell = 0.5 + 0.5 * sin(sy * 4.5 + sx * 1.7 - t * 0.4);
      p = 0.2 + 0.36 * (1.0 - y) + k * 0.24 * swell;
      q = k * (0.3 * (ra + rb + rc) + 0.08 * swell + 0.15 * (ra * rb + rb * rc + rc * ra));
      l = k * 0.1 * (ra * rb + rb * rc + rc * ra)
    `,
  },
  plasma: {
    color: "#FF3D81",
    accent: "#3D6BFF",
    source: `
      u = (x - 0.5) * aspect;
      v = y - 0.5;
      cx = u - 0.35 * sin(t * 0.31);
      cy = v - 0.25 * cos(t * 0.37);
      f = sin(u * 3.2 + t * 0.7) + sin(v * 4.1 - t * 0.9 + 1.7 * sin(u * 1.9 + t * 0.4))
        + sin((u + v) * 2.7 + t * 0.5) + sin(sqrt(cx * cx + cy * cy) * 7.0 - t * 1.1);
      g = f * (0.6 + 0.9 * k);
      p = 0.42 + 0.42 * sin(g * 1.57);
      q = 0.42 + 0.42 * sin(g * 1.57 + 2.2);
      l = k * 0.3 * pow(0.5 + 0.5 * sin(g * 3.14 + 4.0), 5.0)
    `,
  },
};

// Every callable name with its argument count and its meaning on the CPU.
// Each one is a GLSL ES 1.00 builtin with the same name and the same result.
const __ae_filmShaderCalls = new Map([
  ["sin", [1, Math.sin]],
  ["cos", [1, Math.cos]],
  ["tan", [1, Math.tan]],
  ["abs", [1, Math.abs]],
  ["sign", [1, Math.sign]],
  ["floor", [1, Math.floor]],
  ["ceil", [1, Math.ceil]],
  ["sqrt", [1, Math.sqrt]],
  ["exp", [1, Math.exp]],
  ["fract", [1, (a) => a - Math.floor(a)]],
  ["min", [2, Math.min]],
  ["max", [2, Math.max]],
  ["pow", [2, Math.pow]],
  ["atan", [2, Math.atan2]],
  ["mod", [2, (a, b) => a - b * Math.floor(a / b)]],
  ["step", [2, (edge, a) => (a < edge ? 0 : 1)]],
  ["mix", [3, (a, b, k) => a + (b - a) * k]],
  ["clamp", [3, (a, lo, hi) => Math.min(Math.max(a, lo), hi)]],
  [
    "smoothstep",
    [
      3,
      (lo, hi, a) => {
        const k = Math.min(1, Math.max(0, (a - lo) / (hi - lo)));
        return k * k * (3 - 2 * k);
      },
    ],
  ],
]);

// Compiled programs by kind or by custom expression, least recently used first.
const __ae_filmShaderState = { programs: new Map(), gl: undefined, canvas: null, ready: false, cpu: null };

function __ae_filmShaderOptions(input) {
  const o = input || {};
  const kind = ["ocean", "plasma"].includes(o.kind) ? o.kind : "aurora";
  const number = (value, fallback, max) =>
    Math.min(max, Math.max(0, Number.isFinite(value) ? Math.round(value) : fallback));
  const rgb = (value, fallback) => {
    const hex = parseInt((typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value) ? value : fallback).slice(1), 16);
    return [(hex >> 16) / 255, ((hex >> 8) & 255) / 255, (hex & 255) / 255];
  };
  return {
    kind,
    color: rgb(o.color, __ae_filmShaderKinds[kind].color),
    accent: rgb(o.accent, __ae_filmShaderKinds[kind].accent),
    speed: number(o.speed, 100, 300),
    intensity: number(o.intensity, 80, 100),
    glsl: typeof o.glsl === "string" && o.glsl.length <= 600 ? o.glsl.trim() : "",
  };
}

// Returns null unless every token belongs to the language. A custom source is
// one expression of x, y, t, aspect and pi that blends the color into the accent.
function __ae_filmShaderCompile(source, custom) {
  const steps = [];
  const lines = [];
  const scope = new Map();
  let tokens, at;
  const fail = () => {
    throw Error("Unsupported shader expression");
  };
  // Values that change along a row are vectors. The rest are single numbers.
  const value = (g, d, number) => ({
    g,
    d,
    o: d & 1 ? new Float64Array(256) : Float64Array.of(number || 0),
    i: d & 1 ? -1 : 0,
  });
  const apply = (g, op, f, args) => {
    const [a, b = a, c = a] = args;
    const out = value(g, a.d | b.d | c.d);
    steps.push({ op, f, n: args.length, d: out.d, o: out.o, a: a.o, ia: a.i, b: b.o, ib: b.i, c: c.o, ic: c.i });
    return out;
  };
  const chain = (next, ops) => () => {
    let left = next();
    while (ops.includes(tokens[at])) {
      const op = tokens[at++];
      const right = next();
      left = apply("(" + left.g + " " + op + " " + right.g + ")", op, null, [left, right]);
    }
    return left;
  };
  const primary = () => {
    const token = tokens[at++];
    if (token === undefined) fail();
    if (token === "-") {
      const inner = primary();
      return apply("(-" + inner.g + ")", "neg", null, [inner]);
    }
    if (token === "+") return primary();
    if (token === "(") {
      const inner = sum();
      if (tokens[at++] !== ")") fail();
      return inner;
    }
    if (/^[\d.]/.test(token)) {
      const number = Number(token);
      if (token.length > 16 || !Number.isFinite(number)) fail();
      const text = String(number);
      return value(/[.e]/.test(text) ? text : text + ".0", 0, number);
    }
    if (tokens[at] !== "(") return scope.get(token) || fail();
    const call = __ae_filmShaderCalls.get(token) || fail();
    const args = [];
    do {
      at++;
      args.push(sum());
    } while (tokens[at] === ",");
    if (tokens[at++] !== ")" || args.length !== call[0]) fail();
    return apply(token + "(" + args.map((arg) => arg.g).join(", ") + ")", token, call[1], args);
  };
  const sum = chain(chain(primary, "*/"), "+-");
  const parse = (text) => {
    const pattern = /\s*(?:(\d+\.?\d*|\.\d+)|([A-Za-z_]\w*)|([-+*\/(),]))/y;
    tokens = [];
    at = 0;
    let end = 0;
    for (let match; (match = pattern.exec(text)); end = pattern.lastIndex) {
      if (tokens.push(match[1] || match[2] || match[3]) > 256) fail();
    }
    if (text.slice(end).trim()) fail();
    const result = sum();
    if (at !== tokens.length) fail();
    return result;
  };
  const define = (name, node) => {
    lines.push("float " + name + " = " + node.g + ";");
    scope.set(name, { g: name, d: node.d, o: node.o, i: node.i });
  };
  try {
    for (const [name, d] of [["x", 1], ["y", 2], ["t", 0], ["aspect", 0]]) scope.set(name, value(name, d));
    scope.set("pi", value("3.141592653589793", 0, Math.PI));
    let program = source;
    if (custom) {
      define("f", parse(source));
      program = "v = clamp(f, 0, 1) * k; p = 1 - v; q = v; l = 0";
    }
    scope.set("k", value("k", 0));
    for (const line of program.split(";")) {
      const cut = line.indexOf("=");
      if (cut >= 0) define(line.slice(0, cut).trim(), parse(line.slice(cut + 1)));
    }
    const pick = (name) => scope.get(name) || fail();
    return {
      glsl: lines.join("\n"),
      // Steps without y run once per frame. The others run once per row.
      frame: steps.filter((step) => !(step.d & 2)),
      row: steps.filter((step) => step.d & 2),
      x: pick("x").o,
      y: pick("y").o,
      t: pick("t").o,
      aspect: pick("aspect").o,
      k: pick("k").o,
      p: pick("p"),
      q: pick("q"),
      l: pick("l"),
      width: 0,
      program: undefined,
      uniforms: null,
    };
  } catch {
    return null;
  }
}

function __ae_filmShaderRun(steps, width) {
  for (const step of steps) {
    const { o, a, b, c, ia, ib, ic, f } = step;
    const n = step.d & 1 ? width : 1;
    switch (step.op) {
      case "+":
        for (let i = 0; i < n; ++i) o[i] = a[i & ia] + b[i & ib];
        break;
      case "-":
        for (let i = 0; i < n; ++i) o[i] = a[i & ia] - b[i & ib];
        break;
      case "*":
        for (let i = 0; i < n; ++i) o[i] = a[i & ia] * b[i & ib];
        break;
      case "/":
        for (let i = 0; i < n; ++i) o[i] = a[i & ia] / b[i & ib];
        break;
      case "neg":
        for (let i = 0; i < n; ++i) o[i] = -a[i & ia];
        break;
      case "sin":
        for (let i = 0; i < n; ++i) o[i] = Math.sin(a[i & ia]);
        break;
      case "exp":
        for (let i = 0; i < n; ++i) o[i] = Math.exp(a[i & ia]);
        break;
      default:
        if (step.n === 1) for (let i = 0; i < n; ++i) o[i] = f(a[i & ia]);
        else if (step.n === 2) for (let i = 0; i < n; ++i) o[i] = f(a[i & ia], b[i & ib]);
        else for (let i = 0; i < n; ++i) o[i] = f(a[i & ia], b[i & ib], c[i & ic]);
    }
  }
}

// The compiled program for these options. An invalid custom expression is
// remembered as such and the kind is drawn in its place.
function __ae_filmShaderEntry(o) {
  const { programs, gl } = __ae_filmShaderState;
  const find = (key, source, custom) => {
    let entry = programs.get(key);
    if (entry) programs.delete(key);
    else entry = __ae_filmShaderCompile(source, custom) || {};
    programs.set(key, entry);
    if (programs.size > 8) {
      const [oldest, stale] = programs.entries().next().value;
      programs.delete(oldest);
      if (stale.program && gl) gl.deleteProgram(stale.program);
    }
    return entry;
  };
  const entry = o.glsl ? find("=" + o.glsl, o.glsl, true) : {};
  return entry.glsl ? entry : find(o.kind, __ae_filmShaderKinds[o.kind].source, false);
}

// The CPU samples the field on a coarse grid and lets the canvas enlarge it.
// The grid depends only on the logical shape, never on the device or its speed.
function __ae_filmShaderGrid(w, h) {
  const ratio = Math.min(32, Math.max(1 / 32, w / h));
  const width = Math.min(256, Math.max(8, Math.round(Math.sqrt(16384 * ratio))));
  return [width, Math.min(256, Math.max(8, Math.round(width / ratio)))];
}

// Fills RGBA bytes for the grid of a w by h canvas at an absolute time.
function __ae_filmShaderRaster(w, h, seconds, options, data) {
  const o = __ae_filmShaderOptions(options);
  const entry = __ae_filmShaderEntry(o);
  const [width, height] = __ae_filmShaderGrid(w, h);
  const out = data || new Uint8ClampedArray(width * height * 4);
  if (entry.width !== width) {
    for (let i = 0; i < width; ++i) entry.x[i] = (i + 0.5) / width;
    entry.width = width;
  }
  entry.t[0] = ((Number.isFinite(seconds) ? seconds : 0) * o.speed) / 100;
  entry.aspect[0] = w / h;
  entry.k[0] = o.intensity / 100;
  __ae_filmShaderRun(entry.frame, width);
  const { p, q, l } = entry;
  const [cr, cg, cb] = o.color;
  const [ar, ag, ab] = o.accent;
  for (let j = 0, at = 0; j < height; ++j) {
    entry.y[0] = (j + 0.5) / height;
    __ae_filmShaderRun(entry.row, width);
    for (let i = 0; i < width; ++i, at += 4) {
      const pv = p.o[i & p.i],
        qv = q.o[i & q.i],
        lv = l.o[i & l.i];
      out[at] = 255 * (cr * pv + ar * qv + lv);
      out[at + 1] = 255 * (cg * pv + ag * qv + lv);
      out[at + 2] = 255 * (cb * pv + ab * qv + lv);
      out[at + 3] = 255;
    }
  }
  return { width, height, data: out };
}

// One WebGL context is shared by every Canvas on the page. Software WebGL and
// GPUs without high precision floats are slower or coarser than the CPU path.
function __ae_filmShaderContext() {
  const state = __ae_filmShaderState;
  if (state.gl === undefined) {
    state.gl = null;
    try {
      const canvas = __ae_filmSurface(1, 1);
      const gl = canvas.getContext("webgl", {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        failIfMajorPerformanceCaveat: true,
      });
      if (gl && gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, gl.HIGH_FLOAT).precision > 0) {
        state.gl = gl;
        state.canvas = canvas;
        canvas.addEventListener?.("webglcontextlost", (event) => {
          // Allow the browser to restore the context. Its objects are gone.
          event.preventDefault();
          state.ready = false;
          for (const entry of state.programs.values()) entry.program = undefined;
        });
      }
    } catch {}
  }
  return state.gl;
}

function __ae_filmShaderLink(gl, glsl) {
  const program = gl.createProgram();
  const attach = (type, text) => {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, text);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  };
  attach(
    gl.VERTEX_SHADER,
    "attribute vec2 a_at;\nvarying vec2 v_at;\nvoid main() {\n" +
      "v_at = vec2(a_at.x * 0.5 + 0.5, 0.5 - a_at.y * 0.5);\ngl_Position = vec4(a_at, 0.0, 1.0);\n}",
  );
  // A little noise hides the steps of an 8 bit gradient.
  attach(
    gl.FRAGMENT_SHADER,
    "precision highp float;\nvarying vec2 v_at;\nuniform vec3 u_f;\nuniform vec3 u_c;\nuniform vec3 u_a;\n" +
      "void main() {\nfloat x = v_at.x, y = v_at.y, t = u_f.x, aspect = u_f.y, k = u_f.z;\n" +
      glsl +
      "\nfloat n_ = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);\n" +
      "gl_FragColor = vec4(u_c * p + u_a * q + l + (n_ - 0.5) / 255.0, 1.0);\n}",
  );
  gl.bindAttribLocation(program, 0, "a_at");
  gl.linkProgram(program);
  if (gl.getProgramParameter(program, gl.LINK_STATUS)) return program;
  gl.deleteProgram(program);
  return null;
}

function __ae_filmShaderGpu(ctx, w, h, seconds, o, entry) {
  const state = __ae_filmShaderState;
  const gl = __ae_filmShaderContext();
  if (!gl || gl.isContextLost()) return false;
  if (!state.ready) {
    // One triangle covers the viewport.
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    state.ready = true;
  }
  if (entry.program === undefined) {
    entry.program = __ae_filmShaderLink(gl, entry.glsl);
    entry.uniforms = entry.program && ["u_f", "u_c", "u_a"].map((name) => gl.getUniformLocation(entry.program, name));
  }
  if (!entry.program) return false;
  // Match the pixels of the target. The fields are smooth, so 1280 is plenty.
  const m = ctx.getTransform ? ctx.getTransform() : { a: 1, b: 0, c: 0, d: 1 };
  const pw = w * Math.hypot(m.a, m.b),
    ph = h * Math.hypot(m.c, m.d);
  const fit = Math.min(1, 1280 / Math.max(pw, ph));
  const width = Math.max(1, Math.round(pw * fit) || 1),
    height = Math.max(1, Math.round(ph * fit) || 1);
  const canvas = state.canvas;
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  gl.viewport(0, 0, width, height);
  gl.useProgram(entry.program);
  gl.uniform3f(entry.uniforms[0], (seconds * o.speed) / 100, w / h, o.intensity / 100);
  gl.uniform3f(entry.uniforms[1], o.color[0], o.color[1], o.color[2]);
  gl.uniform3f(entry.uniforms[2], o.accent[0], o.accent[1], o.accent[2]);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  if (gl.isContextLost()) return false;
  ctx.drawImage(canvas, 0, 0, w, h);
  return true;
}

function __ae_filmShaderCpu(ctx, w, h, seconds, options) {
  const state = __ae_filmShaderState;
  const [width, height] = __ae_filmShaderGrid(w, h);
  let cpu = state.cpu;
  if (!cpu || cpu.width !== width || cpu.height !== height) {
    const canvas = __ae_filmSurface(width, height);
    const pen = canvas.getContext("2d");
    cpu = state.cpu = { canvas, pen, image: pen.createImageData(width, height), width, height };
  }
  __ae_filmShaderRaster(w, h, seconds, options, cpu.image.data);
  cpu.pen.putImageData(cpu.image, 0, 0);
  ctx.drawImage(cpu.canvas, 0, 0, w, h);
}

// Paints the whole w by h area in logical units. The context comes back unchanged.
function __ae_filmShader(ctx, w, h, seconds, options, blend = 1) {
  if (!(w > 0 && h > 0 && Number.isFinite(w + h))) return;
  const state = __ae_filmShaderState;
  const o = __ae_filmShaderOptions(options);
  const time = Number.isFinite(seconds) ? seconds : 0;
  ctx.save();
  try {
    ctx.globalAlpha = blend;
    ctx.globalCompositeOperation = "source-over";
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "low";
    let drawn = false;
    try {
      drawn = __ae_filmShaderGpu(ctx, w, h, time, o, __ae_filmShaderEntry(o));
    } catch {
      // A driver that fails once is not asked again.
      state.gl = null;
    }
    if (!drawn) __ae_filmShaderCpu(ctx, w, h, time, options);
  } finally {
    ctx.restore();
  }
}
