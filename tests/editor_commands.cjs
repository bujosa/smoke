// Exercise the editor commands and binary resolution against the release CLI, without installing an editor.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { registerCommands } = require("../editors/vscode/commands");
const { resolveBinaryPath, buildCompilerEnv } = require("../editors/vscode/binary");

const binary = path.resolve(process.env.CARGO_TARGET_DIR || "target", "release", "smoke");
const uri = (fsPath) => ({ fsPath, toString: () => fsPath });

test("project creation, preview, cancellation, generation and verification", async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "smoke editor "));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const root = path.join(dir, "shop");
  const product = path.join(root, "src", "product.smoke");
  const commands = new Map();
  const messages = [];
  const lines = [];
  const errors = [];
  let confirmed = false;
  let document;
  const workspace = {
    isTrusted: false,
    textDocuments: [],
    workspaceFolders: [{ uri: uri(root) }],
    getWorkspaceFolder: () => workspace.workspaceFolders[0],
    openTextDocument: (file) => file,
  };
  const vscode = {
    workspace,
    Uri: { file: uri, joinPath: (base, ...rest) => uri(path.join(base.fsPath, ...rest)) },
    ProgressLocation: { Notification: 15 },
    commands: {
      registerCommand: (name, handler) => commands.set(name, handler),
      executeCommand: (cmd, folder) => {
        assert.equal(cmd, "vscode.openFolder");
        assert.equal(folder.fsPath, root);
      },
    },
    window: {
      createOutputChannel: () => ({
        appendLine: (line) => lines.push(line),
        clear: () => {
          lines.length = 0;
        },
        show() {},
      }),
      showQuickPick: (items) => items.find((item) => item.label === "api" || item === "crud"),
      showOpenDialog: () => [uri(dir)],
      showInputBox: ({ validateInput }) =>
        ["shop", "Product"].find((name) => !validateInput(name)),
      showErrorMessage: (message) => errors.push(message),
      showInformationMessage: (message, action) => {
        messages.push(message);
        return confirmed ? action : undefined;
      },
      showTextDocument: (file) => {
        document = file;
      },
      withProgress: (_, fn) => fn(),
    },
  };

  registerCommands(vscode, { subscriptions: [] }, binary);
  const run = (name) => commands.get("smoke." + name)();
  await run("newProject");
  assert.equal(fs.existsSync(root), false);
  workspace.isTrusted = true;
  await run("newProject");
  assert.deepEqual(errors, []);
  const entry = path.join(root, "app.smoke");
  const initial = fs.readFileSync(entry, "utf8");

  workspace.textDocuments.push({ uri: uri(entry), isDirty: true });
  await run("generate");
  assert.match(errors.pop(), /Save changes/);
  workspace.textDocuments.length = 0;
  await run("generate");
  assert.match(lines[0], /model Product/);
  assert.equal(fs.existsSync(product), false);
  assert.equal(fs.readFileSync(entry, "utf8"), initial);

  confirmed = true;
  await run("generate");
  assert.deepEqual(errors, []);
  assert.equal(document.fsPath, product);
  assert.ok(fs.readFileSync(entry, "utf8").startsWith(initial));
  await run("verify");
  assert.deepEqual(errors, []);
  assert.match(messages.at(-1), /4 tests passed/);
  assert.ok(fs.existsSync(path.join(root, "dist", "server", "server.mjs")));
});

