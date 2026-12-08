import type { Finding_Serialize, PlanItem_Serialize, Plan_Serialize, Plans_Serialize, ScanResult_Serialize, SkipReason } from "../../shared/bindings";
import { hardwareLine, known, windowsName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import "./Plans.css";

type Props = { scan: ScanResult_Serialize; plans: Plans_Serialize };

/** Selected changes, startup apps counted one by one (04 §9). */
function changeCount(items: PlanItem_Serialize[]): number {
  return items.filter((i) => i.selected).reduce((n, i) => n + Math.max(1, i.changes.filter((c) => c.selected).length), 0);
}

function isBlockedByTamper(reason: SkipReason): boolean {
  return typeof reason === "object" && "blocked" in reason && reason.blocked === "tamper_protection";
}

function finishNote(plan: Plan_Serialize): string | null {
  if (plan.summary.reboot === "required") return en.plans.restartToFinish;
  if (plan.summary.reboot === "sign_out") return en.plans.signOutToFinish;
  return null;
}

function findingText(finding: Finding_Serialize, scan: ScanResult_Serialize): string {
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

/** 07 §5.4, B34: Optimized and All in side by side. */
export function Plans({ scan, plans }: Props) {
  const hw = hardwareLine(scan.profile);
  const optimized = plans.optimized.items.filter((i) => i.selected);
  const allIn = plans.all_in.items.filter((i) => i.selected);
  const alreadyRight = plans.optimized.skipped.filter((s) => s.reason === "already_set").length;
  const performance = changeCount(allIn.filter((i) => i.group === "performance"));
  const comfort = changeCount(allIn.filter((i) => i.group === "comfort"));
  const security = allIn.filter((i) => i.costs.includes("security"));
  const irreversible = plans.all_in.summary.irreversible;
  const onlyApps = irreversible.every((id) => id.startsWith("apps.remove."));
  const tamper = plans.all_in.skipped.some((s) => isBlockedByTamper(s.reason));
  const allInNotes = [finishNote(plans.all_in), tamper ? en.plans.tamperLeftOut : null].filter(Boolean).join(" ");

  return (
    <main className="screen plans-screen screen-enter">
      <div className="hw">
        <span className="mute">{en.plans.thisPc}</span>
        <span>
          {[hw.cpu, hw.gpu].filter(Boolean).map((part) => (
            <b key={part}>{part} · </b>
          ))}
          {hw.memory && <b>{hw.memory}</b>} {hw.memoryKind} · {windowsName(scan.profile.os)}
        </span>
      </div>
      <div className="plans">
        <section className="plan" aria-labelledby="plan-opt">
          <div className="plan-h">
            <span id="plan-opt">{en.plans.optimized}</span>
            <span>{en.plans.recommended}</span>
          </div>
          {optimized.length === 0 ? (
            <>
              <div className="big disp">
                <span className="n num">0</span>
                <span className="u">{en.plans.changes(0)}</span>
              </div>
              <p className="say">{en.plans.alreadyOptimizedBody}</p>
            </>
          ) : (
            <>
              <div className="big disp">
                <span className="n num">{plans.optimized.summary.changes}</span>
                <span className="u">{en.plans.changes(plans.optimized.summary.changes)}</span>
              </div>
              <p className="say">{en.plans.optimizedSay}</p>
              <ul className="rows">
                {optimized.map((item) => (
                  <li key={item.tweak}>
                    {tweakTitle(item.tweak)}
                    {item.costs.includes("power") && <span>{en.plans.usesMorePower}</span>}
                  </li>
                ))}
              </ul>
            </>
          )}
          {alreadyRight > 0 && <p className="note num">{en.plans.alreadyRight(alreadyRight)}</p>}
          <div className="go">
            <button className="btn btn-1" disabled>
              {optimized.length === 0 ? en.plans.alreadyOptimized : en.plans.applyOptimized}
            </button>
          </div>
        </section>
        <section className="plan" aria-labelledby="plan-all">
          <div className="plan-h">
            <span id="plan-all">{en.plans.allIn}</span>
            <span>{en.plans.maximum}</span>
          </div>
          <div className="big disp">
            <span className="n num">{plans.all_in.summary.changes}</span>
            <span className="u">{en.plans.changes(plans.all_in.summary.changes)}</span>
          </div>
          <p className="say">{plans.all_in_adds_nothing ? en.plans.allInAddsNothing : en.plans.allInSay}</p>
          <ul className="rows">
            {performance > 0 && (
              <li>
                {en.plans.performance}
                <span className="num">{en.plans.changesCount(performance)}</span>
              </li>
            )}
            {comfort > 0 && (
              <li>
                {en.plans.comfort}
                <span className="num">{en.plans.changesCount(comfort)}</span>
              </li>
            )}
            {security.length > 0 && (
              <li>
                {en.plans.lowersSecurity}
                <span>{security.map((i) => tweakTitle(i.tweak)).join(", ")}</span>
              </li>
            )}
            {irreversible.length > 0 && (
              <li>
                {en.plans.cannotBeUndone}
                <span className="bad num">
                  {onlyApps ? en.plans.appsRemoved(irreversible.length) : en.plans.changesCount(irreversible.length)}
                </span>
              </li>
            )}
          </ul>
          {allInNotes && <p className="note">{allInNotes}</p>}
          <div className="go">
            <button className="btn btn-2" disabled>
              {en.plans.reviewAllIn}
            </button>
          </div>
        </section>
      </div>
      {plans.checklist.map((finding, index) => (
        <div className="manual" key={index}>
          <span className="mute">{en.plans.doItYourself}</span>
          <span>{findingText(finding, scan)}</span>
        </div>
      ))}
    </main>
  );
}
