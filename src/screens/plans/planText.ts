import type { Cost, Finding_Serialize, PlanItem_Serialize, Plan_Serialize, ScanResult_Serialize, SkipReason } from "../../shared/bindings";
import { known } from "../../shared/format";
import { en } from "../../shared/i18n/en";

/** Selected changes, startup apps counted one by one (04 §9). */
export function changeCount(items: PlanItem_Serialize[]): number {
  return items.filter((i) => i.selected).reduce((n, i) => n + Math.max(1, i.changes.filter((c) => c.selected).length), 0);
}

export function isBlockedByTamper(reason: SkipReason): boolean {
  return typeof reason === "object" && "blocked" in reason && reason.blocked === "tamper_protection";
}

export function finishNote(plan: Plan_Serialize): string | null {
  if (plan.summary.reboot === "required") return en.plans.restartToFinish;
  if (plan.summary.reboot === "sign_out") return en.plans.signOutToFinish;
  return null;
}

const COST_ORDER: Cost[] = ["irreversible", "security", "feature", "power", "stability"];

/** The one cost in words beside a change (07 §1.1); the strongest first. */
export function costWord(costs: Cost[]): { text: string; bad: boolean; none: boolean } {
  const cost = COST_ORDER.find((c) => costs.includes(c));
  return cost ? { text: en.costs[cost], bad: cost === "irreversible", none: false } : { text: en.costs.none, bad: false, none: true };
}

export function findingText(finding: Finding_Serialize, scan: ScanResult_Serialize): string {
  const displayName = (index: number, name?: string | null) => {
    const displays = known(scan.profile.displays) ?? [];
    const display = displays[index];
    return name ?? (display ? known(display.name) : undefined) ?? en.checklist.unnamedDisplay;
  };
  switch (finding.finding) {
    case "refresh_below_max":
      return en.checklist.refreshBelowMax(displayName(finding.display, finding.name), finding.current_hz, finding.max_hz);
    case "display_on_integrated_gpu":
      return en.checklist.displayOnIntegratedGpu(displayName(finding.display, finding.name));
    case "system_disk_is_hdd":
      return en.checklist.systemDiskIsHdd;
    case "single_memory_module":
      return en.checklist.singleMemoryModule;
  }
}

/** The heading a skipped tweak is listed under in "Not included" (04 §2). */
export function skipHeading(reason: SkipReason): string {
  if (reason === "already_set") return en.inspect.alreadySet;
  if (reason === "not_applicable") return en.inspect.notApplicable;
  if ("unknown" in reason) return en.inspect.unknown;
  if ("replaced" in reason) return en.inspect.replaced;
  if ("requires_missing" in reason) return en.inspect.requiresMissing;
  return en.inspect.blocked;
}
