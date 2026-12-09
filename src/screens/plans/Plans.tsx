import { useState } from "react";
import type { PlanItem_Serialize, PlanKind, ScanResult_Serialize, Skipped, StartupEntry_Serialize, Warning } from "../../shared/bindings";
import { hardwareLine, planName, windowsName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { Arrow } from "../../shared/ui/icons";
import { Dot, ErrorFlag, Facts, Group, Segmented, Sheet, Switch, Under } from "../../shared/ui/parts";
import { useFlow, type Screen } from "../../app/store";
import { Details } from "./Details";
import { changeCount, costTag, findingText, isBlockedByTamper, isRedCost, planFacts, skipHeading } from "./planText";

type PlanScreen = Extract<Screen, { name: "plan_ready" }>;

const KINDS: { value: PlanKind; label: string }[] = [
  { value: "optimized", label: en.plans.optimized },
  { value: "all_in", label: en.plans.allIn },
];

function warningText(warning: Warning): string {
  return warning.warning === "managed" ? en.warnings.managed : en.warnings.rebootPending;
}

function specLine(scan: ScanResult_Serialize): string {
  const hw = hardwareLine(scan.profile);
  return [hw.cpu, hw.gpu, hw.memory, windowsName(scan.profile.os)].filter(Boolean).join(" · ");
}

/**
 * 07 §5.4, 07b §10.2: the dial shows the chosen plan, one segment per change.
 * Optimized applies in one click, All in asks first (04 §8).
 */
export function Plans({ screen }: { screen: PlanScreen }) {
  const setPlansView = useFlow((s) => s.setPlansView);
  const applyPlan = useFlow((s) => s.applyPlan);
  const setOverlay = useFlow((s) => s.setOverlay);
  const kind = screen.view;
  const plan = kind === "optimized" ? screen.plans.optimized : screen.plans.all_in;
  const empty = plan.summary.changes === 0 || (kind === "all_in" && screen.plans.all_in_adds_nothing);
  return (
    <>
      <Under>
        <Segmented label={en.plans.choose} value={kind} options={KINDS} onChange={setPlansView} />
        <Facts facts={planFacts(plan)} />
        {kind === "optimized" ? (
          <button className="cta" disabled={empty || screen.saving} onClick={() => void applyPlan("optimized")}>
            {empty ? en.plans.alreadyOptimized : en.plans.applyOptimized}
            {!empty && <Arrow />}
          </button>
        ) : (
          <button className="cta" disabled={empty || screen.saving} onClick={() => setOverlay({ name: "confirm_all_in" })}>
            {en.plans.reviewAllIn} <Arrow />
          </button>
        )}
      </Under>
      <p className="spec num">{specLine(screen.scan)}</p>
      <PlanSheet key={kind} screen={screen} kind={kind} />
    </>
  );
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

function PlanSheet({ screen, kind }: { screen: PlanScreen; kind: PlanKind }) {
  const scanThisPc = useFlow((s) => s.scanThisPc);
  const [showSkipped, setShowSkipped] = useState(false);
  const plan = kind === "optimized" ? screen.plans.optimized : screen.plans.all_in;
  const left = plan.skipped.length + screen.plans.checklist.length;
  const say =
    kind === "optimized"
      ? plan.summary.changes === 0
        ? en.plans.alreadyOptimizedBody
        : en.plans.optimizedSay
      : screen.plans.all_in_adds_nothing
        ? en.plans.allInAddsNothing
        : en.plans.allInSay;
  return (
    <Sheet
      title={planName(kind)}
      sub={say}
      busy={screen.saving}
      aside={
        left > 0 && (
          <button className="ghost" aria-pressed={showSkipped} onClick={() => setShowSkipped(!showSkipped)}>
            {showSkipped ? en.plans.showChanges : en.inspect.notIncluded}
            <em className="num">{showSkipped ? plan.summary.changes : left}</em>
          </button>
        )
      }
    >
      <div className="list">
        {screen.error && <ErrorFlag error={screen.error} />}
        {screen.warnings.map((warning) => (
          <p className="flag info" key={warning.warning}>
            <span>{warningText(warning)}</span>
          </p>
        ))}
        {showSkipped ? <NotIncluded skipped={plan.skipped} screen={screen} /> : <Changes screen={screen} kind={kind} />}
      </div>
      <div className="sf num">
        <span>{en.profile.scanned((screen.scan.duration_ms / 1000).toFixed(1))}</span>
        <button className="link" onClick={() => void scanThisPc()}>
          {en.report.scanAgain}
        </button>
      </div>
    </Sheet>
  );
}

/** One plan, grouped, where the user can only switch changes off (04 §2). */
function Changes({ screen, kind }: { screen: PlanScreen; kind: PlanKind }) {
  const setExcluded = useFlow((s) => s.setExcluded);
  const catalog = useFlow((s) => s.catalog);
  const [open, setOpen] = useState<string | null>(null);
  const plan = kind === "optimized" ? screen.plans.optimized : screen.plans.all_in;
  const performance = plan.items.filter((i) => i.group === "performance");
  const comfort = plan.items.filter((i) => i.group === "comfort");
  const unchecked = uncheckedIds(plan.items, (id) => catalog[id]?.requires ?? []);
  const row = (item: PlanItem_Serialize) => (
    <Row key={item.tweak} item={item} items={plan.items} screen={screen} open={open === item.tweak} onToggle={() => setOpen(open === item.tweak ? null : item.tweak)} />
  );
  return (
    <>
      {unchecked.length > 0 && (
        <p className="note num">
          {en.inspect.excluded(unchecked.length)}
          <button className="link" disabled={screen.saving} onClick={() => void setExcluded(unchecked, false)}>
            {en.inspect.selectAll}
          </button>
        </p>
      )}
      {plan.items.length === 0 && <p className="note">{en.inspect.nothing}</p>}
      {performance.length > 0 && <Group title={en.plans.performance} note={changeCount(performance)} />}
      {performance.map(row)}
      {comfort.length > 0 && <Group title={en.plans.comfort} note={`${changeCount(comfort)} · ${en.inspect.comfortNote.toLowerCase()}`} />}
      {comfort.map(row)}
    </>
  );
}

function startupEntry(item: PlanItem_Serialize, index: number): StartupEntry_Serialize | null {
  const target = item.changes[index]?.target;
  return target?.type === "startup_entry" ? target : null;
}

function Row({ item, items, screen, open, onToggle }: { item: PlanItem_Serialize; items: PlanItem_Serialize[]; screen: PlanScreen; open: boolean; onToggle: () => void }) {
  const setExcluded = useFlow((s) => s.setExcluded);
  const catalog = useFlow((s) => s.catalog);
  const title = tweakTitle(item.tweak);
  const red = isRedCost(item.costs);
  const entries = item.changes.filter((c) => c.id);
  const requirement = !item.selected ? catalog[item.tweak]?.requires.find((q) => items.some((i) => i.tweak === q && !i.selected)) : undefined;
  const toggleAll = () =>
    entries.length > 0
      ? void setExcluded(
          entries.map((c) => c.id ?? ""),
          item.selected,
        )
      : void setExcluded([item.tweak], item.selected);
  return (
    <>
      <div className={`row${open ? " open" : ""}${item.selected ? "" : " off"}`}>
        <Dot color={item.selected ? (red ? "red" : "ember") : "dim"} />
        <button className="t" aria-expanded={open} onClick={onToggle}>
          {title}
        </button>
        <span className={red ? "tag red" : "tag"}>{costTag(item.costs, item.reboot)}</span>
        <Switch on={item.selected} label={title} disabled={screen.saving || requirement !== undefined} onChange={toggleAll} />
        <span className="b">{requirement ? en.inspect.requires(tweakTitle(requirement)) : en.tweaks[item.tweak]?.body}</span>
        {open && <Details item={item} profile={screen.scan.profile} />}
      </div>
      {entries.map((change) => {
        const entry = startupEntry(item, item.changes.indexOf(change));
        const id = change.id ?? "";
        const name = entry?.name ?? id;
        return (
          <div className={`row sub one${change.selected ? "" : " off"}`} key={id}>
            <span className="t">{name}</span>
            <span className="tag">{en.inspect.startupPublisher(entry?.publisher ?? null)}</span>
            <Switch on={change.selected} label={name} disabled={screen.saving} onChange={() => void setExcluded([id], change.selected)} />
          </div>
        );
      })}
    </>
  );
}

/** What the plan leaves out and why, and what only the user can do (04 §2, §10). */
function NotIncluded({ skipped, screen }: { skipped: Skipped[]; screen: PlanScreen }) {
  const openExternal = useFlow((s) => s.openExternal);
  const groups = new Map<string, Skipped[]>();
  for (const s of skipped) groups.set(skipHeading(s.reason), [...(groups.get(skipHeading(s.reason)) ?? []), s]);
  const why = (s: Skipped) =>
    typeof s.reason === "object" && s.reason.replaced ? en.inspect.replacedBy(tweakTitle(s.reason.replaced)) : isBlockedByTamper(s.reason) ? en.inspect.tamperBlocked : "";
  return (
    <>
      {[...groups].map(([heading, list]) => (
        <section key={heading}>
          <Group title={heading} note={list.length} />
          {list.map((s) => (
            <div className="row one q" key={s.tweak}>
              <Dot color="dim" />
              <span className="t">{tweakTitle(s.tweak)}</span>
              <span className="tag">{why(s)}</span>
            </div>
          ))}
          {list.some((s) => isBlockedByTamper(s.reason)) && (
            <p className="note">
              {en.plans.tamperLeftOut}
              <button className="link" onClick={() => void openExternal({ target: "windows_security" })}>
                {en.inspect.openSecurity}
              </button>
            </p>
          )}
        </section>
      ))}
      {screen.plans.checklist.length > 0 && (
        <section>
          <Group title={en.plans.doItYourself} note={screen.plans.checklist.length} />
          {screen.plans.checklist.map((finding, index) => (
            <div className="row one text" key={index}>
              <Dot color="dim" />
              <span className="t">{findingText(finding, screen.scan)}</span>
            </div>
          ))}
        </section>
      )}
    </>
  );
}
