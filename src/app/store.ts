import { create } from "zustand";
import {
  commands,
  type AccountNotice,
  type AccountStatus_Serialize,
  type ApplyProgress,
  type CommandError,
  type External,
  type History_Serialize,
  type ItemStatus,
  type MeasureProgress,
  type Measurement_Serialize,
  type OsInfo,
  type PlanKind,
  type Plans_Serialize,
  type Restart,
  type RunReport_Serialize,
  type RunSummary_Serialize,
  type Run_Serialize,
  type ScanProgress,
  type ScanResult_Serialize,
  type Startup_Serialize,
  type TweakInfo,
  type UndoReport_Serialize,
  type Warning,
} from "../shared/bindings";
import { en, tweakTitle } from "../shared/i18n/en";

/** Start-up states that are a screen of their own (07 §5.1). */
export type Blocking = Extract<
  Startup_Serialize,
  { state: "version_unknown" | "unsupported" | "not_elevated" | "data_folder" | "busy" | "recovery_failed" }
>;

/** The plans side by side, or one plan to inspect (07 §5.4). */
export type PlansView = "plans" | PlanKind;
/** The report's summary, or its list of changes (07 §5.7). */
export type ReportView = "summary" | "changes";

/** The flow (01 §7): one screen per state. */
export type Screen =
  | { name: "booting" }
  | { name: "blocked"; startup: Blocking }
  | { name: "recovered"; os: OsInfo; runs: RunSummary_Serialize[] }
  | { name: "waiting"; os: OsInfo; run: Run_Serialize; checking: boolean; restart: Restart | null; error: CommandError | null }
  | { name: "idle"; os: OsInfo; last: RunSummary_Serialize | null }
  | { name: "scanning"; os: OsInfo; progress: ScanProgress | null }
  | { name: "measuring"; os: OsInfo; scan: ScanResult_Serialize; progress: MeasureProgress | null }
  | {
      name: "plan_ready";
      os: OsInfo;
      scan: ScanResult_Serialize;
      before: Measurement_Serialize | null;
      plans: Plans_Serialize;
      warnings: Warning[];
      view: PlansView;
      saving: boolean;
      error: CommandError | null;
    }
  | { name: "applying"; os: OsInfo; kind: PlanKind; run: Run_Serialize | null; statuses: Record<string, ItemStatus>; stopping: boolean }
  | { name: "after"; os: OsInfo; run: Run_Serialize; progress: MeasureProgress | null }
  | { name: "report"; os: OsInfo; report: RunReport_Serialize; view: ReportView }
  | { name: "failed"; os: OsInfo | null; error: CommandError };

export type Tab = "optimize" | "history";

/** The History tab, beside the flow (07 §5.8). */
export interface HistoryState {
  data: History_Serialize | null;
  error: CommandError | null;
  /** A run opened from the list. `report` is null while it loads. */
  open: { id: string; report: RunReport_Serialize | null; view: ReportView; error: CommandError | null } | null;
}

/** Dialogs and drawers over the screen; Esc closes the ones that may close (07 §6). */
export type Overlay =
  | { name: "profile" }
  | { name: "tweak"; tweak: string; plan: PlanKind }
  | { name: "confirm_all_in" }
  | { name: "confirm_undo"; run: string | null; undoable: string[]; irreversible: number }
  | { name: "undoing" }
  | { name: "undo_result"; result: UndoReport_Serialize; run: string | null; single: string | null }
  | { name: "undo_failed"; error: CommandError };

export interface Toast {
  id: number;
  text: string;
  action?: { label: string; run: () => void };
}

interface Flow {
  screen: Screen;
  tab: Tab;
  history: HistoryState;
  /** What the UI shows about each tweak, from the engine's catalogue. */
  catalog: Record<string, TweakInfo>;
  overlay: Overlay | null;
  /** The tweak whose Undo runs in the report. */
  undoingTweak: string | null;
  toasts: Toast[];
  /** The window asked to close during an apply (05 §7.4). */
  closeRequested: boolean;
  /** Sign-in is identity only (B11); nothing in the flow reads it. */
  account: AccountStatus_Serialize;

  loadAccount: () => Promise<void>;
  onAccountChanged: (status: AccountStatus_Serialize, notice: AccountNotice | null) => void;
  signIn: () => Promise<void>;
  cancelSignIn: () => Promise<void>;
  signOut: () => Promise<void>;
  copySignInLink: () => Promise<void>;

