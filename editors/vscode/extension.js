// Zero-dependency VS Code / Cursor LSP client for `onza lsp` (no npm install required).
const vscode = require("vscode");
const fs = require("node:fs");
const { spawn } = require("node:child_process");
const { resolveBinaryPath, buildCompilerEnv } = require("./binary");

function normalizeUriForOpenDocs(uriStr) {
  const parsed = vscode.Uri.parse(uriStr);
  try {
    const targetReal = fs.realpathSync(parsed.fsPath);
    for (const doc of vscode.workspace.textDocuments) {
      if (doc.uri && doc.uri.fsPath) {
        try {
          if (fs.realpathSync(doc.uri.fsPath) === targetReal) {
            return doc.uri;
          }
        } catch (_) {}
      }
    }
  } catch (_) {}
  return parsed;
}

class OnzaLspClient {
  constructor(binaryPath, workspaceRoot, diagCollection, onStateChange) {
    this.binaryPath = binaryPath;
    this.workspaceRoot = workspaceRoot;
    this.diagCollection = diagCollection;
    this.onStateChange = onStateChange || (() => {});
    this.nextId = 1;
    this.pending = new Map();
    this.buf = Buffer.alloc(0);
    this.proc = null;
    this.stopping = false;
  }

  start() {
    this.stopping = false;
    this.onStateChange("starting", this.binaryPath);
    this.proc = spawn(this.binaryPath, ["lsp"], {
      cwd: this.workspaceRoot || undefined,
      env: buildCompilerEnv(),
      stdio: ["pipe", "pipe", "ignore"],
    });
    this.proc.stdout.on("data", (chunk) => this.onData(chunk));
    this.proc.stdin.on("error", () => {});
    this.proc.on("error", (err) => {
      this.proc = null;
      for (const { resolve } of this.pending.values()) resolve(null);
      this.pending.clear();
      this.onStateChange("error", `${this.binaryPath}: ${err.message}`);
      vscode.window.showErrorMessage(
        `Onza LSP failed to start ('${this.binaryPath}'): ${err.message}. Install 'onza' or set 'onza.binaryPath' in Settings.`
      );
    });
    this.proc.on("exit", (code) => {
      this.proc = null;
      for (const { resolve } of this.pending.values()) resolve(null);
      this.pending.clear();
      if (!this.stopping) {
        this.onStateChange("error", `LSP exited with code ${code ?? "unknown"}`);
      }
    });

    return this.request("initialize", {
      processId: process.pid,
      rootUri: this.workspaceRoot ? vscode.Uri.file(this.workspaceRoot).toString() : null,
      capabilities: {},
    }).then((res) => {
      if (res) {
        this.notify("initialized", {});
        this.onStateChange("ready", this.binaryPath);
      }
      return res;
    });
  }

  stop() {
    this.stopping = true;
    if (!this.proc) return;
    try {
      this.notify("exit", {});
      this.proc.kill();
    } catch (_) {}
    this.proc = null;
    for (const { resolve } of this.pending.values()) resolve(null);
    this.pending.clear();
  }

