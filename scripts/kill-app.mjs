// Closes a running OSSI Optimizer before `tauri build` overwrites its exe.
// The app runs elevated, so a normal terminal cannot close it: then we stop
// with a clear message instead of a locked-file error deep in the build.

import { execFileSync } from "node:child_process";

const IMAGE = "ossi-optimizer.exe";

function running() {
  const out = execFileSync("tasklist", ["/FI", `IMAGENAME eq ${IMAGE}`, "/NH"], { encoding: "utf8" });
  return out.toLowerCase().includes(IMAGE);
}

if (process.platform === "win32" && running()) {
  try {
    execFileSync("taskkill", ["/F", "/IM", IMAGE], { stdio: ["ignore", "inherit", "ignore"] });
  } catch {
    // Checked below.
  }
  if (running()) {
    console.error("OSSI Optimizer is running as administrator. Close it, then build again.");
    process.exit(1);
  }
}
