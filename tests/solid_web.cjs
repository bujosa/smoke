const {test} = require("node:test");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const vm = require("node:vm");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");

test("solid projection culls hidden faces and drag is independent of display refresh rate", () => {
  const {state, step, turn, frame} = vm.runInNewContext(fs.readFileSync("src/codegen/solid.js","utf8") +
    "\n({state:__ae_solidState,step:__ae_step,turn:__ae_turn,frame:__ae_solidFrame})");
  const a=state(), b=state();
  turn(a,8,12,18); turn(b,8,12,18);
  for (let i=0;i<30;i++) step(a,1000/30,18);
  for (let i=0;i<120;i++) step(b,1000/120,18);
  assert.ok(Math.abs(a.yaw-b.yaw)<1e-10);
  assert.ok(a.velocity<.15);
  const front={...a,yaw:0,pitch:0};
  assert.equal(frame(front,"cube",0).filter(p=>p.key.startsWith("mesh")).length,1);
  for (const kind of ["crystal","diamond","cube"]) {
    for (let i=0;i<120;i++) {
      step(a,16,-160);
      const layers=frame(a,kind,90);
      assert.ok(layers.some(p=>p.key.startsWith("mesh")));
      assert.equal(new Set(layers.map(p=>p.key)).size,layers.length);
      for (const layer of layers) assert.doesNotMatch(layer.d,/NaN|Infinity|undefined/);
    }
  }
});

test("generated web app supports keyboard rotation, pause, reduced motion and cleanup",async t=>{
  const cwd=fs.mkdtempSync(path.join(os.tmpdir(),"orkalio-solid-"));
  t.after(()=>fs.rmSync(cwd,{recursive:true,force:true}));
  const compiler=process.env.ORKALIO_BIN || path.resolve("target/release/orkalio");
  execFileSync(compiler,["build","examples/orbita.oki","--target","web","--minify","--strict","--out",cwd]);
  const read = file=>fs.readFileSync(path.join(cwd,"web",file),"utf8");
  const {window}=new JSDOM(read("index.html"),{runScripts:"outside-only",url:"http://localhost/",pretendToBeVisual:true});
  t.after(()=>window.close());
  const media=new window.EventTarget();
  media.matches=true;
  window.matchMedia=()=>media;
  window.EventSource=class extends window.EventTarget {close() {}};
  const frames=new Map();
  let id=0;
  window.requestAnimationFrame=fn=>{frames.set(++id,fn);return id;};
  window.cancelAnimationFrame=key=>frames.delete(key);
  window.eval(read("app.js"));
  const flush=async()=>{
    await new Promise(resolve=>setImmediate(resolve));
    for(const [idx,fn] of [...frames]) {frames.delete(idx);fn(window.performance.now());}
    await new Promise(resolve=>setImmediate(resolve));
  };
  await flush();
  const solid=window.document.querySelector("orkalio-solid");
  const paths=()=>solid.shadowRoot.querySelectorAll("path");
  assert.ok(paths().length>20);
  assert.equal(frames.size,0);
  const first=solid.shadowRoot.innerHTML;
  solid.dispatchEvent(new window.KeyboardEvent("keydown",{key:"ArrowRight"}));
  assert.notEqual(solid.shadowRoot.innerHTML,first);
  media.matches=false;
  media.dispatchEvent(new window.Event("change"));
  assert.equal(frames.size,1);
  window.document.querySelector("button").click();
  await flush();
  assert.ok(solid.hasAttribute("paused"));
  assert.equal(frames.size,0);
  window.document.querySelector("button").click();
  await flush();
  assert.equal(frames.size,1);
  solid.remove();
  assert.equal(frames.size,0);
  media.dispatchEvent(new window.Event("change"));
  assert.equal(frames.size,0);
});
