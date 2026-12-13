
let __ae_paintId = 0;
function __ae_shape(options, children, key, cssClass) {
  const p = __ae_paint(options);
  const shapes = [];
  if (p.end !== "none" && p.fill !== "none") {
    const id = "ae-paint-" + (++__ae_paintId);
    shapes.push(__ae_h("defs", {}, [
      __ae_h("linearGradient", { id, x1: "0%", y1: "0%", x2: "0%", y2: "100%" }, [
        __ae_h("stop", { offset: "0%", "stop-color": p.fill }, []),
        __ae_h("stop", { offset: "100%", "stop-color": p.end }, [])
      ])
    ]));
    p.fill = "url(#" + id + ")";
  }
  shapes.push(__ae_h("path", { d: p.d, fill: p.fill, stroke: p.stroke, opacity: p.opacity,
    "stroke-width": p.weight, "stroke-linecap": "round", "stroke-linejoin": "round" }, []));
  return __ae_h("svg", { className: "ae-shape", viewBox: "0 0 1000 1000",
    "aria-hidden": "true", preserveAspectRatio: "none" }, shapes, key, cssClass);
}

function __ae_scene(options, children, key, cssClass) {
  const { viewBox, ratio } = __ae_sceneSize(options);
  function project(node) {
    const kind = node?.props?.className?.split(" ", 1)[0];
    if (kind === "ae-shape") node.props.viewBox = viewBox;
    else if (kind !== "ae-scene") node?.children?.forEach(project);
  }
  children.forEach(project);
  return __ae_h("div", { className: "ae-scene", style: "aspect-ratio:" + ratio,
    role: "img", "aria-label": options.alt || undefined, "aria-hidden": options.alt ? undefined : "true" }, children, key, cssClass);
}
