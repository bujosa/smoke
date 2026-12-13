function __ae_filmSurface(width, height) {
  const c = document.createElement("canvas");
  c.width = width;
  c.height = height;
  return c;
}

function __ae_filmPlayer(canvas, request) {
  const context = canvas.getContext("2d", { alpha: false });
  const reduce = matchMedia("(prefers-reduced-motion: reduce)");
  let settings,
    frame,
    previous,
    sampled = -1,
    elapsed = 0,
    pending = false;
  let visible = true,
    disposed = false,
    generation = 0;
  function stopped() {
    return settings.paused || settings.time != null || reduce.matches;
  }
  function refresh(keepClock = false) {
    sampled = -1;
    pending = false;
    generation++;
    // A reactive update may arrive on every display frame. Reuse the
    // scheduled tick in that case, so changing colors never freezes time.
    if (keepClock === true && frame !== undefined) return;
    cancelAnimationFrame(frame);
    previous = undefined;
    frame = undefined;
    if (!disposed && settings && visible && !document.hidden) frame = requestAnimationFrame(tick);
  }
  // A WebView can be slower than the display. Keep at most one outstanding
  // drawing request, and never apply a late reply after pause, seek or resize.
  function present(id, seconds, layers) {
    if (disposed || id !== generation || !pending) return;
    pending = false;
    __ae_filmPaint(context, settings, seconds, layers);
  }
  function tick(now) {
    frame = undefined;
    if (disposed || !visible || document.hidden) return;
    if (previous !== undefined && !stopped()) elapsed += now - previous;
    previous = now;
    elapsed = elapsed % settings.duration;
    const index = Math.floor((elapsed * settings.fps) / 1000);
    if (!pending && index !== sampled) {
      sampled = index;
      pending = true;
      const time = __ae_filmTime(settings, index);
      const id = ++generation;
      const layers = request(id, time);
      if (layers) present(id, time[1], layers);
    }
    if (!stopped()) frame = requestAnimationFrame(tick);
  }
  const observer =
    typeof IntersectionObserver !== "undefined" &&
    new IntersectionObserver((entries) => {
      visible = entries[entries.length - 1].isIntersecting;
      refresh();
    });
  if (observer) observer.observe(canvas);
  document.addEventListener("visibilitychange", refresh);
  reduce.addEventListener("change", refresh);
  return {
    present,
    update(config) {
      const playing = settings && !stopped() && visible && !document.hidden;
      settings = __ae_filmOptions(config);
      if (settings.time != null) elapsed = settings.time;
      if (canvas.width !== settings.width) canvas.width = settings.width;
      if (canvas.height !== settings.height) canvas.height = settings.height;
      refresh(playing && !stopped());
    },
    dispose() {
      disposed = true;
      cancelAnimationFrame(frame);
      document.removeEventListener("visibilitychange", refresh);
      reduce.removeEventListener("change", refresh);
      if (observer) observer.disconnect();
    },
  };
}
