// Canvas uses logical coordinates. The clock and drawing code are identical
// in the browser, the Expo WebView and the offline video encoder.
function __ae_filmInt(n, fallback, lo, hi) {
  return Math.min(hi, Math.max(lo, Number.isFinite(n) ? Math.round(n) : fallback));
}

function __ae_filmOptions(o) {
  const duration = __ae_filmInt(o.duration, 10000, 16, 120000);
  return {
    width: __ae_filmInt(o.width, 960, 1, 4096),
    height: __ae_filmInt(o.height, 540, 1, 4096),
    duration,
    fps: __ae_filmInt(o.fps, 30, 1, 60),
    paused: !!o.paused,
    time: o.time == null ? null : __ae_filmInt(o.time, 0, 0, duration),
    background: __ae_inkColor(o.background, "#07132A"),
  };
}
function __ae_inkColor(value, fallback) {
  return /^#[0-9a-f]{6}$/i.test(value) ? value : fallback;
}
function __ae_filmTime(o, index) {
  const ms = o.time == null ? (index * 1000) / o.fps : o.time;
  return [Math.floor(ms), ms / 1000, ms / o.duration];
}
// Presets have no natural period. At the end of a cycle, blend into the
// run-up to t=0. Both clocks advance, including falling snow and rain.
// Absolute samples keep seeking and offline rendering independent of history.
function __ae_filmLoop(draw, ctx, w, h, seconds, duration, layer, opaque) {
  if (!(duration > 0) || layer.speed === 0) {
    draw(ctx, w, h, seconds, layer);
    return;
  }
  const period = duration / 1000;
  const t = seconds % period;
  const blend = Math.min(1.25, period / 4);
  const f = Math.max(0, 1 - (period - t) / blend);
  const mix = f * f * (3 - 2 * f);
  draw(ctx, w, h, t, layer, opaque ? 1 : 1 - mix);
  if (mix > 0) draw(ctx, w, h, t - period, layer, mix);
}

function __ae_filmPaint(ctx, o, seconds, layers) {
  const w = o.width,
    h = o.height;
  ctx.setTransform(ctx.canvas.width / w, 0, 0, ctx.canvas.height / h, 0, 0);
  ctx.fillStyle = o.background;
  ctx.fillRect(0, 0, w, h);
  for (const p of layers) {
    if (p.op === "Shader") {
      if (p.field) __ae_filmField(ctx, w, h, p);
      else __ae_filmLoop(__ae_filmShader, ctx, w, h, seconds, o.duration, p, true);
      continue;
    }
    if (p.op === "Particles") {
      __ae_filmLoop(__ae_filmParticles, ctx, w, h, seconds, o.duration, p, false);
      continue;
    }
    const x = p.x ?? 0,
      y = p.y ?? 0;
    let top = 0,
      bottom = h,
      path;
    if (p.op === "Shape") {
      // Dynamic paths may be incomplete while editing. Ignore only that layer.
      try {
        path = new Path2D(p.path);
      } catch {
        continue;
      }
    } else {
      path = new Path2D();
      if (p.op === "Circle") {
        const radius = Math.max(0, p.radius);
        if (!Number.isFinite(radius + x + y) || !radius) continue;
        path.arc(x, y, radius, 0, Math.PI * 2);
        top = y - radius;
        bottom = y + radius;
      } else if (p.op === "Rect") {
        if (!Number.isFinite(x + y + p.width + p.height) || p.width <= 0 || p.height <= 0) continue;
        path.rect(x, y, p.width, p.height);
        top = y;
        bottom = y + p.height;
      } else if (p.op === "Line") {
        if (!Number.isFinite(p.x1 + p.x2 + p.y1 + p.y2)) continue;
        path.moveTo(p.x1, p.y1);
        path.lineTo(p.x2, p.y2);
      } else continue;
    }
    ctx.globalAlpha = __ae_filmInt(p.opacity, 100, 0, 100) / 100;
    if (p.op !== "Line" && p.fill !== "none") {
      const start = __ae_inkColor(p.fill, "#FFFFFF");
      const end = __ae_inkColor(p.end, null);
      if (end) {
        const grad = ctx.createLinearGradient(0, top, 0, bottom);
        grad.addColorStop(0, start);
        grad.addColorStop(1, end);
        ctx.fillStyle = grad;
      } else ctx.fillStyle = start;
      ctx.fill(path);
    }
    const stroke = __ae_inkColor(p.stroke, p.op === "Line" && p.stroke !== "none" ? "#FFFFFF" : null);
    const weight = __ae_filmInt(p.weight, 1, 0, 1000);
    if (stroke && weight > 0) {
      ctx.lineWidth = weight;
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      ctx.strokeStyle = stroke;
      ctx.stroke(path);
    }
    ctx.globalAlpha = 1;
  }
}
