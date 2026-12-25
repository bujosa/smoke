const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { JSDOM } = require("jsdom");

const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");

function build(t, src, css = "") {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-css-"));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  fs.writeFileSync(path.join(cwd, "app.oki"), src);
  fs.writeFileSync(path.join(cwd, "tema.css"), css);
  execFileSync(compiler, ["build", "app.oki", "--target", "web", "--minify", "--strict"], { cwd });
  const read = name => fs.readFileSync(path.join(cwd, "dist/web", name), "utf8");
  const { window } = new JSDOM(read("index.html"), {
    url: "http://localhost/", runScripts: "outside-only", pretendToBeVisual: true,
  });
  t.after(() => window.close());
  const style = window.document.createElement("style");
  style.textContent = read("styles.css");
  window.document.head.append(style);
  window.eval(read("app.js"));
  return window;
}

test("Orilla switches themes live and preserves nested motion overrides and state", async t => {
  const win = build(t, fs.readFileSync("examples/aurora.smoke", "utf8"));
  const { document: doc } = win;
  const [toggle, pause] = doc.querySelectorAll("button");
  const check = (name, title, primary, bg, entrance, duration, playState) => {
    assert.equal(doc.documentElement.dataset.aeTheme, name);
    assert.equal(doc.documentElement.dataset.aeScheme, name === "Alba" ? "light" : "dark");
    assert.equal(doc.querySelector("h1").textContent, title);
    assert.equal(doc.querySelector('meta[name="theme-color"]').content, bg);
    const style = win.getComputedStyle(doc.documentElement);
    assert.equal(style.getPropertyValue("--accent").trim(), primary);
    const [heading, boat] = doc.querySelectorAll(".ae-motion");
    assert.equal(heading.style.animationName, "ae-motion-" + entrance);
    assert.equal(heading.style.animationDuration, duration);
    assert.equal(boat.style.animationName, "ae-motion-float");
    assert.equal(boat.style.animationDuration, "3800ms");
    assert.equal(boat.style.animationPlayState, playState);
  };
  check("Alba", "Mar abierto", "#124951", "#FFF5E4", "rise", "520ms", "running");
  pause.click();
  await new Promise(setImmediate);
  toggle.click();
  await new Promise(setImmediate);
  check("Aurora", "Luz del norte", "#8DECCF", "#081731", "spring", "840ms", "paused");
  assert.equal(pause.textContent, "Reanudar el velero");
  toggle.click();
  await new Promise(setImmediate);
  check("Alba", "Mar abierto", "#124951", "#FFF5E4", "rise", "520ms", "paused");
});

test("navigation applies each page's theme and preserves CSS and explicit layout", async t => {
  const win = build(t, `import "./tema.css"
theme Day { primary: "#224466" spacing: 20 motion: "slide" }
theme Night { background: "#0A1020" motion: "pop" }
view First() uses [ui] {
  render {
    Page(theme: "Day") {
      Column(class: "panel", gap: 7) {
        Motion() { Heading("Day") }
        Link(to: "/night", label: "Next")
      }
    }
  }
}
view NightView() uses [ui] {
  render {
    Page(theme: "Night") {
      Motion() { Heading("Night") }
      Link(to: "/plain", label: "Exit")
    }
  }
}
view Plain() uses [ui] { render { Motion() { Heading("Plain") } } }
route "/" -> First
route "/night" -> NightView
route "/plain" -> Plain`, ".panel { gap: 33px; } .panel h1 { color: #426688; }");
  const { document: doc } = win;
  assert.equal(doc.documentElement.dataset.aeTheme, "Day");
  assert.equal(doc.documentElement.dataset.aeScheme, "light");
  assert.equal(win.getComputedStyle(doc.querySelector("h1")).color, "rgb(66, 102, 136)");
  assert.equal(doc.querySelector(".panel").style.gap, "7px");
  assert.equal(doc.querySelector(".ae-motion").style.animationName, "ae-motion-slide");
  win.scrollTo = () => {}; // jsdom has no viewport scrolling.
  doc.querySelector('a[href="/night"]').click();
  await new Promise(setImmediate);
  assert.equal(doc.documentElement.dataset.aeTheme, "Night");
  assert.equal(doc.documentElement.dataset.aeScheme, "dark");
  assert.equal(doc.querySelector(".ae-motion").style.animationName, "ae-motion-pop");
  assert.equal(doc.querySelector('meta[name="theme-color"]').content, "#0A1020");
  doc.querySelector('a[href="/plain"]').click();
  await new Promise(setImmediate);
  assert.equal(doc.documentElement.dataset.aeTheme, "dark");
  assert.equal(doc.querySelector(".ae-motion").style.animationName, "ae-motion-rise");
});

