import { getCurrentWindow } from "@tauri-apps/api/window";
import type { ItemStatus } from "../../shared/bindings";
import { en, tweakTitle } from "../../shared/i18n/en";
import { errorText } from "../blocked/Failed";
import { pendingItems, useFlow, type Screen } from "../../app/store";
import "./Waiting.css";

type Props = { screen: Extract<Screen, { name: "waiting" }> };

function when(status: ItemStatus): string {
  if (status === "pending_reboot") return en.waiting.afterRestart;
  if (status === "pending_sign_out") return en.waiting.afterSignOut;
  return en.waiting.inProgress;
}

function later() {
  getCurrentWindow()
    .close()
    .catch((error: unknown) => console.error("closing the window failed", error));
}

/** 07 §5.6: a run waits for a restart, a sign-out or Windows (05 §8). */
export function Waiting({ screen }: Props) {
  const checkWaiting = useFlow((s) => s.checkWaiting);
  const restartNow = useFlow((s) => s.restartNow);
  const signOutNow = useFlow((s) => s.signOutNow);
  const setReopen = useFlow((s) => s.setReopen);
  const askUndo = useFlow((s) => s.askUndo);
  const showWaitingReport = useFlow((s) => s.showWaitingReport);
  const pending = pendingItems(screen.run);
  const needsRestart = pending.some((i) => i.status === "pending_reboot");
  const needsSignOut = !needsRestart && pending.some((i) => i.status === "pending_sign_out");
  const onlyWindows = !needsRestart && !needsSignOut;

  if (screen.checking) {
    return (
      <main className="screen wait screen-enter" aria-busy="true">
        <h1 className="disp">{en.waiting.checking}</h1>
        <p className="sub">{en.waiting.checkingBody}</p>
      </main>
    );
  }

  const applied = screen.run.items.filter((i) => i.status === "applied").length;
  const counted = applied + pending.length;
  const title = needsRestart ? en.waiting.restartTitle : needsSignOut ? en.waiting.signOutTitle : en.waiting.windowsTitle;
  const takeEffect = needsRestart
    ? en.waiting.takeEffectRestart(pending.length)
    : needsSignOut
      ? en.waiting.takeEffectSignOut(pending.length)
      : en.waiting.takeEffectWindows(pending.length);
  const reopen = screen.run.reopen;
  const canReopen = needsRestart && reopen !== null && (reopen.state === "scheduled" || reopen.state === "turned_off");
  return (
    <main className="screen wait screen-enter">
      <h1 className="disp">{title}</h1>
      <p className="sub num">
        {en.waiting.summary(applied, counted)} {takeEffect}
      </p>
      {screen.restart?.restart === "not_full" && <p className="flag">{en.waiting.notFull}</p>}
      <div className="cols">
        <div>
          <ul className="rows list">
            {pending.map((item) => (
              <li key={item.tweak}>
                {tweakTitle(item.tweak)}
                <span>{when(item.status)}</span>
              </li>
            ))}
          </ul>
          {!onlyWindows && <p className="warnline">{en.waiting.saveWork}</p>}
        </div>
        <div>
          {canReopen ? (
            <div className="opt">
              <button
                className="tog"
                role="switch"
                aria-checked={reopen.state === "scheduled"}
                aria-labelledby="reopen-l"
                onClick={() => void setReopen(reopen.state !== "scheduled")}
              />
              <span id="reopen-l">
                {en.waiting.reopen}
                <small>{en.waiting.reopenBody(pending.length)}</small>
              </span>
            </div>
          ) : (
            needsRestart && <p className="opt-note">{en.waiting.reopenManual}</p>
          )}
          <p className="opt-note">{needsRestart ? en.waiting.restartBody : needsSignOut ? en.waiting.signOutBody : en.waiting.windowsBody}</p>
        </div>
      </div>
      {screen.error && (
        <div className="err-panel" role="alert">
          <b>{en.errors.title}</b>
          <p className="mono">{errorText(screen.error)}</p>
        </div>
      )}
      <div className="foot">
        <div className="foot-l">
          <button className="link" onClick={later}>
            {en.waiting.later}
          </button>
          <button className="link" onClick={() => void askUndo(screen.run.id)}>
            {en.waiting.undoRun}
          </button>
          {onlyWindows && (
            <button className="link" onClick={() => void showWaitingReport()}>
              {en.recovered.viewReport}
            </button>
          )}
        </div>
        {needsRestart ? (
          <button className="btn btn-1" onClick={() => void restartNow()}>
            {en.waiting.restartNow}
          </button>
        ) : needsSignOut ? (
          <button className="btn btn-1" onClick={() => void signOutNow()}>
            {en.waiting.signOutNow}
          </button>
        ) : (
          <button className="btn btn-1" onClick={() => void checkWaiting()}>
            {en.waiting.checkAgain}
          </button>
        )}
      </div>
    </main>
  );
}
