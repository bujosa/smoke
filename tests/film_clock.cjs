// Deterministic clock and asynchronous delivery contract. No browser required.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { compileFunction } = require("node:vm");

function clock(delayed = false) {
  const source = ["film.js", "film_player.js"]
    .map((file) => readFileSync(join(__dirname, "../src/codegen", file), "utf8"))
    .join("\n");
  const scheduler = new Map(),
    samples = [];
  let id = 0,
    paints = 0;
  const visibility = new EventTarget(),
    reduced = new EventTarget();
  const player = compileFunction(source + "\nreturn __ae_filmPlayer;", [
    "document",
    "matchMedia",
    "requestAnimationFrame",
    "cancelAnimationFrame",
  ])(
    visibility,
    () => reduced,
    (cb) => {
      scheduler.set(++id, cb);
      return id;
    },
    (key) => scheduler.delete(key),
  )(
    {
      getContext() {
        return {
          canvas: this,
          setTransform() {},
          fillRect() {
            paints++;
          },
        };
      },
    },
    (id, time) => {
      samples.push({ id, time });
      return delayed ? undefined : [];
    },
  );
  const update = (options = {}) => player.update({ fps: 10, duration: 1000, ...options });
  update();
  return {
    player,
    update,
    samples,
    paints: () => paints,
    tick(ms) {
      assert.equal(scheduler.size, 1);
      const [id, cb] = scheduler.entries().next().value;
      scheduler.delete(id);
      cb(ms);
      return samples.at(-1);
    },
    hidden(value) {
      visibility.hidden = value;
      visibility.dispatchEvent(new Event("visibilitychange"));
    },
    reduce(value) {
      reduced.matches = value;
      reduced.dispatchEvent(new Event("change"));
    },
    idle() {
      assert.equal(scheduler.size, 0);
    },
  };
}

test("reactive changes keep time, pause and reduced motion stop scheduling", () => {
  const c = clock();
  assert.deepEqual(c.tick(0).time, [0, 0, 0]);
  c.tick(55);
  assert.equal(c.samples.length, 1);
  for (let i = 1; i <= 3; i++) {
    c.update({ background: "#453566" });
    assert.equal(c.tick(i * 100).time[0], i * 100);
  }
  c.hidden(true);
  c.idle();
  c.hidden(false);
  assert.equal(c.tick(8000).time[0], 300);
  c.tick(8100);
  c.reduce(true);
  assert.equal(c.tick(8300).time[0], 400);
  c.idle();
  c.reduce(false);
  c.tick(9000);
  assert.equal(c.tick(9700).time[0], 100);
  c.update({ paused: true });
  assert.equal(c.tick(9900).time[0], 100);
  c.idle();
  c.update({ time: 875 });
  assert.deepEqual(c.tick(11000).time, [875, 0.875, 0.875]);
  c.idle();
  c.player.dispose();
  c.reduce(true);
  c.idle();
});

test("a late, repeated or cancelled WebView frame cannot replace the current frame", () => {
  const c = clock(true);
  const first = c.tick(0);
  c.tick(100);
  assert.equal(c.samples.length, 1);
  c.player.present(first.id, 0, []);
  const second = c.tick(200);
  c.player.present(first.id, 0, []);
  assert.equal(c.paints(), 1);
  c.update({ time: 500 });
  const pinned = c.tick(300);
  c.player.present(second.id, 0.2, []);
  assert.equal(c.paints(), 1);
  c.player.present(pinned.id, 0.5, []);
  assert.equal(c.paints(), 2);
  c.update();
  const final = c.tick(400);
  c.player.dispose();
  c.player.present(final.id, 0.5, []);
  assert.equal(c.paints(), 2);
  c.idle();
});
