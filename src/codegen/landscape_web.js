if (typeof customElements !== "undefined" && !customElements.get("orkalio-landscape")) {
  customElements.define(
    "orkalio-landscape",
    class extends HTMLElement {
      static get observedAttributes() {
        return ["data-scene"];
      }
      constructor() {
        super();
        this.canvas = document.createElement("canvas");
        this.canvas.style.cssText =
          "display:block;width:100%;height:100%;object-fit:cover;object-position:var(--landscape-position,50% 50%)";
        this.attachShadow({ mode: "open" }).appendChild(this.canvas);
      }
      connectedCallback() {
        this.player = __ae_landPlayer(this.canvas, JSON.parse(this.dataset.scene || "{}"));
      }
      disconnectedCallback() {
        this.player?.dispose();
        this.player = null;
      }
      attributeChangedCallback() {
        this.player?.update(JSON.parse(this.dataset.scene || "{}"));
      }
    },
  );
}
function __ae_landscape({ alt, ...options }, children, key, cssClass) {
  return __ae_h(
    "orkalio-landscape",
    {
      role: "img",
      "aria-label": alt || "Landscape",
      "data-scene": JSON.stringify(options),
      style: "display:block;aspect-ratio:16/9;width:100%;overflow:hidden;background:#081731",
    },
    [],
    key,
    cssClass,
  );
}
