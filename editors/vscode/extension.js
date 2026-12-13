// Zero-dependency VS Code LSP client for `aether lsp` (no npm install required).
const vscode = require("vscode");
const { spawn } = require("child_process");

class AetherLspClient {
  constructor(binaryPath, workspaceRoot, diagCollection) {
    this.binaryPath = binaryPath;
    this.workspaceRoot = workspaceRoot;
    this.diagCollection = diagCollection;
    this.nextId = 1;
    this.pending = new Map();
    this.buf = Buffer.alloc(0);
    this.proc = null;
  }

  start() {
    this.proc = spawn(this.binaryPath, ["lsp"], {
      cwd: this.workspaceRoot || undefined,
      stdio: ["pipe", "pipe", "ignore"],
    });
    this.proc.stdout.on("data", (chunk) => this.onData(chunk));
    this.proc.stdin.on("error", () => {});
    this.proc.on("error", (err) => {
      this.proc = null;
      for (const { resolve } of this.pending.values()) resolve(null);
      this.pending.clear();
      vscode.window.showErrorMessage(
        `Orkalio LSP failed to start ('${this.binaryPath}'): ${err.message}. Set 'orkalio.binaryPath' in Settings.`
      );
    });
    this.proc.on("exit", () => {
      this.proc = null;
      for (const { resolve } of this.pending.values()) resolve(null);
      this.pending.clear();
    });

    return this.request("initialize", {
      processId: process.pid,
      rootUri: this.workspaceRoot ? vscode.Uri.file(this.workspaceRoot).toString() : null,
      capabilities: {},
    }).then((res) => {
      if (res) this.notify("initialized", {});
    });
  }

  stop() {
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
      const uri = vscode.Uri.parse(msg.params.uri);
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
        vd.source = d.source || "aether";
        return vd;
      });
      this.diagCollection.set(uri, diags);
    }
  }
}

let client = null;

async function activate(context) {
  if (!vscode.workspace.isTrusted) {
    context.subscriptions.push(vscode.workspace.onDidGrantWorkspaceTrust(() => activate(context)));
    return;
  }
  const cfg = vscode.workspace.getConfiguration("orkalio");
  const toco = vscode.workspace.getConfiguration("toco").inspect("binaryPath");
  const legacy = vscode.workspace.getConfiguration("aether").inspect("binaryPath");
  const binaryPath = cfg.inspect("binaryPath")?.globalValue ||
    toco?.globalValue || legacy?.globalValue || cfg.get("binaryPath", "orkalio");
  require("./commands").registerCommands(vscode, context, binaryPath);
  const root = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath || null;
  const diagCollection = vscode.languages.createDiagnosticCollection("aether");
  context.subscriptions.push(diagCollection);

  client = new AetherLspClient(binaryPath, root, diagCollection);
  await client.start();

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

  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((doc) => {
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
    }),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.languageId === "aether") {
        client.notify("textDocument/didChange", {
          textDocument: { uri: e.document.uri.toString(), version: e.document.version },
          contentChanges: [{ text: e.document.getText() }],
        });
      }
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId === "aether") {
        client.notify("textDocument/didClose", {
          textDocument: { uri: doc.uri.toString() },
        });
      }
    }),
    vscode.languages.registerHoverProvider("aether", {
      async provideHover(doc, pos) {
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
            const targetUri = vscode.Uri.parse(uriStr);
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
    })
  );
}

function deactivate() {
  if (client) client.stop();
}

module.exports = { activate, deactivate };
