import { create } from "zustand";
import {
  commands,
  type CommandError,
  type MeasureProgress,
  type Measurement_Serialize,
  type OsInfo,
  type Plans_Serialize,
  type Restart,
  type RunSummary_Serialize,
  type Run_Serialize,
  type ScanProgress,
  type ScanResult_Serialize,
  type Startup_Serialize,
} from "../shared/bindings";

/** Start-up states that are a screen of their own (07 §5.1). */
export type Blocking = Extract<
  Startup_Serialize,
  { state: "version_unknown" | "unsupported" | "not_elevated" | "data_folder" | "busy" | "recovery_failed" }
>;

/** The flow (01 §7): one screen per state. */
export type Screen =
  | { name: "booting" }
  | { name: "blocked"; startup: Blocking }
  | { name: "recovered"; os: OsInfo; runs: RunSummary_Serialize[] }
  | { name: "waiting"; os: OsInfo; run: Run_Serialize; checking: boolean; restart: Restart | null; error: CommandError | null }
  | { name: "idle"; os: OsInfo; last: RunSummary_Serialize | null }
  | { name: "scanning"; os: OsInfo; progress: ScanProgress | null }
  | { name: "measuring"; os: OsInfo; scan: ScanResult_Serialize; progress: MeasureProgress | null }
  | { name: "plan_ready"; os: OsInfo; scan: ScanResult_Serialize; before: Measurement_Serialize | null; plans: Plans_Serialize }
  | { name: "failed"; os: OsInfo | null; error: CommandError };

interface Flow {
  screen: Screen;
  /** The window asked to close during an apply (05 §7.4). */
  closeRequested: boolean;
  boot: () => Promise<void>;
  scanThisPc: () => Promise<void>;
  skipMeasurement: () => Promise<void>;
  checkWaiting: () => Promise<void>;
  restartNow: () => Promise<void>;
  backToStart: () => Promise<void>;
  onScanProgress: (progress: ScanProgress) => void;
  onMeasureProgress: (progress: MeasureProgress) => void;
  setCloseRequested: (requested: boolean) => void;
}

/** A rejected command is the engine's `CommandError`; anything else is a broken bridge. */
export function asCommandError(error: unknown): CommandError {
  if (typeof error === "object" && error !== null && "kind" in error) return error as CommandError;
  return { kind: "internal", message: String(error) };
}

function osOf(screen: Screen): OsInfo | null {
  return "os" in screen ? screen.os : null;
}

export function pendingItems(run: Run_Serialize) {
  return run.items.filter((i) => i.status === "pending_reboot" || i.status === "pending_sign_out" || i.status === "in_progress");
}

export const useFlow = create<Flow>((set, get) => {
  const fail = (error: unknown) => {
    const commandError = asCommandError(error);
    console.error("command failed", commandError);
    set({ screen: { name: "failed", os: osOf(get().screen), error: commandError } });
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

  const toPlans = async (os: OsInfo, scan: ScanResult_Serialize, before: Measurement_Serialize | null) => {
    const plans = await commands.buildPlans();
    set({ screen: { name: "plan_ready", os, scan, before, plans } });
  };

  return {
    screen: { name: "booting" },
    closeRequested: false,

    boot: async () => {
      set({ screen: { name: "booting" } });
      try {
        await commands.launchRun();
        const screen = fromStartup(await commands.startupCheck());
        set({ screen });
        if (screen.name === "waiting") await get().checkWaiting();
      } catch (error) {
        fail(error);
      }
    },

    scanThisPc: async () => {
      const os = osOf(get().screen);
      if (!os) return;
      set({ screen: { name: "scanning", os, progress: null } });
      try {
        const scan = await commands.scan();
        set({ screen: { name: "measuring", os, scan, progress: null } });
        let before: Measurement_Serialize | null = null;
        try {
          before = await commands.measure("before");
        } catch (error) {
          const commandError = asCommandError(error);
          if (!(commandError.kind === "measure" && commandError.error.error === "cancelled")) throw error;
        }
        await toPlans(os, scan, before);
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

    checkWaiting: async () => {
      const screen = get().screen;
      if (screen.name !== "waiting") return;
      set({ screen: { ...screen, checking: true, error: null } });
      try {
        const confirmation = await commands.confirmRun(screen.run.id);
        if (pendingItems(confirmation.run).length === 0) {
          await get().backToStart();
          return;
        }
        set({ screen: { ...screen, run: confirmation.run, restart: confirmation.restart, checking: false, error: null } });
      } catch (error) {
        set({ screen: { ...screen, checking: false, error: asCommandError(error) } });
      }
    },

    restartNow: async () => {
      try {
        await commands.restartNow();
      } catch (error) {
        const screen = get().screen;
        if (screen.name === "waiting") set({ screen: { ...screen, error: asCommandError(error) } });
        else fail(error);
      }
    },

    backToStart: async () => {
      try {
        set({ screen: fromStartup(await commands.startupCheck()) });
      } catch (error) {
        fail(error);
      }
    },

    onScanProgress: (progress) => {
      const screen = get().screen;
      if (screen.name === "scanning") set({ screen: { ...screen, progress } });
    },

    onMeasureProgress: (progress) => {
      const screen = get().screen;
      if (screen.name === "measuring") set({ screen: { ...screen, progress } });
    },

    setCloseRequested: (requested) => set({ closeRequested: requested }),
  };
});