  sendRaw(obj) {
    if (!this.proc || !this.proc.stdin || !this.proc.stdin.writable) return false;
    const body = Buffer.from(JSON.stringify(obj), "utf8");
    const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, "utf8");
    try {
      this.proc.stdin.write(Buffer.concat([header, body]));
      return true;
    } catch (_) {
      return false;
    }
  }

  request(method, params) {
    if (!this.proc || !this.proc.stdin || !this.proc.stdin.writable) {
      return Promise.resolve(null);
    }
    const id = this.nextId++;
    return new Promise((resolve) => {
      this.pending.set(id, { resolve });
      if (!this.sendRaw({ jsonrpc: "2.0", id, method, params })) {
        this.pending.delete(id);
        resolve(null);
      }
    });
  }

  notify(method, params) {
    this.sendRaw({ jsonrpc: "2.0", method, params });
  }

  onData(chunk) {
    this.buf = Buffer.concat([this.buf, chunk]);
    while (true) {
      const sep = this.buf.indexOf("\r\n\r\n");
      if (sep === -1) return;
      const header = this.buf.slice(0, sep).toString("ascii");
      const m = /Content-Length:\s*(\d+)/i.exec(header);
      if (!m) {
        this.buf = this.buf.slice(sep + 4);
        continue;
      }
      const len = Number(m[1]);
      if (this.buf.length < sep + 4 + len) return;
      const payload = this.buf.slice(sep + 4, sep + 4 + len).toString("utf8");
      this.buf = this.buf.slice(sep + 4 + len);
      try {
        this.onMessage(JSON.parse(payload));
      } catch (_) {}
    }
  }

  onMessage(msg) {
    if (msg.id != null && this.pending.has(msg.id)) {
      const { resolve } = this.pending.get(msg.id);
      this.pending.delete(msg.id);
      resolve(msg.result);
      return;
    }
    if (msg.method === "textDocument/publishDiagnostics" && msg.params) {
      const uri = normalizeUriForOpenDocs(msg.params.uri);
      const diags = (msg.params.diagnostics || []).map((d) => {
        const range = new vscode.Range(
          d.range.start.line,
          d.range.start.character,
          d.range.end.line,
          d.range.end.character
        );
        const sev =
          d.severity === 2
            ? vscode.DiagnosticSeverity.Warning
            : vscode.DiagnosticSeverity.Error;
        const vd = new vscode.Diagnostic(range, d.message, sev);
        vd.code = d.code;
        vd.source = d.source || "onza";
        return vd;
      });
      this.diagCollection.set(uri, diags);
    }
  }
}

let client = null;
let activated = false;

