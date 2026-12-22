/**
 * Single-source-of-truth version checker/syncer.
 *
 * Usage:
 *   node scripts/sync-version.cjs --check      Verify all version references match package.json
 *   node scripts/sync-version.cjs 1.8.15       Sync all version references to 1.8.15
 */
const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const read = (rel) => fs.readFileSync(path.join(ROOT, rel), "utf8");
const write = (rel, text) => fs.writeFileSync(path.join(ROOT, rel), text, "utf8");

const arg = process.argv[2] || "--check";
const pkg = JSON.parse(read("package.json"));

if (arg === "--check") {
  const expected = pkg.version;
  const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
  const cargo = read("src-tauri/Cargo.toml");
  const app = read("src/App.jsx");
  const updatePanel = read("src/components/UpdatePanel.jsx");
  const workflow = read(".github/workflows/release.yml");
  const readme = read("README.md");
  const verify = read("scripts/verify-all.mjs");

  const errors = [];
  if (conf.version !== expected) errors.push(`tauri.conf.json: ${conf.version} != ${expected}`);
  if (!new RegExp(`^version = "${expected.replace(/\./g, "\\.")}"`, "m").test(cargo)) {
    errors.push(`Cargo.toml version != ${expected}`);
  }
  if (!app.includes(`useState("${expected}")`)) {
    errors.push(`src/App.jsx appVersion useState != ${expected}`);
  }
  if (!updatePanel.includes(`appVersion = "${expected}"`)) {
    errors.push(`src/components/UpdatePanel.jsx appVersion != ${expected}`);
  }
  if (!workflow.includes(`default: "${expected}"`)) {
    errors.push(`.github/workflows/release.yml dispatch default != ${expected}`);
  }
  if (!readme.includes(`Version-v${expected}`)) {
    errors.push(`README.md badge != v${expected}`);
  }
  if (!verify.includes(`"19. Sürüm ${expected} tutarlı"`)) {
    errors.push(`scripts/verify-all.mjs Test 19 != ${expected}`);
  }

  if (errors.length > 0) {
    console.error("[sync-version] Uyumsuzluk bulundu:\n - " + errors.join("\n - "));
    process.exit(1);
  }
  console.log(`[sync-version] OK — tüm dosyalar ${expected} sürümünde tutarlı.`);
  process.exit(0);
}

if (!/^\d+\.\d+\.\d+$/.test(arg)) {
  console.error("Kullanım: node scripts/sync-version.cjs [--check | X.Y.Z]");
  process.exit(1);
}

const next = arg;
const prev = pkg.version;
const esc = (s) => s.replace(/\./g, "\\.");

pkg.version = next;
write("package.json", JSON.stringify(pkg, null, 2) + "\n");
write("src-tauri/tauri.conf.json", read("src-tauri/tauri.conf.json").replace(`"${prev}"`, `"${next}"`));
write(
  "src-tauri/Cargo.toml",
  read("src-tauri/Cargo.toml").replace(new RegExp(`^version = "${esc(prev)}"`, "m"), `version = "${next}"`)
);
write("src/App.jsx", read("src/App.jsx").replace(`useState("${prev}")`, `useState("${next}")`));
write(
  "src/components/UpdatePanel.jsx",
  read("src/components/UpdatePanel.jsx").replace(`appVersion = "${prev}"`, `appVersion = "${next}"`)
);
write(
  ".github/workflows/release.yml",
  read(".github/workflows/release.yml").replace(`default: "${prev}"`, `default: "${next}"`)
);
write("README.md", read("README.md").replaceAll(prev, next));
write(
  "scripts/verify-all.mjs",
  read("scripts/verify-all.mjs").replaceAll(prev, next).replaceAll(esc(prev), esc(next))
);
console.log(`[sync-version] ${prev} -> ${next} eşitlendi.`);
