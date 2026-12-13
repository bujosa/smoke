// Exercise the editor commands and binary resolution against the release CLI, without installing an editor.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { registerCommands } = require("../editors/vscode/commands");
const { resolveBinaryPath, buildCompilerEnv } = require("../editors/vscode/binary");

const binary = path.resolve(process.env.CARGO_TARGET_DIR || "target", "release", "orkalio");
const uri = (fsPath) => ({ fsPath, toString: () => fsPath });

test("project creation, preview, cancellation, generation and verification", async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio editor "));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const root = path.join(dir, "shop");
  const product = path.join(root, "src", "product.oki");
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
  const run = (name) => commands.get("orkalio." + name)();
  await run("newProject");
  assert.equal(fs.existsSync(root), false);
  workspace.isTrusted = true;
  await run("newProject");
  assert.deepEqual(errors, []);
  const entry = path.join(root, "app.oki");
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
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "orkalio-cmd-"));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const sample = path.join(dir, "sample.oki");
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
      withProgress: (_, fn) => fn(),
    },
  };

  registerCommands(vscode, { subscriptions: [] }, () => binary);

  await commands.get("orkalio.doctor")();
  assert.deepEqual(errors, []);
  assert.match(messages.at(-1), /Orkalio/);

  await commands.get("orkalio.runTests")();
  assert.deepEqual(errors, []);
  assert.match(messages.at(-1), /1 passed, 0 failed/);

  await commands.get("orkalio.fixFile")();
  assert.deepEqual(errors, []);
  assert.match(messages.at(-1), /Remaining errors: 0/);

  await commands.get("orkalio.runFile")();
  assert.deepEqual(errors, []);
  assert.match(sent[0], /run .*sample\.oki/);
});

test("resolveBinaryPath finds ~/.local/bin/orkalio when GUI PATH omits it", () => {
  const mockVscode = {
    workspace: {
      getConfiguration: (section) => ({
        inspect: () => undefined,
        get: (_, fallback) => (section === "orkalio" ? "orkalio" : fallback),
      }),
    },
  };
  const resolved = resolveBinaryPath(mockVscode, "/tmp/project", {
    platform: "darwin",
    homeDir: "/Users/tester",
    env: { PATH: "/usr/bin:/bin" },
    existsSync: (p) => p === "/Users/tester/.local/bin/orkalio",
  });
  assert.equal(resolved, "/Users/tester/.local/bin/orkalio");

  const customVscode = {
    workspace: {
      getConfiguration: (section) => ({
        inspect: () =>
          section === "orkalio" ? { globalValue: "~/custom/orkalio" } : undefined,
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
  assert.equal(customResolved, "/Users/tester/custom/orkalio");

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
