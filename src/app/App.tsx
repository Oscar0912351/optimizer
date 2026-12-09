import { useEffect, useMemo, useState } from "react";
import { commands, events } from "../shared/bindings";
import { en } from "../shared/i18n/en";
import { Dial } from "../shared/ui/Dial";
import { Modal, Toasts } from "../shared/ui/Overlay";
import { TitleBar } from "../shared/ui/TitleBar";
import { Applying } from "../screens/applying/Applying";
import { Blocked } from "../screens/blocked/Blocked";
import { Failed } from "../screens/blocked/Failed";
import { Recovered } from "../screens/blocked/Recovered";
import { History } from "../screens/history/History";
import { ConfirmUndo, UndoFailed, Undoing, UndoResult } from "../screens/history/UndoOverlays";
import { Idle } from "../screens/idle/Idle";
import { SignIn } from "../screens/account/SignIn";
import { ThisPc } from "../screens/pc/ThisPc";
import { ConfirmAllIn } from "../screens/plans/ConfirmAllIn";
import { Plans } from "../screens/plans/Plans";
import { Report } from "../screens/report/Report";
import { After } from "../screens/scanning/After";
import { Measuring } from "../screens/scanning/Measuring";
import { Scanning } from "../screens/scanning/Scanning";
import { Settings } from "../screens/settings/Settings";
  import { WhatsNewHost } from "../screens/settings/WhatsNew";
import { Waiting } from "../screens/waiting/Waiting";
import { dialOf } from "./dial";
import { BUSY, useFlow, type Page, type Screen, type Tab } from "./store";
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

/** 07 §4: nothing but the countdown changes while a measurement runs. */
const STILL: Screen["name"][] = ["measuring", "after"];
const KEYS: Record<string, Tab> = { "1": "optimize", "2": "history", "3": "pc", "4": "settings", ",": "settings" };
/** A little longer than `--d-move`, so the glide always finishes. */
const MOVE_MS = 460;

const scanThisPc = () => void useFlow.getState().scanThisPc();

export function App() {
  const screen = useFlow((s) => s.screen);
  const tab = useFlow((s) => s.tab);
  const history = useFlow((s) => s.history);
  const lastScan = useFlow((s) => s.lastScan);
  const closeRequested = useFlow((s) => s.closeRequested);
  const openTab = useFlow((s) => s.openTab);
  const account = useFlow((s) => s.account);
  const accountOpen = useFlow((s) => s.accountOpen);
  const measure = useFlow((s) => s.prefs.measure);
  const busy = BUSY.includes(screen.name);
  const still = STILL.includes(screen.name);
  const page: Page = busy ? "optimize" : accountOpen ? "account" : tab;
  const dial = useMemo(
    () => dialOf({ screen, page, history, lastScan, account, measure }, scanThisPc),
    [screen, page, history, lastScan, account, measure],
  );

  // The dial glides when it changes place, but follows a window resize at once.
  const [layout, setLayout] = useState(dial.layout);
  const [moving, setMoving] = useState(false);
  if (layout !== dial.layout) {
    setLayout(dial.layout);
    setMoving(!still);
  }
  useEffect(() => {
    if (!moving) return;
    const timer = window.setTimeout(() => setMoving(false), MOVE_MS);
    return () => window.clearTimeout(timer);
  }, [moving, layout]);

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
      events.updateStatus.listen((e) => flow.onUpdateStatus(e.payload)),
      events.updateProgress.listen((e) => flow.onUpdateProgress(e.payload)),
    ]);
    void flow.boot();
    void flow.loadAccount();
    void flow.loadUpdate();
    return stop;
  }, []);

  useEffect(() => {
    // 07 §6: Ctrl+1, 2 and 3 switch pages, Esc closes what may close.
    const onKey = (event: KeyboardEvent) => {
      const flow = useFlow.getState();
      if (event.key === "Escape" && flow.overlay && flow.overlay.name !== "undoing") {
        event.preventDefault();
        flow.setOverlay(null);
        return;
      }
      if (event.key === "Escape" && !flow.overlay && flow.accountOpen && !BUSY.includes(flow.screen.name)) {
        event.preventDefault();
        flow.closeAccount();
        return;
      }
      const target = event.ctrlKey ? KEYS[event.key] : undefined;
      if (!target) return;
      if (BUSY.includes(flow.screen.name) || flow.overlay?.name === "undoing") return;
      event.preventDefault();
      void flow.openTab(target);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="win" data-still={still || undefined}>
      <TitleBar tabs={screen.name !== "booting" && screen.name !== "blocked"} tab={page === "account" ? null : page} pill={page !== "account"} disabled={busy} onTab={(t) => void openTab(t)} />
      <div className="stage" data-layout={dial.layout} data-tone={dial.tone} data-moving={moving || undefined}>
        <div className="amb" aria-hidden="true">
          <i className="g1" />
          <i className="g2" />
        </div>
        <Dial model={dial} />
        {page === "account" ? <SignIn /> : page === "history" ? <History /> : page === "pc" ? <ThisPc scan={lastScan} /> : page === "settings" ? <Settings /> : <ScreenView screen={screen} />}
      </div>
      <OverlayView />
      <WhatsNewHost />
      <Toasts />
      {closeRequested && <CloseDialog />}
    </div>
  );
}

function ScreenView({ screen }: { screen: Screen }) {
  switch (screen.name) {
    case "booting":
      return <main aria-busy="true" />;
    case "blocked":
      return <Blocked startup={screen.startup} />;
    case "recovered":
      return <Recovered runs={screen.runs} />;
    case "waiting":
      return <Waiting screen={screen} />;
    case "idle":
      return <Idle last={screen.last} />;
    case "scanning":
      return <Scanning progress={screen.progress} />;
    case "measuring":
      return <Measuring />;
    case "plan_ready":
      return <Plans screen={screen} />;
    case "applying":
      return <Applying screen={screen} />;
    case "after":
      return <After screen={screen} />;
    case "report":
      return <Report report={screen.report} context="run" />;
    case "failed":
      return <Failed error={screen.error} />;
  }
}

function OverlayView() {
  const overlay = useFlow((s) => s.overlay);
  const screen = useFlow((s) => s.screen);
  const setOverlay = useFlow((s) => s.setOverlay);
  if (!overlay) return null;
  switch (overlay.name) {
    case "confirm_all_in":
      return screen.name === "plan_ready" ? <ConfirmAllIn plans={screen.plans} onClose={() => setOverlay(null)} /> : null;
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
        <button className="btn glass md" onClick={() => void commands.quit()}>
          {en.closeDuringApply.close}
        </button>
        <button className="cta sm" autoFocus onClick={() => setCloseRequested(false)}>
          {en.closeDuringApply.keep}
        </button>
      </div>
    </Modal>
  );
}
