
// Each operation has its own native handler, registered only for the declared capability.
async function __ae_clipboard(operation, value = null) {
  try {
    const result = await window.webkit.messageHandlers[operation].postMessage(value);
    return ok(result);
  } catch (error) {
    return err(String(error?.message || "Clipboard unavailable."));
  }
}
const clipboard = {
  read_text: () => __ae_clipboard("read_text"),
  next_text: () => __ae_clipboard("next_text"),
  write_text: text => __ae_clipboard("write_text", text),
};