  boot: () => Promise<void>;
  scanThisPc: () => Promise<void>;
  skipMeasurement: () => Promise<void>;
  setPlansView: (view: PlansView) => void;
  setExcluded: (ids: string[], excluded: boolean) => Promise<void>;
  applyPlan: (kind: PlanKind) => Promise<void>;
  stopApply: () => Promise<void>;
  onApplyStarted: (run: Run_Serialize) => void;
  onApplyProgress: (progress: ApplyProgress) => void;
  checkWaiting: () => Promise<void>;
  setReopen: (on: boolean) => Promise<void>;
  restartNow: () => Promise<void>;
  signOutNow: () => Promise<void>;
  backToStart: () => Promise<void>;
  showRecoveredReport: () => Promise<void>;
  /** The report of a run that still waits, e.g. while BitLocker decrypts. */
  showWaitingReport: () => Promise<void>;
  setReportView: (view: ReportView) => void;
  openTab: (tab: Tab) => Promise<void>;
  loadHistory: () => Promise<void>;
  openHistoryRun: (id: string) => Promise<void>;
  closeHistoryRun: () => void;
  askUndo: (run: string | null) => Promise<void>;
  undo: (run: string | null) => Promise<void>;
  undoTweak: (run: string, tweak: string, force: boolean) => Promise<void>;
  keepInPlans: (tweak: string) => Promise<void>;
  openExternal: (target: External) => Promise<void>;
  setOverlay: (overlay: Overlay | null) => void;
  pushToast: (text: string, action?: Toast["action"]) => void;
  dismissToast: (id: number) => void;
  onScanProgress: (progress: ScanProgress) => void;
  onMeasureProgress: (progress: MeasureProgress) => void;
  setCloseRequested: (requested: boolean) => void;
}

/** A rejected command is the engine's `CommandError`; anything else is a broken bridge. */
export function asCommandError(error: unknown): CommandError {
  if (typeof error === "object" && error !== null && "kind" in error) return error as CommandError;
  return { kind: "internal", message: String(error) };
}

function isCancelled(error: unknown): boolean {
  const commandError = asCommandError(error);
  return commandError.kind === "measure" && commandError.error.error === "cancelled";
}

function osOf(screen: Screen): OsInfo | null {
  return "os" in screen ? screen.os : null;
}

const PENDING: ItemStatus[] = ["pending_reboot", "pending_sign_out", "in_progress"];

export function pendingItems(run: Run_Serialize) {
  return run.items.filter((i) => PENDING.includes(i.status));
}

/** The engine also checks; this only decides whether the measuring screen shows (06 §4.2). */
function wantsAfter(run: Run_Serialize): boolean {
  const { before, after } = run.measurements;
  const undone = run.undo.some((r) => r.status === "restored" || r.status === "restored_pending_reboot");
  return before !== null && before.status !== "skipped" && after === null && run.state === "completed" && pendingItems(run).length === 0 && !undone;
}

let toastId = 0;

