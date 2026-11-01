/**
 * `npm run check:rust <args>` / `npm run build:rust` wrapper.
 * Runs Cargo inside src-tauri with a space-free CARGO_TARGET_DIR.
 */
import { spawnSync } from "node:child_process";
import path from "node:path";
import { ROOT, resolveTargetDir } from "./target-dir.js";

const cargo = process.env.CARGO || "cargo";
const targetDir = resolveTargetDir();

const result = spawnSync(cargo, process.argv.slice(2), {
  stdio: "inherit",
  cwd: path.join(ROOT, "src-tauri"),
  env: { ...process.env, CARGO_TARGET_DIR: targetDir },
});

process.exit(result.status ?? 1);
