// Builds the release app and its NSIS installer with an embedded build id
// (unix seconds), and stages a consistent release pair in release/:
// OSSI-Optimizer-Setup.exe + latest.json. The installer is signed with the
// ed25519 update key, and the app verifies that signature before it ever
// runs a downloaded file (08 §5.3, §7). Building needs no elevation.

import "./kill-app.mjs";

import { spawnSync } from "node:child_process";
import { createHash, createPrivateKey, sign } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { MANIFEST_HISTORY, pendingPath, readFragments, readHistory } from "./changes.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const { version } = JSON.parse(readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8"));
const noBundle = process.argv.includes("--no-bundle");
const ASSET = "OSSI-Optimizer-Setup.exe";
const REPO = "https://github.com/Oscar0912351/optimizer";

// Read the notes before the long build, so an invalid fragment fails at once.
let fragments;
let history;
try {
  fragments = readFragments();
  history = readHistory();
} catch (err) {
  console.error(`The release notes in changes/ are invalid: ${err.message}`);
  process.exit(1);
}
if (!noBundle && fragments.changes.length === 0) {
  console.warn('Warning: no release notes in changes/ — the update shows nothing under "What\'s new".');
}

// Only the bundled build carries a build id; the exe-only dev build stays a
// dev build with updates off.
const buildId = noBundle ? null : Math.floor(Date.now() / 1000);

console.log(`Building OSSI Optimizer ${version}${noBundle ? " (exe only)" : ` (build ${buildId})`}…`);

// Run tauri.js through node: Windows refuses to spawn .cmd files without a shell.
const tauriCli = join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
const args = [tauriCli, "build", ...(noBundle ? ["--no-bundle"] : [])];
const result = spawnSync(process.execPath, args, {
  cwd: root,
  stdio: "inherit",
  env: { ...process.env, ...(buildId ? { OSSI_OPTIMIZER_BUILD_ID: String(buildId) } : {}) },
});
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

const bytes = readFileSync(staged);
const sha256 = createHash("sha256").update(bytes).digest("hex");

// Sign the installer with the ed25519 private key. Without it new installs
// cannot verify updates; the signature is the real integrity protection
// (sha256 in the same manifest can be recomputed by whoever controls GitHub).
// Missing key: run "node scripts/generate-update-key.mjs" once and keep a
// backup — a lost key cannot be recreated.
const keyPath =
  process.env.OSSI_OPTIMIZER_UPDATE_KEY ?? join(homedir(), ".ossi-optimizer", "update-signing-key.pem");
if (!existsSync(keyPath)) {
  console.error(`The signing key does not exist: ${keyPath}`);
  console.error('Run "node scripts/generate-update-key.mjs" first (once).');
  process.exit(1);
}
const signingKey = createPrivateKey(readFileSync(keyPath, "utf8"));
// The signed message binds the build id to the exe hash — otherwise whoever
// controls the release could serve an old, genuinely signed build as a new
// one (rollback). The format must match signed_message() in update/verify.rs.
const signedMessage = Buffer.from(`ossi-optimizer-update-v1\n${buildId}\n${sha256}\n`, "utf8");
const signature = sign(null, signedMessage, signingKey).toString("base64");

const manifest = {
  version,
  build_id: buildId,
  url: `${REPO}/releases/latest/download/${ASSET}`,
  sha256,
  signature,
  size: bytes.length,
  releases: [
    ...(fragments.changes.length > 0 ? [{ version, build_id: buildId, changes: fragments.changes }] : []),
    ...history.slice(0, MANIFEST_HISTORY),
  ],
};
writeFileSync(join(releaseDir, "latest.json"), JSON.stringify(manifest, null, 2) + "\n");
// Which fragments went in — publish deletes exactly those, and only after publishing.
writeFileSync(
  pendingPath,
  JSON.stringify({ version, buildId, files: fragments.files, changes: fragments.changes }, null, 2) + "\n",
);

console.log(`Release ready in ${releaseDir}`);
console.log(`  ${ASSET} (${(bytes.length / 1024 / 1024).toFixed(1)} MB)`);
console.log(`  latest.json  build_id=${buildId}  sha256=${sha256.slice(0, 12)}…`);
console.log(`  ${fragments.changes.length} release note(s) in "What's new"`);
console.log(`Run "npm run publish" to publish on GitHub.`);
console.log("It is not Authenticode-signed yet, so Windows SmartScreen will warn before it installs.");
