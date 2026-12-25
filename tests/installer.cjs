// Runs install.sh against a release made here, with a `curl` that reads files instead of the network.
const assert = require("node:assert/strict");
const { execFileSync, spawnSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");

const TARGETS = {
  "darwin arm64": "aarch64-apple-darwin",
  "darwin x64": "x86_64-apple-darwin",
  "linux x64": "x86_64-unknown-linux-musl",
  "linux arm64": "aarch64-unknown-linux-musl",
};
const target = TARGETS[`${process.platform} ${process.arch}`];

function install(t, checksum) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "smoke installer "));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const release = path.join(dir, "release");
  const tools = path.join(dir, "tools");
  const home = path.join(dir, "home");
  for (const folder of [release, tools, home]) fs.mkdirSync(folder);

  fs.writeFileSync(path.join(dir, "smoke"), "#!/bin/sh\necho \"smoke from the release\"\n", { mode: 0o755 });
  const archive = `smoke-${target}.tar.gz`;
  execFileSync("tar", ["-czf", path.join(release, archive), "-C", dir, "smoke"]);
  const digest = createHash("sha256").update(fs.readFileSync(path.join(release, archive))).digest("hex");
  fs.writeFileSync(
    path.join(release, "SHA256SUMS.txt"),
    `${"0".repeat(64)}  smoke-other.tar.gz\n${checksum ?? digest}  ${archive}\n`
  );
  fs.writeFileSync(
    path.join(tools, "curl"),
    `#!/bin/sh\n# curl -fsSL <url> -o <file>\ncp "${release}/$(basename "$2")" "$4"\n`,
    { mode: 0o755 }
  );
  for (const name of ["git", "cargo"]) {
    fs.writeFileSync(path.join(tools, name), `#!/bin/sh\necho "${name} was called" >&2\nexit 9\n`, { mode: 0o755 });
  }
  // The script builds from source when it finds Cargo.toml next to it, so it runs from its own folder.
  const script = path.join(dir, "install.sh");
  fs.copyFileSync(path.resolve(__dirname, "../install.sh"), script);

  const result = spawnSync("bash", [script], {
    encoding: "utf8",
    env: { HOME: home, PATH: `${tools}:${process.env.PATH}` },
  });
  return { ...result, installed: fs.existsSync(path.join(home, ".local/bin/smoke")) };
}

test("installs a release that matches its checksum", { skip: !target }, (t) => {
  const result = install(t);
  assert.equal(result.status, 0, result.stderr);
  assert.ok(result.installed);
  assert.match(result.stdout, /smoke from the release/);
});

test("stops when the release does not match its checksum", { skip: !target }, (t) => {
  const result = install(t, "f".repeat(64));
  assert.equal(result.status, 1);
  assert.equal(result.installed, false);
  assert.match(result.stderr, /does not match its checksum/);
  assert.doesNotMatch(result.stderr, /was called/);
});

test("stops when the release has no checksum for this computer", { skip: !target }, (t) => {
  const result = install(t, "");
  assert.equal(result.status, 1);
  assert.equal(result.installed, false);
});