test("doctor, runTests, fixFile and runFile commands work cleanly", async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "smoke-cmd-"));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const sample = path.join(dir, "sample.smoke");
  fs.writeFileSync(
    sample,
    'fn add(a: Int, b: Int) -> Int {\n  a + b\n}\n\ntest "adds numbers" {\n  assert add(2, 3) == 5\n}\n',
    "utf8"
  );

  const commands = new Map();
  const messages = [];
  const lines = [];
  const errors = [];
  const sent = [];

  const vscode = {
    workspace: {
      isTrusted: true,
      textDocuments: [],
      workspaceFolders: [{ uri: uri(dir) }],
      getWorkspaceFolder: () => ({ uri: uri(dir) }),
    },
    Uri: { file: uri, joinPath: (base, ...rest) => uri(path.join(base.fsPath, ...rest)) },
    ProgressLocation: { Notification: 15 },
    commands: {
      registerCommand: (name, handler) => commands.set(name, handler),
      executeCommand: async () => {},
    },
    window: {
      activeTextEditor: {
        document: { uri: uri(sample), languageId: "aether", isDirty: false },
      },
      createOutputChannel: () => ({
        appendLine: (line) => lines.push(line),
        clear: () => {
          lines.length = 0;
        },
        show() {},
      }),
      createTerminal: () => ({
        exitStatus: undefined,
        show() {},
        sendText: (cmd) => sent.push(cmd),
      }),
      showErrorMessage: (message) => errors.push(message),
      showInformationMessage: (message) => messages.push(message),
      showWarningMessage: (message) => messages.push(message),
      withProgress: (_, fn) => fn(),
    },
  };

  registerCommands(vscode, { subscriptions: [] }, () => binary);

  await commands.get("smoke.doctor")();
  assert.deepEqual(errors, []);
  assert.match(messages.at(-1), /Smoke/);

  await commands.get("smoke.runTests")();
  assert.deepEqual(errors, []);
  assert.match(messages.at(-1), /1 passed, 0 failed/);

  const good = fs.readFileSync(sample, "utf8");
  fs.writeFileSync(sample, good.replace("== 5", "== 6"));
  await commands.get("smoke.runTests")();
  assert.match(messages.at(-1), /Black smoke\. 0 passed, 1 failed/);
  assert.ok(lines.includes("          left:  5"), lines.join("\n"));
  assert.ok(lines.includes(`        at ${sample}:6:3`), lines.join("\n"));
  assert.deepEqual(errors, []);

  fs.writeFileSync(sample, good.replace("a + b", "a + c"));
  await commands.get("smoke.runTests")();
  assert.match(errors.pop(), /Check the Smoke output/);
  assert.ok(lines.some((line) => line.startsWith("error[E")), lines.join("\n"));
  assert.ok(lines.includes(`  ${sample}:2:7`), lines.join("\n"));
  fs.writeFileSync(sample, good);

  await commands.get("smoke.fixFile")();
  assert.deepEqual(errors, []);
  assert.match(messages.at(-1), /Remaining errors: 0/);

  await commands.get("smoke.runFile")();
  assert.deepEqual(errors, []);
  assert.match(sent[0], /run .*sample\.smoke/);
});

test("resolveBinaryPath finds ~/.local/bin/smoke when GUI PATH omits it", () => {
  const mockVscode = {
    workspace: {
      getConfiguration: (section) => ({
        inspect: () => undefined,
        get: (_, fallback) => (section === "smoke" ? "smoke" : fallback),
      }),
    },
  };
  const resolved = resolveBinaryPath(mockVscode, "/tmp/project", {
    platform: "darwin",
    homeDir: "/Users/tester",
    env: { PATH: "/usr/bin:/bin" },
    existsSync: (p) => p === "/Users/tester/.local/bin/smoke",
  });
  assert.equal(resolved, "/Users/tester/.local/bin/smoke");

  const customVscode = {
    workspace: {
      getConfiguration: (section) => ({
        inspect: () =>
          section === "smoke" ? { globalValue: "~/custom/smoke" } : undefined,
        get: (_, fallback) => fallback,
      }),
    },
  };
  const customResolved = resolveBinaryPath(customVscode, "/tmp/project", {
    platform: "darwin",
    homeDir: "/Users/tester",
    env: { PATH: "/usr/bin:/bin" },
    existsSync: () => false,
  });
  assert.equal(customResolved, "/Users/tester/custom/smoke");

  const enriched = buildCompilerEnv(
    { PATH: "/usr/bin:/bin" },
    {
      platform: "darwin",
      homeDir: "/Users/tester",
      dirExists: (p) =>
        p === "/Users/tester/.local/bin" ||
        p === "/Users/tester/.bun/bin" ||
        p === "/opt/homebrew/bin",
    }
  );
  assert.ok(enriched.PATH.includes("/Users/tester/.local/bin"));
  assert.ok(enriched.PATH.includes("/Users/tester/.bun/bin"));
  assert.ok(enriched.PATH.includes("/opt/homebrew/bin"));
});

test("the color themes are readable and keep orange for what is wrong", () => {
  const dir = path.join(__dirname, "../editors/vscode");
  const { themes } = require(path.join(dir, "package.json")).contributes;
  assert.deepEqual(themes.map((t) => t.label), ["Smoke Dark", "Smoke Light"]);
  const light = (hex) => {
    const [r, g, b] = [1, 3, 5]
      .map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
      .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (a, b) => {
    const [x, y] = [light(a), light(b)].sort((p, q) => q - p);
    return (x + 0.05) / (y + 0.05);
  };
  for (const { path: file, label } of themes) {
    const theme = JSON.parse(fs.readFileSync(path.join(dir, file), "utf8"));
    assert.equal(theme.name, label);
    const background = theme.colors["editor.background"];
    const ember = theme.colors["editorError.foreground"];
    assert.ok(contrast(ember, background) >= 3, label);
    for (const { scope, settings } of theme.tokenColors) {
      if (!settings.foreground) continue;
      const ratio = contrast(settings.foreground, background);
      assert.ok(ratio >= 4.5 || settings.foreground === ember, `${label} ${scope}: ${ratio}`);
      assert.equal(settings.foreground === ember, scope.includes("invalid"), `${label} ${scope}`);
    }
  }
});
