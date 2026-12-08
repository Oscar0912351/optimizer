import type { Plans_Serialize, ScanResult_Serialize, Warning } from "../../shared/bindings";
import { hardwareLine, windowsName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { useFlow, type Screen } from "../../app/store";
import { Inspect } from "./Inspect";
import { changeCount, findingText, finishNote, isBlockedByTamper } from "./planText";
import "./Plans.css";

type PlanScreen = Extract<Screen, { name: "plan_ready" }>;

function warningText(warning: Warning): string {
  return warning.warning === "managed" ? en.warnings.managed : en.warnings.rebootPending;
}

export function HardwareLine({ scan }: { scan: ScanResult_Serialize }) {
  const setOverlay = useFlow((s) => s.setOverlay);
  const hw = hardwareLine(scan.profile);
  return (
    <div className="hw">
      <span className="mute">{en.plans.thisPc}</span>
      <span>
        {[hw.cpu, hw.gpu].filter(Boolean).map((part) => (
          <b key={part}>{part} · </b>
        ))}
        {hw.memory && <b>{hw.memory}</b>} {hw.memoryKind} · {windowsName(scan.profile.os)}
      </span>
      <button className="link" onClick={() => setOverlay({ name: "profile" })}>
        {en.profile.fullProfile}
      </button>
    </div>
  );
}

/** 07 §5.4: the plans side by side, or one plan to inspect. */
export function Plans({ screen }: { screen: PlanScreen }) {
  if (screen.view !== "plans") return <Inspect screen={screen} kind={screen.view} />;
  return <Overview scan={screen.scan} plans={screen.plans} warnings={screen.warnings} />;
}

/** B34: Optimized and All in side by side. Optimized applies in one click, All in asks first (04 §8). */
function Overview({ scan, plans, warnings }: { scan: ScanResult_Serialize; plans: Plans_Serialize; warnings: Warning[] }) {
  const applyPlan = useFlow((s) => s.applyPlan);
  const setPlansView = useFlow((s) => s.setPlansView);
  const setOverlay = useFlow((s) => s.setOverlay);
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
  const allInEmpty = plans.all_in.summary.changes === 0 || plans.all_in_adds_nothing;

  return (
    <main className="screen plans-screen screen-enter">
      <HardwareLine scan={scan} />
      {warnings.map((warning) => (
        <p className="flag plan-warn" key={warning.warning}>
          {warningText(warning)}
        </p>
      ))}
      <div className="plans">
        <section className="plan" aria-labelledby="plan-opt">
          <div className="plan-h">
            <span id="plan-opt">{en.plans.optimized}</span>
            <span>{en.plans.recommended}</span>
          </div>
          <div className="big disp">
            <span className="n num">{plans.optimized.summary.changes}</span>
            <span className="u">{en.plans.changes(plans.optimized.summary.changes)}</span>
          </div>
          {optimized.length === 0 ? (
            <p className="say">{en.plans.alreadyOptimizedBody}</p>
          ) : (
            <>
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
          {finishNote(plans.optimized) && <p className="note">{finishNote(plans.optimized)}</p>}
          <div className="go">
            <button className="btn btn-1" disabled={optimized.length === 0} onClick={() => void applyPlan("optimized")}>
              {optimized.length === 0 ? en.plans.alreadyOptimized : en.plans.applyOptimized}
            </button>
            <button className="link" onClick={() => setPlansView("optimized")}>
              {en.plans.inspect}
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
            <button className="btn btn-2" disabled={allInEmpty} onClick={() => setOverlay({ name: "confirm_all_in" })}>
              {en.plans.reviewAllIn}
            </button>
            <button className="link" onClick={() => setPlansView("all_in")}>
              {en.plans.inspect}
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
