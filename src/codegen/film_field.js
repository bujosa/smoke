// A field interpolates two colors at normalized pixel centers, top-left origin.
// Only opcodes from the compiler have GLSL translations. Values use uniforms.
const __ae_fields = new WeakMap();
function __ae_fieldGLSL(ops) {
  const stack = [];
  let p = 0;
  if (ops.length > 64) throw Error("Invalid field expression");
  for (const op of ops) {
    if (op === "u" || op === "v") stack.push(op);
    else if (op === "i") stack.push("3.14159265359");
    else if (op === "p") {
      stack.push("params[" + Math.floor(p / 4) + "]." + "xyzw"[p % 4]);
      p++;
    } else if (op === "l") {
      if (stack.length < 3) throw Error("Invalid field expression");
      const fraction = stack.pop(),
        end = stack.pop(),
        start = stack.pop();
      stack.push("mix(" + start + "," + end + "," + fraction + ")");
    } else if ("~scra".includes(op)) {
      if (stack.length < 1) throw Error("Invalid field expression");
      const a = stack.pop();
      stack.push(
        op === "~"
          ? "(-" + a + ")"
          : op === "a"
            ? "abs(" + a + ")"
            : op === "r"
              ? "sqrt(max(0., " + a + "))"
              : (op === "s" ? "sin" : "cos") + "(" + a + ")",
      );
    } else {
      if (stack.length < 2) throw Error("Invalid field expression");
      const b = stack.pop(),
        a = stack.pop();
      if ("+-*".includes(op)) stack.push("(" + a + op + b + ")");
      else if (op === "t") stack.push("angleOf(" + a + "," + b + ")");
      else if (op === "/") stack.push("divide(" + a + "," + b + ")");
      else if (op === "m" || op === "M") stack.push((op === "m" ? "min" : "max") + "(" + a + "," + b + ")");
      else throw Error("Unknown field operation");
    }
  }
  if (stack.length !== 1 || p > 24) throw Error("Invalid field expression");
  return stack[0];
}

function __ae_fieldProgram(gl, ops) {
  const expr = __ae_fieldGLSL(ops);
  const program = gl.createProgram();
  const compile = (kind, source) => {
    const shader = gl.createShader(kind);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    const compiled = gl.getShaderParameter(shader, gl.COMPILE_STATUS);
    if (compiled) gl.attachShader(program, shader);
    gl.deleteShader(shader);
    return compiled;
  };
  const vertex = compile(
    gl.VERTEX_SHADER,
    `#version 300 es
  void main(){
    vec2 p = gl_VertexID==0 ? vec2(-1.,-1.) : gl_VertexID==1 ? vec2(3.,-1.) : vec2(-1.,3.);
    gl_Position=vec4(p,0.,1.);
  }`,
  );
  const fragment = compile(
    gl.FRAGMENT_SHADER,
    `#version 300 es
  precision highp float;
  uniform vec2 dims;
  uniform vec3 lowColor, highColor;
  uniform vec4 params[6];
  out vec4 result;
  float angleOf(float y,float x){return x==0. ? sign(y)*1.57079632679 : atan(y,x);}
  float divide(float a,float b){return abs(b)<0.000001 ? 0. : a/b;}
  void main(){
    float u=gl_FragCoord.x/dims.x;
    float v=1.-gl_FragCoord.y/dims.y;
    float value=${expr};
    result=vec4(mix(lowColor,highColor,clamp(value,0.,1.)),1.);
  }`,
  );
  gl.linkProgram(program);
  if (!vertex || !fragment || !gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }
  const uniform = (name) => gl.getUniformLocation(program, name);
  return {
    program,
    dims: uniform("dims"),
    low: uniform("lowColor"),
    high: uniform("highColor"),
    params: uniform("params[0]"),
  };
}

