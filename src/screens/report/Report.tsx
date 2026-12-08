import type { Comparison_Serialize, MetricId, RestorePoint_Serialize, RunItem_Serialize, RunReport_Serialize } from "../../shared/bindings";
import { clockTime, known, longDate, metricChange, metricValue, planName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { useFlow, type ReportView } from "../../app/store";
import { bucketOf, statusText, undoneAs, type Bucket } from "./status";
import "./Report.css";

type Props = {
  report: RunReport_Serialize;
  view: ReportView;
  /** After a run on the Optimize tab, or opened from History. */
  context: "run" | "history";
};

const TABLE: MetricId[] = ["cpu_idle", "dpc", "interrupt", "mem_used", "processes", "services", "boot_total"];
const IDLE_NOTES = new Set(["skipped", "disturbed", "different_power_source", "shortly_after_start", "conditions_unknown"]);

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
  if (c.note === "same_boot" || c.note === "not_full_boot") return <span className="mute">{en.report.notes[c.note]}</span>;
  const change = c.change ?? null;
  switch (c.verdict) {
    case "better":
      return <span className="good">{change !== null ? `${metricChange(c.id, change)} · ` : ""}{en.report.better}</span>;
    case "worse":
      return <span className="bad">{change !== null ? `${metricChange(c.id, change)} · ` : ""}{en.report.worse}</span>;
    case "no_difference":
      return <span className="mute">{en.report.noChange}</span>;
    case "unavailable":
      return <span className="mute">{en.common.dash}</span>;
  }
}

