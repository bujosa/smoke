const {test} = require("node:test");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const vm = require("node:vm");
const assert = require("node:assert/strict");

const solid = () => vm.runInNewContext(fs.readFileSync("src/codegen/solid.js","utf8") +
  "\n({meshes:__ae_meshes,torus:__ae_torus,state:__ae_solidState,step:__ae_step,frame:__ae_solidFrame})");

test("the torus is a closed ring whose faces all wind outward", () => {
  const {meshes, torus} = solid();
  const {vertices, faces} = meshes.torus;
  assert.equal(vertices.length, 144);
  assert.equal(faces.length, 144);
  // Every directed edge appears once and its reverse belongs to the neighbour.
  const edges = new Set();
  for (const face of faces) face.forEach((from, i) => {
    const edge = from + ">" + face[(i+1)%face.length];
    assert.ok(!edges.has(edge), edge);
    edges.add(edge);
  });
  for (const edge of edges) assert.ok(edges.has(edge.split(">").reverse().join(">")), edge);
  // Vertices - edges + faces is 0 for a surface with one hole.
  assert.equal(vertices.length - edges.size/2 + faces.length, 0);
  for (const face of faces) {
    const [a,b,c] = face.map(i => vertices[i]);
    const u = b.map((n,i) => n-a[i]), v = c.map((n,i) => n-a[i]);
    const normal = [u[1]*v[2]-u[2]*v[1], u[2]*v[0]-u[0]*v[2], u[0]*v[1]-u[1]*v[0]];
    const centre = [0,1,2].map(k => face.reduce((sum,i) => sum+vertices[i][k], 0)/face.length);
    // The nearest point of the circle that runs through the middle of the tube.
    const reach = Math.hypot(centre[0], centre[2]);
    const out = [centre[0]-1.42*centre[0]/reach, centre[1], centre[2]-1.42*centre[2]/reach];
    assert.ok(normal[0]*out[0] + normal[1]*out[1] + normal[2]*out[2] > 0);
  }
  for (const [x,y,z] of vertices) {
    assert.ok(Math.abs((Math.hypot(x,z)-1.42)**2 + y*y - 0.64**2) < 1e-12);
  }
  assert.equal(torus(5, 3, 2, 1).faces.length, 15);
});

test("torus frames draw far faces first and never repeat a key", () => {
  const {state, step, frame} = solid();
  const s = state();
  const centre = d => {
    const points = d.slice(1,-1).split("L").map(p => p.split(" ").map(Number));
    return points.reduce((sum,p) => [sum[0]+p[0]/points.length, sum[1]+p[1]/points.length], [0,0]);
  };
  for (let i=0; i<240; i++) {
    step(s, 16, 150);
    s.pitch = 1.4*Math.sin(i/17);
    const layers = frame(s, "torus", 90);
    const mesh = layers.filter(p => p.key.startsWith("mesh"));
    // Culling keeps roughly the half of the ring that faces the camera.
    assert.ok(mesh.length >= 54 && mesh.length <= 90, String(mesh.length));
    assert.equal(new Set(layers.map(p => p.key)).size, layers.length);
    for (const layer of layers) assert.doesNotMatch(layer.d, /NaN|Infinity|undefined/);
    assert.deepEqual(frame(s, "torus", 90), layers);
  }
  // Seen along its axis the ring shows its hole: no face covers the centre.
  const above = frame({...s, yaw: 0, pitch: Math.PI/2}, "torus", 0).filter(p => p.key.startsWith("mesh"));
  for (const {d} of above) {
    const [x,y] = centre(d);
    assert.ok(Math.hypot(x-400, y-255) > 60, d);
  }
  // Seen edge on, the far inner wall is painted first and the near outer wall
  // last. Perspective makes the near wall more than twice as wide.
  const side = frame({...s, yaw: 0, pitch: 0}, "torus", 0).filter(p => p.key.startsWith("mesh"));
  const width = ({d}) => {
    const xs = d.slice(1,-1).split("L").map(p => Number(p.split(" ")[0]));
    return Math.max(...xs) - Math.min(...xs);
  };
  const back = side[0], front = side[side.length-1];
  assert.ok(Math.abs(centre(back.d)[0]-400) < 1 && Math.abs(centre(front.d)[0]-400) < 1);
  assert.ok(width(front) > 2*width(back));
  assert.equal(Math.max(...side.map(width)), width(front));
  // Unknown kinds still fall back to the crystal.
  assert.deepEqual(frame(s, "ring", 0), frame(s, "crystal", 0));
});

