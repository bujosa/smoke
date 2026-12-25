const execFile = require("node:util").promisify(require("node:child_process").execFile);
const path = require("node:path");
const { NAMES, buildCompilerEnv } = require("./binary");

function registerCommands(vscode, context, binaryOrGetter, hooks = {}) {
  const output = vscode.window.createOutputChannel("Smoke");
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
      const report = parseReport(err.stdout) || parseReport(err.stderr);
      // Failed tests and pending fixes also end with an error status.
      if (report && !report.diagnostics && !report.error) return report;
      if (report?.diagnostics) {
        for (const d of report.diagnostics) {
          output.appendLine(`${d.severity}[${d.code}]: ${d.message}`);
          output.appendLine(`  ${link(cwd, d.file, d.span?.line, d.span?.col)}`);
          if (d.hint) output.appendLine(`  hint: ${d.hint}`);
        }
      } else {
        output.appendLine(report?.error || err.stdout || err.stderr || err.message);
      }
      output.show(true);
      throw new Error("Check the Smoke output for details.");
    }
  }

  function parseReport(text) {
    try {
      return JSON.parse(text);
    } catch {
      return undefined;
    }
  }

  // VS Code turns this form into a link to the line.
  function link(cwd, file, line, column) {
    return `${path.resolve(cwd || ".", file || "")}:${line ?? 1}:${column ?? 1}`;
  }

  function showTests(report, cwd) {
    output.clear();
    for (const item of report.results || []) {
      const badge = item.ok ? "PASS" : "FAIL";
      output.appendLine(`  ${badge}  ${item.name} (${item.duration_ms ?? 0}ms)`);
      if (item.ok) continue;
      for (const line of String(item.error ?? "").split("\n")) {
        output.appendLine(`        ${line}`);
      }
      if (item.file) {
        output.appendLine(`        at ${link(cwd, item.file, item.line, item.column)}`);
      }
    }
    const summary = `${report.failed ? "Black" : "White"} smoke. ${report.passed ?? 0} passed, ${report.failed ?? 0} failed`;
    output.appendLine("\n" + summary);
    output.show(true);
    const show = report.failed ? "showWarningMessage" : "showInformationMessage";
    vscode.window[show]("Smoke · " + summary);
  }

  function register(name, handler) {
    context.subscriptions.push(
      vscode.commands.registerCommand("smoke." + name, async () => {
        if (!vscode.workspace.isTrusted) return;
        try {
          await handler();
        } catch (error) {
          vscode.window.showErrorMessage("Smoke · " + error.message);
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

  async function activeSmokeFile() {
    const editor = vscode.window.activeTextEditor;
    if (!editor || !editor.document) {
      throw new Error("Open a Smoke (.smoke) file first.");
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
    terminal = vscode.window.createTerminal({ name: "Smoke", cwd });
    context.subscriptions.push(terminal);
    return terminal;
  }

  register("newProject", async () => {
    const catalog = await run(undefined, "new", "--list");
    const item = await vscode.window.showQuickPick(
      catalog.templates.map((t) => ({ label: t.name, description: t.summary })),
      { title: "Smoke · Choose a starter", matchOnDescription: true }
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
      title: "Smoke · Project folder name",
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
      title: "Smoke · Add a module",
    });
    if (!kind) return;
    const name = await vscode.window.showInputBox({
      title: "Smoke · Module name",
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
        title: "Smoke · Checking, testing and building",
      },
      async () => {
        const report = await run(cwd, "verify");
        if (report.results) return showTests(report, cwd);
        const message =
          report.tests_passed + " tests passed · " + report.artifacts.length + " build files";
        output.appendLine(message);
        for (const file of report.artifacts) output.appendLine(file.path);
        vscode.window.showInformationMessage("Smoke · " + message);
      }
    );
  });

  register("runFile", async () => {
    const filePath = await activeSmokeFile();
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
    const isSmokeDoc = vscode.window.activeTextEditor?.document?.languageId === "aether";
    let cwd;
    let args = ["test"];
    if (isSmokeDoc && activeUri?.fsPath) {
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
        title: "Smoke · Running tests",
      },
      async () => {
        showTests(await run(cwd, ...args), cwd);
      }
    );
  });

  register("fixFile", async () => {
    const filePath = await activeSmokeFile();
    const cwd = path.dirname(filePath);
    const report = await run(cwd, "fix", filePath);
    const count = report.fixes_applied ?? 0;
    const remaining = report.remaining_errors ?? 0;
    const message =
      count > 0
        ? `Applied ${count} fix(es). Remaining errors: ${remaining}.`
        : `No auto-fixes needed. Remaining errors: ${remaining}.`;
    output.appendLine(`[fix] ${filePath}: ${message}`);
    vscode.window.showInformationMessage("Smoke · " + message);
  });

  register("doctor", async () => {
    const report = await run(undefined, "doctor");
    const binName = path.basename(getBinary()).toLowerCase();
    const name = NAMES.find((n) => binName.startsWith(n)) || "smoke";
    const label = name[0].toUpperCase() + name.slice(1);
    output.clear();
    output.appendLine(`${label} Doctor (${report.compiler_version || "unknown"})`);
    output.appendLine(`  Binary:        ${getBinary()}`);
    output.appendLine(`  Node runtime:  ${report.node || "not found"}`);
    output.appendLine(`  Bun runtime:   ${report.bun || "not found"}`);
    output.appendLine(`  SQLite (Node): ${report.sqlite_node ? "ready" : "unavailable"}`);
    output.appendLine(`  SQLite (Bun):  ${report.sqlite_bun ? "ready" : "unavailable"}`);
    output.show(true);
    const status = report.ok ? "All runtimes ready" : "Check Output panel for missing runtimes";
    vscode.window.showInformationMessage(
      `${label} ${report.compiler_version || ""} · ${status}`
    );
  });

  register("openRepl", async () => {
    const cwd = workspaceRoot();
    runInTerminal("Smoke REPL", cwd, "repl");
  });

  register("pkgAudit", async () => {
    const cwd = workspaceRoot();
    if (!cwd) {
      vscode.window.showWarningMessage("Open a workspace folder to audit Smoke packages.");
      return;
    }
    const report = await run(cwd, "pkg", "audit");
    output.clear();
    output.appendLine(JSON.stringify(report, null, 2));
    output.show(true);
    const status = report.ok ? "All package permissions & digests verified" : "Audit found violations — see Output";
    vscode.window.showInformationMessage("Smoke Package Audit · " + status);
  });

  register("restartLsp", async () => {
    if (typeof hooks.restartLsp === "function") {
      await hooks.restartLsp();
      vscode.window.showInformationMessage("Smoke · Language server restarted.");
    }
  });

  register("showOutput", async () => {
    output.show(true);
  });

  register("menu", async () => {
    const actions = [
      { label: "$(play) Run Current File", command: "smoke.runFile" },
      { label: "$(radio-tower) Start Dev Server (Live Reload)", command: "smoke.devServer" },
      { label: "$(terminal) Open Interactive REPL", command: "smoke.openRepl" },
      { label: "$(beaker) Run Tests", command: "smoke.runTests" },
      { label: "$(check-all) Verify Project (Check, Test & Build)", command: "smoke.verify" },
      { label: "$(shield) Audit Package Dependencies", command: "smoke.pkgAudit" },
      { label: "$(wrench) Auto-Fix Current File", command: "smoke.fixFile" },
      { label: "$(add) Generate Module", command: "smoke.generate" },
      { label: "$(folder-opened) New Project", command: "smoke.newProject" },
      { label: "$(pulse) Check Runtimes (Doctor)", command: "smoke.doctor" },
      { label: "$(refresh) Restart Language Server", command: "smoke.restartLsp" },
      { label: "$(output) Show Smoke Output", command: "smoke.showOutput" },
    ];
    const picked = await vscode.window.showQuickPick(actions, {
      title: "Smoke · Quick Actions",
    });
    if (picked) {
      await vscode.commands.executeCommand(picked.command);
    }
  });

  return { output };
}

module.exports = { registerCommands };
