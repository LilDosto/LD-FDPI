/**
 * Rasterizes public/logo.svg into the 1024x1024 app-icon.png used by `tauri icon`.
 * Run: npm run icon:make
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import sharp from "sharp";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SVG = path.join(ROOT, "public", "logo.svg");
const OUT = path.join(ROOT, "app-icon.png");

if (!fs.existsSync(SVG)) {
  console.error("public/logo.svg bulunamadı.");
  process.exit(1);
}

await sharp(SVG, { density: 300 })
  .resize(1024, 1024, { fit: "cover" })
  .png({ compressionLevel: 9, adaptiveFiltering: true })
  .toFile(OUT);

const meta = await sharp(OUT).metadata();
console.log(`[LD FDPI] app-icon.png üretildi: ${meta.width}x${meta.height}, ${meta.channels} kanal`);
