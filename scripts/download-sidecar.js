/**
 * LD FDPI — Verify or build the patched SpoofDPI 1.5.3 + TUN sidecar.
 *
 * Usage: npm run setup:sidecar [-- --force]
 *   or:  npm run build:engine
 */
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const BIN_DIR = path.join(ROOT, "src-tauri", "binaries");

const VERSION = "1.5.3";
const SHA256 = "de0bc92c7915891a2c2ef83ca575f8de1d0da08501833eb935ab6f18f02ed781";
const MIN_SIZE = 1_500_000;

const TARGETS = [
  path.join(BIN_DIR, "spoofdpi-x86_64-pc-windows-gnu.exe"),
  path.join(BIN_DIR, "spoofdpi-x86_64-pc-windows-msvc.exe"),
];

const force = process.argv.includes("--force");

function sha256(file) {
  return crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

function isValid(file) {
  try {
    const stat = fs.statSync(file);
    if (!stat.isFile() || stat.size < MIN_SIZE) return false;
    const fd = fs.openSync(file, "r");
    const header = Buffer.alloc(2);
    fs.readSync(fd, header, 0, 2, 0);
    fs.closeSync(fd);
    return header[0] === 0x4d && header[1] === 0x5a && sha256(file) === SHA256;
  } catch {
    return false;
  }
}

if (!force && TARGETS.every(isValid)) {
  console.log("[LD FDPI] Verified SpoofDPI", VERSION, "sidecar is already installed (SHA-256 OK).");
  execFileSync(TARGETS[0], ["-v"], { stdio: "inherit", windowsHide: true });
  process.exit(0);
}

console.log("[LD FDPI] Building SpoofDPI", VERSION, "engine from ./engine-spoofdpi...");
execFileSync(process.execPath, [path.join(__dirname, "build-engine.mjs")], {
  stdio: "inherit",
  cwd: ROOT,
});

if (!TARGETS.every(isValid)) {
  console.error("[LD FDPI] Built sidecar does not match expected SHA-256:", SHA256);
  process.exit(1);
}
console.log("[LD FDPI] Sidecar ready (SHA-256 OK).");
