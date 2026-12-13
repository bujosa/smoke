
function __ae_fileInput(label, accept, disabled, controlId, onUpload, onError, key, cssClass) {
  return __ae_h("label", {
    className: "ae-fileupload" + (disabled ? " is-disabled" : ""),
    "data-ae-id": controlId || undefined
  }, [
    __ae_h("span", { className: "ae-fileupload-icon" }, ["⬆"]),
    __ae_h("span", { className: "ae-fileupload-label" }, [label]),
    __ae_h("input", {
      type: "file", accept, disabled, className: "ae-fileupload-input",
      onChange: async event => {
        const input = event.target;
        const file = input.files?.[0];
        if (!file || disabled || input.getAttribute("aria-busy") === "true") return;
        input.setAttribute("aria-busy", "true");
        input.value = "";
        try {
          const url = await __ae_sendFile("", file, accept, __aeAuthToken);
          if (typeof onUpload === "function") await onUpload(url);
        } catch (error) {
          await onError(error instanceof Error ? error.message : __AE_NET_ERR);
        } finally {
          input.removeAttribute("aria-busy");
        }
      }
    }, [])
  ], key, cssClass);
}
