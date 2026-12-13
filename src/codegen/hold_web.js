
// Keep the press on the actual element across view refreshes. Scrolling,
// leaving the control, losing focus or detaching it cancels the gesture.
const __ae_holds = new WeakMap();
function __ae_hold(click, hold, keydown) {
  const cancel = e => {
    const state = __ae_holds.get(e.currentTarget);
    if (state) clearTimeout(state.timer);
    if (!state?.fired) __ae_holds.delete(e.currentTarget);
  };
  return {
    "aria-keyshortcuts": "Shift+Enter",
    onPointerDown(e) {
      const button = e.currentTarget;
      if (e.button !== 0 || e.isPrimary === false || button.disabled) return;
      cancel(e);
      const state = { fired: false };
      state.timer = setTimeout(() => {
        if (button.disabled || !button.isConnected || document.hidden) return;
        state.fired = true;
        hold();
      }, 500);
      __ae_holds.set(button, state);
    },
    onPointerUp: cancel, onPointerCancel: cancel, onPointerLeave: cancel, onBlur: cancel,
    onContextMenu(e) { if (__ae_holds.has(e.currentTarget)) e.preventDefault(); },
    onClick(e) {
      const state = __ae_holds.get(e.currentTarget);
      cancel(e);
      __ae_holds.delete(e.currentTarget);
      if (state?.fired && e.detail !== 0) return;
      click?.(e);
    },
    onKeyDown(e) {
      if (e.shiftKey && e.key === "Enter") {
        e.preventDefault();
        if (!e.repeat) hold();
      } else {
        keydown?.(e);
      }
    }
  };
}
