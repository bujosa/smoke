
// Unit step response of an underdamped spring starting at rest. Sample once
// for both CSS linear() and the React Native animation clock.
const __ae_spring = Array.from({ length: 41 }, (_, i) => {
  const t = i / 40;
  return i === 40 ? 1 : 1 - Math.exp(-6 * t) * (Math.cos(13 * t) + 6 / 13 * Math.sin(13 * t));
});

// A free fall followed by three progressively shorter rebounds. Each
// flight has half the previous impact speed and one quarter its height.
const __ae_bounce = Array.from({length: 41}, (_, i) => {
  const t = i / 40 * 2.75;
  if (t < 1) return t * t;
  if (t < 2) return .75 + (t - 1.5) ** 2;
  if (t < 2.5) return .9375 + (t - 2.25) ** 2;
  return .984375 + (t - 2.625) ** 2;
});

function __ae_motionOptions(options) {
  let { effect = "rise", duration, delay, amount, paused } = options;
  const loop = ["float", "drift", "sway", "spin", "breathe", "twinkle"].includes(effect);
  if (!loop && !["rise", "fade", "slide", "pop", "spring", "flip", "bounce"].includes(effect)) effect = "rise";
  const clamp = (n, lo, hi) => Math.min(hi, Math.max(lo, Math.round(Number(n) || 0)));
  const distance = effect === "sway" ? 4 : effect === "breathe" ? 6 : loop ? 10 : 22;
  return {
    effect, loop, paused: Boolean(paused),
    duration: clamp(duration || (loop ? 4200 : effect === "spring" || effect === "bounce" ? 780 : 520), 16, 120000),
    delay: clamp(delay, 0, 120000),
    amount: clamp(amount ?? distance, -360, 360)
  };
}
