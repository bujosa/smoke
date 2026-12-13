// Exercise the editor commands against the release CLI, without installing an editor.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { registerCommands } = require("../editors/vscode/commands");

const binary = path.resolve(process.env.CARGO_TARGET_DIR || "target", "release", "orkalio");
const uri = fsPath => ({ fsPath, toString: () => fsPath });

test("project creation, preview, cancellation, generation and verification", async t => {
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
    openTextDocument: file => file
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
      }
    },
    window: {
      createOutputChannel: () => ({
        appendLine: line => lines.push(line), clear: () => { lines.length = 0; }, show() {}
      }),
      showQuickPick: items => items.find(item => item.label === "api" || item === "crud"),
      showOpenDialog: () => [uri(dir)],
      showInputBox: ({ validateInput }) => ["shop", "Product"].find(name => !validateInput(name)),
      showErrorMessage: message => errors.push(message),
      showInformationMessage: (message, action) => {
        messages.push(message);
        return confirmed ? action : undefined;
      },
      showTextDocument: file => { document = file; },
      withProgress: (_, fn) => fn()
    }
  };

  registerCommands(vscode, { subscriptions: [] }, binary);
  const run = name => commands.get("orkalio." + name)();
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
