import type { Cost, Finding_Serialize, PlanItem_Serialize, Plan_Serialize, Reboot, ScanResult_Serialize, SkipReason } from "../../shared/bindings";
import { known } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import type { Fact } from "../../shared/ui/parts";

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

/** Costs that are marked red wherever they are shown (07b §10.1). */
export function isRedCost(costs: Cost[]): boolean {
  return costs.includes("irreversible") || costs.includes("security");
}

/** The one cost in words beside a change (07 §1.1), the strongest first, and when it takes effect. */
export function costTag(costs: Cost[], reboot: Reboot): string {
  const cost = COST_ORDER.find((c) => costs.includes(c));
  const when = reboot === "required" ? en.costs.restart : reboot === "sign_out" ? en.costs.signOut : null;
  return [cost ? en.costs[cost] : null, when].filter(Boolean).join(" · ");
}

/** The three facts under the dial: how it finishes, what can be undone, and the strongest cost (07b §10.2). */
export function planFacts(plan: Plan_Serialize): Fact[] {
  const selected = plan.items.filter((i) => i.selected);
  if (selected.length === 0) return [];
  const has = (cost: Cost) => selected.some((i) => i.costs.includes(cost));
  const irreversible = selected.filter((i) => i.costs.includes("irreversible")).length;
  const reboot = plan.summary.reboot;
  const cost: Fact | null = has("security")
    ? { text: en.plans.lowersSecurity, color: "red" }
    : has("feature")
      ? { text: en.plans.costsFeatures, color: "ember" }
      : has("power")
        ? { text: en.plans.usesMorePower, color: "ember" }
        : has("stability")
          ? { text: en.costs.stability, color: "ember" }
          : null;
  return [
    { text: reboot === "required" ? en.plans.restartOnce : reboot === "sign_out" ? en.plans.signOutOnce : en.plans.noRestart },
    irreversible > 0 ? { text: en.plans.cannotUndoCount(irreversible), color: "red" } : { text: en.plans.allUndoable },
    ...(cost ? [cost] : []),
  ];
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
