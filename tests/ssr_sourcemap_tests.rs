//! Server rendering, browser takeover and source maps, checked end to end.
//!
//! Pages come from a running Node server and from the Edge worker's `fetch`.
//! The compiled bundle then takes them over inside a small document that
//! counts every change it makes. Each source map is decoded here, by hand,
//! back to the `.oki` file, line and column it names.

mod support;

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use aether::codegen::sourcemap;

/// One program with a service, several routes and an imported module.
const APP: &str = r##"import "./lib/format"

model Todo {
  title: String
  done: Bool
}

api Todo { crud }

service Greeter {
  @get "/api/hello"
  fn hello(name: String) -> String {
    let greeting = "Hello, {name}"
    greeting
  }
}

view Home uses [ui] {
  state count: Int = 2
  state name: String = "Ada <Lovelace> & \"friends\""
  derived doubled = count * 2

  fn bump() {
    count = count + 1
  }

  render {
    Page(title: "Home page", theme: "docs") {
      Heading("Welcome {name}")
      Subheading("A server rendered page with enough text")
      Text("Count is {count} and doubled is {doubled}")
      Row {
        Button("Add", on_click: bump)
        Link("About", to: "/about")
        Badge("new", tone: "accent")
      }
      Card {
        Stat(label: "Total", value: "{count}")
        ProgressBar(value: count, max: 10)
      }
      Input(value: bind name, placeholder: "Your name")
      if count > 1 {
        Banner(shout("many"), tone: "info")
      } else {
        EmptyState("Nothing")
      }
      Table(columns: ["A", "B"], rows: [["1", "2"], ["3", "4"]])
      Divider()
    }
  }
}

view About {
  render {
    Page(title: "About us") {
      Heading("About")
      Text("This page explains what the application is about.")
    }
  }
}

view Item(id: String) {
  render {
    Heading("Item {id}")
  }
}

view Kit {
  state tab: String = "One"
  state open: Bool = true

  fn pick(next: String) {
    tab = next
  }

  render {
    Page(title: "Kit") {
      Split(gap: 20) {
        Column(gap: 8) {
          Heading("Every block")
          Image(src: "/logo.png", alt: "Logo <mark>")
          CodeBlock(title: "Sample", lang: "js", code: "if (a < b && c) return 1;")
          Tabs(items: ["One", "Two"], active: tab, on_change: pick)
        }
        Grid(columns: 2, gap: 12) {
          Card { Text(stars(3)) }
          Card { EmptyState("Nothing here") }
        }
      }
      Canvas(width: 640, height: 360, duration: 4000, fps: 24, alt: "A <quiet> sea") {
        Circle(x: 320, y: 180, radius: 40, fill: "#FFF4E2")
      }
      Solid(kind: "torus", alt: "A spinning torus", speed: 18)
      Landscape(sky: "aurora", terrain: "fjord", alt: "A fjord at night")
      Modal(open: open, title: "Details", on_close: () => { open = false }) {
        Text("Hidden until opened")
      }
    }
  }
}

route "/" -> Home
route "/about" -> About
route "/items/:id" -> Item
route "/kit" -> Kit
"##;

/// The star takes two UTF-16 units, so a column counted in bytes or in
/// characters lands in the wrong place on the minified line that follows it.
const FORMAT: &str = r#"// Shared helpers that live in their own module file.

fn shout(text: String) -> String {
  let upper = text.to_upper()
  "{upper}!"
}

fn stars(n: Int) -> String {
  let mark = "🌟"
  mark.repeat(n)
}
"#;

/// A single page, the only kind the standalone HTML target accepts.
const SOLO: &str = r#"view Home uses [ui] {
  state count: Int = 2

  fn bump() {
    count = count + 1
  }

  render {
    Page(title: "Solo", theme: "docs") {
      Heading("Welcome solo")
      Text("Count is {count}")
      Button("Add", on_click: bump)
    }
  }
}
"#;

/// A document just large enough to watch the bundle take a served page over.
const TAKEOVER_JS: &str = r##"
const fs = require("node:fs");
const vm = require("node:vm");
const assert = require("node:assert/strict");
const [htmlPath, appPath, pathname, mode] = process.argv.slice(2);

// Every change the bundle makes to the document is counted here.
const stats = { created: 0, removed: 0, swaps: 0, emptied: 0, written: 0 };
let root = null;

class Node {
  parentNode = null;
  childNodes = [];
  get firstChild() { return this.childNodes[0] || null; }
  get lastChild() { return this.childNodes[this.childNodes.length - 1] || null; }
  get nextSibling() {
    const all = this.parentNode ? this.parentNode.childNodes : [];
    return all[all.indexOf(this) + 1] || null;
  }
  contains(node) {
    for (; node; node = node.parentNode) if (node === this) return true;
    return false;
  }
}
function detach(node) {
  const parent = node.parentNode;
  if (!parent) return;
  parent.childNodes.splice(parent.childNodes.indexOf(node), 1);
  node.parentNode = null;
  if (parent === root && parent.childNodes.length === 0) stats.emptied++;
}
class Text extends Node {
  nodeType = 3;
  constructor(value) { super(); this.nodeValue = String(value); }
  get textContent() { return this.nodeValue; }
  splitText(at) {
    const rest = new Text(this.nodeValue.slice(at));
    this.nodeValue = this.nodeValue.slice(0, at);
    this.parentNode.insertBefore(rest, this.nextSibling);
    return rest;
  }
}
class Element extends Node {
  nodeType = 1;
  attrs = new Map();
  listeners = {};
  style = { setProperty() {} };
  dataset = {};
  get tagName() { return this.localName.toUpperCase(); }
  get attributes() { return [...this.attrs].map(([name, value]) => ({ name, value })); }
  getAttribute(name) { return this.attrs.has(name) ? this.attrs.get(name) : null; }
  hasAttribute(name) { return this.attrs.has(name); }
  setAttribute(name, value) { stats.written++; this.attrs.set(name, String(value)); }
  removeAttribute(name) { this.attrs.delete(name); }
  get className() { return this.attrs.get("class") || ""; }
  set className(value) { this.setAttribute("class", value); }
  get disabled() { return this.attrs.has("disabled"); }
  set disabled(on) { if (on) this.attrs.set("disabled", ""); else this.attrs.delete("disabled"); }
  get value() { return this.typed ?? this.attrs.get("value") ?? ""; }
  set value(text) { this.typed = String(text); }
  insertBefore(node, ref) {
    if (node === ref) return node;
    detach(node);
    const at = ref ? this.childNodes.indexOf(ref) : this.childNodes.length;
    this.childNodes.splice(at, 0, node);
    node.parentNode = this;
    return node;
  }
  appendChild(node) { return this.insertBefore(node, null); }
  removeChild(node) { stats.removed++; detach(node); return node; }
  replaceChild(node, old) {
    stats.removed++;
    this.insertBefore(node, old);
    this.childNodes.splice(this.childNodes.indexOf(old), 1);
    old.parentNode = null;
    return old;
  }
  replaceChildren(...nodes) {
    // One step for a browser: the old children leave as the new ones arrive.
    stats.swaps++;
    for (const child of this.childNodes) child.parentNode = null;
    this.childNodes = [];
    for (const node of nodes) {
      if (node.parentNode) detach(node);
      this.childNodes.push(node);
      node.parentNode = this;
    }
  }
  get textContent() { return this.childNodes.map((c) => c.textContent).join(""); }
  set textContent(text) { this.innerHTML = ""; if (text) this.appendChild(new Text(text)); }
  set innerHTML(html) {
    assert.equal(html, "");
    for (const child of this.childNodes) child.parentNode = null;
    this.childNodes = [];
    if (this === root) stats.emptied++;
  }
  addEventListener(type, fn) { (this.listeners[type] ||= []).push(fn); }
  removeEventListener(type, fn) { this.listeners[type] = (this.listeners[type] || []).filter((f) => f !== fn); }
  dispatchEvent(event) {
    event.target = this;
    for (let node = this; node; node = event.bubbles ? node.parentNode : null) {
      for (const fn of (node.listeners && node.listeners[event.type]) || []) fn(event);
    }
    return true;
  }
  focus() { document.activeElement = this; }
  closest() { return null; }
  all(out = []) {
    for (const child of this.childNodes) if (child.nodeType === 1) { out.push(child); child.all(out); }
    return out;
  }
  find(test) { return this.all().find(typeof test === "string" ? (el) => el.localName === test : test); }
}
function make(tag) {
  const el = new Element();
  el.localName = tag;
  return el;
}

