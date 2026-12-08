import type { ItemStatus, RunItem_Serialize, Run_Serialize, UndoStatus } from "../../shared/bindings";
import { en } from "../../shared/i18n/en";

export function statusText(status: ItemStatus): string {
  if (typeof status === "object") {
    const cause = status.skipped;
    if (cause === "already_set") return en.status.already_set;
    if (typeof cause === "object" && cause.requires_failed) return en.status.requires_failed;
    return en.status.skipped;
  }
  return en.status[status];
}

/** The newest undo of an item that restored it, if any (05 §10). */
export function undoneAs(run: Run_Serialize, item: RunItem_Serialize): UndoStatus | null {
  const record = [...run.undo].reverse().find((r) => r.tweak === item.tweak && (r.status === "restored" || r.status === "restored_pending_reboot"));
  return record?.status ?? null;
}

export type Bucket = "problems" | "waiting" | "applied" | "undone" | "skipped";

/** Where an item is listed in the report: failures and put back first (07 §5.7). */
export function bucketOf(run: Run_Serialize, item: RunItem_Serialize): Bucket {
  if (undoneAs(run, item)) return "undone";
  const s = item.status;
  if (s === "failed" || s === "failed_not_restored" || s === "reverted" || s === "not_effective") return "problems";
  if (s === "pending_reboot" || s === "pending_sign_out" || s === "in_progress") return "waiting";
  if (s === "applied") return "applied";
  return "skipped";
}
