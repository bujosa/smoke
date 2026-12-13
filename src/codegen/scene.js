
function __ae_sceneSize({width = 1000, height = 1000}) {
  const size = n => Math.min(10000, Math.max(1, Math.round(Number(n) || 1)));
  const w = size(width), h = size(height);
  return { viewBox: "0 0 " + w + " " + h, ratio: w / h };
}

function __ae_paint({path = "", fill = "#FFFFFF", end = "none", opacity = 100, stroke = "none", weight = 1}) {
  const color = s => /^#[0-9a-f]{6}$/i.test(s) ? s : "none";
  return {
    d: String(path), fill: color(fill), end: color(end), stroke: color(stroke),
    opacity: Math.min(100, Math.max(0, opacity)) / 100,
    weight: Math.min(1000, Math.max(0, weight))
  };
}
