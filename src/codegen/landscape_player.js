// The browser and the Expo WebView share one clock, render loop and lifecycle.
function __ae_landPlayer(canvas, initial) {
  const context = canvas.getContext("2d", { alpha: false });
  const reduce = matchMedia("(prefers-reduced-motion: reduce)");
  let settings = __ae_landOptions(initial);
  let render,
    identity,
    frame = 0,
    last,
    due,
    fade,
    outgoing;
  let visible = true,
    disposed = false,
    limit = 1280,
    slow = 0,
    seconds = 0;
  const stopped = () => settings.paused || !settings.speed || reduce.matches || settings.time != null;
  function update(input) {
    settings = __ae_landOptions(input);
    refresh();
  }
  function refresh() {
    cancelAnimationFrame(frame);
    last = due = undefined;
    if (!disposed && visible && !document.hidden) frame = requestAnimationFrame(tick);
  }
  function tick(now) {
    if (disposed || !visible || document.hidden) return;
    if (now + 1 < due) {
      frame = requestAnimationFrame(tick);
      return;
    }
    // CSS may crop the 16:9 canvas to a portrait viewport.
    const width = Math.max(canvas.clientWidth, (canvas.clientHeight * 16) / 9);
    const w = Math.min(
      limit,
      Math.max(320, Math.round((width * Math.min(devicePixelRatio || 1, 2)) / 32) * 32),
    );
    const h = (w * 9) / 16;
    const key = [w, settings.seed, settings.sky, settings.terrain, settings.village].join("/");
    if (key !== identity) {
      if (render && canvas.width === w && !stopped()) {
        outgoing = document.createElement("canvas");
        outgoing.width = w;
        outgoing.height = h;
        outgoing.getContext("2d").drawImage(canvas, 0, 0);
        fade = now;
      } else outgoing = null;
      canvas.width = w;
      canvas.height = h;
      render = __ae_landRenderer(context, w, h, settings);
      identity = key;
      slow = 0;
    }
    if (settings.time != null) seconds = settings.time / 1000;
    else if (last !== undefined && !stopped()) {
      seconds = (seconds + (Math.min(100, now - last) * settings.speed) / 100000) % 20;
    }
    last = now;
    const start = performance.now();
    render(seconds, settings.wind, settings.intensity);
    if (outgoing && !stopped() && now - fade < 850) {
      const t = (now - fade) / 850;
      context.globalAlpha = 1 - t * t * (3 - 2 * t);
      context.drawImage(outgoing, 0, 0);
      context.globalAlpha = 1;
    } else outgoing = null;
    // Only step down after sustained overload. Reuse all large buffers between frames.
    slow = performance.now() - start > 32 ? slow + 1 : Math.max(0, slow - 1);
    if (slow >= 8 && w > 512) limit = Math.max(512, Math.floor((w * 0.75) / 32) * 32);
    if (!stopped() && (settings.wind || (settings.sky === "aurora" && settings.intensity) || outgoing)) {
      due = (due !== undefined && now - due < 32 ? due : now) + 1000 / 30;
      frame = requestAnimationFrame(tick);
    }
  }
  const viewport =
    typeof IntersectionObserver !== "undefined" &&
    new IntersectionObserver((entries) => {
      visible = entries[entries.length - 1].isIntersecting;
      refresh();
    });
  const resize = typeof ResizeObserver !== "undefined" && new ResizeObserver(refresh);
  if (viewport) viewport.observe(canvas);
  if (resize) resize.observe(canvas);
  document.addEventListener("visibilitychange", refresh);
  reduce.addEventListener("change", refresh);
  refresh();
  return {
    update,
    dispose() {
      disposed = true;
      cancelAnimationFrame(frame);
      document.removeEventListener("visibilitychange", refresh);
      reduce.removeEventListener("change", refresh);
      if (viewport) viewport.disconnect();
      if (resize) resize.disconnect();
      render = outgoing = null;
    },
  };
}
