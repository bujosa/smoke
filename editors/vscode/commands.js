const execFile = require("node:util").promisify(require("node:child_process").execFile);
const path = require("node:path");
const { buildCompilerEnv } = require("./binary");

function registerCommands(vscode, context, binaryOrGetter, hooks = {}) {
  const output = vscode.window.createOutputChannel("Orkalio");
  context.subscriptions.push(output);

  const getBinary =
    typeof binaryOrGetter === "function" ? binaryOrGetter : () => binaryOrGetter;

  function quoteArg(value) {
    if (/^[a-zA-Z0-9_./:@-]+$/.test(value)) return value;
    return `"${String(value).replace(/(["\\$`])/g, "\\$1")}"`;
  }

  async function run(cwd, ...args) {
    try {
      const { stdout } = await execFile(getBinary(), [...args, "--json"], {
        cwd,
        env: buildCompilerEnv(),
        maxBuffer: 4 * 1024 * 1024,
        timeout: 90000,
      });
      return JSON.parse(stdout);
    } catch (err) {
      output.appendLine(err.stdout || err.stderr || err.message);
      output.show(true);
      throw new Error("Check the Orkalio output for details.");
    }
  }

  function register(name, handler) {
    context.subscriptions.push(
      vscode.commands.registerCommand("orkalio." + name, async () => {
        if (!vscode.workspace.isTrusted) return;
        try {
          await handler();
        } catch (error) {
          vscode.window.showErrorMessage("Orkalio · " + error.message);
        }
      })
    );
  }

  async function project() {
    const file = vscode.window.activeTextEditor?.document.uri;
    const folder =
      (file && vscode.workspace.getWorkspaceFolder(file)) ||
      (vscode.workspace.workspaceFolders?.length === 1
        ? vscode.workspace.workspaceFolders[0]
        : await vscode.window.showWorkspaceFolderPick());
    if (!folder) return;
    if (
      vscode.workspace.textDocuments.some(
        (doc) =>
          doc.isDirty &&
          vscode.workspace.getWorkspaceFolder(doc.uri)?.uri.toString() ===
            folder.uri.toString()
      )
    ) {
      throw new Error("Save changes in this project before continuing.");
    }
    return folder.uri.fsPath;
  }

  async function activeOrkalioFile() {
    const editor = vscode.window.activeTextEditor;
    if (!editor || !editor.document) {
      throw new Error("Open an Orkalio (.oki, .toco, or .ae) file first.");
    }
    const doc = editor.document;
    if (doc.isDirty && typeof doc.save === "function") {
      await doc.save();
    }
    return doc.uri.fsPath;
  }

  let terminal = null;
  function getTerminal(cwd) {
    if (terminal && terminal.exitStatus === undefined) {
      return terminal;
    }
    terminal = vscode.window.createTerminal({ name: "Orkalio", cwd });
    context.subscriptions.push(terminal);
    return terminal;
  }

  register("newProject", async () => {
    const catalog = await run(undefined, "new", "--list");
    const item = await vscode.window.showQuickPick(
      catalog.templates.map((t) => ({ label: t.name, description: t.summary })),
      { title: "Orkalio · Choose a starter", matchOnDescription: true }
    );
    if (!item) return;
    const folders = await vscode.window.showOpenDialog({
      canSelectMany: false,
      canSelectFiles: false,
      canSelectFolders: true,
      openLabel: "Select parent folder",
    });
    if (!folders?.length) return;
    const name = await vscode.window.showInputBox({
      title: "Orkalio · Project folder name",
      placeHolder: "my-app",
      validateInput: (s) =>
        /^[a-z0-9][a-z0-9_-]{0,63}$/.test(s)
          ? undefined
          : "Use lowercase letters, digits, dashes or underscores.",
    });
    if (!name) return;
    await run(folders[0].fsPath, "new", item.label, name);
    await vscode.commands.executeCommand(
      "vscode.openFolder",
      vscode.Uri.joinPath(folders[0], name),
      true
    );
  });

  register("generate", async () => {
    const cwd = await project();
    if (!cwd) return;
    const kind = await vscode.window.showQuickPick(["model", "service", "view", "crud"], {
      title: "Orkalio · Add a module",
    });
    if (!kind) return;
    const name = await vscode.window.showInputBox({
      title: "Orkalio · Module name",
      placeHolder: "Product",
      validateInput: (s) =>
        /^[A-Z][a-zA-Z0-9]{0,63}$/.test(s) ? undefined : "Use a name such as Product.",
    });
    if (!name) return;
    const plan = await run(cwd, "generate", kind, name, "--dry-run");
    output.clear();
    output.appendLine(plan.module + "\n\n" + plan.source + "\n" + plan.entry + "\n" + plan.import);
    output.show(true);
    const action = await vscode.window.showInformationMessage(
      "Create " + plan.module + " and add its import to " + plan.entry + "?",
      "Create module"
    );
    if (action !== "Create module") return;
    await run(cwd, "generate", kind, name);
    const entry = vscode.Uri.file(path.resolve(cwd, plan.entry));
    const moduleUri = vscode.Uri.joinPath(entry, "..", plan.module);
    await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(moduleUri));
  });

  register("verify", async () => {
    const cwd = await project();
    if (!cwd) return;
    await vscode.window.withProgress(
      {
        location: vscode.ProgressLocation.Notification,
        title: "Orkalio · Checking, testing and building",
      },
      async () => {
        const report = await run(cwd, "verify");
        const message =
          report.tests_passed + " tests passed · " + report.artifacts.length + " build files";
        output.appendLine(message);
        for (const file of report.artifacts) output.appendLine(file.path);
        vscode.window.showInformationMessage("Orkalio · " + message);
      }
    );
  });

  register("runFile", async () => {
    const filePath = await activeOrkalioFile();
    const cwd = path.dirname(filePath);
    const term = getTerminal(cwd);
    term.show(true);
    term.sendText(`${quoteArg(getBinary())} run ${quoteArg(filePath)}`);
  });

  register("devServer", async () => {
    const cwd = await project();
    if (!cwd) return;
    const term = getTerminal(cwd);
    term.show(true);
    term.sendText(`${quoteArg(getBinary())} dev`);
  });

  register("runTests", async () => {
    const activeUri = vscode.window.activeTextEditor?.document?.uri;
    const isOrkalioDoc = vscode.window.activeTextEditor?.document?.languageId === "aether";
    let cwd;
    let args = ["test"];
    if (isOrkalioDoc && activeUri?.fsPath) {
      if (
        vscode.window.activeTextEditor.document.isDirty &&
        typeof vscode.window.activeTextEditor.document.save === "function"
      ) {
        await vscode.window.activeTextEditor.document.save();
      }
      cwd = path.dirname(activeUri.fsPath);
      args = ["test", activeUri.fsPath];
    } else {
      cwd = await project();
      if (!cwd) return;
    }
    await vscode.window.withProgress(
      {
        location: vscode.ProgressLocation.Notification,
        title: "Orkalio · Running tests",
      },
      async () => {
        const report = await run(cwd, ...args);
        output.clear();
        for (const item of report.results || []) {
          const badge = item.ok ? "PASS" : "FAIL";
          output.appendLine(`  ${badge}  ${item.name} (${item.duration_ms ?? 0}ms)`);
        }
        const summary = `${report.passed ?? 0} passed, ${report.failed ?? 0} failed`;
        output.appendLine("\n" + summary);
        output.show(true);
        vscode.window.showInformationMessage("Orkalio · " + summary);
      }
    );
  });

  register("fixFile", async () => {
    const filePath = await activeOrkalioFile();
    const cwd = path.dirname(filePath);
    const report = await run(cwd, "fix", filePath);
    const count = report.fixes_applied ?? 0;
    const remaining = report.remaining_errors ?? 0;
    const message =
      count > 0
        ? `Applied ${count} fix(es). Remaining errors: ${remaining}.`
        : `No auto-fixes needed. Remaining errors: ${remaining}.`;
    output.appendLine(`[fix] ${filePath}: ${message}`);
    vscode.window.showInformationMessage("Orkalio · " + message);
  });

  register("doctor", async () => {
    const report = await run(undefined, "doctor");
    output.clear();
    output.appendLine(`Orkalio Doctor (${report.compiler_version || "unknown"})`);
    output.appendLine(`  Binary:        ${getBinary()}`);
    output.appendLine(`  Node runtime:  ${report.node || "not found"}`);
    output.appendLine(`  Bun runtime:   ${report.bun || "not found"}`);
    output.appendLine(`  SQLite (Node): ${report.sqlite_node ? "ready" : "unavailable"}`);
    output.appendLine(`  SQLite (Bun):  ${report.sqlite_bun ? "ready" : "unavailable"}`);
    output.show(true);
    const status = report.ok ? "All runtimes ready" : "Check Output panel for missing runtimes";
    vscode.window.showInformationMessage(
      `Orkalio ${report.compiler_version || ""} · ${status}`
    );
  });

  register("restartLsp", async () => {
    if (typeof hooks.restartLsp === "function") {
      await hooks.restartLsp();
      vscode.window.showInformationMessage("Orkalio · Language server restarted.");
    }
  });

  register("showOutput", async () => {
    output.show(true);
  });

  register("menu", async () => {
    const actions = [
      { label: "$(play) Run Current File", command: "orkalio.runFile" },
      { label: "$(radio-tower) Start Dev Server (Live Reload)", command: "orkalio.devServer" },
      { label: "$(beaker) Run Tests", command: "orkalio.runTests" },
      { label: "$(check-all) Verify Project (Check, Test & Build)", command: "orkalio.verify" },
      { label: "$(wrench) Auto-Fix Current File", command: "orkalio.fixFile" },
      { label: "$(add) Generate Module", command: "orkalio.generate" },
      { label: "$(folder-opened) New Project", command: "orkalio.newProject" },
      { label: "$(pulse) Check Runtimes (Doctor)", command: "orkalio.doctor" },
      { label: "$(refresh) Restart Language Server", command: "orkalio.restartLsp" },
      { label: "$(output) Show Orkalio Output", command: "orkalio.showOutput" },
    ];
    const picked = await vscode.window.showQuickPick(actions, {
      title: "Orkalio · Quick Actions",
    });
    if (picked) {
      await vscode.commands.executeCommand(picked.command);
    }
  });

  return { output };
}

module.exports = { registerCommands };
