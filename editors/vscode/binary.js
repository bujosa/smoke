// Zero-dependency compiler path & runtime environment resolver for Onza (and Orkalio/Toco/Aether)
// (handles GUI launches on macOS/Linux/Windows where PATH omits ~/.local/bin, ~/.bun/bin, nvm, homebrew).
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

function findNvmNodeBins(homeDir) {
  try {
    const versionsDir = path.join(homeDir, ".nvm", "versions", "node");
    const entries = fs.readdirSync(versionsDir);
    return entries
      .filter((name) => /^v\d+/.test(name))
      .sort((a, b) => {
        const pa = a.slice(1).split(".").map(Number);
        const pb = b.slice(1).split(".").map(Number);
        for (let i = 0; i < 3; i++) {
          if ((pb[i] || 0) !== (pa[i] || 0)) return (pb[i] || 0) - (pa[i] || 0);
        }
        return 0;
      })
      .map((ver) => path.join(versionsDir, ver, "bin"));
  } catch (_) {
    return [];
  }
}

function buildCompilerEnv(baseEnv = process.env, opts = {}) {
  const platform = opts.platform || process.platform;
  const homeDir = opts.homeDir || os.homedir();
  const dirExists =
    opts.dirExists ||
    ((p) => {
      try {
        return fs.statSync(p).isDirectory();
      } catch (_) {
        return false;
      }
    });

  const pathKey =
    Object.keys(baseEnv).find((k) => k.toLowerCase() === "path") || "PATH";
  const existing = (baseEnv[pathKey] || "").split(path.delimiter).filter(Boolean);
  const seen = new Set(existing);

  const extraDirs =
    platform === "win32"
      ? [
          path.join(homeDir, ".local", "bin"),
          path.join(homeDir, ".bun", "bin"),
          path.join(homeDir, ".cargo", "bin"),
        ]
      : [
          path.join(homeDir, ".local", "bin"),
          path.join(homeDir, ".bun", "bin"),
          path.join(homeDir, ".volta", "bin"),
          path.join(homeDir, ".asdf", "shims"),
          path.join(homeDir, ".cargo", "bin"),
          "/opt/homebrew/bin",
          "/usr/local/bin",
          ...findNvmNodeBins(homeDir),
        ];

  const merged = [...existing];
  for (const dir of extraDirs) {
    if (dir && !seen.has(dir) && dirExists(dir)) {
      seen.add(dir);
      merged.push(dir);
    }
  }

  return {
    ...baseEnv,
    [pathKey]: merged.join(path.delimiter),
  };
}

function getConfiguredBinary(vscode) {
  const onzaCfg = vscode.workspace.getConfiguration("onza");
  const onzaInspected = onzaCfg.inspect ? onzaCfg.inspect("binaryPath") : null;
  const cfg = vscode.workspace.getConfiguration("orkalio");
  const orkalioInspected = cfg.inspect ? cfg.inspect("binaryPath") : null;
  const tocoInspected = vscode.workspace.getConfiguration("toco").inspect?.("binaryPath");
  const legacyInspected = vscode.workspace.getConfiguration("aether").inspect?.("binaryPath");

  return (
    onzaInspected?.workspaceFolderValue ||
    onzaInspected?.workspaceValue ||
    onzaInspected?.globalValue ||
    orkalioInspected?.workspaceFolderValue ||
    orkalioInspected?.workspaceValue ||
    orkalioInspected?.globalValue ||
    tocoInspected?.workspaceFolderValue ||
    tocoInspected?.workspaceValue ||
    tocoInspected?.globalValue ||
    legacyInspected?.workspaceFolderValue ||
    legacyInspected?.workspaceValue ||
    legacyInspected?.globalValue ||
    onzaCfg.get("binaryPath", "onza")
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

  const configured = getConfiguredBinary(vscode) || "onza";
  if (!isBareCommand(configured)) {
    if (configured.startsWith("~/")) {
      return path.join(homeDir, configured.slice(2));
    }
    return configured;
  }

  const pathDirs = (env.PATH || "").split(path.delimiter).filter(Boolean);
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

  const candidates = configured === "onza" ? ["onza", "orkalio"] : [configured];
  for (const name of candidates) {
    const fromPath = findInDirs(name, pathDirs, platform, existsFn);
    if (fromPath) return fromPath;
    const fromFallback = findInDirs(name, fallbackDirs, platform, existsFn);
    if (fromFallback) return fromFallback;
  }

  return configured;
}

module.exports = { resolveBinaryPath, getConfiguredBinary, buildCompilerEnv };
