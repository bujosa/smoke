
// Seeded particles for Canvas. Every position is a closed form of the absolute
// time, so pausing, seeking backwards and offline export agree on each frame.
// Nothing grows between frames: one scratch buffer and at most four sprites.

// Defaults per kind. Lengths are logical pixels. Wind and gravity are percentages
// of the natural fall of the kind, so wind 100 leans snow and rain by 45 degrees.
const __ae_filmParticleKinds = {
  snow: { count: 140, size: 5, gravity: 100, color: "#FFFFFF" },
  rain: { count: 220, size: 2, gravity: 100, color: "#B8D4F0" },
  sparks: { count: 120, size: 3, gravity: 100, color: "#FFB454" },
  stars: { count: 180, size: 2, gravity: 0, color: "#FFFFFF" },
};

// Six numbers per particle: x, y, tail x, tail y, radius, alpha.
const __ae_filmParticleData = new Float32Array(2000 * 6);
const __ae_filmParticleSprites = [];
let __ae_filmParticleUses = 0;

function __ae_filmParticleOptions(input) {
  const o = input || {};
  const kind = ["rain", "sparks", "stars"].includes(o.kind) ? o.kind : "snow";
  const base = __ae_filmParticleKinds[kind];
  const number = (value, fallback, min, max) =>
    Math.min(max, Math.max(min, Number.isFinite(value) ? Math.round(value) : fallback));
  return {
    kind,
    count: number(o.count, base.count, 0, 2000),
    seed: number(o.seed, 1, 0, 65535),
    wind: number(o.wind, 0, -1000, 1000),
    gravity: number(o.gravity, base.gravity, -1000, 1000),
    speed: number(o.speed, 100, 0, 300),
    size: number(o.size, base.size, 1, 100),
    color: typeof o.color === "string" && /^#[0-9a-f]{6}$/i.test(o.color) ? o.color : base.color,
    opacity: number(o.opacity, 100, 0, 100),
  };
}

// A fixed value from 0 to 1 for one property of one particle.
function __ae_filmParticleRandom(seed, index, salt) {
  let n = Math.imul(seed + 1, 0x9e3779b1) ^ Math.imul(index + 1, 0x85ebca6b) ^ Math.imul(salt + 1, 0xc2b2ae35);
  n = Math.imul(n ^ (n >>> 16), 0x7feb352d);
  n = Math.imul(n ^ (n >>> 15), 0x846ca68b);
  return ((n ^ (n >>> 16)) >>> 0) / 4294967296;
}

// Height above the floor and distance travelled along it, for a spark thrown
// upwards at `rise` that loses speed at each of at most three bounces.
function __ae_filmParticleHop(age, rise, pull, bounce, out) {
  if (!(pull > 0)) {
    out[0] = rise * age;
    out[1] = age;
    out[2] = 0;
    return;
  }
  // Each flight lasts `bounce` times the one before, so flight n starts at
  // first * (1 - bounce ** n) / (1 - bounce). Invert that sum to find n.
  const first = (2 * rise) / pull;
  const done = (age * (1 - bounce)) / first;
  const n = done < 1 ? Math.min(3, Math.floor(Math.log(1 - done) / Math.log(bounce))) : 3;
  const since = age - (first * (1 - bounce ** n)) / (1 - bounce);
  const grip = 0.6 * bounce;
  out[0] = Math.max(0, rise * bounce ** n * since - (pull * since * since) / 2);
  out[1] = (first * (1 - grip ** n)) / (1 - grip) + 0.6 ** n * since;
  out[2] = n ? Math.exp(-12 * Math.max(0, since)) : 0;
}

