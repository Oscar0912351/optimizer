// Builds the release app and its NSIS installer, and stages the installer as
// release/OSSI-Optimizer-Setup.exe. Building needs no elevation; running and
// installing the app do. Signing and the updater come in phase 11.

import "./kill-app.mjs";

import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const { version } = JSON.parse(readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8"));
const noBundle = process.argv.includes("--no-bundle");
const ASSET = "OSSI-Optimizer-Setup.exe";

console.log(`Building OSSI Optimizer ${version}${noBundle ? " (exe only)" : ""}…`);

// Run tauri.js through node: Windows refuses to spawn .cmd files without a shell.
const tauriCli = join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
const args = [tauriCli, "build", ...(noBundle ? ["--no-bundle"] : [])];
const result = spawnSync(process.execPath, args, { cwd: root, stdio: "inherit" });
if (result.error || result.status !== 0) {
  if (result.error) console.error(`Could not start tauri build: ${result.error.message}`);
  process.exit(result.status ?? 1);
}

const releaseTarget = join(root, "target", "release");
if (noBundle) {
  console.log(`App: ${join(releaseTarget, "ossi-optimizer.exe")}`);
  process.exit(0);
}

const nsisDir = join(releaseTarget, "bundle", "nsis");
const installers = existsSync(nsisDir)
  ? readdirSync(nsisDir)
      .filter((name) => name.endsWith("-setup.exe"))
      .map((name) => ({ name, mtime: statSync(join(nsisDir, name)).mtimeMs }))
      .sort((a, b) => b.mtime - a.mtime)
  : [];
if (installers.length === 0) {
  console.error(`No *-setup.exe in ${nsisDir}`);
  process.exit(1);
}

const releaseDir = join(root, "release");
mkdirSync(releaseDir, { recursive: true });
const staged = join(releaseDir, ASSET);
copyFileSync(join(nsisDir, installers[0].name), staged);

const size = (statSync(staged).size / 1024 / 1024).toFixed(1);
console.log(`Installer: ${staged} (${size} MB)`);
console.log("It is not signed yet, so Windows SmartScreen will warn before it installs.");