const VOID = new Set(["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"]);
const ENTITY = { "&amp;": "&", "&lt;": "<", "&gt;": ">", "&quot;": '"', "&#39;": "'" };
const plain = (text) => text.replace(/&(?:amp|lt|gt|quot|#39);/g, (m) => ENTITY[m]);
// Reads the markup the server sent: quoted attributes, void elements, texts.
function parse(html) {
  const top = make("#fragment");
  let cur = top;
  const token = /<\/([a-z0-9-]+)>|<([a-z0-9-]+)((?:\s+[^\s=>]+(?:="[^"]*")?)*)\s*>|([^<]+)/g;
  for (let m; (m = token.exec(html)); ) {
    if (m[1]) {
      assert.equal(cur.localName, m[1], "the served markup closes what it opened");
      cur = cur.parentNode;
    } else if (m[2]) {
      const el = make(m[2]);
      for (const a of m[3].matchAll(/([^\s=]+)(?:="([^"]*)")?/g)) el.attrs.set(a[1], plain(a[2] || ""));
      cur.childNodes.push(el);
      el.parentNode = cur;
      if (!VOID.has(m[2])) cur = el;
    } else {
      const text = new Text(plain(m[4]));
      cur.childNodes.push(text);
      text.parentNode = cur;
    }
  }
  assert.equal(cur, top, "the served markup is balanced");
  return top;
}

const page = fs.readFileSync(htmlPath, "utf8");
const from = page.indexOf('<div id="app"');
const to = page.lastIndexOf("</div>", page.indexOf("<noscript>", from)) + "</div>".length;
assert.ok(from >= 0 && to > from, "the page carries the application root");
root = parse(page.slice(from, to)).firstChild;
root.parentNode = null;
assert.equal(root.getAttribute("id"), "app");

const document = {
  documentElement: make("html"),
  body: make("body"),
  activeElement: null,
  title: "",
  createElement(tag) { stats.created++; return make(tag); },
  createTextNode(text) { return new Text(text); },
  getElementById: (id) => (id === "app" ? root : null),
  querySelector: () => null,
  querySelectorAll: () => [],
  addEventListener() {},
  removeEventListener() {},
};
const window = {
  document,
  location: { pathname, search: "", hash: "", origin: "http://localhost", href: "http://localhost" + pathname },
  history: { length: 1, pushState() {}, replaceState() {}, back() {} },
  addEventListener() {},
  removeEventListener() {},
  scrollTo() {},
  matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }),
  requestAnimationFrame: () => 0,
  cancelAnimationFrame() {},
};
class Event {
  constructor(type, init) { this.type = type; this.bubbles = Boolean(init && init.bubbles); }
  preventDefault() {}
  stopPropagation() {}
}
const define = (name, value) => Object.defineProperty(globalThis, name, { value, writable: true, configurable: true });
define("window", window);
define("document", document);
define("Event", Event);
define("matchMedia", window.matchMedia);
define("requestAnimationFrame", window.requestAnimationFrame);
define("cancelAnimationFrame", window.cancelAnimationFrame);
define("location", window.location);
define("history", window.history);

const settle = () => new Promise((done) => setTimeout(done, 0));
const run = () => vm.runInThisContext(fs.readFileSync(appPath, "utf8"), { filename: appPath });
const served = root.all();
const marks = ["data-ae-ssr", "data-ae-ssr-view", "data-ae-ssr-route"];

(async () => {
  if (mode === "adopt") {
    assert.equal(root.getAttribute("data-ae-ssr-view"), "Home");
    const [main, h1, button, input] = ["main", "h1", "button", "input"].map((tag) => root.find(tag));
    // Someone clicks into the field and types before the script arrives.
    input.focus();
    input.value = "Grace";
    run();
    for (const name of marks) assert.equal(root.hasAttribute(name), false, name + " is cleared");
    assert.equal(root.getAttribute("id"), "app");
    assert.deepEqual(stats, { created: 0, removed: 0, swaps: 0, emptied: 0, written: 0 }, "the served nodes are adopted untouched");
    const live = root.all();
    assert.equal(live.length, served.length);
    live.forEach((el, i) => assert.equal(el, served[i], "element " + i + " is the served one"));
    assert.equal(document.activeElement, input, "focus stays where it was");
    assert.equal(input.value, "Grace", "typed text survives");
    assert.equal(document.title, "Home page");
    await settle();
    assert.equal(root.find("h1"), h1);
    assert.equal(h1.textContent, "Welcome Grace", "the bound state caught up with the typed text");
    assert.equal(input.value, "Grace");
    const count = () => root.find((el) => el.localName === "span" && el.textContent.startsWith("Count is")).textContent;
    assert.equal(count(), "Count is 2 and doubled is 4");
    button.dispatchEvent(new Event("click", { bubbles: true }));
    await settle();
    assert.equal(count(), "Count is 3 and doubled is 6", "the served button got its handler");
    assert.equal(root.find("main"), main);
    assert.equal(root.find("input"), input);
    assert.equal(document.activeElement, input);
    assert.equal(stats.created, 0, "an update patches the adopted tree");
    assert.equal(stats.swaps, 0);
    assert.equal(stats.emptied, 0);
  } else if (mode === "swap") {
    // A static shell, or a page another view rendered, is exchanged in one step.
    const old = root.firstChild;
    run();
    for (const name of marks) assert.equal(root.hasAttribute(name), false, name + " is cleared");
    assert.equal(stats.swaps, 1, "one exchange");
    assert.equal(stats.emptied, 0, "the root is never empty");
    assert.equal(old.parentNode, null);
    assert.equal(root.childNodes.length, 1);
    assert.equal(root.firstChild.className, "ae-page ae-page-docs");
    assert.equal(root.find("h1").textContent, 'Welcome Ada <Lovelace> & "friends"');
    root.find("button").dispatchEvent(new Event("click", { bubbles: true }));
    await settle();
    assert.ok(root.textContent.includes("Count is 3 and doubled is 6"));
  } else if (mode === "holes") {
    const kinds = () => root.all().filter((el) => el.hasAttribute("data-ae-hole")).map((el) => el.getAttribute("data-ae-hole"));
    assert.deepEqual(kinds(), ["canvas", "solid", "landscape", "modal"]);
    const tags = ["main", "h1", "img", "pre", "code"];
    const kept = tags.map((tag) => root.find(tag));
    run();
    assert.equal(stats.swaps, 0, "the page is adopted and only its placeholders change");
    assert.equal(stats.emptied, 0);
    tags.forEach((tag, i) => assert.equal(root.find(tag), kept[i], tag + " is the served one"));
    assert.deepEqual(kinds(), [], "no placeholder is left");
    assert.equal(root.all().some((el) => el.className.includes("ae-ssr-hole")), false);
    const engines = root.all().map((el) => el.localName).filter((tag) => tag.startsWith("orkalio-"));
    assert.deepEqual(engines, ["orkalio-canvas", "orkalio-solid", "orkalio-landscape"]);
    assert.ok(root.textContent.includes("Hidden until opened"), "the open modal is drawn by the browser");
  } else {
    assert.fail("unknown mode " + mode);
  }
  console.log("TAKEOVER " + mode + " " + JSON.stringify(stats));
})().catch((error) => { console.error(error); process.exit(1); });
"##;

/// Calls the Edge worker the way a platform does and reports each response.
/// The pages the Node renderer builds for the same paths come along, to compare.
const EDGE_JS: &str = r#"
import fs from "node:fs";
import { pathToFileURL } from "node:url";
const [workerPath, ssrPath, indexPath] = process.argv.slice(2);
const worker = (await import(pathToFileURL(workerPath))).default;
const node = await import(pathToFileURL(ssrPath));
const doc = fs.readFileSync(indexPath, "utf8");
const html = { accept: "text/html,application/xhtml+xml" };
const cases = [
  ["home", "/", { headers: html }],
  ["about-clean-url", "/about", {}],
  ["item", "/items/42?ref=mail", { headers: html }],
  ["kit", "/kit", { headers: html }],
  ["head", "/items/5", { method: "HEAD", headers: html }],
  ["unknown-page", "/nope", { headers: html }],
  ["unknown-asset", "/nope", {}],
  ["api", "/api/hello?name=E", { headers: html }],
  ["api-missing", "/api/unknown", {}],
  ["post", "/", { method: "POST", headers: html }],
];
const out = [];
for (const [name, path, init] of cases) {
  const res = await worker.fetch(new Request("http://localhost" + path, init), {}, { waitUntil() {} });
  out.push({
    name,
    status: res.status,
    type: res.headers.get("content-type") || "",
    render: res.headers.get("x-aether-render") || "",
    body: await res.text(),
    node: node.page(doc, path.split("?")[0]) || "",
  });
}
console.log(JSON.stringify(out));
"#;

/// Asks Node's own source map reader where a generated position came from.
const NODE_MAP_JS: &str = r#"
const { SourceMap } = require("node:module");
const fs = require("node:fs");
const [mapPath, ...positions] = process.argv.slice(2);
const map = new SourceMap(JSON.parse(fs.readFileSync(mapPath, "utf8")));
for (const position of positions) {
  const [line, column] = position.split(":").map(Number);
  const hit = map.findEntry(line, column);
  console.log([hit.originalSource, hit.originalLine, hit.originalColumn].join(" "));
}
"#;

// ---------------------------------------------------------------------------
// Building and running
// ---------------------------------------------------------------------------

/// A program on disk that is removed when the test ends.
struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "orkalio-ssr-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("lib")).expect("create project");
        fs::write(dir.join("app.oki"), APP).expect("write app.oki");
        fs::write(dir.join("lib/format.oki"), FORMAT).expect("write format.oki");
        Project { dir }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.join(name);
        fs::write(&path, text).expect("write file");
        path
    }

    /// Runs the real compiler binary, as a user would.
    fn build_file(&self, entry: &str, target: &str, out: &str, minify: bool) -> PathBuf {
        let out_dir = self.dir.join(out);
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_orkalio"));
        cmd.arg("build")
            .arg(self.dir.join(entry))
            .args(["--target", target, "--out"])
            .arg(&out_dir);
        if minify {
            cmd.arg("--minify");
        }
        let done = cmd.output().expect("run orkalio build");
        assert!(
            done.status.success(),
            "orkalio build --target {target} failed:\n{}\n{}",
            String::from_utf8_lossy(&done.stdout),
            String::from_utf8_lossy(&done.stderr)
        );
        out_dir
    }

    fn build(&self, target: &str, out: &str, minify: bool) -> PathBuf {
        self.build_file("app.oki", target, out, minify)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Runs a script with Node and returns what it printed.
fn node(script: &Path, args: &[&str]) -> String {
    let done = Command::new("node")
        .arg(script)
        .args(args)
        .output()
        .expect("run node");
    assert!(
        done.status.success(),
        "node {} failed:\n{}\n{}",
        script.display(),
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).expect("node prints UTF-8")
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8(self.body.clone()).expect("the body is UTF-8")
    }
}

/// The compiled Node server, listening on its own port until dropped.
struct Server {
    child: Child,
    port: u16,
}

impl Server {
    fn start(project: &Project, out: &Path, env: &[(&str, &str)]) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .expect("find a free port")
            .local_addr()
            .expect("read the port")
            .port();
        let mut child = Command::new("node")
            .arg(out.join("server/server.mjs"))
            .env("PORT", port.to_string())
            .env("ORKALIO_HOST", "127.0.0.1")
            .env(
                "AETHER_DB_PATH",
                project.dir.join(format!("db-{port}.sqlite")),
            )
            .env_remove("AETHER_SSR")
            .env_remove("ORKALIO_SSR")
            .envs(env.iter().copied())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn node server");
        support::wait_for_server(&mut child, port);
        Server { child, port }
    }

    /// One request over a fresh connection, without compression.
    fn request(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> Reply {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("set timeout");
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n",
            self.port
        );
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("Connection: close\r\n\r\n");
        stream.write_all(head.as_bytes()).expect("send request");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).expect("read response");
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("the response has a head");
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .expect("the response has a status");
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_string()))
            .collect();
        Reply {
            status,
            headers,
            body: raw[split + 4..].to_vec(),
        }
    }

    fn page(&self, path: &str) -> Reply {
        self.request(
            "GET",
            path,
            &[("Accept", "text/html,application/xhtml+xml")],
        )
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The application root of a document, from its opening tag to its close.
fn app_root(html: &str) -> &str {
    let from = html
        .find("<div id=\"app\"")
        .expect("the page has an application root");
    let after = from + html[from..].find("<noscript>").expect("a noscript note");
    let to = html[..after].rfind("</div>").expect("the root closes") + "</div>".len();
    &html[from..to]
}

fn assert_has(text: &str, needle: &str) {
    assert!(text.contains(needle), "missing `{needle}` in:\n{text}");
}

fn assert_lacks(text: &str, needle: &str) {
    assert!(!text.contains(needle), "unexpected `{needle}` in:\n{text}");
}

/// What every server-rendered page of the program must look like.
fn assert_home_page(html: &str, route: &str) {
    let root = app_root(html);
    assert_has(
        root,
        &format!(
            "<div id=\"app\" data-ae-ssr=\"1\" data-ae-ssr-view=\"Home\" data-ae-ssr-route=\"{route}\">\
             <main class=\"ae-page ae-page-docs\">"
        ),
    );
    // State and interpolation ran on the server, and their text is escaped.
    assert_has(
        root,
        "<h1 class=\"ae-heading\">Welcome Ada &lt;Lovelace&gt; &amp; &quot;friends&quot;</h1>",
    );
    assert_lacks(root, "<Lovelace>");
    assert_has(
        root,
        "<p class=\"ae-subheading\">A server rendered page with enough text</p>",
    );
    assert_has(
        root,
        "<span class=\"ae-text\">Count is 2 and doubled is 4</span>",
    );
    assert_has(
        root,
        "<button type=\"button\" class=\"ae-btn ae-btn-primary ae-btn-size-md\">Add</button>",
    );
    assert_has(
        root,
        "<a class=\"ae-link ae-link-default\" href=\"/about\">About</a>",
    );
    assert_has(root, "<span class=\"ae-badge ae-badge-accent\">new</span>");
    assert_has(root, "<div class=\"ae-stat-value\">2</div>");
    assert_has(
        root,
        "role=\"progressbar\" aria-label=\"Progreso\" aria-valuemin=\"0\" aria-valuemax=\"100\" aria-valuenow=\"20\"",
    );
    assert_has(
        root,
        "<input type=\"text\" class=\"ae-input ae-input-grow\" \
         value=\"Ada &lt;Lovelace&gt; &amp; &quot;friends&quot;\" placeholder=\"Your name\">",
    );
    // The branch that holds was taken, with a function from the imported module.
    assert_has(
        root,
        "<span class=\"ae-banner-msg\" role=\"status\" aria-live=\"polite\">MANY!</span>",
    );
    assert_lacks(root, "ae-empty");
    assert_has(
        root,
        "<table class=\"ae-table\"><thead><tr><th>A</th><th>B</th></tr></thead>\
         <tbody><tr><td>1</td><td>2</td></tr><tr><td>3</td><td>4</td></tr></tbody></table>",
    );
    assert_has(root, "<hr class=\"ae-divider\"></main></div>");
    // Handlers stay in the bundle: nothing executable is written into the page.
    assert_lacks(root, "onclick");
    assert_lacks(root, "<script");
    assert_lacks(root, "function");

    assert_has(html, "<title>Home page</title>");
    assert_has(html, "<meta property=\"og:title\" content=\"Home page\" />");
    assert_has(
        html,
        "<html lang=\"en\" data-theme=\"docs\" data-ae-theme=\"docs\" data-ae-scheme=\"dark\">",
    );
    assert_has(html, "<meta name=\"theme-color\" content=\"#090b10\" />");
    assert_has(html, "<script type=\"module\" src=\"/app.js\"></script>");
    assert_lacks(html, "<main class=\"ae-ssr-shell\">");
}

/// Blocks with semantic markup, and placeholders for what only a browser draws.
fn assert_kit_page(html: &str) {
    let root = app_root(html);
    assert_has(
        root,
        "data-ae-ssr-view=\"Kit\" data-ae-ssr-route=\"/kit\"><main class=\"ae-page ae-page-dark\">",
    );
    assert_has(root, "<div class=\"ae-split\" style=\"gap:20px\">");
    assert_has(root, "<div class=\"ae-col\" style=\"gap:8px\">");
    assert_has(root, "<h1 class=\"ae-heading\">Every block</h1>");
    assert_has(
        root,
        "<img class=\"ae-image\" src=\"/logo.png\" alt=\"Logo &lt;mark&gt;\">",
    );
    assert_has(
        root,
        "<pre class=\"ae-codeblock-pre\"><code class=\"ae-codeblock-code ae-lang-js\">\
         if (a &lt; b &amp;&amp; c) return 1;</code></pre>",
    );
    assert_has(
        root,
        "<div class=\"ae-tabs\" role=\"tablist\"><button type=\"button\" role=\"tab\" \
         aria-selected=\"true\" tabindex=\"0\" class=\"ae-tab ae-tab-active\">One</button>",
    );
    assert_has(
        root,
        "<div class=\"ae-grid\" style=\"--ae-cols:2;gap:12px\">",
    );
    assert_has(root, "<span class=\"ae-text\">🌟🌟🌟</span>");
    assert_has(root, "<div class=\"ae-empty-title\">Nothing here</div>");

    assert_has(
        root,
        "<div class=\"ae-ssr-hole\" data-ae-hole=\"canvas\" aria-label=\"A &lt;quiet&gt; sea\" \
         role=\"img\" style=\"display:block;width:100%;overflow:hidden;aspect-ratio:640/360;",
    );
    assert_has(
        root,
        "<div class=\"ae-ssr-hole\" data-ae-hole=\"solid\" aria-label=\"A spinning torus\" role=\"img\"",
    );
    assert_has(
        root,
        "<div class=\"ae-ssr-hole\" data-ae-hole=\"landscape\" aria-label=\"A fjord at night\" role=\"img\"",
    );
    assert_has(
        root,
        "<div class=\"ae-ssr-hole\" data-ae-hole=\"modal\" aria-label=\"Details\" role=\"dialog\" hidden=\"\"></div>",
    );
    assert_eq!(root.matches("data-ae-hole=").count(), 4);
    assert_lacks(root, "<canvas");
    assert_lacks(root, "<orkalio-");
    assert_lacks(root, "<svg");
    assert_lacks(root, "Hidden until opened");

    assert_has(html, "<title>Kit</title>");
    assert_has(html, "Enable JavaScript to interact with Kit.");
}

// ---------------------------------------------------------------------------
// Reading JSON and source maps without the compiler's help
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn parse(text: &str) -> Json {
        let chars: Vec<char> = text.chars().collect();
        let mut at = 0;
        let value = Json::value(&chars, &mut at);
        Json::space(&chars, &mut at);
        assert_eq!(at, chars.len(), "text after the JSON value");
        value
    }

    fn space(chars: &[char], at: &mut usize) {
        while *at < chars.len() && chars[*at].is_ascii_whitespace() {
            *at += 1;
        }
    }

    fn word(chars: &[char], at: &mut usize, word: &str, value: Json) -> Json {
        let end = *at + word.len();
        let found: String = chars[*at..end.min(chars.len())].iter().collect();
        assert_eq!(found, word, "a JSON literal at {at}");
        *at = end;
        value
    }

    fn value(chars: &[char], at: &mut usize) -> Json {
        Json::space(chars, at);
        match chars.get(*at).copied().expect("a JSON value") {
            'n' => Json::word(chars, at, "null", Json::Null),
            't' => Json::word(chars, at, "true", Json::Bool(true)),
            'f' => Json::word(chars, at, "false", Json::Bool(false)),
            '"' => Json::Text(Json::string(chars, at)),
            '[' => {
                *at += 1;
                let mut items = Vec::new();
                loop {
                    Json::space(chars, at);
                    if chars[*at] == ']' {
                        *at += 1;
                        return Json::List(items);
                    }
                    if !items.is_empty() {
                        assert_eq!(chars[*at], ',', "a comma between items at {at}");
                        *at += 1;
                    }
                    items.push(Json::value(chars, at));
                }
            }
            '{' => {
                *at += 1;
                let mut fields = Vec::new();
                loop {
                    Json::space(chars, at);
                    if chars[*at] == '}' {
                        *at += 1;
                        return Json::Object(fields);
                    }
                    if !fields.is_empty() {
                        assert_eq!(chars[*at], ',', "a comma between fields at {at}");
                        *at += 1;
                        Json::space(chars, at);
                    }
                    let key = Json::string(chars, at);
                    Json::space(chars, at);
                    assert_eq!(chars[*at], ':', "a colon after the key at {at}");
                    *at += 1;
                    fields.push((key, Json::value(chars, at)));
                }
            }
            _ => {
                let from = *at;
                while *at < chars.len()
                    && (chars[*at].is_ascii_digit() || "+-.eE".contains(chars[*at]))
                {
                    *at += 1;
                }
                let number: String = chars[from..*at].iter().collect();
                Json::Number(
                    number
                        .parse()
                        .unwrap_or_else(|_| panic!("a JSON number at {from}: `{number}`")),
                )
            }
        }
    }

    fn string(chars: &[char], at: &mut usize) -> String {
        assert_eq!(chars[*at], '"', "a JSON string at {at}");
        *at += 1;
        let mut units: Vec<u16> = Vec::new();
        loop {
            let ch = chars[*at];
            *at += 1;
            match ch {
                '"' => break,
                '\\' => {
                    let escape = chars[*at];
                    *at += 1;
                    let plain = match escape {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        'u' => {
                            let hex: String = chars[*at..*at + 4].iter().collect();
                            *at += 4;
                            units.push(u16::from_str_radix(&hex, 16).expect("four hex digits"));
                            continue;
                        }
                        other => other,
                    };
                    units.extend(plain.encode_utf16(&mut [0; 2]).iter());
                }
                other => {
                    assert!(other >= ' ', "a raw control character inside a JSON string");
                    units.extend(other.encode_utf16(&mut [0; 2]).iter());
                }
            }
        }
        String::from_utf16(&units).expect("well formed text")
    }

    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Object(fields) => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value)
                .unwrap_or_else(|| panic!("no field `{key}`")),
            other => panic!("not an object: {other:?}"),
        }
    }

    fn text(&self) -> &str {
        match self {
            Json::Text(text) => text,
            other => panic!("not a string: {other:?}"),
        }
    }

    fn list(&self) -> &[Json] {
        match self {
            Json::List(items) => items,
            other => panic!("not a list: {other:?}"),
        }
    }

    fn number(&self) -> f64 {
        match self {
            Json::Number(number) => *number,
            other => panic!("not a number: {other:?}"),
        }
    }
}

