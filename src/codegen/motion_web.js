
const __ae_springCurve = "linear(" + __ae_spring.map(x => x.toFixed(5)).join(",") + ")";
const __ae_bounceCurve = "linear(" + __ae_bounce.map(x => x.toFixed(5)).join(",") + ")";
function __ae_motion(options, children, key, cssClass) {
  const { effect, duration, amount, delay, paused, loop } = __ae_motionOptions(options);
  // An occluded WebKit window can suspend its compositing clock indefinitely.
  // Always render the final entrance pose when mounted in a background window.
  if (!loop && typeof document !== "undefined" && document.hidden) {
    return __ae_h("div", {className: "ae-motion"}, children, key, cssClass);
  }
  const style = [
    "animation-fill-mode:" + (loop ? "both" : "backwards"), "animation-name:ae-motion-" + effect, "animation-duration:" + duration + "ms",
    "animation-delay:" + delay + "ms", "animation-play-state:" + (paused ? "paused" : "running"),
    "animation-iteration-count:" + (loop ? "infinite" : "1"),
    "animation-timing-function:" + (effect === "bounce" ? __ae_bounceCurve : effect === "spring" ? __ae_springCurve : effect === "spin" ? "linear" : loop ? "ease-in-out" : "cubic-bezier(.2,.85,.25,1)"),
    "--ae-distance:" + amount + "px", "--ae-turn:" + amount + "deg",
    "--ae-zoom:" + Math.max(0.01, 1 + amount / 100)
  ].join(";");
  return __ae_h("div", { className: "ae-motion", style }, children, key, cssClass);
}
