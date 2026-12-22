/**
 * Resolves a space-free Cargo target directory outside OneDrive/Desktop paths.
 *
 * Why this exists: on Windows with the `x86_64-pc-windows-gnu` toolchain,
 * `tauri-winres` → `embed-resource` → GNU `windres` passes the output/include
 * directory to `cc1` without quoting, so paths containing spaces abort the
 * build. Additionally, running Rust build scripts (e.g. `autocfg` in `indexmap`)
 * under synced/sibling workspace folders can fail with `could not execute rustc`.
 *
 * Using `%LOCALAPPDATA%\ld-fdpi-build\target` (unless overridden via
 * `CARGO_TARGET_DIR`) avoids both path-space issues and build-script spawning
 * issues while staying outside the repository directory.
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export function resolveTargetDir() {
  const override = (process.env.CARGO_TARGET_DIR || "").trim();
  let dir = override || path.join(process.env.LOCALAPPDATA || os.tmpdir(), "ld-fdpi-build", "target");
  if (dir.includes(" ")) {
    dir = path.join(os.tmpdir(), "ld-fdpi-build", "target");
  }
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}
