import { useEffect } from "react";
import { commands, events } from "../shared/bindings";
import { en } from "../shared/i18n/en";
import { Modal, Toasts } from "../shared/ui/Overlay";
import { TitleBar } from "../shared/ui/TitleBar";
import { Applying } from "../screens/applying/Applying";
import { Blocked } from "../screens/blocked/Blocked";
import { Failed } from "../screens/blocked/Failed";
import { Recovered } from "../screens/blocked/Recovered";
import { History } from "../screens/history/History";
import { ConfirmUndo, UndoFailed, Undoing, UndoResult } from "../screens/history/UndoOverlays";
import { Idle } from "../screens/idle/Idle";
import { ConfirmAllIn, ProfileDrawer, TweakDrawer } from "../screens/plans/PlanOverlays";
import { Plans } from "../screens/plans/Plans";
import { Report } from "../screens/report/Report";
import { After } from "../screens/scanning/After";
import { Measuring } from "../screens/scanning/Measuring";
import { Scanning } from "../screens/scanning/Scanning";
import { Waiting } from "../screens/waiting/Waiting";
import { useFlow, type Screen } from "./store";
import "./app.css";

function listenAll(listeners: Promise<() => void>[]) {
  const stops: (() => void)[] = [];
  let stopped = false;
  for (const listener of listeners) {
    listener.then(
      (stop) => (stopped ? stop() : stops.push(stop)),
      (error: unknown) => console.error("event listener failed", error),
    );
  }
  return () => {
    stopped = true;
    stops.forEach((stop) => stop());
  };
}

/** While the engine works, the tabs stay where they are (07 §2, §6). */
const BUSY: Screen["name"][] = ["booting", "blocked", "scanning", "measuring", "applying", "after"];

export function App() {
  const screen = useFlow((s) => s.screen);
  const tab = useFlow((s) => s.tab);
  const closeRequested = useFlow((s) => s.closeRequested);
  const openTab = useFlow((s) => s.openTab);
  const busy = BUSY.includes(screen.name);

  useEffect(() => {
    const flow = useFlow.getState();
    const stop = listenAll([
      events.scanProgress.listen((e) => flow.onScanProgress(e.payload)),
      events.measureProgress.listen((e) => flow.onMeasureProgress(e.payload)),
      events.applyStarted.listen((e) => flow.onApplyStarted(e.payload)),
      events.applyProgress.listen((e) => flow.onApplyProgress(e.payload)),
      events.appResume.listen(() => void flow.boot()),
      events.appCloseRequested.listen(() => flow.setCloseRequested(true)),
      events.accountChanged.listen((e) => flow.onAccountChanged(e.payload.status, e.payload.notice)),
    ]);
    void flow.boot();
    void flow.loadAccount();
    return stop;
  }, []);

  useEffect(() => {
    // 07 §6: Ctrl+1 / Ctrl+2 switch tabs, Esc closes what may close.
    const onKey = (event: KeyboardEvent) => {
      const flow = useFlow.getState();
      if (event.key === "Escape" && flow.overlay && flow.overlay.name !== "undoing") {
        event.preventDefault();
        flow.setOverlay(null);
        return;
      }
      if (!event.ctrlKey || (event.key !== "1" && event.key !== "2")) return;
      if (BUSY.includes(flow.screen.name) || flow.overlay?.name === "undoing") return;
      event.preventDefault();
      void flow.openTab(event.key === "1" ? "optimize" : "history");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="win">
      <TitleBar tabs={screen.name !== "booting" && screen.name !== "blocked"} tab={tab} disabled={busy} onTab={(t) => void openTab(t)} />
      {tab === "history" && !busy ? <History /> : <ScreenView screen={screen} />}
      <OverlayView />
      <Toasts />
      {closeRequested && <CloseDialog />}
    </div>
  );
}

function ScreenView({ screen }: { screen: Screen }) {
  switch (screen.name) {
    case "booting":
      return <main className="screen" aria-busy="true" />;
    case "blocked":
      return <Blocked startup={screen.startup} />;
    case "recovered":
      return <Recovered runs={screen.runs} />;
    case "waiting":
      return <Waiting screen={screen} />;
    case "idle":
      return <Idle os={screen.os} last={screen.last} />;
    case "scanning":
      return <Scanning progress={screen.progress} />;
    case "measuring":
      return <Measuring scan={screen.scan} progress={screen.progress} />;
    case "plan_ready":
      return <Plans screen={screen} />;
    case "applying":
      return <Applying screen={screen} />;
    case "after":
      return <After screen={screen} />;
    case "report":
      return <Report report={screen.report} view={screen.view} context="run" />;
    case "failed":
      return <Failed error={screen.error} />;
  }
}

function OverlayView() {
  const overlay = useFlow((s) => s.overlay);
  const screen = useFlow((s) => s.screen);
  const setOverlay = useFlow((s) => s.setOverlay);
  const close = () => setOverlay(null);
  if (!overlay) return null;
  switch (overlay.name) {
    case "profile":
      return screen.name === "plan_ready" ? <ProfileDrawer profile={screen.scan.profile} onClose={close} /> : null;
    case "tweak":
      return screen.name === "plan_ready" ? <TweakDrawer plans={screen.plans} profile={screen.scan.profile} tweak={overlay.tweak} plan={overlay.plan} onClose={close} /> : null;
    case "confirm_all_in":
      return screen.name === "plan_ready" ? <ConfirmAllIn plans={screen.plans} onClose={close} /> : null;
    case "confirm_undo":
      return <ConfirmUndo overlay={overlay} />;
    case "undoing":
      return <Undoing />;
    case "undo_result":
      return <UndoResult overlay={overlay} />;
    case "undo_failed":
      return <UndoFailed overlay={overlay} />;
  }
}

/** 05 §7.4: closing during an apply asks first. */
function CloseDialog() {
  const setCloseRequested = useFlow((s) => s.setCloseRequested);
  return (
    <Modal title={en.closeDuringApply.title} alert>
      <p>{en.closeDuringApply.body}</p>
      <div className="acts">
        <button className="link" onClick={() => void commands.quit()}>
          {en.closeDuringApply.close}
        </button>
        <button className="btn btn-1" autoFocus onClick={() => setCloseRequested(false)}>
          {en.closeDuringApply.keep}
        </button>
      </div>
    </Modal>
  );
}
