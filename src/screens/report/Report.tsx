import type { Comparison_Serialize, MetricId, RestorePoint_Serialize, RunItem_Serialize, RunReport_Serialize } from "../../shared/bindings";
import { clockTime, known, longDate, metricChange, metricValue, planName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { Arrow } from "../../shared/ui/icons";
import { Dot, Facts, Group, Sheet, Under, type Fact } from "../../shared/ui/parts";
import { reportSeg } from "../../app/dial";
import { useFlow } from "../../app/store";
import { bucketOf, statusText, undoneAs, type Bucket } from "./status";
import { StatusText } from "./StatusText";

type Props = {
  report: RunReport_Serialize;
  /** After a run on the Optimize page, or opened from History. */
  context: "run" | "history";
};

const TABLE: MetricId[] = ["cpu_idle", "dpc", "interrupt", "mem_used", "processes", "services", "boot_total"];
const IDLE_NOTES = new Set(["skipped", "disturbed", "different_power_source", "shortly_after_start", "conditions_unknown"]);
const PENDING = ["pending_reboot", "pending_sign_out", "in_progress"];

function restoreLine(point: RestorePoint_Serialize | null): string | null {
  if (!point) return null;
  switch (point.outcome) {
    case "created":
      return en.report.restore.created(clockTime(point.created_at));
    case "reused":
      return en.report.restore.reused(clockTime(point.created_at));
    case "disabled":
      return en.report.restore.disabled;
    case "failed":
      return en.report.restore.failed(point.code === null ? en.common.dash : `0x${(point.code >>> 0).toString(16).padStart(8, "0")}`);
  }
}

function value(probe: Comparison_Serialize["before"]): number | null {
  return known(probe) ?? null;
}

function Verdict({ c }: { c: Comparison_Serialize }) {
  if (c.note === "same_boot" || c.note === "not_full_boot") return <span>{en.report.notes[c.note]}</span>;
  const change = c.change ?? null;
  switch (c.verdict) {
    case "better":
      return <span className="good">{change !== null ? `${metricChange(c.id, change)} · ` : ""}{en.report.better}</span>;
    case "worse":
      return <span className="bad">{change !== null ? `${metricChange(c.id, change)} · ` : ""}{en.report.worse}</span>;
    case "no_difference":
      return <span>{en.report.noChange}</span>;
    case "unavailable":
      return <span>{en.common.dash}</span>;
  }
}

/** 06 §8: before and after, and the engine's verdict when it gives one. Missing values are `—`. */
function Measured({ report }: { report: RunReport_Serialize }) {
  const { before } = report.run.measurements;
  const rows = report.comparisons?.filter((c) => TABLE.includes(c.id)) ?? [];
  const idleNote = rows.find((c) => c.note && IDLE_NOTES.has(c.note))?.note;
  const rated = rows.some((c) => c.verdict !== "unavailable");
  return (
    <section>
      <Group title={en.report.measured} note={idleNote ? en.report.notes[idleNote] : undefined} />
      {rows.length === 0 ? (
        <p className="note">{before === null || before.status === "skipped" ? en.report.notMeasured : en.report.afterSkipped}</p>
      ) : (
        <table className="mt num">
          <thead>
            <tr>
              <th scope="col">{en.report.metric}</th>
              <th scope="col" className="v">
                {en.report.before}
              </th>
              <th scope="col" className="v">
                {en.report.after}
              </th>
              {rated && (
                <th scope="col" className="d">
                  {en.report.change}
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {rows.map((c) => (
              <tr key={c.id}>
                <th scope="row">{en.report.metrics[c.id]}</th>
                <td className="v was">{metricValue(c.id, value(c.before))}</td>
                <td className="v">{metricValue(c.id, value(c.after))}</td>
                {rated && (
                  <td className="d">
                    <Verdict c={c} />
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function headline(items: RunItem_Serialize[]): string {
  const applied = items.filter((i) => i.status === "applied").length;
  if (items.length === 0) return en.report.nothing;
  return applied === items.length ? en.report.allVerified(applied) : en.report.someVerified(applied, items.length);
}

const BUCKETS: Bucket[] = ["problems", "waiting", "applied", "undone", "skipped"];

function ItemRow({ report, item }: { report: RunReport_Serialize; item: RunItem_Serialize }) {
  const undoTweak = useFlow((s) => s.undoTweak);
  const undoingTweak = useFlow((s) => s.undoingTweak);
  const openExternal = useFlow((s) => s.openExternal);
  const run = report.run;
  const undone = undoneAs(run, item);
  const undoable = report.owned.undoable.includes(item.tweak);
  const irreversible = report.owned.irreversible.includes(item.tweak);
  const status = undone ? (undone === "restored" ? en.status.undone : en.status.undonePending) : statusText(item.status);
  const manual = irreversible ? (item.tweak.startsWith("apps.remove.") ? en.report.reinstall : en.tweaks[item.tweak]?.body) : null;
  const body = item.error ? null : (manual ?? en.tweaks[item.tweak]?.body);
  const tamper = undone !== null && item.tweak === "security.defender-realtime.off";
  return (
    <li className="row">
      <Dot color={reportSeg(run, item)} />
      <span className="t">{tweakTitle(item.tweak)}</span>
      {irreversible && <span className="tag">{en.costs.irreversible}</span>}
      {undoable ? (
        <span className="end swap">
          <StatusText status={item.status} text={status} />
          <button className="mini" disabled={undoingTweak !== null} onClick={() => void undoTweak(run.id, item.tweak, false)}>
            {undoingTweak === item.tweak ? en.report.undoing : en.report.undo}
          </button>
        </span>
      ) : (
        <StatusText status={undone ? "pending" : item.status} text={status} />
      )}
      <span className="b">
        {item.error && <span className="mono">{item.error.message}</span>}
        {body}
        {tamper && (
          <>
            {" "}
            {en.report.tamperReminder}{" "}
            <button className="link" onClick={() => void openExternal({ target: "windows_security" })}>
              {en.inspect.openSecurity}
            </button>
          </>
        )}
      </span>
    </li>
  );
}

/**
 * 07 §5.7, 07b §10.2: the result of a run, also when it is opened from History.
 * The dial shows what is in place now; the sheet has the measurement, then every change.
 */
export function Report({ report, context }: Props) {
  const askUndo = useFlow((s) => s.askUndo);
  const scanThisPc = useFlow((s) => s.scanThisPc);
  const closeHistoryRun = useFlow((s) => s.closeHistoryRun);
  const catalog = useFlow((s) => s.catalog);
  const run = report.run;
  const count = (test: (i: RunItem_Serialize) => boolean) => run.items.filter(test).length;
  const inBucket = (bucket: Bucket) => count((i) => bucketOf(run, i) === bucket);
  const failed = count((i) => i.status === "failed");
  const notEffective = count((i) => i.status === "not_effective");
  const notRestored = count((i) => i.status === "failed_not_restored");
  const pending = count((i) => PENDING.includes(i.status as string));
  const cancelled = count((i) => i.status === "cancelled");
  const skipped = count((i) => typeof i.status === "object");
  const undone = inBucket("undone");
  const reverted = run.items.filter((i) => i.status === "reverted");
  const sentences = [
    headline(run.items),
    failed > 0 ? en.report.failed(failed) : null,
    notEffective > 0 ? en.report.notEffective(notEffective) : null,
    pending > 0 ? en.report.pending(pending) : null,
    cancelled > 0 ? en.report.cancelled(cancelled) : null,
    skipped > 0 ? en.report.skipped(skipped) : null,
    undone > 0 ? en.report.undone(undone) : null,
  ].filter(Boolean);
  const facts: Fact[] = [
    { text: en.report.factVerified(inBucket("applied")), color: "ok" as const },
    ...(undone > 0 ? [{ text: en.report.factUndone(undone) }] : []),
    ...(inBucket("problems") > 0 ? [{ text: en.report.factAttention(inBucket("problems")), color: "red" as const }] : []),
    ...(inBucket("waiting") > 0 ? [{ text: en.report.factWaiting(inBucket("waiting")) }] : []),
  ].slice(0, 3);
  const documented = run.items.some((i) => i.status === "applied" && catalog[i.tweak]?.effect === "documented");
  const restore = restoreLine(run.restore_point);
  const groups = BUCKETS.flatMap((bucket): { key: string; title: string; items: RunItem_Serialize[] }[] => {
    const items = run.items.filter((i) => bucketOf(run, i) === bucket && i.status !== "reverted");
    if (bucket !== "applied") return [{ key: bucket, title: en.report.groups[bucket], items }];
    return [
      { key: "applied", title: en.report.groups.applied, items: items.filter((i) => catalog[i.tweak]?.group !== "comfort") },
      { key: "comfort", title: en.report.groups.comfort, items: items.filter((i) => catalog[i.tweak]?.group === "comfort") },
    ];
  }).filter((g) => g.items.length > 0);

  return (
    <>
      <Under>
        <Facts facts={facts} />
        <div className="acts">
          {report.owned.undoable.length > 0 && (
            <button className="btn glass lg" onClick={() => void askUndo(run.id)}>
              {en.report.undoRun}
            </button>
          )}
          {context === "history" ? (
            <button className="btn glass lg" onClick={closeHistoryRun}>
              {en.report.backToHistory}
            </button>
          ) : (
            <button className="cta" onClick={() => void scanThisPc()}>
              {en.report.scanAgain} <Arrow />
            </button>
          )}
        </div>
      </Under>
      <Sheet title={en.report.when(planName(run.plan), longDate(run.started_at))} sub={sentences.join(" ")}>
        <div className="list">
          {run.state === "interrupted" && (
            <div className="flag info">
              <b>{en.report.interrupted}</b>
              <span>{en.report.interruptedBody}</span>
            </div>
          )}
          {notRestored > 0 && (
            <div className="flag" role="alert">
              <b>{en.report.failedNotRestored(notRestored)}</b>
              <span>{en.report.failedNotRestoredBody}</span>
            </div>
          )}
          {reverted.map((item) => (
            <div className="flag" key={item.tweak}>
              <b>{en.report.revertedFlag(tweakTitle(item.tweak))}</b>
              <span>{en.report.revertedFlagBody}</span>
            </div>
          ))}
          <Measured report={report} />
          {documented && <p className="note">{en.report.documentedNote}</p>}
          {restore && <p className="note num">{restore}</p>}
          {groups.map((group) => (
            <section key={group.key}>
              <Group title={group.title} note={group.items.length} />
              <ul>
                {group.items.map((item) => (
                  <ItemRow key={item.tweak} report={report} item={item} />
                ))}
              </ul>
            </section>
          ))}
        </div>
      </Sheet>
    </>
  );
}
