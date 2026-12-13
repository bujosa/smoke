if (typeof customElements !== "undefined" && !customElements.get("orkalio-canvas")) {
  customElements.define(
    "orkalio-canvas",
    class extends HTMLElement {
      constructor() {
        super();
        this.surface = document.createElement("canvas");
        this.surface.style.cssText = "display:block;width:100%;height:100%";
        this.attachShadow({ mode: "open" }).appendChild(this.surface);
      }
      set scene(config) {
        this.config = config;
        this.player?.update(config);
      }
      connectedCallback() {
        this.player = __ae_filmPlayer(this.surface, (_, args) => this.config.draw(...args));
        if (this.config) this.player.update(this.config);
      }
      disconnectedCallback() {
        this.player?.dispose();
        this.player = null;
      }
    },
  );
}
function __ae_film(spec, key, cssClass) {
  const o = __ae_filmOptions(spec);
  return __ae_h(
    "orkalio-canvas",
    {
      role: "img",
      "aria-label": spec.alt || "Canvas",
      __film: spec,
      style:
        "display:block;width:100%;overflow:hidden;aspect-ratio:" +
        o.width +
        "/" +
        o.height +
        ";background:" +
        o.background,
    },
    [],
    key,
    cssClass,
  );
}
