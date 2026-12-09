// Publishes the staged release pair (release/OSSI-Optimizer-Setup.exe +
// release/latest.json) as a new GitHub release. The app looks up latest.json
// through the stable releases/latest/download/ address and compares build_id.
//
// Default: a full release marked "latest", so installs update to it.
// --prerelease: a test build that is NOT marked latest (08 §7.1) — Oscar
// installs those by hand and they never reach users as an update.

import { spawnSync } from "node:child_process";
import { createHash, createPublicKey, verify } from "node:crypto";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { archiveRelease, pendingPath, renderMarkdown } from "./changes.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const releaseDir = join(root, "release");
const manifestPath = join(releaseDir, "latest.json");
const REPO = "https://github.com/Oscar0912351/optimizer";
const prerelease = process.argv.includes("--prerelease");

function fail(msg) {
  console.error(`Error: ${msg}`);
  process.exit(1);
}

if (!existsSync(manifestPath)) {
  fail(`release/latest.json does not exist. Run "npm run build:tauri" first.`);
}
const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
const { version, build_id: buildId, sha256, signature } = manifest;
if (!existsSync(pendingPath)) {
  fail(`release/pending-changes.json does not exist. Run a fresh "npm run build:tauri".`);
}
const pending = JSON.parse(readFileSync(pendingPath, "utf8"));
if (pending.buildId !== buildId) {
  fail(`The release notes belong to another build than latest.json. Run a fresh "npm run build:tauri".`);
}
const stagedExe = join(releaseDir, "OSSI-Optimizer-Setup.exe");
if (!existsSync(stagedExe)) {
  fail(`${stagedExe} does not exist. Run "npm run build:tauri" first.`);
}
if (!signature) {
  fail(
    "latest.json is missing the ed25519 signature. Run a fresh " +
      '"npm run build:tauri" — builds without a signature cannot be verified by installs.',
  );
}

// Verify that the staged exe still matches the manifest — both hash and signature.
const stagedBytes = readFileSync(stagedExe);
const actual = createHash("sha256").update(stagedBytes).digest("hex");
if (actual !== sha256) {
  fail(`SHA-256 of ${stagedExe} does not match latest.json — run "npm run build:tauri" again.`);
}
const pubDerPrefix = Buffer.from("302a300506032b6570032100", "hex");
const pubHex = "f4af1ec8e7a200212e7724b802bbdf0448107a8e735b5a0ce204b4c4fae1a456";
const pubKey = createPublicKey({
  key: Buffer.concat([pubDerPrefix, Buffer.from(pubHex, "hex")]),
  format: "der",
  type: "spki",
});
// The same canonical message format the app verifies against (verify.rs).
const signedMessage = Buffer.from(`ossi-optimizer-update-v1\n${buildId}\n${sha256}\n`, "utf8");
if (!verify(null, signedMessage, pubKey, Buffer.from(signature, "base64"))) {
  fail(
    "The signature in latest.json does not verify against the embedded public key. " +
      "Was the file signed with another key? Run a fresh build.",
  );
}

// Warn if the nsis folder holds a newer build than the staged one.
const nsisDir = join(root, "target", "release", "bundle", "nsis");
if (existsSync(nsisDir)) {
  const newest = readdirSync(nsisDir)
    .filter((name) => name.endsWith("-setup.exe"))
    .map((name) => statSync(join(nsisDir, name)).mtimeMs)
    .sort((a, b) => b - a)[0];
  if (newest && newest > statSync(stagedExe).mtimeMs + 2000) {
    console.warn("Warning: the nsis folder contains a newer build than release/.");
    console.warn('  Run "npm run build:tauri" again if you want to publish that instead.');
  }
}

// gh must be installed and signed in.
const auth = spawnSync("gh", ["auth", "status"], { stdio: "pipe" });
if (auth.error || auth.status !== 0) {
  fail('gh CLI is not installed or not signed in. Run "gh auth login" first.');
}

const tag = `v${version}-b${buildId}`;
const date = new Date(buildId * 1000).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" });
const title = `OSSI Optimizer ${version} (build ${date})`;

console.log(`Publishing ${tag} to ${REPO}${prerelease ? " as a pre-release" : ""}…`);
const args = [
  "release", "create", tag,
  stagedExe,
  manifestPath,
  "--repo", "Oscar0912351/optimizer",
  "--target", "main",
  "--title", title,
  "--notes", [renderMarkdown(pending.changes), `Built ${date}.`].filter(Boolean).join("\n\n"),
  ...(prerelease ? ["--prerelease"] : ["--latest"]),
];
const gh = spawnSync("gh", args, { stdio: "inherit" });
if (gh.status !== 0) {
  console.error("");
  fail("gh release create failed. Are the code changes pushed to main? (The tag target must exist on the remote.)");
}

console.log(`Published: ${REPO}/releases/tag/${tag}`);
if (!prerelease) {
  console.log(`Manifest address: ${REPO}/releases/latest/download/latest.json`);
} else {
  console.log("Pre-release: installs do not update to it (releases/latest is unchanged).");
}

// Only now is the release out — archive the notes and clean up the fragments
// that went in. Fragments added after the build stay for the next release.
try {
  archiveRelease(pending);
  console.log(
    `${pending.files.length} release note(s) archived in changes/released.json and CHANGELOG.md. ` +
      "Remember to commit them.",
  );
} catch (err) {
  console.error(
    `The release is published, but the notes could not be archived: ${err.message}. ` +
      "Clean up changes/ by hand so the notes do not come along again.",
  );
  process.exit(1);
}
