// A deterministic landscape. Coordinates in the public API are independent of
// pixel density. The clock is external so offline recording and pause agree.
function __ae_landOptions(input) {
  const number = (value, fallback, max) =>
    value == null || !Number.isFinite(+value) ? fallback : Math.min(max, Math.max(0, Math.round(+value)));
  return {
    sky: ["dawn", "night"].includes(input.sky) ? input.sky : "aurora",
    terrain: ["islands", "open"].includes(input.terrain) ? input.terrain : "fjord",
    seed: number(input.seed, 17, 65535),
    wind: number(input.wind, 42, 100),
    intensity: number(input.intensity, 78, 100),
    speed: number(input.speed, 100, 300),
    time: number(input.time, null, 20000),
    village: input.village !== false,
    paused: !!input.paused,
  };
}

function __ae_landRandom(seed) {
  let state = (seed + 1) * 7919;
  return function random() {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 4294967296;
  };
}

function __ae_landNoise(seed) {
  const random = __ae_landRandom(seed);
  const grid = Float32Array.from({ length: 65536 }, () => random() * 2 - 1);
  // Smooth, periodically tiled noise for terrain erosion and moving water.
  function noise(x, y) {
    const i = Math.floor(x),
      j = Math.floor(y);
    let u = x - i,
      v = y - j;
    u *= u * (3 - 2 * u);
    v *= v * (3 - 2 * v);
    const a = i & 255,
      b = (i + 1) & 255,
      c = (j & 255) << 8,
      d = ((j + 1) & 255) << 8;
    return (
      (grid[c + a] * (1 - u) + grid[c + b] * u) * (1 - v) + (grid[d + a] * (1 - u) + grid[d + b] * u) * v
    );
  }
  function fractal(x, y, count) {
    let sum = 0,
      amplitude = 0.6;
    for (let i = 0; i < count; ++i) {
      sum += noise(x, y) * amplitude;
      const x1 = x * 1.71 + y * 1.19;
      y = y * 1.71 - x * 1.19;
      x = x1;
      amplitude *= 0.54;
    }
    return sum;
  }
  return { random, noise, fractal };
}

