/**
 * Single-command release builder for LD FDPI v2.0.0 (Pure-Rust GPUI).
 *
 * Steps:
 *  1. Ensure precompiled DXBC shaders exist (`GPUI_SHADERS_DIR`).
 *  2. Verify pinned `spoofdpi-x86_64-pc-windows-gnu.exe` and `wintun.dll`.
 *  3. Run `cargo build --release` in `src-tauri/`.
 *  4. Patch Windows manifest (`requireAdministrator` + icon) via `rcedit`.
 *  5. Compile Tauri-compatible NSIS installer via `makensis.exe`.
 *  6. Sign installer with Minisign (NEVER logs private key or password).
 *  7. Emit `release/SHA256SUMS.txt` and `release/latest.json`.
 */
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { ensureGpuiShaders } from "./ensure-gpui-shaders.mjs";
import { patchManifest } from "./patch-manifest.mjs";
import { ROOT, resolveTargetDir } from "./target-dir.js";

function readCargoVersion() {
  const toml = fs.readFileSync(path.join(ROOT, "src-tauri", "Cargo.toml"), "utf8");
  const m = toml.match(/^version\s*=\s*"([^"]+)"/m);
  if (!m) throw new Error("src-tauri/Cargo.toml içinde version bulunamadı.");
  return m[1];
}

function sha256File(filePath) {
  return crypto.createHash("sha256").update(fs.readFileSync(filePath)).digest("hex");
}

function findMakensis() {
  const candidates = [
    path.join(process.env.LOCALAPPDATA || "", "tauri", "NSIS", "makensis.exe"),
    "C:\\Program Files (x86)\\NSIS\\makensis.exe",
    "C:\\Program Files\\NSIS\\makensis.exe",
  ];
  for (const c of candidates) {
    if (c && fs.existsSync(c)) return c;
  }
  return "makensis.exe";
}

async function main() {
  const version = readCargoVersion();
  const targetDir = resolveTargetDir();
  const shadersDir = ensureGpuiShaders();

  const sidecarPath = path.join(ROOT, "src-tauri", "binaries", "spoofdpi-x86_64-pc-windows-gnu.exe");
  const wintunPath = path.join(ROOT, "src-tauri", "binaries", "wintun.dll");
  const licensesDir = path.join(ROOT, "src-tauri", "licenses");
  const iconPath = path.join(ROOT, "src-tauri", "icons", "icon.ico");
  const nsiScript = path.join(ROOT, "src-tauri", "nsis", "installer-gpui.nsi");

  for (const req of [sidecarPath, wintunPath, licensesDir, iconPath, nsiScript]) {
    if (!fs.existsSync(req)) {
      throw new Error(`Gerekli dosya bulunamadı: ${req}`);
    }
  }

  console.log(`[LD FDPI] Building pure-Rust GPUI release v${version}...`);
  const build = spawnSync("cargo", ["build", "--release"], {
    stdio: "inherit",
    cwd: path.join(ROOT, "src-tauri"),
    env: {
      ...process.env,
      CARGO_TARGET_DIR: targetDir,
      GPUI_SHADERS_DIR: shadersDir,
    },
  });
  if ((build.status ?? 1) !== 0) {
    throw new Error(`cargo build --release başarısız (kod ${build.status})`);
  }

  const exePath = await patchManifest();

  const releaseDir = path.join(ROOT, "release");
  fs.mkdirSync(releaseDir, { recursive: true });
  const setupName = `LD-FDPI_${version}_x64-setup.exe`;
  const setupPath = path.join(releaseDir, setupName);
  const sigPath = `${setupPath}.sig`;

  const makensis = findMakensis();
  console.log(`[LD FDPI] Packaging NSIS installer with ${makensis}...`);
  const nsis = spawnSync(
    makensis,
    [
      `/DVERSION=${version}`,
      `/DOUTFILE=${setupPath}`,
      `/DEXE_PATH=${exePath}`,
      `/DSIDECAR_PATH=${sidecarPath}`,
      `/DWINTUN_PATH=${wintunPath}`,
      `/DLICENSES_DIR=${licensesDir}`,
      `/DICON_PATH=${iconPath}`,
      nsiScript,
    ],
    { stdio: "inherit", cwd: path.join(ROOT, "src-tauri", "nsis") }
  );
  if ((nsis.status ?? 1) !== 0) {
    throw new Error(`makensis başarısız (kod ${nsis.status})`);
  }

  const keyPath = path.join(os.homedir(), ".tauri", "ld-fdpi-updater.key");
  const pwPath = path.join(os.homedir(), ".tauri", "ld-fdpi-updater.password");
  const tauriCli = path.join(ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js");
  let signature = "";
  if (fs.existsSync(keyPath) && fs.existsSync(pwPath) && fs.existsSync(tauriCli)) {
    const password = fs.readFileSync(pwPath, "utf8").trim();
    console.log("[LD FDPI] Signing installer with Minisign...");
    const sign = spawnSync(
      process.execPath,
      [
        tauriCli,
        "signer",
        "sign",
        "-f",
        keyPath,
        "-p",
        password,
        "--app-version",
        version,
        setupPath,
      ],
      { stdio: "inherit" }
    );
    if ((sign.status ?? 1) !== 0 || !fs.existsSync(sigPath)) {
      throw new Error("Minisign imzalama başarısız oldu.");
    }
    signature = fs.readFileSync(sigPath, "utf8").trim();
  } else {
    throw new Error("Minisign imzalama anahtarı/şifresi veya @tauri-apps/cli bulunamadı.");
  }

  const setupSha = sha256File(setupPath);
  const exeSha = sha256File(exePath);
  const checksums = `${setupSha}  ${setupName}\n${exeSha}  ld-fdpi.exe\n`;
  fs.writeFileSync(path.join(releaseDir, "SHA256SUMS.txt"), checksums, "utf8");

  const latest = {
    version,
    notes: `LD FDPI v${version} — Pure-Rust GPUI desktop build (zero WebView2).`,
    pub_date: new Date().toISOString(),
    platforms: {
      "windows-x86_64": {
        signature,
        url: `https://ttmadethat.shop/static/downloads/ld-apps/${setupName}`,
      },
    },
  };
  fs.writeFileSync(
    path.join(releaseDir, "latest.json"),
    `${JSON.stringify(latest, null, 2)}\n`,
    "utf8"
  );

  const mb = (fs.statSync(setupPath).size / (1024 * 1024)).toFixed(2);
  console.log(`[LD FDPI] Release complete: ${setupPath} (${mb} MiB)`);
  console.log(`[LD FDPI] SHA-256: ${setupSha}`);
  console.log(`[LD FDPI] Signature: ${sigPath}`);
}

main().catch((err) => {
  console.error("[LD FDPI]", err.message);
  process.exit(1);
});