function Measured({ report }: { report: RunReport_Serialize }) {
  const { before } = report.run.measurements;
  const rows = report.comparisons?.filter((c) => TABLE.includes(c.id)) ?? [];
  const idleNote = rows.find((c) => c.note && IDLE_NOTES.has(c.note))?.note;
  const rated = rows.some((c) => c.verdict !== "unavailable");
  return (
    <div className="rsec">
      <div className="sec">
        {en.report.measured} {idleNote && <span>{en.report.notes[idleNote]}</span>}
      </div>
      {rows.length === 0 ? (
        <p className="notes">{before === null || before.status === "skipped" ? en.report.notMeasured : en.report.afterSkipped}</p>
      ) : (
        <table className="m num">
          <thead>
            <tr>
              <th scope="col">{en.report.metric}</th>
              <th scope="col">{en.report.before}</th>
              <th scope="col">{en.report.after}</th>
              {rated && <th scope="col">{en.report.change}</th>}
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
    </div>
  );
}

function headline(items: RunItem_Serialize[]): string {
  const applied = items.filter((i) => i.status === "applied").length;
  if (items.length === 0) return en.report.nothing;
  return applied === items.length ? en.report.allVerified(applied) : en.report.someVerified(applied, items.length);
}

function Summary({ report, context }: { report: RunReport_Serialize; context: Props["context"] }) {
  const setReportView = useFlow((s) => s.setReportView);
  const catalog = useFlow((s) => s.catalog);
  const run = report.run;
  const count = (test: (i: RunItem_Serialize) => boolean) => run.items.filter(test).length;
  const reverted = run.items.filter((i) => i.status === "reverted");
  const notRestored = count((i) => i.status === "failed_not_restored");
  const sentences = [
    reverted.length > 0 ? en.report.reverted(reverted.map((i) => tweakTitle(i.tweak)).join(", ")) : null,
    count((i) => i.status === "failed") > 0 ? en.report.failed(count((i) => i.status === "failed")) : null,
    count((i) => i.status === "not_effective") > 0 ? en.report.notEffective(count((i) => i.status === "not_effective")) : null,
    count((i) => ["pending_reboot", "pending_sign_out", "in_progress"].includes(i.status as string)) > 0
      ? en.report.pending(count((i) => ["pending_reboot", "pending_sign_out", "in_progress"].includes(i.status as string)))
      : null,
    count((i) => i.status === "cancelled") > 0 ? en.report.cancelled(count((i) => i.status === "cancelled")) : null,
    count((i) => typeof i.status === "object") > 0 ? en.report.skipped(count((i) => typeof i.status === "object")) : null,
    count((i) => undoneAs(run, i) !== null) > 0 ? en.report.undone(count((i) => undoneAs(run, i) !== null)) : null,
  ].filter(Boolean);
  const documented = run.items.some((i) => i.status === "applied" && catalog[i.tweak]?.effect === "documented");
  const restore = restoreLine(run.restore_point);
  return (
    <main className="screen rep screen-enter">
      <div className="when num">{en.report.when(planName(run.plan), longDate(run.started_at))}</div>
      <h1 className="disp num">{headline(run.items)}</h1>
      <p className="sub num">
        {sentences.join(" ")}{" "}
        {run.items.length > 0 && (
          <button className="link" onClick={() => setReportView("changes")}>
            {en.report.seeChanges}
          </button>
        )}
      </p>
      <div className="scroll rep-body">
      {run.state === "interrupted" && (
        <p className="flag info">
          {en.report.interrupted}
          <small>{en.report.interruptedBody}</small>
        </p>
      )}
      {notRestored > 0 && (
        <p className="flag err" role="alert">
          {en.report.failedNotRestored(notRestored)}
          <small>{en.report.failedNotRestoredBody}</small>
        </p>
      )}
      <Measured report={report} />
      <div className="notes">
        {documented && <p>{en.report.documentedNote}</p>}
        {restore && <p>{restore}</p>}
      </div>
      </div>
      <Foot report={report} context={context} />
    </main>
  );
}

function Foot({ report, context, changes }: { report: RunReport_Serialize; context: Props["context"]; changes?: boolean }) {
  const askUndo = useFlow((s) => s.askUndo);
  const scanThisPc = useFlow((s) => s.scanThisPc);
  const setReportView = useFlow((s) => s.setReportView);
  const closeHistoryRun = useFlow((s) => s.closeHistoryRun);
  return (
    <div className="foot">
      <div className="foot-l">
        {report.owned.undoable.length > 0 && (
          <button className="link" onClick={() => void askUndo(report.run.id)}>
            {en.report.undoRun}
          </button>
        )}
      </div>
      {changes ? (
        <button className="btn btn-2" onClick={() => setReportView("summary")}>
          {en.report.backToReport}
        </button>
      ) : context === "history" ? (
        <button className="btn btn-2" onClick={closeHistoryRun}>
          {en.report.backToHistory}
        </button>
      ) : (
        <button className="btn btn-1" onClick={() => void scanThisPc()}>
          {en.report.scanAgain}
        </button>
      )}
    </div>
  );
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
  const bad = item.status === "failed" || item.status === "failed_not_restored";
  const status = undone ? (undone === "restored" ? en.status.undone : en.status.undonePending) : statusText(item.status);
  const manual = irreversible ? (item.tweak.startsWith("apps.remove.") ? en.report.reinstall : en.tweaks[item.tweak]?.body) : null;
  return (
    <div className="item nochk">
      <span className="nm">{tweakTitle(item.tweak)}</span>
      <span className={`ex${bad ? " bad" : ""}`}>
        {status}
        {item.error && <span className="mono err-code"> · {item.error.message}</span>}
        {manual && ` · ${manual}`}
        {undone && item.tweak === "security.defender-realtime.off" && (
          <>
            {" · "}
            {en.report.tamperReminder}{" "}
            <button className="link" onClick={() => void openExternal({ target: "windows_security" })}>
              {en.inspect.openSecurity}
            </button>
          </>
        )}
      </span>
      <span className={`c${irreversible ? " bad" : ""}`}>
        {undoable ? (
          <button className="link" disabled={undoingTweak !== null} onClick={() => void undoTweak(run.id, item.tweak, false)}>
            {undoingTweak === item.tweak ? en.report.undoing : en.report.undo}
          </button>
        ) : irreversible ? (
          en.costs.irreversible
        ) : null}
      </span>
    </div>
  );
}

function Changes({ report, context }: { report: RunReport_Serialize; context: Props["context"] }) {
  const catalog = useFlow((s) => s.catalog);
  const run = report.run;
  const reverted = run.items.filter((i) => i.status === "reverted");
  const groups = BUCKETS.flatMap((bucket): { key: string; title: string; items: RunItem_Serialize[] }[] => {
    const items = run.items.filter((i) => bucketOf(run, i) === bucket && i.status !== "reverted");
    if (bucket !== "applied") return [{ key: bucket, title: en.report.groups[bucket], items }];
    return [
      { key: "applied", title: en.report.groups.applied, items: items.filter((i) => catalog[i.tweak]?.group !== "comfort") },
      { key: "comfort", title: en.report.groups.comfort, items: items.filter((i) => catalog[i.tweak]?.group === "comfort") },
    ];
  }).filter((g) => g.items.length > 0);
  return (
    <main className="screen rep screen-enter">
      <div className="when num">{en.report.when(planName(run.plan), longDate(run.started_at))}</div>
      <h1 className="disp small">{en.report.changes}</h1>
      {reverted.map((item) => (
        <p className="flag" key={item.tweak}>
          {en.report.revertedFlag(tweakTitle(item.tweak))}
          <small>{en.report.revertedFlagBody}</small>
        </p>
      ))}
      <div className="scroll chg">
        {groups.map((group) => (
          <section key={group.key}>
            <div className="sec">
              {group.title} <span className="num">{group.items.length}</span>
            </div>
            {group.items.map((item) => (
              <ItemRow key={item.tweak} report={report} item={item} />
            ))}
          </section>
        ))}
      </div>
      <Foot report={report} context={context} changes />
    </main>
  );
}

/** 07 §5.7: the result of a run, also when it is opened from History. */
export function Report({ report, view, context }: Props) {
  return view === "changes" ? <Changes report={report} context={context} /> : <Summary report={report} context={context} />;
}
