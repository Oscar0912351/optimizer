// prepare-commit-msg hook (installed with "npm run hooks:install").
// If the commit message is empty, it becomes the release notes of the
// changes/ fragments staged in this commit. A hand-written message always
// stays. The hook must never stop a commit: any failure leaves the message
// untouched.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { parseFragmentText, sortChanges } from "./changes.mjs";

const KIND_HEADING = { new: "New", improved: "Improved", fixed: "Fixed" };
const KIND_ORDER = ["new", "improved", "fixed"];
const SUBJECT_MAX = 72;

function git(args) {
  return execFileSync("git", args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}

function stagedChanges() {
  const files = git(["diff", "--cached", "--name-only", "--diff-filter=AM", "-z", "--", "changes/"])
    .split("\0")
    .filter((path) => /^changes\/[^/]+\.md$/i.test(path) && !/\/readme\.md$/i.test(path));
  return sortChanges(files.map((path) => parseFragmentText(path, git(["show", `:${path}`]))));
}

function renderPlainText(changes) {
  return KIND_ORDER.flatMap((kind) => {
    const items = changes.filter((c) => c.kind === kind);
    return items.length ? [`${KIND_HEADING[kind]}:`, ...items.map((c) => `- ${c.text}`)] : [];
  }).join("\n");
}

function buildMessage(changes) {
  const type = changes.some((c) => c.kind !== "fixed") ? "feat" : "fix";
  const more = changes.length > 1 ? ` (+${changes.length - 1})` : "";
  const prefix = `${type}(optimizer): `;
  let summary = changes[0].text.replace(/\.$/, "");
  const room = SUBJECT_MAX - prefix.length - more.length;
  if (summary.length > room) summary = `${summary.slice(0, room - 1).trimEnd()}…`;
  return `${prefix}${summary}${more}\n\n${renderPlainText(changes)}\n`;
}

function main() {
  const [msgFile, source = ""] = process.argv.slice(2);
  if (!msgFile) return;
  // Merge, squash and --amend/-c already carry a meaningful message.
  if (source !== "" && source !== "message") return;

  const current = readFileSync(msgFile, "utf8");
  const written = current
    .split(/\r?\n/)
    .filter((line) => !line.startsWith("#"))
    .join("\n")
    .trim();
  if (written !== "") return;

  const changes = stagedChanges();
  if (changes.length === 0) return;

  const comments = current.split(/\r?\n/).filter((line) => line.startsWith("#")).join("\n");
  writeFileSync(msgFile, buildMessage(changes) + (comments ? `\n${comments}\n` : ""));
}

try {
  main();
} catch (err) {
  console.error(`[optimizer] Could not write the commit message from changes/: ${err.message}`);
}