test("the shared solid runtime type checks as part of App.tsx", t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-torus-ts-"));
  t.after(() => fs.rmSync(cwd, {recursive:true, force:true}));
  fs.copyFileSync("src/codegen/solid.js", path.join(cwd, "solid.ts"));
  try {
    execFileSync("tsc", ["--noEmit", "--target", "es2020", "--lib", "es2020", "solid.ts"], {cwd, encoding:"utf8"});
  } catch (error) {
    if (error.code === "ENOENT") return t.skip("tsc is not installed");
    assert.fail(error.stdout);
  }
});

test("a generated web page draws the torus and stops it when paused", async t => {
  let JSDOM;
  try { ({JSDOM} = require("jsdom")); } catch { return t.skip("jsdom is not installed"); }
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-torus-"));
  t.after(() => fs.rmSync(cwd, {recursive:true, force:true}));
  fs.writeFileSync(path.join(cwd, "app.oki"), `view Anillo() uses [ui] {
  state pausa: Bool = false
  state forma: String = "torus"
  render {
    Page(title: "Anillo") {
      Solid(kind: forma, alt: "Anillo", speed: 30, particles: 40, paused: pausa)
      Button(label: "Pausa", on_click: () => { pausa = !pausa })
      Button(label: "Cubo", on_click: () => { forma = "cube" })
    }
  }
}
route "/" -> Anillo
`);
  const compiler = process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");
  execFileSync(compiler, ["build", path.join(cwd, "app.oki"), "--target", "web", "--minify", "--strict", "--out", cwd]);
  const read = file => fs.readFileSync(path.join(cwd, "web", file), "utf8");
  const {window} = new JSDOM(read("index.html"), {runScripts:"outside-only", url:"http://localhost/", pretendToBeVisual:true});
  t.after(() => window.close());
  const media = new window.EventTarget();
  media.matches = false;
  window.matchMedia = () => media;
  window.EventSource = class extends window.EventTarget {close() {}};
  const frames = new Map();
  let id = 0, clock = 1000;
  window.requestAnimationFrame = fn => { frames.set(++id, fn); return id; };
  window.cancelAnimationFrame = key => frames.delete(key);
  window.performance.now = () => clock;
  window.eval(read("app.js"));
  const flush = async () => {
    await new Promise(resolve => setImmediate(resolve));
    clock += 16;
    for (const [key,fn] of [...frames]) { frames.delete(key); fn(clock); }
    await new Promise(resolve => setImmediate(resolve));
  };
  await flush();
  const solid = window.document.querySelector("orkalio-solid");
  assert.equal(solid.getAttribute("kind"), "torus");
  assert.equal(solid.getAttribute("aria-label"), "Anillo");
  const faces = () => [...solid.shadowRoot.querySelectorAll("path")].filter(p => p.getAttribute("stroke") === "#B9FFF0");
  assert.ok(faces().length >= 54 && faces().length <= 90, String(faces().length));
  const first = solid.shadowRoot.innerHTML;
  await flush();
  assert.notEqual(solid.shadowRoot.innerHTML, first);
  const [pause, cube] = window.document.querySelectorAll("button");
  pause.click();
  await flush();
  assert.ok(solid.hasAttribute("paused"));
  assert.equal(frames.size, 0);
  cube.click();
  await flush();
  assert.equal(solid.getAttribute("kind"), "cube");
  assert.ok(faces().length <= 3);
});
