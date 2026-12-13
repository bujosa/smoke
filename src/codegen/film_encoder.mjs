import { createRequire as __ae_import } from "node:module";
import * as __ae_fs from "node:fs";
import * as __ae_path from "node:path";
import { spawn as __ae_spawn, spawnSync as __ae_spawnSync } from "node:child_process";
import { once as __ae_once } from "node:events";
import { pipeline as __ae_pipe } from "node:stream/promises";

function __ae_canvasModule() {
  const load = __ae_import(__ae_path.resolve("target/render/orkalio.cjs"));
  try {
    return load("@napi-rs/canvas");
  } catch {
    throw Error(
      "Video needs Canvas. Run npm install --prefix target/render --no-save @napi-rs/canvas@0.1.100 in the current directory.",
    );
  }
}
let __ae_filmSurface, Path2D;

// Read local files only. Fail before rendering when the track cannot be decoded.
const __ae_audioSource = ["-protocol_whitelist", "file", "-i"];
function __ae_audioInput(file) {
  const track = __ae_path.resolve(file);
  const probe = __ae_spawnSync(
    "ffmpeg",
    ["-nostdin", "-v", "error", ...__ae_audioSource, track, "-map", "0:a:0", "-t", "0.05", "-f", "null", "-"],
    { stdio: "ignore" },
  );
  if (probe.error) throw probe.error;
  if (probe.status !== 0)
    throw Error(
      file + " has no audio that FFmpeg can read. Choose a local audio file such as .mp3, .wav or .m4a.",
    );
  return track;
}

async function __ae_encode(file, audio) {
  const track = audio ? __ae_audioInput(audio) : null;
  ({ createCanvas: __ae_filmSurface, Path2D } = __ae_canvasModule());
  const spec = __ae_initialScene();
  const opts = __ae_isLandscape
    ? { width: 1920, height: 1080, duration: 20000, fps: 30 }
    : __ae_filmOptions(spec);
  const { width, height, duration, fps } = opts;
  const total = Math.ceil((duration * fps) / 1000);
  // The drawing sets the length. Cut a longer track and fill a shorter one with silence.
  const length = (total / fps).toFixed(6);
  const sound = track
    ? [
        ...__ae_audioSource,
        track,
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-af",
        "atrim=duration=" + length + ",apad=whole_dur=" + length,
        "-c:a",
        "aac",
        "-b:a",
        "192k",
      ]
    : ["-an"];
  const canvas = __ae_filmSurface(width, height);
  const ctx = canvas.getContext("2d");
  const landscape = __ae_isLandscape && __ae_landRenderer(ctx, width, height, spec);
  const params = __ae_isLandscape && __ae_landOptions(spec);
  function* frames() {
    for (let i = 0; i < total; i++) {
      if (landscape) {
        const t =
          params.time != null ? params.time / 1000 : params.paused ? 0 : (i * params.speed) / (100 * fps);
        landscape(t);
      } else {
        const time = __ae_filmTime(opts, opts.paused ? 0 : i);
        __ae_filmPaint(ctx, opts, time[1], spec.draw(...time));
      }
      yield Buffer.from(canvas.data());
    }
  }
  const destination = __ae_path.resolve(file);
  const dir = __ae_path.dirname(destination);
  __ae_fs.mkdirSync(dir, { recursive: true });
  const temp = __ae_fs.mkdtempSync(__ae_path.join(dir, ".orkalio-video-"));
  const movie = __ae_path.join(temp, "render.mp4");
  try {
    const encoder = __ae_spawn(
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
        width + "x" + height,
        "-framerate",
        String(fps),
        "-i",
        "pipe:0",
        ...sound,
        "-vf",
        "pad=ceil(iw/2)*2:ceil(ih/2)*2,scale=in_range=full:out_range=limited:out_color_matrix=bt709,format=yuv420p",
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
        movie,
      ],
      { stdio: ["pipe", "ignore", "inherit"] },
    );
    const [[code]] = await Promise.all([__ae_once(encoder, "close"), __ae_pipe(frames(), encoder.stdin)]);
    if (code !== 0)
      throw Error(
        track
          ? "FFmpeg failed. Install FFmpeg with libx264 and AAC support, and check the --audio file."
          : "FFmpeg failed. Install FFmpeg with libx264 support.",
      );
    // Create atomically, never replace a file created while encoding.
    __ae_fs.linkSync(movie, destination);
    console.log(
      "__ORKALIO_VIDEO__" +
        JSON.stringify({
          ok: true,
          path: file,
          width: width + (width % 2),
          height: height + (height % 2),
          fps,
          frames: total,
          duration_ms: (total * 1000) / fps,
          ...(audio ? { audio } : {}),
        }),
    );
  } finally {
    __ae_fs.rmSync(temp, { recursive: true, force: true });
  }
}
try {
  await __ae_encode(process.argv[2], process.argv[3]);
} catch (error) {
  console.error(
    error.code === "ENOENT" && error.path === "ffmpeg"
      ? "Install FFmpeg with libx264 support."
      : error.message,
  );
  process.exitCode = 1;
}