function __ae_landBackdrop(ctx, w, h, line, settings, field) {
  const { random, noise, fractal } = field;
  const dawn = settings.sky === "dawn",
    night = settings.sky === "night";
  const base = ctx.createImageData(w, line);
  const px = base.data;
  const edge = new Int32Array(w).fill(line);
  const scale = w / 1440;
  const clamp = (v) => Math.min(1, Math.max(0, v));
  const lerp = (a, b, k) => a + (b - a) * k;
  for (let y = 0; y < line; ++y) {
    const v = y / line,
      horizon = v * v,
      air = horizon * horizon;
    for (let x = 0; x < w; ++x) {
      const u = x / w,
        i = (y * w + x) * 4;
      const mist = fractal(u * 7, v * 5, 5);
      const dust = dawn ? 0 : fractal(u * 38, v * 19, 4) + 0.22 * noise(x * 0.21, y * 0.21);
      const band = u - 0.78 + 0.36 * v + mist * 0.15;
      const stars = 1 / (1 + 100 * band * band);
      const veil = stars * Math.max(0, 0.45 + mist + dust * 0.65);
      const light = Math.exp(-12 * (u - 0.54) ** 2) * air;
      const grain = random() * 3 - 1.5;
      if (dawn) {
        const sun = Math.exp(-18 * ((u - 0.58) ** 2 + (v - 0.83) ** 2));
        const cloud = clamp((fractal(u * 5 + v, v * 36, 6) + mist * 0.45 - 0.12) * 2.5) * v;
        px[i] = 30 + 212 * v + 66 * sun - 35 * cloud + grain;
        px[i + 1] = 46 + 70 * v + 107 * sun - 27 * cloud + grain;
        px[i + 2] = 95 + 45 * v - 44 * air + 35 * sun - 6 * cloud + grain;
      } else {
        const haze = 6 * mist + 27 * veil + grain;
        px[i] = 4 + 12 * v + (night ? 63 : 28) * air + 39 * light + haze * 0.86;
        px[i + 1] = 9 + 38 * v + (night ? 31 : 66) * air + 16 * light + haze;
        px[i + 2] = 27 + 69 * v + 12 * air + 17 * light + haze * 1.5;
      }
      px[i + 3] = 255;
    }
  }

  // Render ridges front to back along the line of sight. Slope, exposure
  // and altitude determine where snow accumulates on each crag.
  if (settings.terrain !== "open") {
    const islands = settings.terrain === "islands";
    const profiles = [
      [
        0.18, 0.16, 0.11, 0.08, 0.09, 0.067, 0.13, 0.08, 0.105, 0.072, 0.063, 0.079, 0.05, 0.082, 0.12, 0.085,
        0.15, 0.17, 0.14, 0.16, 0.17,
      ],
      [
        0.1, 0.15, 0.21, 0.138, 0.106, 0.142, 0.097, 0.056, 0.08, 0.047, 0.028, 0.037, 0.045, 0.071, 0.108,
        0.095, 0.162, 0.121, 0.229, 0.171, 0.145,
      ],
      [
        0.212, 0.24, 0.184, 0.148, 0.078, 0.051, 0.067, 0.036, 0.008, 0, 0, 0, 0, 0.012, 0.04, 0.068, 0.111,
        0.207, 0.135, 0.192, 0.218,
      ],
    ];
    const prev = new Float32Array(w);
    const drop = new Float32Array(w);
    const section = new Float32Array(w);
    const crest = new Float32Array(w);
    for (let layer = 0; layer < 3; ++layer) {
      const profile = profiles[layer];
      const rise = islands ? 0.34 : 1;
      const fog = [0.65, 0.34, 0.065][layer];
      const depth = Math.ceil(h * (0.105 + layer * 0.025));
      for (let x = 0; x < w; x++) {
        const t = (x / w) * 20,
          j = Math.floor(t);
        const peak = lerp(profile[j], profile[j + 1], t - j);
        const cut = fractal((x / w) * 42, 91 + layer * 12, 6);
        crest[x] = Math.max(0, (peak + cut * 0.032 * clamp(peak * 20)) * h * rise);
        drop[x] = 0;
      }
      prev.fill(0);
      for (let z = 0; z <= depth; z++) {
        const f = z / depth;
        for (let x = 0; x < w; x++) {
          const X = x / h,
            Z = z / h;
          const shift =
            (1 - f) *
            (0.014 * noise(X * 15, layer * 14 + Z * 18) +
              0.09 * noise(X * 9, layer * 19) +
              0.036 * Math.sin(X * 70));
          const rim = crest[x];
          const scar = fractal(X * 18 + shift * 10, layer * 27 + Z * 8, 6);
          const height = Math.max(
            0,
            rim *
              (f ** 0.84 + (scar * 0.35 + 0.055 * noise(X * 125 + shift * 47, Z * 70)) * Math.sin(f * 2.64)),
          );
          section[x] = height;
          if (height <= drop[x]) continue;
          const slopeX = (height - (x > 2 ? section[x - 3] : height)) / 3;
          const slopeZ = height - prev[x];
          const normal = 1 / Math.sqrt(1 + slopeX * slopeX + slopeZ * slopeZ * 0.36);
          const face = clamp((0.55 + slopeX * 0.78 - slopeZ * 0.14) * normal);
          const snow = islands
            ? 0
            : clamp(
                (normal * 0.52 + (height / h) * 3.0 + scar * 0.44 + 0.16 * noise(X * 163, Z * 78) - 0.58) * 6,
              );
          const frost = (snow * 0.83 + 0.17) * (0.3 + face * 0.92) * clamp((height / h) * 18);
          const k = Math.max(0, Math.round(line - height));
          const end = line - Math.round(drop[x]);
          drop[x] = height;
          if (end <= k) continue;
          edge[x] = Math.min(edge[x], k);
          const haze = fog + (1 - fog) * 0.1 * (1 - f);
          const light = dawn ? 1.2 : night ? 0.91 : 1;
          const r = lerp(3 + frost * (dawn ? 219 : 94) * light, dawn ? 212 : 45, haze);
          const g = lerp(11 + frost * (dawn ? 131 : 137) * light, dawn ? 114 : 89, haze);
          const b = lerp(23 + frost * (dawn ? 117 : 171) * light, dawn ? 136 : 135, haze);
          for (let y = k; y < end; y++) {
            const i = (y * w + x) * 4;
            const grit = (random() - 0.5) * (2 + frost * 15);
            px[i] = r + grit;
            px[i + 1] = g + grit;
            px[i + 2] = b + grit;
          }
        }
        prev.set(section);
      }
    }
  }
  ctx.putImageData(base, 0, 0);
  ctx.save();
  ctx.scale(scale, scale);
  const sea = line / scale;
  function halo(x, y, r, color) {
    const g = ctx.createRadialGradient(x, y, 0, x, y, r);
    g.addColorStop(0, color);
    g.addColorStop(1, color.slice(0, 7) + "00");
    ctx.fillStyle = g;
    ctx.fillRect(x - r, y - r, r * 2, r * 2);
  }
  if (!dawn) {
    // Keep stars and village lights fixed when changing sky or resolution.
    const random = __ae_landRandom(settings.seed + 101);
    ctx.globalCompositeOperation = "lighter";
    for (let j = 0; j < 3200; j++) {
      const x = random() * 1440,
        y = random() * sea;
      const value = random() ** 7,
        size = 0.44 + value * 1.06;
      if (y * scale >= edge[Math.floor(x * scale)] - 1) continue;
      ctx.fillStyle = "rgba(221,244,255," + (0.15 + value * 0.8) * (1 - (y / sea) * 0.72) + ")";
      ctx.fillRect(x, y, size, size);
      if (value > 0.85) halo(x, y, size * 3.3, "#9bcdff56");
    }
    ctx.globalCompositeOperation = "source-over";
  }
  if (dawn || night) {
    const x = 1440 * (dawn ? 0.58 : 0.67),
      y = sea * (dawn ? 0.77 : 0.295),
      r = dawn ? 23 : 28;
    halo(x, y, 172, dawn ? "#ffe9a9a6" : "#afcef54f");
    halo(x, y, 63, dawn ? "#ffedbcbc" : "#b3daf982");
    ctx.beginPath();
    ctx.arc(x, y, r, 0, Math.PI * 2);
    ctx.fillStyle = dawn ? "#fff9da" : "#ebf9ff";
    ctx.fill();
  }
  if (settings.terrain !== "open") {
    const random = __ae_landRandom(settings.seed + 102);
    const points = (color, ...p) => {
      ctx.fillStyle = color;
      ctx.beginPath();
      for (let k = 0; k < p.length; k += 2) ctx.lineTo(p[k], p[k + 1]);
      ctx.closePath();
      ctx.fill();
    };
    const shore = (x) =>
      Math.max(0, 22 * Math.exp(-((x - 226) ** 2) / 32500) + 10 * Math.exp(-((x - 38) ** 2) / 26000) - 1);
    for (let x = 0; x < 560; x++) {
      const dy = shore(x);
      if (dy < 0.25) continue;
      const ground = sea - dy + random() * 1.3;
      ctx.fillStyle = "#040d16";
      ctx.fillRect(x, ground, 1, sea - ground);
      if (x % 2 === 0) {
        const tree = (0.27 + random() ** 2) * Math.min(75, dy * 2.1) * (x > 145 ? 0.37 : 1);
        const apex = ground - tree;
        const rad = tree * 0.13;
        ctx.fillRect(x, apex, 1, tree + 2);
        for (let f = 0.1; f < 1; f += 0.1) {
          const t = apex + tree * f,
            r = rad * f * (0.5 + random());
          points("#030b15", x, t - tree * 0.18, x - r, t + 1, x, t, x + r, t + 2);
        }
        for (let col = Math.floor(x * scale); col < Math.ceil((x + 2) * scale); col++)
          edge[col] = Math.min(edge[col], Math.floor(apex * scale));
      }
    }
    if (settings.village) {
      const lamps = [];
      for (const [x, sz] of [
        [422, 0.17],
        [401, 0.25],
        [352, 0.31],
        [324, 0.46],
        [293, 0.36],
        [230, 0.93],
        [182, 0.62],
        [143, 0.24],
        [121, 0.35],
      ]) {
        const y = sea - shore(x) * 0.37;
        ctx.save();
        ctx.translate(x, y);
        ctx.scale(sz, sz);
        points("#461e1c", -19, 0, -19, -23, 0, -40, 19, -23, 19, 0);
        points("#261c20", 19, 0, 19, -23, 48, -23, 48, -2);
        points("#152537", 0, -40, 31, -40, 52, -21, 19, -21);
        points("#7498ac", -23, -21, 0, -43, 33, -43, 52, -22, 34, -28, 1, -38, -20, -20);
        ctx.fillStyle = "#a2b8bd";
        ctx.fillRect(24, -46, 4, 7);
        ctx.fillStyle = "#102030";
        ctx.fillRect(24, -46, 2, 7);
        ctx.fillStyle = "#1b12134f";
        for (let nb = -18; nb < 18; nb += 2.3) ctx.fillRect(nb, -21, 1.2, 20);
        ctx.fillStyle = "#6d95b0";
        ctx.fillRect(-20, -2, 39, 1.2);
        ctx.fillStyle = "#091225";
        ctx.fillRect(-3, -12, 7, 13);
        ctx.fillRect(-21, 0, 73, 1.4);
        for (const [a, b] of [
          [-12, -15],
          [7, -15],
          [-2, -29],
          [26, -15],
          [38, -15],
        ]) {
          if (random() < 0.23 && sz < 0.8) continue;
          ctx.fillStyle = "#ffa646";
          ctx.fillRect(a - 1, b - 1, 5, 7);
          ctx.fillStyle = "#fff8b5";
          ctx.fillRect(a, b, 3, 5);
          ctx.fillStyle = "#ce7139";
          ctx.fillRect(a, b + 2, 3, 0.65);
          lamps.push([x + (a + 1) * sz, (b + 2) * sz + y, sz]);
        }
        ctx.restore();
      }
      for (let j = 0; j < 63; j++) {
        const x = 930 + random() * 484,
          y = sea - 1 - random() ** 3 * 11;
        lamps.push([x, y, 0.09 + random() * 0.19]);
      }
      ctx.globalCompositeOperation = "lighter";
      for (const [x, y, k] of lamps) {
        ctx.fillStyle = "#ffbb66";
        ctx.fillRect(x, y, 1.2, 1);
        halo(x, y, 5 * k + 1, "#ffa135e1");
        halo(x, y, 19 * k, "#ff690f4f");
      }
    }
  }
  ctx.restore();
  return { pixels: ctx.getImageData(0, 0, w, line).data, edge };
}

