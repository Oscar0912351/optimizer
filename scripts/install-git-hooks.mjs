// Installs the prepare-commit-msg hook in this repo (.git/hooks), so the
// commit message automatically becomes the release notes from changes/.
// Never overwrites a hook that is not ours.

import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const MARKER = "ossi-optimizer:commit-msg-from-changes";
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const hooksDir = resolve(
  root,
  execFileSync("git", ["rev-parse", "--git-path", "hooks"], { cwd: root, encoding: "utf8" }).trim(),
);
const hookPath = join(hooksDir, "prepare-commit-msg");

const hook = `#!/bin/sh
# ${MARKER} — installed by scripts/install-git-hooks.mjs
command -v node >/dev/null 2>&1 || exit 0
node "$(git rev-parse --show-toplevel)/scripts/commit-msg-from-changes.mjs" "$@" || true
exit 0
`;

if (existsSync(hookPath) && !readFileSync(hookPath, "utf8").includes(MARKER)) {
  console.error(`Another prepare-commit-msg hook already exists: ${hookPath}`);
  console.error("It was not overwritten. Merge by hand if both should run.");
  process.exit(1);
}
mkdirSync(hooksDir, { recursive: true });
writeFileSync(hookPath, hook);
chmodSync(hookPath, 0o755);
console.log(`Installed: ${hookPath}`);