// Fills the scratch buffer for one instant and returns the particle count.
function __ae_filmParticleFrame(o, w, h, seconds) {
  const data = __ae_filmParticleData;
  const t = (seconds * o.speed) / 100;
  const fall = o.gravity / 100,
    drift = o.wind / 100;
  const random = (index, salt) => __ae_filmParticleRandom(o.seed, index, salt);
  const wrap = (value, span) => value - span * Math.floor(value / span);
  if (o.kind === "sparks") {
    // Gravity pulls towards the floor, or towards the ceiling when negative.
    const pull = Math.abs(fall) * 1.7 * h;
    const floor = fall < 0 ? Math.max(1, o.size / 2) : h - Math.max(1, o.size / 2);
    const up = fall < 0 ? 1 : -1;
    const hop = [0, 0, 0];
    for (let i = 0, at = 0; i < o.count; ++i, at += 6) {
      const life = 1.4 + 1.4 * random(i, 0);
      const turn = t / life + random(i, 1);
      const cycle = Math.floor(turn);
      const age = (turn - cycle) * life;
      // Every rebirth throws the spark with a new angle, power and bounce.
      const angle = (random(i, 4 * cycle + 4) - 0.5) * 1.5;
      const power = (0.75 + 0.75 * random(i, 4 * cycle + 5)) * h;
      const bounce = 0.35 + 0.3 * random(i, 4 * cycle + 6);
      const run = Math.sin(angle) * power * 0.8 + drift * 0.3 * h;
      const rise = Math.cos(angle) * power;
      const fade = 1 - age / life;
      __ae_filmParticleHop(Math.max(0, age - 0.06), rise, pull, bounce, hop);
      data[at + 2] = w / 2 + run * hop[1];
      data[at + 3] = floor + up * hop[0];
      __ae_filmParticleHop(age, rise, pull, bounce, hop);
      data[at] = w / 2 + run * hop[1];
      data[at + 1] = floor + up * hop[0];
      data[at + 4] = o.size * (0.2 + 0.3 * fade);
      // Embers flicker, flash when they hit the floor and cool before they die.
      data[at + 5] = Math.min(1, fade ** 1.5 * (0.85 + 0.15 * Math.sin(t * 37 + i)) * (1 + 0.8 * hop[2]));
    }
    return o.count;
  }
  const rain = o.kind === "rain",
    stars = o.kind === "stars";
  // Natural speed in heights per second and the seconds a streak stays exposed.
  const pace = rain ? 1.5 : stars ? 0.02 : 0.13;
  const exposure = rain ? 0.045 : 0;
  // Particles wrap around outside the picture, where the jump cannot be seen.
  const margin = o.size * 1.5 + h * (0.02 + pace * exposure * Math.max(Math.abs(fall), Math.abs(drift)));
  const spanX = w + 2 * margin,
    spanY = h + 2 * margin;
  for (let i = 0, at = 0; i < o.count; ++i, at += 6) {
    const depth = random(i, 0);
    const near = rain ? 0.55 + 0.45 * depth : 0.35 + 0.65 * depth;
    const vx = drift * near * pace * h,
      vy = fall * near * pace * h;
    let x = wrap(random(i, 1) * spanX + vx * t, spanX) - margin;
    const y = wrap(random(i, 2) * spanY + vy * t, spanY) - margin;
    let radius = o.size * near * 0.5,
      alpha = 0.3 + 0.7 * depth;
    if (rain) {
      radius = o.size * (0.2 + 0.3 * depth);
      alpha = 0.3 + 0.5 * depth;
    } else if (stars) {
      // Most stars are small. Each one twinkles at its own rate.
      radius = o.size * (0.32 + 0.38 * depth * depth);
      alpha = (0.5 + 0.5 * random(i, 5)) * (0.7 + 0.3 * Math.sin(t * (0.7 + 2.3 * random(i, 3)) + 6.283 * random(i, 4)));
    } else {
      x += Math.sin(t * (0.6 + random(i, 3)) + 6.283 * random(i, 4)) * h * 0.018 * near;
    }
    data[at] = x;
    data[at + 1] = y;
    data[at + 2] = x - vx * exposure;
    data[at + 3] = y - vy * exposure;
    data[at + 4] = radius;
    data[at + 5] = alpha;
  }
  return o.count;
}