test("Luna preserves button state, focus and built-in classes when CSS changes", async t => {
  const read = name => fs.readFileSync(path.join("examples/luna", name), "utf8");
  const win = build(t, read("app.smoke"), read("tema.css"));
  const { document } = win;
  const title = document.querySelector(".luna .ficha .titulo");
  assert.equal(win.getComputedStyle(title).color, "rgb(51, 33, 70)");
  assert.equal(win.getComputedStyle(title.parentElement).gap, "18px");
  const button = document.querySelector("button.favorito");
  button.focus();
  for (const selected of [true, false]) {
    button.click();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(document.activeElement, button);
    assert.equal(button.classList.contains("marcado"), selected);
    assert.ok(button.matches(".ae-btn.ae-btn-primary.favorito"));
    assert.equal(button.getAttribute("aria-pressed"), String(selected));
    assert.equal(button.textContent, selected ? "Quitar de favoritos" : "Añadir a favoritos");
    assert.equal(win.getComputedStyle(button).borderRadius, "999px");
  }
});

test("explicit layout props win, class names remain text and scene geometry survives", t => {
  const win = build(t, `import "./tema.css"
view Demo() uses [ui] {
  render {
    Page(title: "Test") {
      Column(class: "panel", gap: 7) {
        Heading(class: "name <em>ok</em>", text: "Hello")
        Card(class: "card") {
          Scene(width: 100, height: 50, class: "sky") {
            Motion(effect: "float", class: "drift") {
              Shape(class: "cloud", path: "M0 0H80V30Z")
            }
          }
        }
      }
    }
  }
}
route "/" -> Demo`, ".panel { gap: 33px; } .card { padding: 29px; }");
  const { document } = win;
  const panel = document.querySelector(".panel");
  assert.equal(panel.style.gap, "7px");
  assert.equal(win.getComputedStyle(panel.querySelector(".card")).padding, "29px");
  assert.equal(document.querySelector("em"), null);
  assert.equal(document.querySelector("h1.name").textContent, "Hello");
  const shape = panel.querySelector(".sky .drift svg.cloud");
  assert.equal(shape.getAttribute("viewBox"), "0 0 100 50");
});

test("headings have levels and a link to one stays on the page", async t => {
  const win = build(t, `view Home() uses [ui] {
  state big: Bool = false
  state count: Int = 0
  render {
    Page(title: "Guide") {
      Heading("Guide")
      Link(to: "#install", label: "Install")
      Button(label: "Add {count}", on_click: () => { count += 1 big = true })
      Heading("Install", level: 2, control_id: "install")
      Heading("On Linux", level: if big { 9 } else { 3 }, class: "part")
    }
  }
}
view Other() uses [ui] { render { Page(title: "Other") { Heading("Other") } } }
route "/other" -> Other
route "/" -> Home`);
  const { document: doc } = win;
  const outline = () => [...doc.querySelectorAll("h1, h2, h3, h4, h5, h6")].map(h => h.localName + " " + h.textContent);
  assert.deepEqual(outline(), ["h1 Guide", "h2 Install", "h3 On Linux"]);
  const part = doc.querySelector("h3.part");
  assert.ok(part.matches(".ae-heading.ae-heading-3"));

  doc.querySelector("button").click();
  await new Promise(setImmediate);
  assert.deepEqual(outline(), ["h1 Guide", "h2 Install", "h6 On Linux"], "a level outside 1 to 6 is the nearest one");

  const link = doc.querySelector("a");
  assert.equal(doc.getElementById(link.getAttribute("href").slice(1)).textContent, "Install");
  link.click();
  await new Promise(resolve => setTimeout(resolve, 20));
  win.dispatchEvent(new win.PopStateEvent("popstate"));
  assert.equal(win.location.hash, "#install");
  assert.equal(doc.querySelector("button").textContent, "Add 1", "the state of the page survives");

  win.history.pushState({}, "", "/other");
  win.dispatchEvent(new win.PopStateEvent("popstate"));
  assert.deepEqual(outline(), ["h1 Other"]);
  win.history.pushState({}, "", "/#install");
  win.dispatchEvent(new win.PopStateEvent("popstate"));
  assert.equal(doc.querySelector("h1").textContent, "Guide");
});