// Project folded sheets of light into a pair of reusable emission buffers.
// A ray is green near the lower edge and violet at higher altitudes.
function __ae_landAurora(w, h, line, field) {
  const columns = w + Math.ceil(w * 0.45),
    offset = Math.floor(w * 0.225);
  const mint = new Float32Array(columns * line),
    violet = new Float32Array(columns * line);
  const { noise } = field;
  const sin = Math.sin,
    cos = Math.cos;
  const green = new Float32Array(512),
    purple = new Float32Array(512);
  for (let j = 0; j < 512; j++) {
    const t = j / 384 - 0.27;
    green[j] = Math.exp(-Math.abs(t) * 7.4) * (t < 0 ? 0.14 + 0.86 * Math.exp(t * 32) : 1);
    purple[j] = Math.max(0, t) * Math.exp(-((t - 0.12) ** 2) * 12) * 1.25;
  }
  function sheet(layer, phase) {
    const step = 0.5 / w;
    for (let s = -0.27; s <= 1.27; s += step) {
      const bend = 18 * s + layer * 5 + 0.6 * cos(phase * 2 - 11 * s);
      const fold = 0.63 * sin(bend * 1.75 + phase) + 0.26 * sin(bend * 3.2 - phase);
      const ripple =
        0.46 * noise(s * 19, layer * 41 + sin(phase)) + 0.18 * noise(s * 58, 13 + cos(phase * 2));
      let x, base, size, glow;
      if (layer === 0) {
        x = s + 0.013 * sin(bend + 0.4 * sin(phase)) + 0.007 * fold;
        base =
          0.39 + 0.058 * sin(7.6 * s - 1.35 + 0.48 * sin(phase)) + 0.013 * sin(bend + 0.8) + 0.014 * fold;
        size = 0.34 + 0.09 * cos(4 * s + phase);
        glow = 0.29;
      } else if (layer === 1) {
        x = s + 0.024 * sin(bend + 1.1) + 0.017 * fold;
        base =
          0.19 +
          0.115 * sin(4.35 * s + 0.7 + 0.45 * sin(phase - 0.8)) +
          0.072 * sin(s * 13.1 - 2.3 + 0.76 * cos(phase)) +
          0.035 * fold;
        size = 0.72 + 0.22 * cos(s * 9 - phase);
        glow = 1.28;
      } else {
        x = s + 0.027 * sin(bend + 0.8) + 0.01 * fold;
        base = 0.125 + 0.14 * sin(5.2 * s - 1.8 + 0.34 * cos(phase)) + 0.028 * sin(bend + 0.6) + 0.021 * fold;
        size = 0.69;
        glow = 0.72;
      }
      const xi = x * w + offset,
        col = Math.floor(xi),
        fraction = xi - col;
      if (col < 0 || col >= columns - 1) continue;
      const curtain = 0.51 + 0.3 * cos(phase - 17 * s) + 0.18 * sin(42 * s + phase * 2) + ripple;
      const threads =
        0.91 +
        0.46 * noise(180 * s + cos(phase), layer * 9 + sin(phase)) +
        0.36 * noise(s * 541, 7 + sin(phase * 2));
      const a = Math.max(0.025, curtain) * threads * glow * 0.5;
      const b = (base + ripple * 0.022) * h,
        length = size * h * (0.93 + ripple * 0.4);
      const end = Math.min(line, Math.ceil(b + length * 0.27));
      const rate = 384 / length;
      let k = (b + 0.27 * length) * rate;
      for (let i = col; i < end * columns; i += columns, k -= rate) {
        if (k >= 512) continue;
        const g = green[k | 0] * a,
          v = purple[k | 0] * a;
        mint[i] += g * (1 - fraction);
        mint[i + 1] += g * fraction;
        violet[i] += v * (1 - fraction);
        violet[i + 1] += v * fraction;
      }
    }
  }
  // A soft core around each filament keeps the glow continuous when folds
  // overlap. The same projection is used for both emission bands.
  const soft = new Float32Array(columns * line);
  const brightness = Float32Array.from({ length: 4096 }, (_, n) => 1 - Math.exp(-n / 270));
  const tone = (n) => brightness[Math.min(4095, n | 0)];
  return (rgba, backdrop, phase, gain) => {
    mint.fill(0);
    violet.fill(0);
    sheet(0, phase);
    sheet(1, phase);
    sheet(2, phase);
    const weight = Math.min(0.3, 24 / w);
    for (let y = 0; y < line; y++) {
      let g = 0;
      const first = y * columns,
        last = first + columns - 1;
      for (let i = first; i <= last; i++) {
        g += (mint[i] - g) * weight;
        soft[i] = g;
      }
      for (let i = last; i >= first; i--) {
        g += (soft[i] - g) * weight;
        soft[i] = g;
      }
    }
    const { pixels, edge } = backdrop;
    for (let y = 0; y < line; y++) {
      const v = y / h;
      const tilt = 1.21 - v * 0.49,
        delta = -w * (tilt - 1) * 0.19;
      let src = offset + w * 0.5 * (1 - tilt) + delta;
      for (let x = 0; x < w; x++, src += tilt) {
        if (y >= edge[x]) continue;
        const ix = Math.min(columns - 2, Math.max(0, src));
        const l = ix | 0,
          t = ix - l,
          j = y * columns + l;
        const m = mint[j] + (mint[j + 1] - mint[j]) * t;
        const p = violet[j] + (violet[j + 1] - violet[j]) * t;
        const blur = soft[j];
        const em = tone(((m / (1 + 1.3 * m)) * 0.63 + blur * 0.91) * gain);
        const upper = tone((p / (1 + p)) * gain * 0.83);
        const i = (y * w + x) * 4;
        rgba[i] = pixels[i] + em * em * 99 + upper * 150;
        rgba[i + 1] = pixels[i + 1] + em * 241 + upper * 7;
        rgba[i + 2] = pixels[i + 2] + em * 120 + upper * 154;
      }
    }
  };
}