// A soft round dot of one color. The least recently used sprite is repainted
// when a fifth color appears, so animated colors never allocate.
function __ae_filmParticleSprite(color) {
  const sprites = __ae_filmParticleSprites;
  let sprite = sprites.find((item) => item.color === color);
  if (!sprite) {
    if (sprites.length < 4) sprites.push((sprite = { canvas: __ae_filmSurface(64, 64), color, used: 0 }));
    else sprite = sprites.reduce((oldest, item) => (item.used < oldest.used ? item : oldest));
    sprite.color = color;
    // Opaque in the middle and fading out, so a dot looks lit rather than cut out.
    const pen = sprite.canvas.getContext("2d");
    const rgb = parseInt(color.slice(1), 16);
    const ink = "rgba(" + (rgb >> 16) + "," + ((rgb >> 8) & 255) + "," + (rgb & 255) + ",";
    const glow = pen.createRadialGradient(32, 32, 0, 32, 32, 32);
    for (const [stop, alpha] of [[0, 1], [0.3, 0.85], [0.55, 0.3], [1, 0]]) glow.addColorStop(stop, ink + alpha + ")");
    pen.clearRect(0, 0, 64, 64);
    pen.fillStyle = glow;
    pen.fillRect(0, 0, 64, 64);
  }
  sprite.used = ++__ae_filmParticleUses;
  return sprite.canvas;
}

// Draws over the w by h area in logical units and restores the context. The
// current path is left empty.
function __ae_filmParticles(ctx, w, h, seconds, options, blend = 1) {
  const o = __ae_filmParticleOptions(options);
  if (!(w > 0 && h > 0 && Number.isFinite(w + h)) || !o.count || !o.opacity) return;
  const count = __ae_filmParticleFrame(o, w, h, Number.isFinite(seconds) ? seconds : 0);
  const data = __ae_filmParticleData;
  const sparks = o.kind === "sparks",
    rain = o.kind === "rain";
  const sprite = rain ? null : __ae_filmParticleSprite(o.color);
  const opacity = (o.opacity * blend) / 100;
  ctx.save();
  try {
    ctx.beginPath();
    ctx.rect(0, 0, w, h);
    ctx.clip();
    ctx.globalCompositeOperation = sparks ? "lighter" : "source-over";
    ctx.fillStyle = ctx.strokeStyle = o.color;
    ctx.imageSmoothingEnabled = true;
    if (rain) {
      ctx.lineCap = "round";
      ctx.setLineDash([]);
    }
    if (sparks) {
      // The source of the sparks glows on the floor.
      const reach = h * 0.14;
      ctx.globalAlpha = 0.3 * opacity;
      ctx.drawImage(sprite, w / 2 - reach, (o.gravity < 0 ? 0 : h) - reach, reach * 2, reach * 2);
    }
    // One small draw per particle. Skia is far slower on one path with thousands of shapes.
    for (let i = 0, at = 0; i < count; ++i, at += 6) {
      const x = data[at],
        y = data[at + 1],
        tx = data[at + 2],
        ty = data[at + 3],
        r = data[at + 4];
      const alpha = data[at + 5] * opacity;
      const reach = r * 4;
      if (!(alpha > 0) || Math.max(x, tx) < -reach || Math.min(x, tx) > w + reach) continue;
      if (Math.max(y, ty) < -reach || Math.min(y, ty) > h + reach) continue;
      ctx.globalAlpha = alpha;
      if (rain) {
        ctx.lineWidth = r * 2;
        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.lineTo(tx, ty);
        ctx.stroke();
      } else if (sparks) {
        // A streak that narrows towards where the spark was, and a glowing head.
        const length = Math.hypot(x - tx, y - ty) || 1;
        const nx = ((ty - y) / length) * r,
          ny = ((x - tx) / length) * r;
        ctx.beginPath();
        ctx.moveTo(x + nx, y + ny);
        ctx.lineTo(x - nx, y - ny);
        ctx.lineTo(tx, ty);
        ctx.fill();
        ctx.globalAlpha = alpha * 0.6;
        ctx.drawImage(sprite, x - reach, y - reach, reach * 2, reach * 2);
      } else if (r < 0.8) {
        // Below a pixel and a half a square of the same area looks like a disc.
        ctx.fillRect(x - r * 0.886, y - r * 0.886, r * 1.772, r * 1.772);
      } else ctx.drawImage(sprite, x - r * 1.9, y - r * 1.9, r * 3.8, r * 3.8);
    }
  } finally {
    ctx.restore();
    ctx.beginPath();
  }
}
