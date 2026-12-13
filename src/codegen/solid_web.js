
if (typeof customElements !== "undefined" && !customElements.get("orkalio-solid")) {
  customElements.define("orkalio-solid", class extends HTMLElement {
    static get observedAttributes() { return ["kind","speed","particles","paused"]; }
    constructor() {
      super();
      this.state = __ae_solidState();
      this.svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      this.svg.setAttribute("viewBox", "0 0 800 510");
      this.svg.style.cssText = "display:block;width:100%;background:#08172F;border-radius:20px";
      this.attachShadow({mode:"open"}).appendChild(this.svg);
      this.reduce = matchMedia("(prefers-reduced-motion: reduce)");
      this.refresh = () => {
        cancelAnimationFrame(this.frame);
        this.draw();
        if (!this.isConnected || this.reduce.matches || this.hasAttribute("paused") || document.hidden) {
          this.state.velocity = 0;
          return;
        }
        let last = performance.now();
        const step = now => {
          __ae_step(this.state, now-last, Number(this.getAttribute("speed") ?? 18));
          last = now;
          this.draw();
          this.frame = requestAnimationFrame(step);
        };
        this.frame = requestAnimationFrame(step);
      };
      this.onpointerdown = e => {
        if (!e.isPrimary || e.button !== 0) return;
        this.setPointerCapture(e.pointerId);
        this.state.dragging = true;
        this.state.velocity = 0;
        this.last = e;
      };
      this.onpointermove = e => {
        if (!this.state.dragging || e.pointerId !== this.last.pointerId) return;
        __ae_turn(this.state, e.clientX-this.last.clientX, e.clientY-this.last.clientY, e.timeStamp-this.last.timeStamp);
        this.last = e;
        this.draw();
      };
      this.onlostpointercapture = e => {
        this.state.dragging = false;
        if (this.reduce.matches || this.hasAttribute("paused") || e.timeStamp-this.last.timeStamp > 90) this.state.velocity = 0;
      };
      this.onkeydown = e => {
        if (!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown"].includes(e.key)) return;
        e.preventDefault();
        __ae_turn(this.state, e.key==="ArrowLeft" ? -24 : e.key==="ArrowRight" ? 24 : 0,
          e.key==="ArrowUp" ? -24 : e.key==="ArrowDown" ? 24 : 0, 100);
        this.state.velocity = 0;
        this.draw();
      };
    }
    connectedCallback() {
      this.reduce.addEventListener("change",this.refresh);
      document.addEventListener("visibilitychange", this.refresh);
      this.refresh();
    }
    disconnectedCallback() {
      this.reduce.removeEventListener("change",this.refresh);
      document.removeEventListener("visibilitychange", this.refresh);
      cancelAnimationFrame(this.frame);
    }
    attributeChangedCallback(name, oldValue, value) {
      if (!this.isConnected) return;
      if (name === "kind" && value !== oldValue) this.state.velocity = 4;
      this.refresh();
    }
    draw() {
      const paths = __ae_solidFrame(this.state, this.getAttribute("kind"), Number(this.getAttribute("particles") ?? 72));
      paths.forEach(({d,fill,stroke,opacity,width}, i) => {
        const path = this.svg.children[i] || this.svg.appendChild(document.createElementNS(this.svg.namespaceURI, "path"));
        for (const [name,value] of Object.entries({d,fill,stroke,opacity,"stroke-width":width,"stroke-linecap":"round","stroke-linejoin":"round"})) {
          if (path.getAttribute(name) !== String(value)) path.setAttribute(name, String(value));
        }
      });
      while (this.svg.children.length > paths.length) this.svg.lastChild.remove();
    }
  });
}
function __ae_solid({kind, particles, speed, paused, alt}, children, key, cssClass) {
  return __ae_h("orkalio-solid", {kind, particles, speed, paused, tabindex: 0, role:"img",
    "aria-label":alt || kind || "3D",style:"display:block;touch-action:none;cursor:grab;user-select:none"},[],key,cssClass);
}