// Coefficients of short and long crossing swells in perspective. Store two
// quadratures per band so advancing time needs no per-pixel trigonometry.
function __ae_landWater(w, h, line, field) {
  const { noise, random } = field;
  const slopes = new Float32Array(w * (h - line) * 6);
  const fog = new Float32Array(h - line);
  for (let y = line; y < h; y++) {
    const v = (y - line) / (h - line),
      zoom = 1 / (0.11 + 0.89 * v);
    fog[y - line] = Math.exp(-v * 12);
    for (let x = 0; x < w; x++) {
      const u = (x - w * 0.5) / w;
      const p = u * zoom,
        d = zoom * 10;
      const i = ((y - line) * w + x) * 6;
      const drift = noise(p * 6, d) * 0.55;
      for (let k = 0; k < 3; k++) {
        const size = k === 0 ? 1.1 : k === 1 ? 3.25 : 8.5;
        const X = p * size * 7.5,
          Z = d * size * 3.5 + drift * size + p * (k === 1 ? 1 : -1) * size * 4;
        const phase = Z * 1.7 + 2.9 * noise(X * 0.52, Z * 0.16);
        const amplitude = 0.43 + 0.42 * noise(X * 0.72, Z * 0.31);
        slopes[i + k * 2] = Math.sin(phase) * amplitude + 0.45 * noise(X, Z);
        slopes[i + k * 2 + 1] = Math.cos(phase) * amplitude + 0.45 * noise(X + 90, Z - 18);
      }
      slopes[i + 5] += (random() - 0.5) * 0.26;
    }
  }
  return (rgba, phase, wind) => {
    const a = Math.cos(phase * 3),
      b = Math.sin(phase * 3);
    const c = Math.cos(phase * 7),
      d = Math.sin(phase * 7);
    const e = Math.cos(phase * 13),
      f = Math.sin(phase * 13);
    const strength = wind * 0.01;
    for (let y = line; y < h; y++) {
      const v = (y - line) / (h - line);
      const height = Math.min(line - 1, y - line);
      const amp = (0.002 + v * 0.14 + Math.sqrt(v) * 0.078) * strength * h;
      const water = 0.81 - 0.24 * v;
      const mist = fog[y - line];
      const dark = 1 - 0.35 * v;
      let i = y * w * 4;
      for (let x = 0; x < w; x++, i += 4) {
        const j = ((y - line) * w + x) * 6;
        const swell = slopes[j] * a + slopes[j + 1] * b;
        const chop = slopes[j + 2] * c + slopes[j + 3] * d;
        const ripple = slopes[j + 4] * e + slopes[j + 5] * f;
        const slope = swell + chop * 0.73 + ripple * 0.36;
        const x1 = Math.min(w - 1, Math.max(0, x + amp * 0.18 * (chop - swell * 0.56 + ripple * 0.4))) | 0;
        const y1 = Math.min(line - 1, Math.abs(height + amp * slope)) | 0;
        const sample = ((line - 1 - y1) * w + x1) * 4;
        const ratio = water * (1 + 0.48 * strength * slope);
        const light = (1.7 + 4 * mist + strength * (chop * 3 + ripple * 6)) * dark;
        rgba[i] = rgba[sample] * ratio * 0.9 + light;
        rgba[i + 1] = rgba[sample + 1] * ratio + light * 1.3 + 3;
        rgba[i + 2] = rgba[sample + 2] * ratio + light * 1.55 + 6;
        rgba[i + 3] = 255;
      }
    }
  };
}

function __ae_landRenderer(ctx, w, h, input) {
  const settings = __ae_landOptions(input);
  const line = Math.round(h * 0.602);
  const field = __ae_landNoise(settings.seed);
  const backdrop = __ae_landBackdrop(ctx, w, h, line, settings, field);
  const image = ctx.createImageData(w, h),
    rgba = image.data;
  rgba.set(backdrop.pixels);
  const sky = settings.sky === "aurora" ? __ae_landAurora(w, h, line, field) : null;
  const ocean = __ae_landWater(w, h, line, field);
  return (seconds, wind = settings.wind, intensity = settings.intensity) => {
    const phase = ((seconds % 20) * Math.PI) / 10;
    if (sky) sky(rgba, backdrop, phase, intensity * 6.3);
    ocean(rgba, phase, wind);
    ctx.putImageData(image, 0, 0);
  };
}
