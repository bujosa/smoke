// Optional offline export of the compiler's Landscape renderer, without app UI.
// No arguments runs the clock checks and a local timing sample.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pipeline } from "node:stream/promises";
import { fileURLToPath } from "node:url";
import { compileFunction } from "node:vm";

const require = createRequire(new URL("../target/render/entry.cjs", import.meta.url));
const { createCanvas } = require("@napi-rs/canvas");
// Load only the compiler-owned, dependency-free source used by both targets.
const filename = fileURLToPath(new URL("../src/codegen/landscape.js", import.meta.url));
const source = readFileSync(filename, "utf8");
const renderer = compileFunction(source + "\nreturn __ae_landRenderer;", [], { filename })();
const skies = ["aurora", "night", "dawn"];
const coasts = ["fjord", "islands", "open"];

function scene(width, sky, terrain) {
  const height = (width * 9) / 16;
  const canvas = createCanvas(width, height);
  const draw = renderer(canvas.getContext("2d"), width, height, { sky, terrain });
  const snapshot = (seconds) => {
    draw(seconds);
    // Copy the mutable backing buffer before another draw can change it.
    return Buffer.from(canvas.data());
  };
  return { draw, snapshot };
}

function measure() {
  for (const sky of skies) {
    for (const terrain of coasts) {
      const { snapshot } = scene(320, sky, terrain);
      const start = snapshot(0);
      const middle = snapshot(9.5);
      assert.ok(!start.equals(middle), "The clock must advance");
      assert.ok(start.equals(snapshot(20)), "The end must match the start");
      assert.ok(middle.equals(snapshot(9.5)), "Seeking must be repeatable");
    }
  }
  const start = performance.now();
  const { draw } = scene(960, "aurora", "fjord");
  const setup = performance.now() - start;
  for (let i = 0; i < 10; ++i) draw(i / 30);
  const times = Array.from({ length: 120 }, (_, i) => {
    const before = performance.now();
    draw(i / 30);
    return performance.now() - before;
  }).sort((a, b) => a - b);
  console.log(
    JSON.stringify({
      loops: skies.length * coasts.length,
      resolution: "960x540",
      samples: times.length,
      setup_ms: +setup.toFixed(2),
      median_ms: +((times[59] + times[60]) / 2).toFixed(2),
      p95_ms: +times[113].toFixed(2),
    }),
  );
}

async function record(file, sky = "aurora", terrain = "fjord") {
  if (!file.endsWith(".mp4") || file.startsWith("-") || !skies.includes(sky) || !coasts.includes(terrain)) {
    throw Error("Use <file.mp4> [aurora|night|dawn] [fjord|islands|open]");
  }
  const { snapshot } = scene(1920, sky, terrain);
  const ffmpeg = spawn(
    "ffmpeg",
    [
      "-n",
      "-nostdin",
      "-xerror",
      "-v",
      "error",
      "-f",
      "rawvideo",
      "-pix_fmt",
      "rgba",
      "-s",
      "1920x1080",
      "-framerate",
      "30",
      "-i",
      "pipe:0",
      "-an",
      "-vf",
      "scale=in_range=full:out_range=limited:out_color_matrix=bt709,format=yuv420p",
      "-color_primaries",
      "bt709",
      "-color_trc",
      "bt709",
      "-colorspace",
      "bt709",
      "-c:v",
      "libx264",
      "-preset",
      "fast",
      "-crf",
      "17",
      "-movflags",
      "+faststart",
      resolve(file),
    ],
    { stdio: ["pipe", "ignore", "inherit"] },
  );
  // Let the pipe apply backpressure. Never duplicate the endpoint.
  function* frames() {
    for (let i = 0; i < 600; i++) yield snapshot(i / 30);
  }
  const [[code]] = await Promise.all([once(ffmpeg, "close"), pipeline(frames(), ffmpeg.stdin)]);
  if (code !== 0) throw Error("FFmpeg could not export the video");
}

if (process.argv[2]) await record(...process.argv.slice(2));
else measure();