/// Base64 VLQ, written from the Source Map v3 description: five bits a digit,
/// the sixth says another digit follows, and the lowest bit of the number is
/// its sign.
fn vlq(segment: &str) -> Vec<i64> {
    const DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut value, mut shift) = (0i64, 0u32);
    for ch in segment.chars() {
        let digit = DIGITS
            .find(ch)
            .unwrap_or_else(|| panic!("`{ch}` is not a base64 digit")) as i64;
        value |= (digit & 31) << shift;
        if digit & 32 != 0 {
            shift += 5;
        } else {
            out.push(if value & 1 == 1 {
                -(value >> 1)
            } else {
                value >> 1
            });
            value = 0;
            shift = 0;
        }
    }
    assert_eq!(shift, 0, "segment `{segment}` ends inside a number");
    out
}

/// Where a generated position came from. Everything counts from zero.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Origin {
    source: usize,
    line: usize,
    column: usize,
}

#[derive(Debug, Clone, Copy)]
struct Segment {
    column: usize,
    origin: Option<Origin>,
}

/// One list of segments for each generated line.
fn decode(mappings: &str) -> Vec<Vec<Segment>> {
    let (mut source, mut line, mut column) = (0i64, 0i64, 0i64);
    let mut lines = Vec::new();
    for group in mappings.split(';') {
        let mut generated = 0i64;
        let mut segments = Vec::new();
        for segment in group.split(',').filter(|s| !s.is_empty()) {
            let fields = vlq(segment);
            assert!(
                matches!(fields.len(), 1 | 4 | 5),
                "segment `{segment}` has {} fields",
                fields.len()
            );
            generated += fields[0];
            let origin = (fields.len() >= 4).then(|| {
                source += fields[1];
                line += fields[2];
                column += fields[3];
                Origin {
                    source: usize::try_from(source).expect("a source index"),
                    line: usize::try_from(line).expect("a source line"),
                    column: usize::try_from(column).expect("a source column"),
                }
            });
            segments.push(Segment {
                column: usize::try_from(generated).expect("a generated column"),
                origin,
            });
        }
        lines.push(segments);
    }
    lines
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The rest of a line from a column counted in UTF-16 units.
fn from_utf16(line: &str, column: usize) -> &str {
    let mut units = 0;
    for (at, ch) in line.char_indices() {
        if units == column {
            return &line[at..];
        }
        units += ch.len_utf16();
    }
    assert_eq!(units, column, "column {column} is past the end of `{line}`");
    ""
}

/// The one-based line of the first place `needle` appears.
fn line_of(text: &str, needle: &str) -> usize {
    let at = text
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` is not in the source"));
    text[..at].matches('\n').count() + 1
}

struct Map {
    path: PathBuf,
    raw: String,
    file: String,
    sources: Vec<String>,
    contents: Vec<Option<String>>,
    lines: Vec<Vec<Segment>>,
}

impl Map {
    /// Reads a map and holds it to the Source Map v3 format.
    fn load(path: &Path) -> Map {
        let raw = read(path);
        let json = Json::parse(&raw);
        assert_eq!(json.get("version").number(), 3.0, "Source Map version");
        assert_eq!(json.get("sourceRoot").text(), "");
        assert!(json.get("names").list().is_empty());
        let sources: Vec<String> = json
            .get("sources")
            .list()
            .iter()
            .map(|source| source.text().to_string())
            .collect();
        let contents: Vec<Option<String>> = json
            .get("sourcesContent")
            .list()
            .iter()
            .map(|content| match content {
                Json::Null => None,
                other => Some(other.text().to_string()),
            })
            .collect();
        assert_eq!(sources.len(), contents.len(), "one content for each source");
        let mappings = json.get("mappings").text();
        assert!(
            mappings
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "+/,;".contains(ch)),
            "mappings hold only base64 digits and separators"
        );
        let lines = decode(mappings);
        let file = json.get("file").text().to_string();
        Map {
            path: path.to_path_buf(),
            raw,
            file,
            sources,
            contents,
            lines,
        }
    }

    /// The file a source index names, resolved from the map's own folder.
    fn source_path(&self, source: usize) -> PathBuf {
        let dir = self.path.parent().expect("the map has a folder");
        dir.join(&self.sources[source])
            .canonicalize()
            .unwrap_or_else(|e| panic!("source `{}` does not exist: {e}", self.sources[source]))
    }

    /// Every segment must point inside the generated file and inside a source.
    fn check(&self, js: &str) -> usize {
        let generated: Vec<&str> = js.split('\n').collect();
        assert!(
            self.lines.len() <= generated.len(),
            "the map has {} lines, the file {}",
            self.lines.len(),
            generated.len()
        );
        let texts: Vec<Option<String>> = (0..self.sources.len())
            .map(|i| fs::read_to_string(self.source_path(i)).ok())
            .collect();
        let mut mapped = 0;
        for (line, segments) in self.lines.iter().enumerate() {
            let width = utf16_len(generated[line]);
            let mut last = None;
            for segment in segments {
                assert!(
                    segment.column <= width,
                    "line {line}: column {} is past the end",
                    segment.column
                );
                if let Some(before) = last {
                    assert!(before < segment.column, "line {line}: columns must ascend");
                }
                last = Some(segment.column);
                let Some(origin) = segment.origin else {
                    continue;
                };
                mapped += 1;
                assert!(origin.source < self.sources.len(), "source index in range");
                let text = texts[origin.source]
                    .as_ref()
                    .expect("the source is on disk");
                let source_line = text.split('\n').nth(origin.line).unwrap_or_else(|| {
                    panic!("line {line}: source line {} is missing", origin.line)
                });
                assert!(
                    origin.column <= utf16_len(source_line),
                    "line {line}: source column {} is past the end of `{source_line}`",
                    origin.column
                );
            }
        }
        mapped
    }

    /// The generated position where `needle` starts, and where it came from.
    /// A segment must begin exactly there.
    fn origin_of(&self, js: &str, needle: &str) -> (usize, usize, Origin) {
        let (line, text) = js
            .split('\n')
            .enumerate()
            .find(|(_, text)| text.contains(needle))
            .unwrap_or_else(|| panic!("`{needle}` is not in {}", self.file));
        let column = utf16_len(&text[..text.find(needle).expect("found above")]);
        let segment = self
            .lines
            .get(line)
            .and_then(|segments| segments.iter().find(|segment| segment.column == column))
            .unwrap_or_else(|| {
                panic!(
                    "{}:{}:{column} has no segment for `{needle}`",
                    self.file,
                    line + 1
                )
            });
        let origin = segment
            .origin
            .unwrap_or_else(|| panic!("`{needle}` is marked as having no source"));
        (line, column, origin)
    }
}

/// One expectation: generated text, the source file it came from, the source
/// text of that line, and what stands at the mapped column.
struct Point {
    generated: &'static str,
    file: &'static str,
    source: &'static str,
    token: &'static str,
}

const fn point(
    generated: &'static str,
    file: &'static str,
    source: &'static str,
    token: &'static str,
) -> Point {
    Point {
        generated,
        file,
        source,
        token,
    }
}

/// Holds each point to the exact file, line and column, then asks Node's own
/// reader the same questions and expects the same answers.
fn assert_points(project: &Project, map: &Map, js: &str, points: &[Point]) {
    let mut asked = Vec::new();
    let mut expected = Vec::new();
    for want in points {
        let (line, column, origin) = map.origin_of(js, want.generated);
        let file = project.dir.join(want.file);
        assert_eq!(
            map.source_path(origin.source),
            file.canonicalize().expect("the source exists"),
            "`{}` maps into the wrong file",
            want.generated
        );
        let text = read(&file);
        assert_eq!(
            origin.line + 1,
            line_of(&text, want.source),
            "`{}` maps to the wrong line of {}",
            want.generated,
            want.file
        );
        let source_line = text.split('\n').nth(origin.line).expect("the line exists");
        assert!(
            from_utf16(source_line, origin.column).starts_with(want.token),
            "`{}` maps to {}:{}:{}, which reads `{}`, not `{}`",
            want.generated,
            want.file,
            origin.line + 1,
            origin.column,
            from_utf16(source_line, origin.column),
            want.token
        );
        // The copy inside the map reads the same at that place.
        if let Some(content) = &map.contents[origin.source] {
            assert_eq!(content.split('\n').nth(origin.line), Some(source_line));
        }
        asked.push(format!("{line}:{column}"));
        expected.push(format!(
            "{} {} {}",
            map.sources[origin.source], origin.line, origin.column
        ));
    }

    let script = project.write("node-map.cjs", NODE_MAP_JS);
    let map_path = map.path.to_string_lossy().to_string();
    let mut args = vec![map_path.as_str()];
    args.extend(asked.iter().map(String::as_str));
    let answers = node(&script, &args);
    assert_eq!(
        answers.lines().collect::<Vec<_>>(),
        expected,
        "Node reads the map differently"
    );
}

// ---------------------------------------------------------------------------
// Server rendering
// ---------------------------------------------------------------------------

#[test]
fn node_server_renders_every_route_into_the_document() {
    let project = Project::new("node");
    let out = project.build("all", "dist", false);
    let server = Server::start(&project, &out, &[]);

    let home = server.page("/");
    assert_eq!(home.status, 200);
    assert_eq!(
        home.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(home.header("x-aether-render"), Some("server"));
    assert_eq!(
        home.header("content-length"),
        Some(home.body.len().to_string().as_str())
    );
    let etag = home.header("etag").expect("an ETag").to_string();
    assert!(etag.starts_with("W/\"ssr-"), "{etag}");
    assert_home_page(&home.text(), "/");
    assert_eq!(server.page("/").header("etag"), Some(etag.as_str()));
    let unchanged = server.request(
        "GET",
        "/",
        &[("Accept", "text/html"), ("If-None-Match", etag.as_str())],
    );
    assert_eq!(unchanged.status, 304);
    assert!(unchanged.body.is_empty());

    // A clean URL is a page even when the client does not ask for HTML.
    let about = server.request("GET", "/about", &[]);
    assert_eq!(about.status, 200);
    assert_eq!(about.header("x-aether-render"), Some("server"));
    assert_ne!(about.header("etag"), Some(etag.as_str()));
    let about = about.text();
    assert_has(
        &about,
        "<div id=\"app\" data-ae-ssr=\"1\" data-ae-ssr-view=\"About\" data-ae-ssr-route=\"/about\">\
         <main class=\"ae-page ae-page-dark\"><h1 class=\"ae-heading\">About</h1>\
         <span class=\"ae-text\">This page explains what the application is about.</span></main></div>",
    );
    assert_has(&about, "<title>About us</title>");
    assert_has(
        &about,
        "<meta name=\"description\" content=\"This page explains what the application is about.\" />",
    );
    assert_has(
        &about,
        "<meta property=\"og:title\" content=\"About us\" />",
    );
    assert_has(&about, "Enable JavaScript to interact with About us.");
    assert_lacks(&about, "Home page");

    // Route parameters reach the view, and the query does not reach the page.
    let item = server.page("/items/42?ref=mail").text();
    assert_has(
        &item,
        "<div id=\"app\" data-ae-ssr=\"1\" data-ae-ssr-view=\"Item\" data-ae-ssr-route=\"/items/42\">\
         <h1 class=\"ae-heading\">Item 42</h1></div>",
    );
    assert_has(&item, "<title>Item</title>");
    let hostile = server.page("/items/%3Cb%3E%22x").text();
    assert_has(app_root(&hostile), "Item &lt;b&gt;&quot;x</h1>");
    assert_lacks(app_root(&hostile), "<b>");

    assert_kit_page(&server.page("/kit").text());

    // A path no route declares gets what the browser router would show there.
    let unknown = server.page("/nope");
    assert_eq!(unknown.status, 200);
    assert_home_page(&unknown.text(), "/nope");

    let head = server.request("HEAD", "/", &[("Accept", "text/html")]);
    assert_eq!(head.status, 200);
    assert_eq!(head.header("x-aether-render"), Some("server"));
    assert_eq!(
        head.header("content-length"),
        Some(home.body.len().to_string().as_str())
    );
    assert!(head.body.is_empty());

    // Services keep answering under their own paths, whatever the client accepts.
    let api = server.page("/api/hello?name=Z");
    assert_eq!(api.status, 200);
    assert_eq!(
        api.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(api.header("x-aether-render"), None);
    assert_eq!(api.text(), "\"Hello, Z\"");
}

#[test]
fn node_server_serves_source_maps_as_json() {
    let project = Project::new("maps-http");
    let out = project.build("all", "dist", false);
    let server = Server::start(&project, &out, &[]);

    let map = server.request("GET", "/app.js.map", &[]);
    assert_eq!(map.status, 200);
    assert_eq!(
        map.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(map.header("x-aether-render"), None);
    assert_eq!(map.text(), read(&out.join("web/app.js.map")));
    let json = Json::parse(&map.text());
    assert_eq!(json.get("version").number(), 3.0);
    assert_eq!(json.get("file").text(), "app.js");

    let bundle = server.request("GET", "/app.js", &[]);
    assert_eq!(bundle.status, 200);
    assert!(bundle
        .header("content-type")
        .is_some_and(|kind| kind.contains("javascript")));
    assert!(bundle
        .text()
        .ends_with("\n//# sourceMappingURL=app.js.map\n"));

    // The server's own map stays beside the server. It is not a public file.
    // Asking for it gets the page every unknown path gets, never the map.
    let private = server.request("GET", "/server.mjs.map", &[]);
    assert_eq!(
        private.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(private.text(), read(&out.join("web/index.html")));
    for path in ["/server.mjs.map", "/ssr.mjs", "/server.mjs"] {
        let reply = server.page(path).text();
        assert_lacks(&reply, "\"mappings\"");
        assert_lacks(&reply, "__ae_ssrPage");
    }
}

#[test]
fn node_server_falls_back_to_the_shell() {
    let project = Project::new("fallback");
    let out = project.build("all", "dist", false);
    let shell = read(&out.join("web/index.html"));
    assert_has(
        &shell,
        "<div id=\"app\" data-ae-ssr=\"1\"><main class=\"ae-ssr-shell\">",
    );
    assert_lacks(&shell, "data-ae-ssr-view");
    let renderer = out.join("server/ssr.mjs");
    let working = read(&renderer);

    let assert_shell = |server: &Server, why: &str| {
        for path in ["/", "/about", "/items/7"] {
            let reply = server.page(path);
            assert_eq!(reply.status, 200, "{why}: {path}");
            assert_eq!(reply.header("x-aether-render"), None, "{why}: {path}");
            assert_eq!(reply.text(), shell, "{why}: {path}");
        }
        assert_eq!(server.page("/api/hello?name=Z").text(), "\"Hello, Z\"");
    };

    // Switched off by the operator.
    assert_shell(
        &Server::start(&project, &out, &[("AETHER_SSR", "0")]),
        "AETHER_SSR=0",
    );
    assert_shell(
        &Server::start(&project, &out, &[("ORKALIO_SSR", "0")]),
        "ORKALIO_SSR=0",
    );

    // A renderer that throws while drawing a page.
    fs::write(
        &renderer,
        "export function page() { throw new Error(\"boom\"); }\n",
    )
    .expect("break the renderer");
    assert_shell(&Server::start(&project, &out, &[]), "page() throws");

    // A renderer that does not even load.
    fs::write(&renderer, "this is not a module {\n").expect("corrupt the renderer");
    assert_shell(
        &Server::start(&project, &out, &[]),
        "renderer does not parse",
    );

    // No renderer at all, as in a build made before this one.
    fs::remove_file(&renderer).expect("remove the renderer");
    assert_shell(&Server::start(&project, &out, &[]), "renderer is missing");

    // Put back, the same build renders again.
    fs::write(&renderer, working).expect("restore the renderer");
    let server = Server::start(&project, &out, &[]);
    assert_eq!(server.page("/").header("x-aether-render"), Some("server"));
}

#[test]
fn edge_worker_fetch_renders_the_same_pages() {
    let project = Project::new("edge");
    let web = project.build("all", "dist", false);
    let edge = project.build("edge", "edge", false);
    let worker = edge.join("edge/worker.mjs");
    assert!(worker.exists(), "worker.mjs is built");

    let script = project.write("edge.mjs", EDGE_JS);
    let paths = [
        worker,
        web.join("server/ssr.mjs"),
        web.join("web/index.html"),
    ]
    .map(|path| path.to_string_lossy().to_string());
    let report = node(&script, &[&paths[0], &paths[1], &paths[2]]);
    let report = Json::parse(&report);
    let case = |name: &str| {
        report
            .list()
            .iter()
            .find(|case| case.get("name").text() == name)
            .unwrap_or_else(|| panic!("no case `{name}`"))
    };
    let rendered = |name: &str| {
        let reply = case(name);
        assert_eq!(reply.get("status").number(), 200.0, "{name}");
        assert_eq!(
            reply.get("type").text(),
            "text/html; charset=utf-8",
            "{name}"
        );
        assert_eq!(reply.get("render").text(), "server", "{name}");
        reply.get("body").text().to_string()
    };
    let not_found = |name: &str| {
        let reply = case(name);
        assert_eq!(reply.get("status").number(), 404.0, "{name}");
        assert_eq!(
            reply.get("type").text(),
            "application/json; charset=utf-8",
            "{name}"
        );
        assert_eq!(reply.get("render").text(), "", "{name}");
        assert_eq!(
            reply.get("body").text(),
            "{\"error\":\"Not Found\"}",
            "{name}"
        );
    };

    assert_home_page(&rendered("home"), "/");
    assert_kit_page(&rendered("kit"));
    let about = rendered("about-clean-url");
    assert_has(
        &about,
        "data-ae-ssr-view=\"About\" data-ae-ssr-route=\"/about\"",
    );
    assert_has(&about, "<title>About us</title>");
    let item = rendered("item");
    assert_has(
        &item,
        "data-ae-ssr-view=\"Item\" data-ae-ssr-route=\"/items/42\"><h1 class=\"ae-heading\">Item 42</h1></div>",
    );
    assert_home_page(&rendered("unknown-page"), "/nope");

    // The worker and the Node server draw a route with the same renderer.
    for name in ["home", "about-clean-url", "item", "kit", "unknown-page"] {
        let node_page = case(name).get("node").text();
        assert!(
            !node_page.is_empty(),
            "{name}: the Node renderer has a page"
        );
        assert_eq!(app_root(&rendered(name)), app_root(node_page), "{name}");
    }

    let head = case("head");
    assert_eq!(head.get("status").number(), 200.0);
    assert_eq!(head.get("render").text(), "server");
    assert_eq!(head.get("body").text(), "");

    // Everything that is not a page keeps its old answer.
    let api = case("api");
    assert_eq!(api.get("status").number(), 200.0);
    assert_eq!(api.get("type").text(), "application/json; charset=utf-8");
    assert_eq!(api.get("render").text(), "");
    assert_eq!(api.get("body").text(), "\"Hello, E\"");
    not_found("unknown-asset");
    not_found("api-missing");
    not_found("post");
}

// ---------------------------------------------------------------------------
// Takeover in the browser
// ---------------------------------------------------------------------------

#[test]
fn browser_adopts_the_served_page_without_rebuilding_it() {
    let project = Project::new("adopt");
    let out = project.build("all", "dist", false);
    let small = project.build("all", "dist-min", true);
    let server = Server::start(&project, &out, &[]);
    let script = project.write("takeover.cjs", TAKEOVER_JS);
    let script_text = |path: &Path| path.to_string_lossy().to_string();

    let home = project.write("home.html", &server.page("/").text());
    for bundle in [out.join("web/app.js"), small.join("web/app.js")] {
        let said = node(
            &script,
            &[&script_text(&home), &script_text(&bundle), "/", "adopt"],
        );
        assert_has(&said, "TAKEOVER adopt");
    }

    // The placeholders give way to the live engines. The rest is kept.
    let kit = project.write("kit.html", &server.page("/kit").text());
    let said = node(
        &script,
        &[
            &script_text(&kit),
            &script_text(&out.join("web/app.js")),
            "/kit",
            "holes",
        ],
    );
    assert_has(&said, "TAKEOVER holes");
}

#[test]
fn browser_swaps_a_shell_or_a_foreign_page_in_one_step() {
    let project = Project::new("swap");
    let out = project.build("all", "dist", false);
    let server = Server::start(&project, &out, &[]);
    let script = project.write("takeover.cjs", TAKEOVER_JS);
    let bundle = out.join("web/app.js").to_string_lossy().to_string();

    // The static shell, which is what a server without rendering sends.
    let shell = out.join("web/index.html").to_string_lossy().to_string();
    assert_has(
        &node(&script, &[&shell, &bundle, "/", "swap"]),
        "TAKEOVER swap",
    );

    // A page drawn for another view, as after a redirect on the client.
    let about = project.write("about.html", &server.page("/about").text());
    let about = about.to_string_lossy().to_string();
    assert_has(
        &node(&script, &[&about, &bundle, "/", "swap"]),
        "TAKEOVER swap",
    );

    // The bundle only clears the root itself when no server wrote into it.
    let js = read(&out.join("web/app.js"));
    assert_has(&js, "const __ssr = __ae_ssrTake(root, \"Home\");");
    assert_has(&js, "__prevVNode = __ae_mount(root, renderView(), __ssr);");
    assert_has(
        &js,
        "if (!(root.getAttribute && root.getAttribute(\"data-ae-ssr\"))) root.innerHTML = \"\";",
    );
}

#[test]
fn standalone_html_keeps_its_static_shell() {
    let project = Project::new("standalone");
    project.write("solo.oki", SOLO);
    let out = project.build_file("solo.oki", "html", "solo", false);
    let page = read(&out.join("html/index.html"));
    assert_has(
        &page,
        "<div id=\"app\" data-ae-ssr=\"1\"><main class=\"ae-ssr-shell\">",
    );
    assert_lacks(app_root(&page), "data-ae-ssr-view");
    assert_lacks(app_root(&page), "data-ae-ssr-route");
    // The page is one file: it takes its shell over, and names no map.
    assert_has(&page, "__ae_ssrTake");
    assert_lacks(&page, "sourceMappingURL");
    assert!(!out.join("html/app.js.map").exists());
}

// ---------------------------------------------------------------------------
// Source maps
// ---------------------------------------------------------------------------

#[test]
fn vlq_decoder_reads_the_reference_values() {
    assert_eq!(vlq("AAAA"), [0, 0, 0, 0]);
    assert_eq!(vlq("C"), [1]);
    assert_eq!(vlq("D"), [-1]);
    assert_eq!(vlq("gB"), [16]);
    assert_eq!(vlq("hB"), [-16]);
    assert_eq!(vlq("2H"), [123]);
    assert_eq!(vlq("3H"), [-123]);
    assert_eq!(vlq("+/////D"), [2_147_483_647]);
    assert_eq!(vlq("//////D"), [-2_147_483_647]);
    assert_eq!(vlq("AAgBC"), [0, 0, 16, 1]);

    // What the compiler's encoder writes, this decoder reads back.
    let values = [
        0,
        1,
        -1,
        15,
        16,
        -16,
        31,
        32,
        1023,
        1024,
        -65_536,
        2_147_483_647,
        -2_147_483_647,
    ];
    let mut encoded = String::new();
    for value in values {
        sourcemap::vlq_encode(value, &mut encoded);
    }
    assert_eq!(vlq(&encoded), values);

    let lines = decode("AAAA,IAAC;;EACA,G");
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].len(), 2);
    assert_eq!(
        lines[0][1].origin,
        Some(Origin {
            source: 0,
            line: 0,
            column: 1
        })
    );
    assert_eq!(lines[0][1].column, 4);
    assert!(lines[1].is_empty());
    // Generated columns start over on each line. Source positions carry on.
    assert_eq!(lines[2][0].column, 2);
    assert_eq!(
        lines[2][0].origin,
        Some(Origin {
            source: 0,
            line: 1,
            column: 1
        })
    );
    assert_eq!(lines[2][1].column, 5);
    assert_eq!(lines[2][1].origin, None);
}

#[test]
fn browser_map_points_at_exact_oki_lines() {
    let project = Project::new("web-map");
    let out = project.build("all", "dist", false);
    let js = read(&out.join("web/app.js"));
    let map = Map::load(&out.join("web/app.js.map"));

    assert_eq!(map.file, "app.js");
    assert_eq!(map.sources, ["../../lib/format.oki", "../../app.oki"]);
    assert!(js.ends_with("\n//# sourceMappingURL=app.js.map\n"));
    assert_eq!(js.matches("sourceMappingURL").count(), 1);
    let mapped = map.check(&js);
    assert!(mapped >= 80, "the views are mapped line by line: {mapped}");

    assert_points(
        &project,
        &map,
        &js,
        &[
            // Functions and their statements, in the imported module.
            point(
                "function shout(text) {",
                "lib/format.oki",
                "fn shout(",
                "shout(",
            ),
            point(
                "const upper = String(text)",
                "lib/format.oki",
                "let upper",
                "let upper",
            ),
            point(
                "return `${upper}!`;",
                "lib/format.oki",
                "\"{upper}!\"",
                "\"{upper}!\"",
            ),
            point(
                "function stars(n) {",
                "lib/format.oki",
                "fn stars(",
                "stars(",
            ),
            point(
                "const mark = \"🌟\";",
                "lib/format.oki",
                "let mark",
                "let mark",
            ),
            point(
                "return mark.repeat(n);",
                "lib/format.oki",
                "mark.repeat(n)",
                "mark.repeat(n)",
            ),
            // Views, their state, their methods and each node they draw.
            point("function mount_Home(", "app.oki", "view Home", "Home uses"),
            point(
                "state.count = 2;",
                "app.oki",
                "state count: Int = 2",
                "state count",
            ),
            point(
                "const derived_doubled = ",
                "app.oki",
                "derived doubled",
                "derived doubled",
            ),
            point("async function bump() {", "app.oki", "fn bump()", "bump()"),
            point(
                "state.count = (state.count + 1);",
                "app.oki",
                "count = count + 1",
                "count = count + 1",
            ),
            point(
                "__c_0.push(__ae_h(\"h1\"",
                "app.oki",
                "Heading(\"Welcome {name}\")",
                "Heading(",
            ),
            point(
                "__c_4.push(__ae_h(\"button\"",
                "app.oki",
                "Button(\"Add\"",
                "Button(",
            ),
            point(
                "if ((state.count > 1)) {",
                "app.oki",
                "if count > 1 {",
                "if count > 1",
            ),
            point(
                "__c_0.push(__ae_h(\"hr\"",
                "app.oki",
                "Divider()",
                "Divider()",
            ),
            point("function mount_About(", "app.oki", "view About", "About {"),
            point("function mount_Item(", "app.oki", "view Item(", "Item(id"),
            point(
                "__children.push(__ae_h(\"h1\"",
                "app.oki",
                "Heading(\"Item {id}\")",
                "Heading(",
            ),
            point("function mount_Kit(", "app.oki", "view Kit", "Kit {"),
            point(
                "async function pick(next) {",
                "app.oki",
                "fn pick(",
                "pick(",
            ),
            point(
                "__c_2.push(__ae_h(\"img\"",
                "app.oki",
                "Image(src:",
                "Image(",
            ),
            // Two nodes on one source line keep their own columns.
            point(
                "__c_8.push(__ae_h(\"span\"",
                "app.oki",
                "Card { Text(stars(3)) }",
                "Text(stars(3))",
            ),
            point("__c_0.push(__ae_solid(", "app.oki", "Solid(kind:", "Solid("),
        ],
    );

    // Only what the browser runs is embedded. Every other line is left blank,
    // so line numbers hold and nothing else is published.
    let embedded = |source: usize, original: &'static str| -> Vec<String> {
        let content = map.contents[source]
            .as_ref()
            .expect("the source is embedded");
        let shipped: Vec<String> = content.split('\n').map(str::to_string).collect();
        let original: Vec<&str> = original.split('\n').collect();
        assert_eq!(shipped.len(), original.len(), "line numbers are preserved");
        for (line, (kept, source)) in shipped.iter().zip(&original).enumerate() {
            assert!(
                kept == source || kept.is_empty(),
                "line {} is neither the source nor blank: `{kept}`",
                line + 1
            );
        }
        shipped
    };
    let format = embedded(0, FORMAT);
    assert_eq!(
        format[line_of(FORMAT, "fn shout(") - 1],
        "fn shout(text: String) -> String {"
    );
    assert_eq!(
        format[line_of(FORMAT, "let mark") - 1],
        "  let mark = \"🌟\""
    );
    let shipped = embedded(1, APP);
    let service = line_of(APP, "service Greeter");
    let end = line_of(APP, "view Home");
    for line in service..end {
        assert_eq!(shipped[line - 1], "", "service line {line} must not ship");
    }
    assert_eq!(
        shipped[line_of(APP, "view Home") - 1],
        "view Home uses [ui] {"
    );
    assert_lacks(&map.raw, "greeting");
    assert_lacks(&map.raw, "/api/hello");
}

#[test]
fn server_map_points_at_exact_oki_lines() {
    let project = Project::new("server-map");
    let out = project.build("all", "dist", false);
    let js = read(&out.join("server/server.mjs"));
    let map = Map::load(&out.join("server/server.mjs.map"));

    assert_eq!(map.file, "server.mjs");
    assert_eq!(map.sources, ["../../app.oki", "server.mjs"]);
    assert!(js.ends_with("\n//# sourceMappingURL=server.mjs.map\n"));
    assert_eq!(js.matches("sourceMappingURL=").count(), 1);
    map.check(&js);

    assert_points(
        &project,
        &map,
        &js,
        &[
            point(
                "const Greeter = {",
                "app.oki",
                "service Greeter",
                "Greeter {",
            ),
            point(
                "hello(name) {",
                "app.oki",
                "fn hello(",
                "hello(name: String)",
            ),
            point(
                "const greeting = `Hello, ${name}`;",
                "app.oki",
                "let greeting",
                "let greeting",
            ),
            point("return greeting;", "app.oki", "    greeting\n", "greeting"),
            point(
                "const TodoApi = {",
                "app.oki",
                "api Todo { crud }",
                "Todo { crud }",
            ),
        ],
    );

    // The server keeps its sources whole: nothing leaves the machine.
    assert_eq!(map.contents[0].as_deref(), Some(APP));
    assert_eq!(map.contents[1], None);

    // Runtime lines name the generated file itself, so a stack frame inside
    // the runtime is never blamed on the line of the program before it.
    let own = map.sources.iter().position(|s| s == "server.mjs").unwrap();
    let mut runtime = 0;
    for (line, segments) in map.lines.iter().enumerate() {
        for segment in segments {
            let origin = segment.origin.expect("every server segment has a source");
            if origin.source == own {
                assert_eq!((origin.line, origin.column), (line, segment.column));
                runtime += 1;
            }
        }
    }
    assert!(
        runtime > 500,
        "the runtime is mapped onto itself: {runtime}"
    );
    let (line, _, origin) = map.origin_of(&js, "function __ae_wantsPage(");
    assert_eq!((origin.source, origin.line), (own, line));

    // The generated server still starts, and runs the mapped service.
    let server = Server::start(&project, &out, &[]);
    assert_eq!(server.page("/api/hello?name=Map").text(), "\"Hello, Map\"");
}

#[test]
fn minified_builds_keep_exact_maps() {
    let project = Project::new("min-map");
    let plain = project.build("all", "dist", false);
    let out = project.build("all", "dist-min", true);

    let js = read(&out.join("web/app.js"));
    assert!(js.len() < read(&plain.join("web/app.js")).len());
    assert!(js.ends_with("\n//# sourceMappingURL=app.js.map\n"));
    assert_eq!(js.matches("sourceMappingURL").count(), 1);
    let map = Map::load(&out.join("web/app.js.map"));
    assert_eq!(map.sources, ["../../lib/format.oki", "../../app.oki"]);
    // Minifying moves every statement and drops none of their mappings.
    assert_eq!(
        map.check(&js),
        Map::load(&plain.join("web/app.js.map")).check(&read(&plain.join("web/app.js")))
    );
    assert_points(
        &project,
        &map,
        &js,
        &[
            // Several statements share a line now. Each keeps its own column.
            point(
                "function shout(text){",
                "lib/format.oki",
                "fn shout(",
                "shout(",
            ),
            point(
                "const upper=String(text)",
                "lib/format.oki",
                "let upper",
                "let upper",
            ),
            point(
                "return`${upper}!`;",
                "lib/format.oki",
                "\"{upper}!\"",
                "\"{upper}!\"",
            ),
            point(
                "function stars(n){",
                "lib/format.oki",
                "fn stars(",
                "stars(",
            ),
            point(
                "const mark=\"🌟\";",
                "lib/format.oki",
                "let mark",
                "let mark",
            ),
            // This one follows the star on its line: columns count UTF-16 units.
            point(
                "return mark.repeat(n);",
                "lib/format.oki",
                "mark.repeat(n)",
                "mark.repeat(n)",
            ),
            point(
                "function mount_Home(root,",
                "app.oki",
                "view Home",
                "Home uses",
            ),
            point(
                "state.count=2;",
                "app.oki",
                "state count: Int = 2",
                "state count",
            ),
            point(
                "const derived_doubled=",
                "app.oki",
                "derived doubled",
                "derived doubled",
            ),
            point("async function bump(){", "app.oki", "fn bump()", "bump()"),
            point(
                "state.count=(state.count+1);",
                "app.oki",
                "count = count + 1",
                "count = count + 1",
            ),
            point(
                "__c_0.push(__ae_h(\"h1\",",
                "app.oki",
                "Heading(\"Welcome {name}\")",
                "Heading(",
            ),
            point(
                "if((state.count>1)){",
                "app.oki",
                "if count > 1 {",
                "if count > 1",
            ),
            point(
                "function mount_About(root,",
                "app.oki",
                "view About",
                "About {",
            ),
            point("function mount_Kit(root,", "app.oki", "view Kit", "Kit {"),
        ],
    );
    let (line, column, _) = map.origin_of(&js, "return mark.repeat(n);");
    let text = js.split('\n').nth(line).expect("the line exists");
    let bytes = text.find("return mark.repeat(n);").expect("found above");
    assert_eq!(
        column,
        text[..bytes].chars().count() + 1,
        "the star counts as two units"
    );
    assert!(column < bytes, "and as four bytes");

    let server_js = read(&out.join("server/server.mjs"));
    assert!(server_js.ends_with("\n//# sourceMappingURL=server.mjs.map\n"));
    let server_map = Map::load(&out.join("server/server.mjs.map"));
    server_map.check(&server_js);
    assert_points(
        &project,
        &server_map,
        &server_js,
        &[
            point("const Greeter={", "app.oki", "service Greeter", "Greeter {"),
            point(
                "hello(name){",
                "app.oki",
                "fn hello(",
                "hello(name: String)",
            ),
            point(
                "const greeting=`Hello, ${name}`;",
                "app.oki",
                "let greeting",
                "let greeting",
            ),
            point("return greeting;", "app.oki", "    greeting\n", "greeting"),
            point(
                "const TodoApi={",
                "app.oki",
                "api Todo { crud }",
                "Todo { crud }",
            ),
        ],
    );

    // The minified build renders and takes over like the plain one.
    let server = Server::start(&project, &out, &[]);
    let home = server.page("/");
    assert_eq!(home.header("x-aether-render"), Some("server"));
    assert_home_page(&home.text(), "/");
    assert_eq!(
        server
            .request("GET", "/app.js.map", &[])
            .header("content-type"),
        Some("application/json; charset=utf-8")
    );
}

/// Sources are loaded through their real path. A project reached through a
/// link must still get short relative names, not the path of the machine.
#[cfg(unix)]
#[test]
fn maps_name_sources_relative_to_a_linked_project() {
    let project = Project::new("linked");
    let link = project.dir.with_extension("link");
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(&project.dir, &link).expect("link the project");
    let done = Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .arg("build")
        .arg(link.join("app.oki"))
        .args(["--target", "all", "--out"])
        .arg(link.join("dist"))
        .output()
        .expect("run orkalio build");
    let web = Map::load(&link.join("dist/web/app.js.map"));
    let server = Map::load(&link.join("dist/server/server.mjs.map"));
    let _ = fs::remove_file(&link);
    assert!(done.status.success());
    assert_eq!(web.sources, ["../../lib/format.oki", "../../app.oki"]);
    assert_eq!(server.sources, ["../../app.oki", "server.mjs"]);
    assert_lacks(&web.raw, &project.dir.to_string_lossy());
}

#[test]
fn only_mapped_targets_name_a_map() {
    let project = Project::new("targets");
    let out = project.build("all", "dist", false);
    // The renderer and the mobile runtime are not debugged through a map.
    assert_lacks(&read(&out.join("server/ssr.mjs")), "sourceMappingURL");
    for entry in fs::read_dir(out.join("server")).expect("list dist/server") {
        let name = entry.expect("an entry").file_name();
        let name = name.to_string_lossy().to_string();
        assert!(
            ["server.mjs", "server.mjs.map", "ssr.mjs"].contains(&name.as_str()),
            "unexpected file in dist/server: {name}"
        );
    }
    let edge = project.build("edge", "edge", false);
    assert_lacks(&read(&edge.join("edge/worker.mjs")), "sourceMappingURL");
    assert!(!edge.join("edge/worker.mjs.map").exists());
}

#[test]
fn ssr_prefetches_safe_on_mount_data_and_skips_protected_methods() {
    let dir = std::env::temp_dir().join(format!("ork_ssr_prefetch_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.oki");
    fs::write(
        &app,
        r#"
model Article {
  id: Id
  title: String
}

service FeedApi {
  @get "/api/articles"
  fn list() -> List<Article> uses [db.read, db.write] {
    if db.count("Article") == 0 {
      db.insert("Article", Article(id: "a1", title: "Prefetched Headline"))
      db.insert("Article", Article(id: "a2", title: "Zero-Flicker SSR"))
    }
    db.all("Article")
  }

  fn secret_admin() -> String uses [auth.admin] {
    "TOP_SECRET_LEAK"
  }
}

view Feed uses [ui, net] {
  state items: List<Article> = []
  state secret: String = ""

  on_mount {
    items = FeedApi.list()
    secret = FeedApi.secret_admin()
  }

  render {
    Page(title: "Live Feed") {
      Heading("Live Feed")
      for item in items {
        Text(item.title)
      }
      if secret != "" {
        Text(secret)
      }
    }
  }
}

route "/" -> Feed
"#,
    )
    .unwrap();

    let out = dir.join("dist");
    let build = Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .arg("build")
        .arg(&app)
        .args(["--target", "all", "--out"])
        .arg(&out)
        .output()
        .expect("build ssr prefetch app");
    assert!(
        build.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    let project = Project { dir: dir.clone() };
    let server = Server::start(&project, &out, &[]);
    let res = server.page("/");
    assert_eq!(res.header("x-aether-render"), Some("server"));
    let html = res.text();
    assert_has(&html, "Prefetched Headline");
    assert_has(&html, "Zero-Flicker SSR");
    assert_has(
        &html,
        r#"<script id="__ae_ssr_state" type="application/json">"#,
    );
    assert_lacks(&html, "TOP_SECRET_LEAK");

    // Verify client bundle consumes __ae_ssr_state cleanly
    let web_js = read(&out.join("web/app.js"));
    assert_has(&web_js, "__ae_ssrStateTake(__ssr)");
}
