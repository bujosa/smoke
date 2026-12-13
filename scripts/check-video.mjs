// Integration contract for the optional video command. Requires ffmpeg,
// ffprobe and @napi-rs/canvas. Does not run a browser or a device.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync, readFileSync, readdirSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("../", import.meta.url));
const bin = resolve(process.env.ORKALIO_BIN || join(root, "target/release/orkalio"));
const dir = mkdtempSync(join(tmpdir(), "orkalio-film-"));
const entry = join(dir, "app.oki");
const source = (x, clock = "") => `view Film() {
  state base: Int = 8
  derived x = base + 2
  render {
    Canvas(width: 160, height: 90, duration: 1000, fps: 8${clock}) {
      Rect(width: 160,height: 90,fill: "#11243B")
      Circle(x: ${x}, y: 45, radius: 9)
    }
  }
}
route "/" -> Film`;
const args = (out) => ["video", entry, "--strict", "--json", "--out", out];
function record(name, program) {
  const file = join(dir, name + ".mp4");
  writeFileSync(entry, program);
  const report = JSON.parse(execFileSync(bin, args(file), { cwd: root }));
  assert.equal(report.ok, true);
  assert.equal(report.frames, 8);
  const probe = JSON.parse(execFileSync("ffprobe", ["-v", "error", "-show_streams", "-of", "json", file]));
  const [v] = probe.streams;
  assert.equal(v.codec_name, "h264");
  assert.equal(v.nb_frames, "8");
  assert.equal(v.avg_frame_rate, "8/1");
  assert.equal(v.width, 160);
  assert.equal(v.height, 90);
  return execFileSync("ffmpeg", ["-v", "error", "-xerror", "-i", file, "-f", "hash", "-"], {
    encoding: "utf8",
  }).trim();
}
try {
  const forward = record("forward", source("x + progress * 140"));
  const backward = record("backward", source("150 - progress * 140"));
  assert.notEqual(forward, backward);
  assert.equal(record("seek", source("x + progress * 140", ", time: 500")), record("middle", source("80")));
  assert.equal(record("pause", source("x + progress * 140", ", paused: true")), record("zero", source("10")));
  const pixels = source("x").replace(
    /Rect\([\s\S]*?radius: 9\)/,
    'Shader(field: u * 0.5 + v * 0.25 + progress * 0.25, color: "#000000", accent: "#FFFFFF")',
  );
  record("field", pixels);
  const decoded = execFileSync("ffmpeg", [
    "-v",
    "error",
    "-xerror",
    "-i",
    join(dir, "field.mp4"),
    "-f",
    "rawvideo",
    "-pix_fmt",
    "gray",
    "-",
  ]);
  assert.equal(decoded.length, 160 * 90 * 8);
  for (const frame of [0, 3, 7])
    for (const x of [10, 80, 150])
      for (const y of [5, 80]) {
        const expected = 255 * ((x + 0.5) / 320 + (y + 0.5) / 360 + frame / 32);
        assert.ok(
          Math.abs(decoded[(frame * 90 + y) * 160 + x] - expected) < 5,
          "field coordinates and timing",
        );
      }
  // Exercise the assembled compiler output, not just each runtime in isolation.
  const weather = source("x").replace(
    /Rect\([\s\S]*?radius: 9\)/,
    'Shader(kind: "aurora") Particles(kind: "snow", seed: 27, count: 80)',
  );
  const snow = record("snow", weather);
  assert.equal(snow, record("repeat", weather));
  assert.notEqual(snow, record("different-seed", weather.replace("seed: 27", "seed: 28")));
  assert.notEqual(snow, record("different-sky", weather.replace('"aurora"', '"plasma"')));
  const file = join(dir, "forward.mp4");
  const original = readFileSync(file);
  const retry = spawnSync(bin, args(file), { cwd: root });
  assert.equal(retry.status, 1);
  assert.equal(JSON.parse(retry.stdout).ok, false);
  assert.ok(original.equals(readFileSync(file)));

  // Optional sound: a 440 Hz tone written as 16-bit mono PCM WAV, without extra tools.
  const tone = (name, seconds, rate = 8000) => {
    const wav = Buffer.alloc(44 + seconds * rate * 2);
    wav.write("RIFF", 0);
    wav.writeUInt32LE(wav.length - 8, 4);
    wav.write("WAVEfmt ", 8);
    wav.writeUInt32LE(16, 16);
    wav.writeUInt16LE(1, 20);
    wav.writeUInt16LE(1, 22);
    wav.writeUInt32LE(rate, 24);
    wav.writeUInt32LE(rate * 2, 28);
    wav.writeUInt16LE(2, 32);
    wav.writeUInt16LE(16, 34);
    wav.write("data", 36);
    wav.writeUInt32LE(wav.length - 44, 40);
    for (let i = 0; i < seconds * rate; i++)
      wav.writeInt16LE(Math.round(12000 * Math.sin((2 * Math.PI * 440 * i) / rate)), 44 + i * 2);
    writeFileSync(join(dir, name), wav);
    return join(dir, name);
  };
  const run = (out, ...extra) => spawnSync(bin, [...args(out), ...extra], { cwd: root, encoding: "utf8" });
  // Mean level of each tenth of a second of the decoded track.
  const levels = (movie) => {
    const pcm = execFileSync("ffmpeg", [
      "-v", "error", "-xerror", "-i", movie, "-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "-",
    ]);
    const out = [];
    for (let start = 0; start + 1600 <= pcm.length; start += 1600) {
      let sum = 0;
      for (let i = start; i < start + 1600; i += 2) sum += Math.abs(pcm.readInt16LE(i));
      out.push(sum / 800);
    }
    return out;
  };
  const sounded = (name, track) => {
    const movie = join(dir, name + ".mp4");
    const before = readFileSync(track);
    const done = run(movie, "--audio", track);
    assert.equal(done.status, 0, done.stdout + done.stderr);
    const report = JSON.parse(done.stdout);
    assert.equal(report.ok, true);
    assert.equal(report.audio, track);
    assert.equal(report.frames, 8);
    assert.equal(report.duration_ms, 1000);
    assert.ok(before.equals(readFileSync(track)), "the audio file is only read");
    const probe = JSON.parse(
      execFileSync("ffprobe", ["-v", "error", "-show_streams", "-show_format", "-of", "json", movie]),
    );
    assert.deepEqual(probe.streams.map((s) => s.codec_name), ["h264", "aac"]);
    const [v, a] = probe.streams;
    assert.equal(v.nb_frames, "8");
    assert.equal(v.avg_frame_rate, "8/1");
    assert.equal(Number(v.duration), 1);
    assert.ok(Math.abs(Number(a.duration) - 1) < 0.06, "audio length " + a.duration);
    assert.ok(Math.abs(Number(probe.format.duration) - 1) < 0.06, "length " + probe.format.duration);
    // The picture is the same as the silent export.
    const picture = execFileSync("ffmpeg", ["-v", "error", "-xerror", "-i", movie, "-an", "-f", "hash", "-"], {
      encoding: "utf8",
    }).trim();
    assert.equal(picture, forward);
    return levels(movie);
  };
  writeFileSync(entry, source("x + progress * 140"));
  const long = sounded("long-track", tone("long.wav", 3));
  assert.ok(long.length >= 9 && long.length <= 11, "a longer track is cut to the drawing");
  assert.ok(long.slice(1, 9).every((level) => level > 3000), "tone through the whole clip");
  const short = sounded("short-track", tone("short.wav", 0.25));
  assert.ok(short[0] > 3000 && short[1] > 3000, "tone at the start");
  assert.ok(short.slice(4, 9).every((level) => level < 50), "silence after a shorter track");
  // The silent mode still writes one video stream.
  const silent = JSON.parse(
    execFileSync("ffprobe", ["-v", "error", "-show_streams", "-of", "json", join(dir, "forward.mp4")]),
  );
  assert.equal(silent.streams.length, 1);

  const refused = (name, expected, ...extra) => {
    const movie = join(dir, name + ".mp4");
    const failed = run(movie, ...extra);
    assert.equal(failed.status, 1, name);
    const report = JSON.parse(failed.stdout);
    assert.equal(report.ok, false);
    assert.match(report.error, expected);
    assert.ok(!existsSync(movie), name + " leaves no file");
  };
  refused("missing-track", /Audio file .*nothing\.mp3 was not found/, "--audio", join(dir, "nothing.mp3"));
  refused("folder-track", /is not a file/, "--audio", dir);
  writeFileSync(join(dir, "notes.mp3"), "not audio");
  refused("text-track", /notes\.mp3 has no audio that FFmpeg can read/, "--audio", join(dir, "notes.mp3"));
  // A video without sound is not a track either.
  refused("mute-track", /has no audio/, "--audio", file);
  for (const extra of [["--audio"], ["--audio", "--strict"], ["--audio", "a.wav", "--audio", "b.wav"]]) {
    const syntax = spawnSync(bin, ["video", entry, "--out", join(dir, "syntax.mp4"), ...extra], {
      cwd: root,
      encoding: "utf8",
    });
    assert.notEqual(syntax.status, 0);
    assert.match(syntax.stderr, /Missing value for --audio\. Expected track\.mp3|Use '--audio' only once/);
    assert.ok(!existsSync(join(dir, "syntax.mp4")));
  }
  assert.match(
    spawnSync(bin, ["build", entry, "--audio", "a.wav"], { cwd: root, encoding: "utf8" }).stderr,
    /Unknown option '--audio'/,
  );
  // With sound the output is still exclusive and no work folder remains.
  const kept = readFileSync(join(dir, "long-track.mp4"));
  const again = run(join(dir, "long-track.mp4"), "--audio", join(dir, "short.wav"));
  assert.equal(again.status, 1);
  assert.match(JSON.parse(again.stdout).error, /already exists/);
  assert.ok(kept.equals(readFileSync(join(dir, "long-track.mp4"))));
  assert.deepEqual(readdirSync(dir).filter((name) => name.startsWith(".orkalio-video-")), []);
  console.log(
    "MP4 metadata, frame expressions, seeking, pause, field samples, seeded effects, exclusive output and optional audio OK",
  );
} finally {
  rmSync(dir, { force: true, recursive: true });
}
