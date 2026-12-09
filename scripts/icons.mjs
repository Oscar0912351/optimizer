// Builds the app icons from two sources in src-tauri/icons/: icon.svg, a simplified
// drawing for 16-32 px, and master.png, the full icon for 40 px and up. The glass and
// glow of the full icon blur together at small sizes, so those get the drawing.
// Run after changing either source.

import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const icons = join(root, "src-tauri", "icons");
const tauriCli = join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
const SMALL = [16, 20, 24, 32];
const LARGE = [40, 48, 64, 128, 256];
const ICO = [16, 20, 24, 32, 40, 48, 64, 256];

function render(source, sizes, out) {
  const args = [tauriCli, "icon", source, "--output", out, "--png", sizes.join(",")];
  const result = spawnSync(process.execPath, args, { cwd: root, stdio: "inherit" });
  if (result.error || result.status !== 0) {
    if (result.error) console.error(`Could not start tauri icon: ${result.error.message}`);
    process.exit(result.status ?? 1);
  }
}

// One PNG entry per size; Windows reads PNG entries in .ico files since Vista.
function ico(entries) {
  const header = Buffer.alloc(6 + 16 * entries.length);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(entries.length, 4);
  let offset = header.length;
  entries.forEach(({ size, png }, i) => {
    const at = 6 + 16 * i;
    header.writeUInt8(size % 256, at);
    header.writeUInt8(size % 256, at + 1);
    header.writeUInt16LE(1, at + 4);
    header.writeUInt16LE(32, at + 6);
    header.writeUInt32LE(png.length, at + 8);
    header.writeUInt32LE(offset, at + 12);
    offset += png.length;
  });
  return Buffer.concat([header, ...entries.map((entry) => entry.png)]);
}

const work = mkdtempSync(join(tmpdir(), "ossi-icons-"));
try {
  render(join(icons, "icon.svg"), SMALL, work);
  render(join(icons, "master.png"), LARGE, work);
  const file = (size) => join(work, `${size}x${size}.png`);
  const entries = ICO.map((size) => {
    const png = readFileSync(file(size));
    if (png.readUInt32BE(16) !== size || png.readUInt32BE(20) !== size) {
      throw new Error(`${size}x${size}.png has the wrong size`);
    }
    return { size, png };
  });
  writeFileSync(join(icons, "icon.ico"), ico(entries));
  copyFileSync(file(32), join(icons, "32x32.png"));
  copyFileSync(file(128), join(icons, "128x128.png"));
  copyFileSync(file(256), join(icons, "128x128@2x.png"));
  console.log(`Icons written to ${icons}`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