function __ae_fieldCpu(state, w, h, field, low, high) {
  // A bounded software surface keeps video export and non-WebGL hosts usable.
  const scale = Math.min(1, 480 / w, 360 / h);
  const width = Math.max(1, Math.round(w * scale)),
    height = Math.max(1, Math.round(h * scale));
  if (!state.bitmap || state.bitmap.width !== width || state.bitmap.height !== height) {
    state.bitmap = __ae_filmSurface(width, height);
    state.cpu = state.bitmap.getContext("2d");
    state.image = state.cpu.createImageData(width, height);
    // Interpret an instruction once per scanline. Reuse registers for the
    // whole frame instead of dispatching an opcode for each individual pixel.
    state.rows = Array.from({ length: 64 }, () => new Float32Array(width));
    state.u = Float32Array.from({ length: width }, (_, x) => (x + 0.5) / width);
  }
  const { data } = state.image,
    { rows } = state,
    { ops, values } = field;
  let pixel = 0;
  for (let y = 0; y < height; y++) {
    let n = 0,
      p = 0;
    for (const op of ops) {
      const a = rows[n - 1],
        b = rows[n - 2];
      switch (op) {
        case "p":
          rows[n++].fill(values[p++]);
          break;
        case "u":
          rows[n++].set(state.u);
          break;
        case "v":
          rows[n++].fill((y + 0.5) / height);
          break;
        case "i":
          rows[n++].fill(Math.PI);
          break;
        case "a":
          for (let x = 0; x < width; x++) a[x] = Math.abs(a[x]);
          break;
        case "~":
          for (let x = 0; x < width; x++) a[x] = -a[x];
          break;
        case "s":
          for (let x = 0; x < width; x++) a[x] = Math.sin(a[x]);
          break;
        case "c":
          for (let x = 0; x < width; x++) a[x] = Math.cos(a[x]);
          break;
        case "r":
          for (let x = 0; x < width; x++) a[x] = Math.sqrt(Math.max(0, a[x]));
          break;
        case "+":
          for (let x = 0; x < width; x++) b[x] += a[x];
          n--;
          break;
        case "-":
          for (let x = 0; x < width; x++) b[x] -= a[x];
          n--;
          break;
        case "*":
          for (let x = 0; x < width; x++) b[x] *= a[x];
          n--;
          break;
        case "/":
          for (let x = 0; x < width; x++) b[x] = Math.abs(a[x]) < 1e-6 ? 0 : b[x] / a[x];
          n--;
          break;
        case "t":
          for (let x = 0; x < width; x++) b[x] = a[x] === 0 && b[x] === 0 ? 0 : Math.atan2(b[x], a[x]);
          n--;
          break;
        case "l": {
          const start = rows[n - 3];
          for (let x = 0; x < width; x++) start[x] = a[x] === 1 ? b[x] : start[x] + (b[x] - start[x]) * a[x];
          n -= 2;
          break;
        }
        case "m":
          for (let x = 0; x < width; x++) b[x] = Math.min(b[x], a[x]);
          n--;
          break;
        case "M":
          for (let x = 0; x < width; x++) b[x] = Math.max(b[x], a[x]);
          n--;
          break;
      }
    }
    for (let x = 0; x < width; x++) {
      const t = Math.min(1, Math.max(0, rows[0][x]));
      for (let c = 0; c < 3; c++) data[pixel++] = low[c] + (high[c] - low[c]) * t;
      data[pixel++] = 255;
    }
  }
  state.cpu.putImageData(state.image, 0, 0);
  return state.bitmap;
}
function __ae_filmField(ctx, w, h, layer) {
  const rgb = (s) => [1, 3, 5].map((i) => parseInt(s.slice(i, i + 2), 16));
  const low = rgb(__ae_inkColor(layer.color, "#07132A")),
    high = rgb(__ae_inkColor(layer.accent, "#49F2C7"));
  const { ops, values } = layer.field;
  let state = __ae_fields.get(ctx);
  if (!state) {
    state = { programs: new Map(), values: new Float32Array(24) };
    __ae_fields.set(ctx, state);
    if (typeof WebGL2RenderingContext !== "undefined") {
      const surface = __ae_filmSurface(w, h);
      state.gl = surface.getContext("webgl2", { alpha: false, antialias: false });
      surface.addEventListener("webglcontextlost", (event) => event.preventDefault());
      surface.addEventListener("webglcontextrestored", () => state.programs.clear());
    }
  }
  const { gl, programs } = state;
  if (gl && !gl.isContextLost()) {
    if (gl.canvas.width !== w) gl.canvas.width = w;
    if (gl.canvas.height !== h) gl.canvas.height = h;
    if (!programs.has(ops)) {
      if (programs.size >= 8) {
        const key = programs.keys().next().value;
        const old = programs.get(key);
        if (old) gl.deleteProgram(old.program);
        programs.delete(key);
      }
      programs.set(ops, __ae_fieldProgram(gl, ops));
    }
    const f = programs.get(ops);
    if (f) {
      gl.viewport(0, 0, w, h);
      gl.useProgram(f.program);
      gl.uniform2f(f.dims, w, h);
      gl.uniform3f(f.low, low[0] / 255, low[1] / 255, low[2] / 255);
      gl.uniform3f(f.high, high[0] / 255, high[1] / 255, high[2] / 255);
      if (f.params !== null) {
        state.values.set(values);
        gl.uniform4fv(f.params, state.values, 0, 4 * Math.ceil(values.length / 4));
      }
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      ctx.drawImage(gl.canvas, 0, 0, w, h);
      return;
    }
  }
  ctx.drawImage(__ae_fieldCpu(state, w, h, layer.field, low, high), 0, 0, w, h);
}
