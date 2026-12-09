import { getCurrentWindow } from "@tauri-apps/api/window";
import type { ItemStatus, RunItem_Serialize } from "../../shared/bindings";
import { en, tweakTitle } from "../../shared/i18n/en";
import { Arrow } from "../../shared/ui/icons";
import { Dot, ErrorFlag, Group, Loading, Sheet, Switch, Under } from "../../shared/ui/parts";
import { statusSeg } from "../../app/dial";
import { pendingItems, useFlow, type Screen } from "../../app/store";
import { StatusText } from "../report/StatusText";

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

function Rows({ items }: { items: RunItem_Serialize[] }) {
  return (
    <ul>
      {items.map((item) => (
        <li className="row" key={item.tweak}>
          <Dot color={statusSeg(item.status)} />
          <span className="t">{tweakTitle(item.tweak)}</span>
          <StatusText status={item.status} text={item.status === "applied" ? undefined : when(item.status)} />
          <span className="b">{en.tweaks[item.tweak]?.body}</span>
        </li>
      ))}
    </ul>
  );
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
      <>
        <Under>
          <p className="hint">{en.waiting.checkingBody}</p>
        </Under>
        <Sheet title={en.waiting.checking} busy>
          <Loading label={en.waiting.checking} />
        </Sheet>
      </>
    );
  }

  const applied = screen.run.items.filter((i) => i.status === "applied");
  const title = needsRestart ? en.waiting.restartTitle : needsSignOut ? en.waiting.signOutTitle : en.waiting.windowsTitle;
  const takeEffect = needsRestart
    ? en.waiting.takeEffectRestart(pending.length)
    : needsSignOut
      ? en.waiting.takeEffectSignOut(pending.length)
      : en.waiting.takeEffectWindows(pending.length);
  const reopen = screen.run.reopen;
  const canReopen = needsRestart && reopen !== null && (reopen.state === "scheduled" || reopen.state === "turned_off");
  const groups = (["pending_reboot", "pending_sign_out", "in_progress"] as const)
    .map((status) => ({ status, items: pending.filter((i) => i.status === status) }))
    .filter((g) => g.items.length > 0);
  return (
    <>
      <Under>
        <p className="hint num">
          {takeEffect} {!onlyWindows && en.waiting.saveWork}
        </p>
        <div className="acts">
          <button className="btn glass lg" onClick={later}>
            {en.waiting.later}
          </button>
          {needsRestart ? (
            <button className="cta" onClick={() => void restartNow()}>
              {en.waiting.restartNow} <Arrow />
            </button>
          ) : needsSignOut ? (
            <button className="cta" onClick={() => void signOutNow()}>
              {en.waiting.signOutNow} <Arrow />
            </button>
          ) : (
            <button className="cta" onClick={() => void checkWaiting()}>
              {en.waiting.checkAgain}
            </button>
          )}
        </div>
      </Under>
      <Sheet
        title={title}
        sub={en.waiting.summary(applied.length, screen.run.items.length)}
        aside={
          <button className="ghost" onClick={() => void askUndo(screen.run.id)}>
            {en.waiting.undoRun}
          </button>
        }
      >
        <div className="list">
          {screen.error && <ErrorFlag error={screen.error} />}
          {screen.restart?.restart === "not_full" && (
            <div className="flag" role="alert">
              <b>{en.waiting.notFull}</b>
            </div>
          )}
          {canReopen && (
            <div className="row">
              <span className="t" id="reopen-l">
                {en.waiting.reopen}
              </span>
              <Switch on={reopen.state === "scheduled"} labelledBy="reopen-l" onChange={(on) => void setReopen(on)} />
              <span className="b num">{en.waiting.reopenBody(pending.length)}</span>
            </div>
          )}
          <p className="note">
            {needsRestart ? en.waiting.restartBody : needsSignOut ? en.waiting.signOutBody : en.waiting.windowsBody}
            {needsRestart && !canReopen && ` ${en.waiting.reopenManual}`}
          </p>
          {groups.map((group) => (
            <section key={group.status}>
              <Group title={when(group.status)} note={group.items.length} />
              <Rows items={group.items} />
            </section>
          ))}
          {applied.length > 0 && (
            <section>
              <Group title={en.status.applied} note={applied.length} />
              <Rows items={applied} />
            </section>
          )}
        </div>
        {onlyWindows && (
          <div className="sf">
            <button className="link" onClick={() => void showWaitingReport()}>
              {en.recovered.viewReport}
            </button>
          </div>
        )}
      </Sheet>
    </>
  );
}
