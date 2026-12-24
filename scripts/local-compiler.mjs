// Resolve before entering a test workspace, in either a source tree or a kit.
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const root = fileURLToPath(new URL("../", import.meta.url));
export function compilerPath(override) {
  const requested = override || process.env.SMOKE_BIN || process.env.ONZA_BIN || process.env.ORKALIO_BIN;
  if (requested) return resolve(requested);
  const name = process.platform === "win32" ? "smoke.exe" : "smoke";
  const bundled = join(root, "bin", name);
  return existsSync(bundled) ? bundled : join(root, "target", "release", name);
}
