// A single subscription keeps a scene's layers in sync. Stay still until the
// system preference is known, even when the first native query is slow.
const __ae_motionSubscribers = new Set<() => void>();
let __ae_reduced: boolean | null = null;
let __ae_motionListener: ReturnType<typeof AccessibilityInfo.addEventListener> | undefined;
function __ae_watchMotion(notify: () => void) {
  __ae_motionSubscribers.add(notify);
  if (__ae_motionSubscribers.size === 1) {
    const update = (value: boolean) => {
      __ae_reduced = value;
      __ae_motionSubscribers.forEach(fn => fn());
    };
    const listener = AccessibilityInfo.addEventListener("reduceMotionChanged", update);
    __ae_motionListener = listener;
    AccessibilityInfo.isReduceMotionEnabled().then(value => {
      if (listener === __ae_motionListener && __ae_reduced === null) update(value);
    }).catch(() => {});
  }
  return () => {
    __ae_motionSubscribers.delete(notify);
    if (!__ae_motionSubscribers.size) {
      __ae_motionListener?.remove();
      __ae_motionListener = undefined;
      __ae_reduced = null;
    }
  };
}

