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

/** 07 §5.6: a run waits for a restart, a sign-out or Windows (05 §8.3). */
export function Waiting({ screen }: Props) {
  const checkWaiting = useFlow((s) => s.checkWaiting);
  const restartNow = useFlow((s) => s.restartNow);
  const pending = pendingItems(screen.run);
  const needsRestart = pending.some((i) => i.status === "pending_reboot");
  const needsSignOut = pending.some((i) => i.status === "pending_sign_out");

  if (screen.checking) {
    return (
      <main className="screen wait screen-enter" aria-busy="true">
        <h1 className="disp">{en.waiting.checking}</h1>
        <p className="sub">{en.waiting.checkingBody}</p>
      </main>
    );
  }

  const title = needsRestart ? en.waiting.restartTitle : needsSignOut ? en.waiting.signOutTitle : en.waiting.windowsTitle;
  const body =
    screen.restart?.restart === "not_full"
      ? en.waiting.notFull
      : needsRestart
        ? en.waiting.restartBody
        : needsSignOut
          ? en.waiting.signOutBody
          : en.waiting.windowsBody;
  return (
    <main className="screen wait screen-enter">
      <h1 className="disp">{title}</h1>
      <p className="sub num">
        {en.waiting.waitingCount(pending.length)}. {body}
      </p>
      <ul className="rows list">
        {pending.map((item) => (
          <li key={item.tweak}>
            {tweakTitle(item.tweak)}
            <span>{when(item.status)}</span>
          </li>
        ))}
      </ul>
      {screen.error && (
        <div className="err-panel">
          <b>{en.errors.title}</b>
          <p className="mono">{errorText(screen.error)}</p>
        </div>
      )}
      <div className="foot">
        <button className={needsRestart ? "link" : "btn btn-1"} onClick={() => void checkWaiting()}>
          {en.waiting.checkAgain}
        </button>
        {needsRestart && (
          <button className="btn btn-1" autoFocus onClick={() => void restartNow()}>
            {en.waiting.restartNow}
          </button>
        )}
      </div>
    </main>
  );
}
