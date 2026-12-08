import { useEffect } from "react";
import { commands, events } from "../shared/bindings";
import { en } from "../shared/i18n/en";
import { TitleBar } from "../shared/ui/TitleBar";
import { Blocked } from "../screens/blocked/Blocked";
import { Failed } from "../screens/blocked/Failed";
import { Recovered } from "../screens/blocked/Recovered";
import { Idle } from "../screens/idle/Idle";
import { Plans } from "../screens/plans/Plans";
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

export function App() {
  const screen = useFlow((s) => s.screen);
  const closeRequested = useFlow((s) => s.closeRequested);

  useEffect(() => {
    const flow = useFlow.getState();
    const stop = listenAll([
      events.scanProgress.listen((e) => flow.onScanProgress(e.payload)),
      events.measureProgress.listen((e) => flow.onMeasureProgress(e.payload)),
      events.appResume.listen(() => void flow.boot()),
      events.appCloseRequested.listen(() => flow.setCloseRequested(true)),
    ]);
    void flow.boot();
    return stop;
  }, []);

  const ready = screen.name !== "booting" && screen.name !== "blocked";
  return (
    <div className="win">
      <TitleBar tabs={ready} historyDisabled />
      <ScreenView screen={screen} />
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
      return <Plans scan={screen.scan} plans={screen.plans} />;
    case "failed":
      return <Failed error={screen.error} />;
  }
}

/** 05 §7.4: closing during an apply asks first. */
function CloseDialog() {
  const setCloseRequested = useFlow((s) => s.setCloseRequested);
  return (
    <>
      <div className="scrim" />
      <div className="dialog" role="alertdialog" aria-labelledby="close-t" aria-describedby="close-b">
        <h2 id="close-t">{en.closeDuringApply.title}</h2>
        <p id="close-b">{en.closeDuringApply.body}</p>
        <div className="acts">
          <button className="link" onClick={() => void commands.quit()}>
            {en.closeDuringApply.close}
          </button>
          <button className="btn btn-1" autoFocus onClick={() => setCloseRequested(false)}>
            {en.closeDuringApply.keep}
          </button>
        </div>
      </div>
    </>
  );
}
