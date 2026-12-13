const execFile = require("node:util").promisify(require("node:child_process").execFile);

function registerCommands(vscode, context, binary) {
  const output = vscode.window.createOutputChannel("Orkalio");
  context.subscriptions.push(output);

  async function run(cwd, ...args) {
    try {
      const { stdout } = await execFile(binary, [...args, "--json"], {
        cwd, maxBuffer: 4 * 1024 * 1024, timeout: 90000
      });
      return JSON.parse(stdout);
    } catch (err) {
      output.appendLine(err.stdout || err.stderr || err.message);
      output.show(true);
      throw new Error("Check the Orkalio output for details.");
    }
  }

  function register(name, handler) {
    context.subscriptions.push(vscode.commands.registerCommand("orkalio." + name, async () => {
      if (!vscode.workspace.isTrusted) return;
      try {
        await handler();
      } catch (error) {
        vscode.window.showErrorMessage("Orkalio · " + error.message);
      }
    }));
  }

  async function project() {
    const file = vscode.window.activeTextEditor?.document.uri;
    const folder = (file && vscode.workspace.getWorkspaceFolder(file)) ||
      (vscode.workspace.workspaceFolders?.length === 1
        ? vscode.workspace.workspaceFolders[0]
        : await vscode.window.showWorkspaceFolderPick());
    if (!folder) return;
    if (vscode.workspace.textDocuments.some(doc => doc.isDirty &&
      vscode.workspace.getWorkspaceFolder(doc.uri)?.uri.toString() === folder.uri.toString())) {
      throw new Error("Save changes in this project before continuing.");
    }
    return folder.uri.fsPath;
  }

  register("newProject", async () => {
    const catalog = await run(undefined, "new", "--list");
    const item = await vscode.window.showQuickPick(
      catalog.templates.map(t => ({ label: t.name, description: t.summary })),
      { title: "Orkalio · Choose a starter", matchOnDescription: true }
    );
    if (!item) return;
    const folders = await vscode.window.showOpenDialog({
      canSelectMany: false, canSelectFiles: false, canSelectFolders: true,
      openLabel: "Select parent folder"
    });
    if (!folders?.length) return;
    const name = await vscode.window.showInputBox({
      title: "Orkalio · Project folder name", placeHolder: "my-app",
      validateInput: s => /^[a-z0-9][a-z0-9_-]{0,63}$/.test(s)
        ? undefined : "Use lowercase letters, digits, dashes or underscores."
    });
    if (!name) return;
    await run(folders[0].fsPath, "new", item.label, name);
    await vscode.commands.executeCommand("vscode.openFolder", vscode.Uri.joinPath(folders[0], name), true);
  });

  register("generate", async () => {
    const cwd = await project();
    if (!cwd) return;
    const kind = await vscode.window.showQuickPick(["model", "service", "view", "crud"], {
      title: "Orkalio · Add a module"
    });
    if (!kind) return;
    const name = await vscode.window.showInputBox({
      title: "Orkalio · Module name", placeHolder: "Product",
      validateInput: s => /^[A-Z][a-zA-Z0-9]{0,63}$/.test(s) ? undefined : "Use a name such as Product."
    });
    if (!name) return;
    const plan = await run(cwd, "generate", kind, name, "--dry-run");
    output.clear();
    output.appendLine(plan.module + "\n\n" + plan.source + "\n" + plan.entry + "\n" + plan.import);
    output.show(true);
    const action = await vscode.window.showInformationMessage(
      "Create " + plan.module + " and add its import to " + plan.entry + "?", "Create module"
    );
    if (action !== "Create module") return;
    await run(cwd, "generate", kind, name);
    const entry = vscode.Uri.file(require("node:path").resolve(cwd, plan.entry));
    const module = vscode.Uri.joinPath(entry, "..", plan.module);
    await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(module));
  });

  register("verify", async () => {
    const cwd = await project();
    if (!cwd) return;
    await vscode.window.withProgress({ location: vscode.ProgressLocation.Notification,
      title: "Orkalio · Checking, testing and building" }, async () => {
      const report = await run(cwd, "verify");
      const message = report.tests_passed + " tests passed · " + report.artifacts.length + " build files";
      output.appendLine(message);
      for (const file of report.artifacts) output.appendLine(file.path);
      vscode.window.showInformationMessage("Orkalio · " + message);
    });
  });
}

module.exports = { registerCommands };
