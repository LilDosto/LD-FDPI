/**
 * `npm run check:rust <args>` / `node scripts/cargo.js test --lib` wrapper.
 * Runs Cargo inside src-tauri with a space-free CARGO_TARGET_DIR and
 * precompiled GPUI D3D11 shaders (`GPUI_SHADERS_DIR`).
 *
 * When invoked with `test`, builds test executables with `--no-run`, attaches a
 * side-by-side `.manifest` declaring ComCtl32 v6 (`TaskDialogIndirect`) +
 * `asInvoker`, and then executes `cargo test`.
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { ensureGpuiShaders } from "./ensure-gpui-shaders.mjs";
import { ROOT, resolveTargetDir } from "./target-dir.js";

const cargo = process.env.CARGO || "cargo";
const targetDir = resolveTargetDir();
const shadersDir = ensureGpuiShaders();
const args = process.argv.slice(2);
const env = {
  ...process.env,
  CARGO_TARGET_DIR: targetDir,
  GPUI_SHADERS_DIR: shadersDir,
};

const TEST_MANIFEST = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
</assembly>
`;

function runCargo(cargoArgs) {
  return spawnSync(cargo, cargoArgs, {
    stdio: "inherit",
    cwd: path.join(ROOT, "src-tauri"),
    env,
  });
}

if (args[0] === "test") {
  env.LD_FDPI_NO_ADMIN = "1";
  const debugDir = path.join(targetDir, "debug");
  env.PATH = `${debugDir};${env.PATH || ""}`;

  if (!args.includes("--no-run")) {
    const pre = runCargo([...args, "--no-run"]);
    if ((pre.status ?? 1) !== 0) {
      process.exit(pre.status ?? 1);
    }
  }

  const candidateDirs = [path.join(debugDir, "deps")];
  const buildLdDir = path.join(debugDir, "build", "ld-fdpi");
  if (fs.existsSync(buildLdDir)) {
    for (const entry of fs.readdirSync(buildLdDir)) {
      const outDir = path.join(buildLdDir, entry, "out");
      if (fs.existsSync(outDir)) candidateDirs.push(outDir);
    }
  }
  for (const dir of candidateDirs) {
    if (!fs.existsSync(dir)) continue;
    for (const name of fs.readdirSync(dir)) {
      if (/^(ld_fdpi_lib|ld_fdpi|ld-fdpi)-[0-9a-f]+\.exe$/i.test(name)) {
        const exePath = path.join(dir, name);
        fs.writeFileSync(path.join(dir, `${name}.manifest`), TEST_MANIFEST, "utf8");
        const now = new Date();
        try {
          fs.utimesSync(exePath, now, now);
        } catch {
          /* ignore */
        }
      }
    }
  }
}

const result = runCargo(args);
process.exit(result.status ?? 1);
