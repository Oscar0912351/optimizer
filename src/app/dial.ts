import type { AccountStatus_Serialize, ItemStatus, MeasureProgress, Plan_Serialize, RunReport_Serialize, Run_Serialize, ScanResult_Serialize } from "../shared/bindings";
import { duration, planName } from "../shared/format";
import { en } from "../shared/i18n/en";
import type { DialModel, Seg } from "../shared/ui/Dial";
import { bucketOf } from "../screens/report/status";
import type { HistoryState, Page, Screen } from "./store";

/** The scan steps, in the order the engine reports them (02 §8). */
export const SCAN_STEPS = Object.keys(en.scan.steps) as (keyof typeof en.scan.steps)[];

const repeat = (seg: Seg, n: number): Seg[] => Array.from({ length: Math.max(0, n) }, () => seg);
const label = (...parts: (string | undefined)[]) => parts.filter(Boolean).join(" ");

/** One segment per change; what is switched off is dark (07b §10.2). */
export function planSegs(plan: Plan_Serialize): Seg[] {
  return plan.items.flatMap((item) => {
    const color: Seg = item.costs.includes("irreversible") || item.costs.includes("security") ? "red" : "ember";
    const total = Math.max(1, item.changes.length);
    const lit = item.selected ? Math.max(1, item.changes.filter((c) => c.selected).length) : 0;
    return [...repeat(color, lit), ...repeat("dim", total - lit)];
  });
}

/** How a change in a run shows on the ring: white while written, green once read back. */
export function statusSeg(status: ItemStatus): Seg {
  switch (status) {
    case "applied":
      return "ok";
    case "writing":
      return "hot";
    case "pending_reboot":
    case "pending_sign_out":
    case "in_progress":
      return "wait";
    case "failed":
    case "failed_not_restored":
    case "reverted":
    case "not_effective":
      return "red";
    default:
      return "dim";
  }
}

/** How a change shows once the run is over: what was undone is dark again. */
export function reportSeg(run: Run_Serialize, item: Run_Serialize["items"][number]): Seg {
  switch (bucketOf(run, item)) {
    case "applied":
      return "ok";
    case "problems":
      return "red";
    case "waiting":
      return "wait";
    default:
      return "dim";
  }
}

function runDial(run: Run_Serialize, statuses?: Record<string, ItemStatus>): DialModel {
  const status = (tweak: string, own: ItemStatus) => statuses?.[tweak] ?? own;
  const verified = run.items.filter((i) => status(i.tweak, i.status) === "applied").length;
  const unit = en.applying.verifiedOf(run.items.length);
  return {
    layout: "side",
    tone: "ember",
    segs: run.items.map((i) => statusSeg(status(i.tweak, i.status))),
    center: { kind: "count", value: String(verified), unit },
    label: label(String(verified), unit),
  };
}

function reportDial(report: RunReport_Serialize): DialModel {
  const run = report.run;
  const segs = run.items.map((i) => reportSeg(run, i));
  const inPlace = segs.filter((s) => s === "ok").length;
  const unit = en.report.inPlaceOf(run.items.length);
  return { layout: "side", tone: "ember", segs, center: { kind: "count", value: String(inPlace), unit }, label: label(String(inPlace), unit) };
}

/** The countdown of a measurement: the outer marks go out one by one, nothing else moves. */
function countdownDial(title: string, progress: MeasureProgress | null, fallback: number | null, span: number): DialModel {
  const remaining = progress?.remaining_s ?? fallback;
  const lit = remaining === null ? 0 : Math.max(0, Math.min(60, Math.round((remaining / span) * 60)));
  const base = { layout: "center", tone: "quiet", ticks: { total: 60, lit } } as const;
  if (progress?.step === "finishing") return { ...base, center: { kind: "count", label: title, value: en.measure.finishing, long: true }, label: label(title, en.measure.finishing) };
  if (remaining === null) return { ...base, center: { kind: "count", label: title, value: en.common.dash, long: true }, label: title };
  if (remaining >= 60) return { ...base, center: { kind: "count", label: title, value: duration(remaining), long: true }, label: label(title, duration(remaining)) };
  const unit = en.measure.seconds(remaining);
  return { ...base, center: { kind: "count", label: title, value: String(remaining), unit }, label: label(title, String(remaining), unit) };
}

const QUIET: DialModel = { layout: "side", tone: "dark", center: { kind: "empty" }, label: en.app.name };

function historyDial(history: HistoryState): DialModel {
  if (history.open) return history.open.report ? reportDial(history.open.report) : QUIET;
  const data = history.data;
  if (!data || history.error) return QUIET;
  if (data.runs.length === 0) {
    return { layout: "center", tone: "dark", center: { kind: "message", title: en.history.emptyTitle, meta: en.history.emptyBody }, label: en.history.emptyTitle };
  }
  const owned = Object.values(data.owned).filter((o) => o !== undefined);
  const undoable = owned.reduce((n, o) => n + o.undoable.length, 0);
  const irreversible = owned.reduce((n, o) => n + o.irreversible.length, 0);
  return {
    layout: "side",
    tone: undoable > 0 ? "ember" : "dark",
    segs: [...repeat("ok", undoable), ...repeat("dim", irreversible)],
    center: { kind: "count", value: String(undoable), unit: en.history.canBeUndone },
    label: label(String(undoable), en.history.canBeUndone),
  };
}

