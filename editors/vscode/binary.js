// Zero-dependency compiler path resolver for Orkalio (handles GUI launches on macOS/Linux/Windows).
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

function isBareCommand(cmd) {
  return typeof cmd === "string" && cmd.length > 0 && !cmd.includes("/") && !cmd.includes("\\");
}

function candidateNames(name, platform) {
  if (platform === "win32" && !name.toLowerCase().endsWith(".exe")) {
    return [name + ".exe", name];
  }
  return [name];
}

function isExecutableFile(filePath, existsFn) {
  try {
    return existsFn(filePath);
  } catch (_) {
    return false;
  }
}

function findInDirs(name, dirs, platform, existsFn) {
  const names = candidateNames(name, platform);
  for (const dir of dirs) {
    if (!dir) continue;
    for (const candidate of names) {
      const full = path.join(dir, candidate);
      if (isExecutableFile(full, existsFn)) return full;
    }
  }
  return null;
}

function getConfiguredBinary(vscode) {
  const cfg = vscode.workspace.getConfiguration("orkalio");
  const orkalioInspected = cfg.inspect ? cfg.inspect("binaryPath") : null;
  const tocoInspected = vscode.workspace.getConfiguration("toco").inspect?.("binaryPath");
  const legacyInspected = vscode.workspace.getConfiguration("aether").inspect?.("binaryPath");

  return (
    orkalioInspected?.workspaceFolderValue ||
    orkalioInspected?.workspaceValue ||
    orkalioInspected?.globalValue ||
    tocoInspected?.workspaceFolderValue ||
    tocoInspected?.workspaceValue ||
    tocoInspected?.globalValue ||
    legacyInspected?.workspaceFolderValue ||
    legacyInspected?.workspaceValue ||
    legacyInspected?.globalValue ||
    cfg.get("binaryPath", "orkalio")
  );
}

function resolveBinaryPath(vscode, workspaceRoot, opts = {}) {
  const platform = opts.platform || process.platform;
  const env = opts.env || process.env;
  const homeDir = opts.homeDir || os.homedir();
  const existsFn =
    opts.existsSync ||
    ((p) => {
      try {
        const st = fs.statSync(p);
        return st.isFile();
      } catch (_) {
        return false;
      }
    });

  const configured = getConfiguredBinary(vscode) || "orkalio";
  if (!isBareCommand(configured)) {
    if (configured.startsWith("~/")) {
      return path.join(homeDir, configured.slice(2));
    }
    return configured;
  }

  const pathDirs = (env.PATH || "").split(path.delimiter).filter(Boolean);
  const fromPath = findInDirs(configured, pathDirs, platform, existsFn);
  if (fromPath) return fromPath;

  const fallbackDirs =
    platform === "win32"
      ? [
          path.join(homeDir, ".local", "bin"),
          path.join(homeDir, ".cargo", "bin"),
          workspaceRoot ? path.join(workspaceRoot, "target", "release") : "",
        ]
      : [
          path.join(homeDir, ".local", "bin"),
          "/opt/homebrew/bin",
          "/usr/local/bin",
          path.join(homeDir, ".cargo", "bin"),
          workspaceRoot ? path.join(workspaceRoot, "target", "release") : "",
        ];

  return findInDirs(configured, fallbackDirs, platform, existsFn) || configured;
}

module.exports = { resolveBinaryPath, getConfiguredBinary };
