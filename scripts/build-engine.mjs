/**
 * Builds the patched SpoofDPI 1.5.3 + Wintun TUN Go sidecar from `engine-spoofdpi/`
 * and runs its Go test suite (including `internal/nettest/dpisim` hostile DPI tests).
 *
 * Usage: node scripts/build-engine.mjs
 */
import crypto from "node:crypto";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ENGINE_DIR = path.join(ROOT, "engine-spoofdpi");
const BIN_DIR = path.join(ROOT, "src-tauri", "binaries");

const GO_CACHE_ROOT = path.join(
  process.env.LOCALAPPDATA || os.tmpdir(),
  "ld-fdpi-build",
  "go-cache"
);

function goEnv(extraEnv = {}) {
  const base = {
    GOPATH: process.env.GOPATH || path.join(GO_CACHE_ROOT, "gopath"),
    GOMODCACHE: process.env.GOMODCACHE || path.join(GO_CACHE_ROOT, "pkg", "mod"),
    GOCACHE: process.env.GOCACHE || path.join(GO_CACHE_ROOT, "build"),
  };
  return { ...process.env, ...base, ...extraEnv };
}

function run(cmd, args, cwd = ENGINE_DIR, extraEnv = {}) {
  const res = spawnSync(cmd, args, {
    cwd,
    stdio: "inherit",
    env: goEnv(extraEnv),
  });
  return res.status ?? 1;
}

function findGoBinary() {
  const candidates = [
    "go",
    "C:\\Program Files\\Go\\bin\\go.exe",
    process.env.LOCALAPPDATA
      ? path.join(process.env.LOCALAPPDATA, "Programs", "Go", "bin", "go.exe")
      : null,
  ].filter(Boolean);

  for (const candidate of candidates) {
    if (candidate !== "go" && !fs.existsSync(candidate)) continue;
    const probe = spawnSync(candidate, ["version"], { encoding: "utf8" });
    if (probe.status === 0) {
      return { cmd: candidate, version: probe.stdout.trim() };
    }
  }
  return null;
}

const foundGo = findGoBinary();
if (!foundGo) {
  console.error(
    "[LD FDPI] Go toolchain (`go.exe`) bulunamadı. SpoofDPI 1.5.3 + Wintun TUN motorunu derlemek için Go 1.24+ kurun: https://go.dev/dl/"
  );
  process.exit(1);
}
const goCmd = foundGo.cmd;
console.log(`[LD FDPI] ${foundGo.version} (${goCmd})`);

console.log("[LD FDPI] SpoofDPI 1.5.3 + dpisim Go testleri çalıştırılıyor...");
const testStatus = run(goCmd, ["test", "./..."]);
if (testStatus !== 0) {
  process.exit(testStatus);
}

const outGnu = path.join(BIN_DIR, "spoofdpi-x86_64-pc-windows-gnu.exe");
const outMsvc = path.join(BIN_DIR, "spoofdpi-x86_64-pc-windows-msvc.exe");
fs.mkdirSync(BIN_DIR, { recursive: true });

console.log("[LD FDPI] Windows x64 SpoofDPI 1.5.3 ikilisi derleniyor...");
const buildStatus = run(
  goCmd,
  [
    "build",
    "-trimpath",
    "-ldflags=-s -w -X main.version=1.5.3",
    "-o",
    outGnu,
    "./cmd/spoofdpi",
  ],
  ENGINE_DIR,
  { GOOS: "windows", GOARCH: "amd64", CGO_ENABLED: "0" }
);
if (buildStatus !== 0) {
  process.exit(buildStatus);
}

fs.copyFileSync(outGnu, outMsvc);
const hash = crypto.createHash("sha256").update(fs.readFileSync(outGnu)).digest("hex");
console.log(`[LD FDPI] Engine hazır: ${outGnu}`);
console.log(`[LD FDPI] SHA-256: ${hash}`);
console.log("[LD FDPI] Hatırlatma: yeni ikiliyi aktif etmek için src-tauri/src/engine.rs SIDECAR_SHA256 pin'ini güncelleyin.");