export const useFlow = create<Flow>((set, get) => {
  const fail = (error: unknown) => {
    const commandError = asCommandError(error);
    console.error("command failed", commandError);
    set({ screen: { name: "failed", os: osOf(get().screen), error: commandError }, overlay: null });
  };

  const fromStartup = (startup: Startup_Serialize): Screen => {
    switch (startup.state) {
      case "ready":
        return { name: "idle", os: startup.os, last: startup.last };
      case "recovered":
        return { name: "recovered", os: startup.os, runs: startup.runs };
      case "waiting":
        return { name: "waiting", os: startup.os, run: startup.run, checking: true, restart: null, error: null };
      default:
        return { name: "blocked", startup };
    }
  };

  const rebuildPlans = async () => {
    const screen = get().screen;
    if (screen.name !== "plan_ready") return;
    const [plans, warnings] = await Promise.all([commands.buildPlans(), commands.planWarnings()]);
    const now = get().screen;
    if (now.name === "plan_ready") set({ screen: { ...now, plans, warnings, saving: false, error: null } });
  };

  /** After apply or confirmation: wait for a restart, measure, or report (07 §5.5–§5.7). */
  const finishRun = async (os: OsInfo, run: Run_Serialize) => {
    if (pendingItems(run).length > 0) {
      set({ screen: { name: "waiting", os, run, checking: false, restart: null, error: null } });
      return;
    }
    if (wantsAfter(run)) set({ screen: { name: "after", os, run, progress: null }, toasts: [] });
    const report = await commands.measureAfter(run.id);
    if (report) set({ screen: { name: "report", os, report, view: "summary" } });
    else set({ screen: fromStartup(await commands.startupCheck()) });
  };

  /** Everything an undo can change on screen is read again from the engine. */
  const refreshAfterUndo = async () => {
    const { screen, history } = get();
    if (screen.name === "report") {
      const report = await commands.report(screen.report.run.id);
      const now = get().screen;
      if (report && now.name === "report") set({ screen: { ...now, report } });
    }
    if (screen.name === "plan_ready") await rebuildPlans();
    if (screen.name === "waiting") set({ screen: fromStartup(await commands.startupCheck()) });
    if (history.data || history.open) {
      const data = await commands.history();
      const open = get().history.open;
      const report = open ? await commands.report(open.id) : null;
      set({ history: { data, error: null, open: open && { ...open, report, error: null } } });
    }
  };

  const undoFinished = async (result: UndoReport_Serialize, run: string | null, single: string | null) => {
    await refreshAfterUndo();
    const restored = single !== null && result.items.some((i) => i.tweak === single && i.status === "restored");
    if (restored && result.reboot === "none" && single) {
      set({ overlay: null });
      get().pushToast(en.toast.restored(tweakTitle(single)), {
        label: en.toast.keep,
        run: () => void get().keepInPlans(single),
      });
      return;
    }
    set({ overlay: { name: "undo_result", result, run, single } });
  };

  return {
    screen: { name: "booting" },
    tab: "optimize",
    history: { data: null, error: null, open: null },
    catalog: {},
    overlay: null,
    undoingTweak: null,
    toasts: [],
    closeRequested: false,
    account: { state: "guest" },

    loadAccount: async () => {
      try {
        set({ account: await commands.accountStatus() });
      } catch (error) {
        console.error("account status failed", asCommandError(error));
      }
    },

    onAccountChanged: (status, notice) => {
      set({ account: status });
      if (notice === "sign_in_failed") get().pushToast(en.account.signInFailed);
      if (notice === "signed_out") get().pushToast(en.account.signedOut);
      if (notice === "signed_out_offline") get().pushToast(en.account.signedOutOffline);
    },

    signIn: async () => {
      try {
        set({ account: await commands.signIn() });
      } catch (error) {
        console.error("sign-in failed", asCommandError(error));
        get().pushToast(en.account.signInFailed);
      }
    },

    cancelSignIn: async () => {
      await commands.cancelSignIn().catch((error: unknown) => console.error("cancel sign-in failed", error));
    },

    signOut: async () => {
      try {
        set({ account: await commands.signOut() });
      } catch (error) {
        console.error("sign-out failed", asCommandError(error));
      }
    },

    copySignInLink: async () => {
      try {
        await commands.copySignInLink();
        get().pushToast(en.account.linkCopied);
      } catch (error) {
        console.error("copying the sign-in link failed", asCommandError(error));
      }
    },

    boot: async () => {
      set({ screen: { name: "booting" }, overlay: null, tab: "optimize" });
      try {
        await commands.launchRun();
        const [startup, info] = await Promise.all([commands.startupCheck(), commands.catalogInfo()]);
        const screen = fromStartup(startup);
        set({ screen, catalog: Object.fromEntries(info.map((t) => [t.id, t])) });
        if (screen.name === "waiting") await get().checkWaiting();
      } catch (error) {
        fail(error);
      }
    },

    scanThisPc: async () => {
      const os = osOf(get().screen);
      if (!os) return;
      set({ screen: { name: "scanning", os, progress: null }, tab: "optimize", overlay: null, toasts: [] });
      try {
        const scan = await commands.scan();
        set({ screen: { name: "measuring", os, scan, progress: null } });
        let before: Measurement_Serialize | null = null;
        try {
          before = await commands.measure("before");
        } catch (error) {
          if (!isCancelled(error)) throw error;
        }
        const [plans, warnings] = await Promise.all([commands.buildPlans(), commands.planWarnings()]);
        set({ screen: { name: "plan_ready", os, scan, before, plans, warnings, view: "plans", saving: false, error: null } });
      } catch (error) {
        fail(error);
      }
    },

    skipMeasurement: async () => {
      try {
        await commands.cancelMeasure();
      } catch (error) {
        fail(error);
      }
    },

    setPlansView: (view) => {
      const screen = get().screen;
      if (screen.name === "plan_ready") set({ screen: { ...screen, view } });
    },

    setExcluded: async (ids, excluded) => {
      const screen = get().screen;
      if (screen.name !== "plan_ready" || screen.saving) return;
      set({ screen: { ...screen, saving: true, error: null } });
      try {
        for (const id of ids) await commands.setExcluded(id, excluded);
        await rebuildPlans();
      } catch (error) {
        const now = get().screen;
        if (now.name === "plan_ready") set({ screen: { ...now, saving: false, error: asCommandError(error) } });
      }
    },

    applyPlan: async (kind) => {
      const screen = get().screen;
      if (screen.name !== "plan_ready") return;
      const os = screen.os;
      set({ screen: { name: "applying", os, kind, run: null, statuses: {}, stopping: false }, overlay: null, toasts: [] });
      try {
        const run = await commands.apply(kind, []);
        await finishRun(os, run);
      } catch (error) {
        fail(error);
      }
    },

    stopApply: async () => {
      const screen = get().screen;
      if (screen.name !== "applying") return;
      set({ screen: { ...screen, stopping: true } });
      try {
        await commands.cancelApply();
      } catch (error) {
        fail(error);
      }
    },

    onApplyStarted: (run) => {
      const screen = get().screen;
      if (screen.name === "applying") set({ screen: { ...screen, run } });
    },

    onApplyProgress: (progress) => {
      const screen = get().screen;
      if (screen.name === "applying") set({ screen: { ...screen, statuses: { ...screen.statuses, [progress.tweak]: progress.status } } });
    },

    checkWaiting: async () => {
      const screen = get().screen;
      if (screen.name !== "waiting") return;
      set({ screen: { ...screen, checking: true, error: null } });
      try {
        const confirmation = await commands.confirmRun(screen.run.id);
        if (pendingItems(confirmation.run).length === 0) {
          await finishRun(screen.os, confirmation.run);
          return;
        }
        set({ screen: { ...screen, run: confirmation.run, restart: confirmation.restart, checking: false, error: null } });
      } catch (error) {
        set({ screen: { ...screen, checking: false, error: asCommandError(error) } });
      }
    },

    setReopen: async (on) => {
      const screen = get().screen;
      if (screen.name !== "waiting") return;
      try {
        const reopen = await commands.setReopenAfterRestart(screen.run.id, on);
        const now = get().screen;
        if (now.name === "waiting") set({ screen: { ...now, run: { ...now.run, reopen }, error: null } });
      } catch (error) {
        const now = get().screen;
        if (now.name === "waiting") set({ screen: { ...now, error: asCommandError(error) } });
      }
    },

    restartNow: async () => {
      try {
        await commands.restartNow();
      } catch (error) {
        const screen = get().screen;
        if (screen.name === "waiting") set({ screen: { ...screen, error: asCommandError(error) } });
        else set({ overlay: { name: "undo_failed", error: asCommandError(error) } });
      }
    },

    signOutNow: async () => {
      try {
        await commands.signOutNow();
      } catch (error) {
        const screen = get().screen;
        if (screen.name === "waiting") set({ screen: { ...screen, error: asCommandError(error) } });
        else set({ overlay: { name: "undo_failed", error: asCommandError(error) } });
      }
    },

    backToStart: async () => {
      try {
        set({ screen: fromStartup(await commands.startupCheck()), tab: "optimize", overlay: null });
      } catch (error) {
        fail(error);
      }
    },

    showRecoveredReport: async () => {
      const screen = get().screen;
      if (screen.name !== "recovered" || !screen.runs[0]) return;
      try {
        const report = await commands.report(screen.runs[0].id);
        if (report) set({ screen: { name: "report", os: screen.os, report, view: "summary" } });
        else await get().backToStart();
      } catch (error) {
        fail(error);
      }
    },

    showWaitingReport: async () => {
      const screen = get().screen;
      if (screen.name !== "waiting") return;
      try {
        const report = await commands.report(screen.run.id);
        if (report) set({ screen: { name: "report", os: screen.os, report, view: "summary" } });
      } catch (error) {
        set({ screen: { ...screen, error: asCommandError(error) } });
      }
    },

    setReportView: (view) => {
      const { tab, screen, history } = get();
      if (tab === "history" && history.open) set({ history: { ...history, open: { ...history.open, view } } });
      else if (screen.name === "report") set({ screen: { ...screen, view } });
    },

    openTab: async (tab) => {
      set({ tab, overlay: null });
      if (tab === "history") {
        set({ history: { ...get().history, open: null } });
        await get().loadHistory();
      }
    },

    loadHistory: async () => {
      set({ history: { ...get().history, error: null } });
      try {
        const data = await commands.history();
        set({ history: { ...get().history, data, error: null } });
      } catch (error) {
        set({ history: { ...get().history, error: asCommandError(error) } });
      }
    },

    openHistoryRun: async (id) => {
      set({ tab: "history", overlay: null, history: { ...get().history, open: { id, report: null, view: "summary", error: null } } });
      try {
        const report = await commands.report(id);
        const open = get().history.open;
        if (open?.id !== id) return;
        if (report) set({ history: { ...get().history, open: { ...open, report } } });
        else set({ history: { ...get().history, open: { ...open, error: { kind: "internal", message: en.report.missing } } } });
      } catch (error) {
        const open = get().history.open;
        if (open?.id === id) set({ history: { ...get().history, open: { ...open, error: asCommandError(error) } } });
      }
    },

    closeHistoryRun: () => {
      set({ history: { ...get().history, open: null } });
      void get().loadHistory();
    },

    askUndo: async (run) => {
      try {
        if (run) {
          const report = await commands.report(run);
          if (!report) return;
          set({ overlay: { name: "confirm_undo", run, undoable: report.owned.undoable, irreversible: report.owned.irreversible.length } });
        } else {
          const history = await commands.history();
          const owned = Object.values(history.owned).filter((o) => o !== undefined);
          set({
            overlay: {
              name: "confirm_undo",
              run: null,
              undoable: owned.flatMap((o) => o.undoable),
              irreversible: owned.reduce((n, o) => n + o.irreversible.length, 0),
            },
          });
        }
      } catch (error) {
        set({ overlay: { name: "undo_failed", error: asCommandError(error) } });
      }
    },

    undo: async (run) => {
      set({ overlay: { name: "undoing" } });
      try {
        const result = run ? await commands.undo(run, null, false) : await commands.undoAll();
        await undoFinished(result, run, null);
      } catch (error) {
        set({ overlay: { name: "undo_failed", error: asCommandError(error) } });
      }
    },

    undoTweak: async (run, tweak, force) => {
      if (get().undoingTweak) return;
      set({ undoingTweak: tweak, overlay: force ? { name: "undoing" } : get().overlay });
      try {
        const result = await commands.undo(run, [tweak], force);
        await undoFinished(result, run, tweak);
      } catch (error) {
        set({ overlay: { name: "undo_failed", error: asCommandError(error) } });
      } finally {
        set({ undoingTweak: null });
      }
    },

    keepInPlans: async (tweak) => {
      try {
        await commands.setExcluded(tweak, false);
        get().pushToast(en.toast.kept(tweakTitle(tweak)));
        await rebuildPlans();
      } catch (error) {
        set({ overlay: { name: "undo_failed", error: asCommandError(error) } });
      }
    },

    openExternal: async (target) => {
      try {
        await commands.openExternal(target);
      } catch (error) {
        console.error("opening failed", asCommandError(error));
        get().pushToast(en.toast.openFailed);
      }
    },

    setOverlay: (overlay) => set({ overlay }),

    pushToast: (text, action) => set({ toasts: [...get().toasts, { id: ++toastId, text, action }].slice(-2) }),

    dismissToast: (id) => set({ toasts: get().toasts.filter((t) => t.id !== id) }),

    onScanProgress: (progress) => {
      const screen = get().screen;
      if (screen.name === "scanning") set({ screen: { ...screen, progress } });
    },

    onMeasureProgress: (progress) => {
      const screen = get().screen;
      if (screen.name === "measuring" || screen.name === "after") set({ screen: { ...screen, progress } });
    },

    setCloseRequested: (requested) => set({ closeRequested: requested }),
  };
});