function pcDial(scan: ScanResult_Serialize | null): DialModel {
  if (!scan) {
    return { layout: "center", tone: "dark", center: { kind: "message", title: en.profile.notScanned, meta: en.profile.notScannedBody }, label: en.profile.notScanned };
  }
  const total = SCAN_STEPS.length;
  return {
    layout: "side",
    tone: "ember",
    segs: repeat("ember", total),
    center: { kind: "count", value: String(total), unit: en.scan.read(total) },
    label: label(String(total), en.scan.read(total)),
  };
}

/** Plan 11 §1: where the sign-in stands. Green once Central has answered. */
function accountDial(account: AccountStatus_Serialize): DialModel {
  const t = en.signin;
  switch (account.state) {
    case "guest":
      return { layout: "alert", tone: "ember", full: "ember", center: { kind: "message", icon: "mark", title: t.title, meta: t.meta }, label: t.title };
    case "signing_in":
      return { layout: "alert", tone: "quiet", center: { kind: "message", icon: "spin", title: en.account.signingIn, meta: en.account.signingInBody }, label: en.account.signingIn };
    case "signed_in": {
      const handle = `@${account.handle}`;
      const meta = account.offline ? en.account.offline : en.account.signedInWith;
      return { layout: "alert", tone: "ok", full: "ok", center: { kind: "message", icon: "ok", title: handle, meta }, label: label(handle, meta) };
    }
    case "unavailable":
      return { layout: "alert", tone: "dark", center: { kind: "message", icon: "mark", title: en.account.unavailable }, label: en.account.unavailable };
  }
}

function settingsDial(version: string | null): DialModel {
  const meta = version ? en.settings.versionOf(version) : undefined;
  return { layout: "side", tone: "dark", center: { kind: "message", icon: "mark", title: en.app.shortName, meta }, label: label(en.app.name, meta) };
}

function screenDial(screen: Screen, scanThisPc: () => void, measure: boolean): DialModel {
  switch (screen.name) {
    case "booting":
      return { layout: "center", tone: "dark", center: { kind: "empty" }, label: en.app.name };
    case "blocked":
      return { layout: "alert", tone: "red", full: "red", center: { kind: "message", icon: "stop", title: en.blocked.cannotContinue }, label: en.blocked.cannotContinue };
    case "failed":
      return { layout: "alert", tone: "red", full: "red", center: { kind: "message", icon: "stop", title: en.errors.title }, label: en.errors.title };
    case "recovered":
      return { layout: "alert", tone: "ember", full: "ember", center: { kind: "message", icon: "mark", title: en.recovered.eyebrow }, label: en.recovered.eyebrow };
    case "idle":
      return { layout: "center", tone: "ember", full: "ember", center: { kind: "action", title: en.idle.cta, meta: measure ? en.idle.meta : en.idle.metaQuick, run: scanThisPc }, label: en.idle.cta };
    case "scanning": {
      const total = screen.progress?.total ?? SCAN_STEPS.length;
      const done = screen.progress?.completed ?? 0;
      const segs = Array.from({ length: total }, (_, i): Seg => (i < done ? "ember" : i === done ? "hot" : "dim"));
      return { layout: "side", tone: "ember", segs, center: { kind: "count", value: String(done), unit: en.scan.read(total) }, label: label(String(done), en.scan.read(total)) };
    }
    case "measuring":
      return countdownDial(en.measure.title, screen.progress, 30, 30);
    case "plan_ready": {
      const plan = screen.view === "optimized" ? screen.plans.optimized : screen.plans.all_in;
      const changes = plan.summary.changes;
      return {
        layout: "side",
        tone: changes > 0 ? "ember" : "dark",
        segs: planSegs(plan),
        center: { kind: "count", value: String(changes), unit: en.plans.changes(changes) },
        label: label(planName(screen.view), String(changes), en.plans.changes(changes)),
      };
    }
    case "applying":
      if (!screen.run) {
        return { layout: "side", tone: "ember", center: { kind: "count", value: "0", unit: en.applying.verified }, label: en.applying.title(planName(screen.kind)) };
      }
      return runDial(screen.run, screen.statuses);
    case "waiting":
      return runDial(screen.run);
    case "after": {
      const progress = screen.progress;
      const settling = progress === null || progress.step === "settling";
      const afterRestart = screen.run.confirmed_at !== null;
      const title = !settling ? en.after.title : afterRestart ? en.after.startupTitle : en.after.settlingTitle;
      return countdownDial(title, progress, afterRestart ? null : 10, settling ? (afterRestart ? 300 : 10) : 30);
    }
    case "report":
      return reportDial(screen.report);
  }
}

/**
 * What the dial shows right now (07b §10.2). One function, so the dial can stay
 * mounted while the screens around it change.
 */
export function dialOf(
  state: {
    screen: Screen;
    page: Page;
    history: HistoryState;
    lastScan: ScanResult_Serialize | null;
    account: AccountStatus_Serialize;
    version: string | null;
    /** Whether a scan also measures (plan 11 §3); the start screen says how long it takes. */
    measure: boolean;
  },
  scanThisPc: () => void,
): DialModel {
  if (state.page === "account") return accountDial(state.account);
  if (state.page === "history") return historyDial(state.history);
  if (state.page === "pc") return pcDial(state.lastScan);
  if (state.page === "settings") return settingsDial(state.version);
  return screenDial(state.screen, scanThisPc, state.measure);
}
