// Composite the actual generated layers on the encoder's software canvas.
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {compileFunction} = require("node:vm");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {createRequire} = require("node:module");
const {createCanvas} = createRequire(join(__dirname, "../target/render/package.json"))("@napi-rs/canvas");
const source = ["film.js", "film_shader.js", "film_particles.js"]
  .map(name => readFileSync(join(__dirname, "../src/codegen", name), "utf8"))
  .join("\n");
const paint = compileFunction(source + "\nreturn __ae_filmPaint;", ["__ae_filmSurface"])(createCanvas);

function difference(a,b) {
  let delta=0;
  for(let i=0;i<a.length;i++) delta+=Math.abs(a[i]-b[i]);
  return delta / a.length;
}
for(const kind of ["aurora","plasma","ocean","snow","stars","rain","sparks"]) {
  test(kind + " returns continuously to the first frame and stays seekable",()=>{
    const width=256, height=144, duration=8000;
    const canvas=createCanvas(width,height);
    const ctx=canvas.getContext("2d");
    const op=["aurora","plasma","ocean"].includes(kind)?"Shader":"Particles";
    function snapshot(time,speed=100) {
      paint(ctx,{width,height,duration,background:"#011223"},time,[{op,kind,speed,seed:42}]);
      return Buffer.from(canvas.data());
    }
    const start=snapshot(0);
    const halfway=snapshot(4);
    assert.ok(difference(start,halfway)>0.01,kind+" is animated");
    assert.ok(snapshot(8).equals(start),kind+" wraps at the exact endpoint");
    assert.ok(snapshot(7.5,0).equals(start),kind+" speed 0 stays still during the blend");
    const nearEnd=snapshot(7.99999);
    assert.ok(difference(nearEnd,start)<.03,kind+" jumps before the endpoint");
    assert.ok(snapshot(4).equals(halfway),kind+" backward seek differs");
    assert.ok(snapshot(15.5).equals(snapshot(7.5)),kind+" later cycles differ");
  });
}