async function activate(context) {
  if (!vscode.workspace.isTrusted) {
    context.subscriptions.push(
      vscode.workspace.onDidGrantWorkspaceTrust(() => {
        if (!activated) activate(context);
      })
    );
    return;
  }
  if (activated) return;
  activated = true;

  const root = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath || null;
  let currentBinary = resolveBinaryPath(vscode, root);

  const diagCollection = vscode.languages.createDiagnosticCollection("onza");
  context.subscriptions.push(diagCollection);

  const statusBar = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 100);
  statusBar.command = "onza.menu";
  statusBar.text = "$(sync~spin) Onza";
  statusBar.tooltip = "Starting Onza language server…";
  statusBar.show();
  context.subscriptions.push(statusBar);

  function updateStatus(state, detail) {
    if (state === "starting") {
      statusBar.text = "$(sync~spin) Onza";
      statusBar.tooltip = `Starting Onza LSP (${detail}) — Click for quick actions`;
    } else if (state === "ready") {
      statusBar.text = "$(check) Onza";
      statusBar.tooltip = `Onza LSP active (${detail}) — Click for quick actions`;
    } else {
      statusBar.text = "$(warning) Onza LSP";
      statusBar.tooltip = `Onza LSP offline (${detail}) — Click for quick actions or Restart LSP`;
    }
  }

  function syncOpenDocuments() {
    if (!client) return;
    for (const doc of vscode.workspace.textDocuments) {
      if (doc.languageId === "aether") {
        client.notify("textDocument/didOpen", {
          textDocument: {
            uri: doc.uri.toString(),
            languageId: "aether",
            version: doc.version,
            text: doc.getText(),
          },
        });
      }
    }
  }

  async function startLsp() {
    if (client) {
      client.stop();
      client = null;
    }
    diagCollection.clear();
    currentBinary = resolveBinaryPath(vscode, root);
    client = new OnzaLspClient(currentBinary, root, diagCollection, updateStatus);
    await client.start();
    syncOpenDocuments();
  }

  require("./commands").registerCommands(vscode, context, () => currentBinary, {
    restartLsp: startLsp,
  });

  await startLsp();

  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (
        e.affectsConfiguration("onza.binaryPath") ||
        e.affectsConfiguration("orkalio.binaryPath") ||
        e.affectsConfiguration("toco.binaryPath") ||
        e.affectsConfiguration("aether.binaryPath")
      ) {
        startLsp();
      }
    }),
    vscode.workspace.onDidOpenTextDocument((doc) => {
      if (doc.languageId === "aether" && client) {
        client.notify("textDocument/didOpen", {
          textDocument: {
            uri: doc.uri.toString(),
            languageId: "aether",
            version: doc.version,
            text: doc.getText(),
          },
        });
      }
    }),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.languageId === "aether" && client) {
        client.notify("textDocument/didChange", {
          textDocument: { uri: e.document.uri.toString(), version: e.document.version },
          contentChanges: [{ text: e.document.getText() }],
        });
      }
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId === "aether" && client) {
        client.notify("textDocument/didClose", {
          textDocument: { uri: doc.uri.toString() },
        });
        diagCollection.delete(doc.uri);
      }
    }),
    vscode.languages.registerHoverProvider("aether", {
      async provideHover(doc, pos) {
        if (!client) return null;
        const res = await client.request("textDocument/hover", {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        if (!res || !res.contents) return null;
        return new vscode.Hover(new vscode.MarkdownString(res.contents.value || ""));
      },
    }),
    vscode.languages.registerDefinitionProvider("aether", {
      async provideDefinition(doc, pos) {
        if (!client) return null;
        const res = await client.request("textDocument/definition", {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        if (!res || !res.uri) return null;
        const range = new vscode.Range(
          res.range.start.line,
          res.range.start.character,
          res.range.end.line,
          res.range.end.character
        );
        return new vscode.Location(vscode.Uri.parse(res.uri), range);
      },
    }),
    vscode.languages.registerCodeActionsProvider("aether", {
      async provideCodeActions(doc, range) {
        if (!client) return [];
        const res = await client.request("textDocument/codeAction", {
          textDocument: { uri: doc.uri.toString() },
          range: {
            start: { line: range.start.line, character: range.start.character },
            end: { line: range.end.line, character: range.end.character },
          },
          context: { diagnostics: [] },
        });
        if (!Array.isArray(res)) return [];
        return res.map((a) => {
          const action = new vscode.CodeAction(a.title, vscode.CodeActionKind.QuickFix);
          action.isPreferred = Boolean(a.isPreferred);
          const edit = new vscode.WorkspaceEdit();
          for (const [uriStr, edits] of Object.entries(a.edit?.changes || {})) {
            const targetUri = normalizeUriForOpenDocs(uriStr);
            for (const te of edits) {
              const r = new vscode.Range(
                te.range.start.line,
                te.range.start.character,
                te.range.end.line,
                te.range.end.character
              );
              edit.replace(targetUri, r, te.newText);
            }
          }
          action.edit = edit;
          return action;
        });
      },
    }),
    vscode.languages.registerCompletionItemProvider(
      "aether",
      {
        async provideCompletionItems(doc, pos) {
          if (!client) return [];
          const res = await client.request("textDocument/completion", {
            textDocument: { uri: doc.uri.toString() },
            position: { line: pos.line, character: pos.character },
          });
          if (!Array.isArray(res)) return [];
          const kindMap = {
            2: vscode.CompletionItemKind.Method,
            3: vscode.CompletionItemKind.Function,
            5: vscode.CompletionItemKind.Field,
            7: vscode.CompletionItemKind.Class,
            9: vscode.CompletionItemKind.Module,
            10: vscode.CompletionItemKind.Property,
            13: vscode.CompletionItemKind.Enum,
            14: vscode.CompletionItemKind.Keyword,
            20: vscode.CompletionItemKind.EnumMember,
            23: vscode.CompletionItemKind.Struct,
          };
          return res.map((it) => {
            const ci = new vscode.CompletionItem(
              it.label,
              kindMap[it.kind] ?? vscode.CompletionItemKind.Text
            );
            if (it.detail) ci.detail = it.detail;
            return ci;
          });
        },
      },
      ".",
      "@"
    ),
    vscode.languages.registerDocumentSymbolProvider("aether", {
      async provideDocumentSymbols(doc) {
        if (!client) return [];
        const res = await client.request("textDocument/documentSymbol", {
          textDocument: { uri: doc.uri.toString() },
        });
        if (!Array.isArray(res)) return [];
        const mapKind = (k) => {
          const table = {
            5: vscode.SymbolKind.Class,
            6: vscode.SymbolKind.Method,
            7: vscode.SymbolKind.Property,
            8: vscode.SymbolKind.Field,
            10: vscode.SymbolKind.Enum,
            12: vscode.SymbolKind.Function,
            13: vscode.SymbolKind.Variable,
            14: vscode.SymbolKind.Constant,
            22: vscode.SymbolKind.EnumMember,
            23: vscode.SymbolKind.Struct,
          };
          return table[k] ?? vscode.SymbolKind.Object;
        };
        const toRange = (r) =>
          new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character);
        const convert = (s) => {
          const ds = new vscode.DocumentSymbol(
            s.name,
            s.detail || "",
            mapKind(s.kind),
            toRange(s.range),
            toRange(s.selectionRange)
          );
          ds.children = (s.children || []).map(convert);
          return ds;
        };
        return res.map(convert);
      },
    }),
    vscode.languages.registerDocumentFormattingEditProvider("aether", {
      async provideDocumentFormattingEdits(doc) {
        if (!client) return [];
        const res = await client.request("textDocument/formatting", {
          textDocument: { uri: doc.uri.toString() },
          options: { tabSize: 2, insertSpaces: true },
        });
        if (!Array.isArray(res)) return [];
        return res.map((te) => {
          const r = new vscode.Range(
            te.range.start.line,
            te.range.start.character,
            te.range.end.line,
            te.range.end.character
          );
          return vscode.TextEdit.replace(r, te.newText);
        });
      },
    }),
    vscode.languages.registerReferenceProvider("aether", {
      async provideReferences(doc, pos, ctx) {
        if (!client) return [];
        const res = await client.request("textDocument/references", {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
          context: { includeDeclaration: Boolean(ctx?.includeDeclaration) },
        });
        if (!Array.isArray(res)) return [];
        return res.map((loc) => {
          const r = new vscode.Range(
            loc.range.start.line,
            loc.range.start.character,
            loc.range.end.line,
            loc.range.end.character
          );
          return new vscode.Location(normalizeUriForOpenDocs(loc.uri), r);
        });
      },
    }),
    vscode.languages.registerRenameProvider("aether", {
      async prepareRename(doc, pos) {
        if (!client) return null;
        const res = await client.request("textDocument/prepareRename", {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        if (!res || !res.range) {
          throw new Error("This symbol cannot be renamed.");
        }
        return {
          range: new vscode.Range(
            res.range.start.line,
            res.range.start.character,
            res.range.end.line,
            res.range.end.character
          ),
          placeholder: res.placeholder || "",
        };
      },
      async provideRenameEdits(doc, pos, newName) {
        if (!client) return null;
        const res = await client.request("textDocument/rename", {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
          newName,
        });
        if (!res || !res.changes) return null;
        const edit = new vscode.WorkspaceEdit();
        for (const [uriStr, edits] of Object.entries(res.changes)) {
          const targetUri = normalizeUriForOpenDocs(uriStr);
          for (const te of edits) {
            const r = new vscode.Range(
              te.range.start.line,
              te.range.start.character,
              te.range.end.line,
              te.range.end.character
            );
            edit.replace(targetUri, r, te.newText);
          }
        }
        return edit;
      },
    }),
    vscode.languages.registerInlayHintsProvider("aether", {
      async provideInlayHints(doc, range) {
        if (!client) return [];
        const res = await client.request("textDocument/inlayHint", {
          textDocument: { uri: doc.uri.toString() },
          range: {
            start: { line: range.start.line, character: range.start.character },
            end: { line: range.end.line, character: range.end.character },
          },
        });
        if (!Array.isArray(res)) return [];
        return res.map((h) => {
          const pos = new vscode.Position(h.position.line, h.position.character);
          const hint = new vscode.InlayHint(
            pos,
            String(h.label || ""),
            h.kind === 2 ? vscode.InlayHintKind.Parameter : vscode.InlayHintKind.Type
          );
          hint.paddingLeft = Boolean(h.paddingLeft);
          hint.paddingRight = Boolean(h.paddingRight);
          return hint;
        });
      },
    })
  );
}

function deactivate() {
  activated = false;
  if (client) {
    client.stop();
    client = null;
  }
}

module.exports = { activate, deactivate };
