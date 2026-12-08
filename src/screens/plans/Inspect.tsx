import type { PlanItem_Serialize, PlanKind, Skipped, StartupEntry_Serialize } from "../../shared/bindings";
import { planName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { useFlow, type Screen } from "../../app/store";
import { errorText } from "../blocked/Failed";
import { changeCount, costWord, finishNote, isBlockedByTamper, skipHeading } from "./planText";

type PlanScreen = Extract<Screen, { name: "plan_ready" }>;

function startupEntry(item: PlanItem_Serialize, index: number): StartupEntry_Serialize | null {
  const target = item.changes[index]?.target;
  return target?.type === "startup_entry" ? target : null;
}

/** Ids the user has unchecked: whole tweaks, and single startup apps (B27). */
function uncheckedIds(items: PlanItem_Serialize[], catalogRequires: (id: string) => string[]): string[] {
  const unselected = new Set(items.filter((i) => !i.selected).map((i) => i.tweak));
  const ids: string[] = [];
  for (const item of items) {
    const byRequirement = !item.selected && catalogRequires(item.tweak).some((q) => unselected.has(q));
    if (!item.selected && !byRequirement && !item.changes.some((c) => c.id)) ids.push(item.tweak);
    for (const change of item.changes) if (change.id && !change.selected) ids.push(change.id);
  }
  return ids;
}

function Row({ item, plan, saving }: { item: PlanItem_Serialize; plan: PlanKind; saving: boolean }) {
  const setExcluded = useFlow((s) => s.setExcluded);
  const setOverlay = useFlow((s) => s.setOverlay);
  const catalog = useFlow((s) => s.catalog);
  const screen = useFlow((s) => s.screen);
  const cost = costWord(item.costs);
  const title = tweakTitle(item.tweak);
  const entries = item.changes.filter((c) => c.id);
  const items = screen.name === "plan_ready" ? (plan === "optimized" ? screen.plans.optimized : screen.plans.all_in).items : [];
  const requirement = !item.selected
    ? catalog[item.tweak]?.requires.find((q) => items.some((i) => i.tweak === q && !i.selected))
    : undefined;
  const after = item.reboot === "required" ? ` ${en.inspect.afterRestart}` : item.reboot === "sign_out" ? ` ${en.inspect.afterSignOut}` : "";
  const toggleAll = () =>
    entries.length > 0
      ? void setExcluded(
          entries.map((c) => c.id ?? ""),
          item.selected,
        )
      : void setExcluded([item.tweak], item.selected);
  return (
    <>
      <div className={`item${item.selected ? "" : " off"}`}>
        <input
          type="checkbox"
          className="chk"
          checked={item.selected}
          disabled={saving || requirement !== undefined}
          aria-label={title}
          onChange={toggleAll}
        />
        <button className="nm nm-btn" onClick={() => setOverlay({ name: "tweak", tweak: item.tweak, plan })}>
          {title}
        </button>
        <span className="ex">
          {requirement ? en.inspect.requires(tweakTitle(requirement)) : `${en.tweaks[item.tweak]?.body ?? ""}${after}`}
        </span>
        <span className={`c${cost.bad ? " bad" : cost.none ? " mute" : ""}`}>{cost.text}</span>
      </div>
      {entries.map((change) => {
        const index = item.changes.indexOf(change);
        const entry = startupEntry(item, index);
        const id = change.id ?? "";
        return (
          <div className={`item sub${change.selected ? "" : " off"}`} key={id}>
            <input
              type="checkbox"
              className="chk"
              checked={change.selected}
              disabled={saving}
              aria-label={entry?.name ?? id}
              onChange={() => void setExcluded([id], change.selected)}
            />
            <span className="nm">{entry?.name ?? id}</span>
            <span className="ex">{en.inspect.startupPublisher(entry?.publisher ?? null)}</span>
          </div>
        );
      })}
    </>
  );
}

function NotIncluded({ skipped }: { skipped: Skipped[] }) {
  const openExternal = useFlow((s) => s.openExternal);
  if (skipped.length === 0) return null;
  const groups = new Map<string, Skipped[]>();
  for (const s of skipped) groups.set(skipHeading(s.reason), [...(groups.get(skipHeading(s.reason)) ?? []), s]);
  return (
    <>
      <div className="sec">
        {en.inspect.notIncluded} <span className="num">{skipped.length}</span>
      </div>
      <div className="ni">
        {[...groups].map(([heading, list]) => (
          <p key={heading}>
            <b>{heading}</b> ·{" "}
            {list
              .map((s) =>
                typeof s.reason === "object" && s.reason.replaced
                  ? `${tweakTitle(s.tweak)}, ${en.inspect.replacedBy(tweakTitle(s.reason.replaced))}`
                  : isBlockedByTamper(s.reason)
                    ? `${tweakTitle(s.tweak)}: ${en.inspect.tamperBlocked}`
                    : tweakTitle(s.tweak),
              )
              .join(", ")}
            {list.some((s) => isBlockedByTamper(s.reason)) && (
              <>
                {" "}
                <button className="link" onClick={() => void openExternal({ target: "windows_security" })}>
                  {en.inspect.openSecurity}
                </button>
              </>
            )}
          </p>
        ))}
      </div>
    </>
  );
}

/** 07 §5.4, details: one plan, grouped, where the user can only uncheck (04 §2). */
export function Inspect({ screen, kind }: { screen: PlanScreen; kind: PlanKind }) {
  const setPlansView = useFlow((s) => s.setPlansView);
  const setExcluded = useFlow((s) => s.setExcluded);
  const applyPlan = useFlow((s) => s.applyPlan);
  const setOverlay = useFlow((s) => s.setOverlay);
  const catalog = useFlow((s) => s.catalog);
  const plan = kind === "optimized" ? screen.plans.optimized : screen.plans.all_in;
  const performance = plan.items.filter((i) => i.group === "performance");
  const comfort = plan.items.filter((i) => i.group === "comfort");
  const unchecked = uncheckedIds(plan.items, (id) => catalog[id]?.requires ?? []);
  const finish = finishNote(plan);
  const empty = plan.summary.changes === 0 || (kind === "all_in" && screen.plans.all_in_adds_nothing);
  const group = (items: PlanItem_Serialize[]) => en.inspect.groupCount(items.filter((i) => i.selected).length, changeCount(items));

  return (
    <main className="screen screen-enter">
      <div className="insp-h">
        <div>
          <h1 className="disp">{planName(kind)}</h1>
          <p className="num">
            {en.inspect.summary(plan.summary.count, plan.summary.changes)}
            {finish ? ` · ${finish.charAt(0).toLowerCase()}${finish.slice(1)}` : "."} {en.inspect.uncheckHint}
          </p>
        </div>
        <div className="acts">
          <button className="link" onClick={() => setPlansView("plans")}>
            {en.inspect.backToPlans}
          </button>
          <button
            className="btn btn-1 btn-s"
            disabled={empty || screen.saving}
            onClick={() => (kind === "optimized" ? void applyPlan("optimized") : setOverlay({ name: "confirm_all_in" }))}
          >
            {kind === "optimized" ? en.inspect.applyOptimized : en.inspect.reviewAndApply}
          </button>
        </div>
      </div>
      <div className="scroll insp">
        {screen.error && (
          <div className="err-panel" role="alert">
            <b>{en.errors.title}</b>
            <p className="mono">{errorText(screen.error)}</p>
          </div>
        )}
        {unchecked.length > 0 && (
          <p className="excl num">
            {en.inspect.excluded(unchecked.length)}
            <button className="link" disabled={screen.saving} onClick={() => void setExcluded(unchecked, false)}>
              {en.inspect.selectAll}
            </button>
          </p>
        )}
        {plan.items.length === 0 && <p className="ni">{en.inspect.nothing}</p>}
        {performance.length > 0 && (
          <div className="sec">
            {en.plans.performance} <span className="num">{group(performance)}</span>
          </div>
        )}
        {performance.map((item) => (
          <Row key={item.tweak} item={item} plan={kind} saving={screen.saving} />
        ))}
        {comfort.length > 0 && (
          <div className="sec">
            {en.plans.comfort} <span>{en.inspect.comfortNote}</span>
          </div>
        )}
        {comfort.map((item) => (
          <Row key={item.tweak} item={item} plan={kind} saving={screen.saving} />
        ))}
        <NotIncluded skipped={plan.skipped} />
      </div>
    </main>
  );
}
