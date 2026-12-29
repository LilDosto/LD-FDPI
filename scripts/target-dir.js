/**
 * Resolves a space-free Cargo target directory outside OneDrive/Desktop paths.
 *
 * Why this exists: on Windows with the `x86_64-pc-windows-gnu` toolchain,
 * GNU `windres` passes output/include directories without quoting, so paths
 * containing spaces abort the build. Additionally, running Rust build scripts
 * under synced/sibling workspace folders can fail.
 *
 * Using `%LOCALAPPDATA%\ld-fdpi-build\target-gpui` (unless overridden via
 * `CARGO_TARGET_DIR`) avoids both issues and keeps the GPUI incremental cache
 * warm outside the repository directory.
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export function resolveTargetDir() {
  const override = (process.env.CARGO_TARGET_DIR || "").trim();
  let dir =
    override ||
    path.join(process.env.LOCALAPPDATA || os.tmpdir(), "ld-fdpi-build", "target-gpui");
  if (dir.includes(" ")) {
    dir = path.join(os.tmpdir(), "ld-fdpi-build", "target-gpui");
  }
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

export function resolveShadersDir() {
  const override = (process.env.GPUI_SHADERS_DIR || "").trim();
  return (
    override ||
    path.join(process.env.LOCALAPPDATA || os.tmpdir(), "ld-fdpi-build", "gpui-shaders")
  );
}
