import type { Reboot, UndoStatus } from "../../shared/bindings";
import { en, tweakTitle } from "../../shared/i18n/en";
import { Modal } from "../../shared/ui/Overlay";
import { useFlow, type Overlay } from "../../app/store";
import { errorText } from "../blocked/Failed";

const RANK: Record<Reboot, number> = { none: 0, sign_out: 1, required: 2 };

/** 07 §5.8: how many are restored, that what cannot be undone is left alone, and any restart. */
export function ConfirmUndo({ overlay }: { overlay: Extract<Overlay, { name: "confirm_undo" }> }) {
  const undo = useFlow((s) => s.undo);
  const setOverlay = useFlow((s) => s.setOverlay);
  const catalog = useFlow((s) => s.catalog);
  const reboot = overlay.undoable.reduce<Reboot>((max, id) => {
    const need = catalog[id]?.reboot ?? "none";
    return RANK[need] > RANK[max] ? need : max;
  }, "none");
  const close = () => setOverlay(null);
  return (
    <Modal title={overlay.run ? en.undo.runTitle : en.undo.allTitle} alert onClose={close}>
      <p className="num">{en.undo.body(overlay.undoable.length)}</p>
      {overlay.irreversible > 0 && <p className="num">{en.undo.irreversible(overlay.irreversible)}</p>}
      {reboot !== "none" && <p>{reboot === "required" ? en.undo.restart : en.undo.signOut}</p>}
      <div className="acts">
        <button className="link" autoFocus onClick={close}>
          {en.common.cancel}
        </button>
        <button className="btn btn-1" disabled={overlay.undoable.length === 0} onClick={() => void undo(overlay.run)}>
          {en.undo.confirm}
        </button>
      </div>
    </Modal>
  );
}

export function Undoing() {
  return (
    <Modal title={en.undo.working} alert>
      <p aria-busy="true">{en.undo.workingBody}</p>
    </Modal>
  );
}

/** The outcome of an undo, with "Restore original anyway" for what something else changed (05 §10.2). */
export function UndoResult({ overlay }: { overlay: Extract<Overlay, { name: "undo_result" }> }) {
  const setOverlay = useFlow((s) => s.setOverlay);
  const undoTweak = useFlow((s) => s.undoTweak);
  const restartNow = useFlow((s) => s.restartNow);
  const signOutNow = useFlow((s) => s.signOutNow);
  const keepInPlans = useFlow((s) => s.keepInPlans);
  const { result, single } = overlay;
  const count = (status: UndoStatus) => result.items.filter((i) => i.status === status).length;
  const drifted = result.items.filter((i) => i.status === "drifted");
  const lines = [
    count("restored") > 0 ? en.undo.restored(count("restored")) : null,
    count("restored_pending_reboot") > 0 ? en.undo.restoredPending(count("restored_pending_reboot")) : null,
    count("failed") > 0 ? en.undo.failed(count("failed")) : null,
    count("not_restorable") > 0 ? en.undo.notRestorable(count("not_restorable")) : null,
  ].filter(Boolean);
  const restoredSingle = single !== null && result.items.some((i) => i.tweak === single && (i.status === "restored" || i.status === "restored_pending_reboot"));
  const title = result.reboot === "required" ? en.undo.restartTitle : result.reboot === "sign_out" ? en.undo.signOutTitle : en.undo.doneTitle;
  const close = () => setOverlay(null);
  return (
    <Modal title={title} wide onClose={close}>
      <p className="num">{lines.length > 0 ? lines.join(" ") : drifted.length > 0 ? "" : en.undo.nothing}</p>
      {restoredSingle && <p>{en.undo.excluded}</p>}
      {result.items
        .filter((i) => i.status === "failed" && i.error)
        .map((i) => (
          <p className="mono" key={i.tweak}>
            {tweakTitle(i.tweak)} · {i.error?.message}
          </p>
        ))}
      {drifted.length > 0 && (
        <div className="dl">
          {drifted.map((item) => (
            <div className="r" key={`${item.run}-${item.tweak}`}>
              <dt className="warn">{en.undo.drifted}</dt>
              <dd>
                {tweakTitle(item.tweak)}
                <small>{en.undo.driftedBody}</small>
                <button className="link" onClick={() => void undoTweak(item.run, item.tweak, true)}>
                  {en.undo.restoreAnyway}
                </button>
              </dd>
            </div>
          ))}
        </div>
      )}
      <div className="acts">
        {restoredSingle && single && (
          <button
            className="link"
            onClick={() => {
              close();
              void keepInPlans(single);
            }}
          >
            {en.toast.keep}
          </button>
        )}
        {result.reboot === "none" ? (
          <button className="btn btn-1" autoFocus onClick={close}>
            {en.undo.done}
          </button>
        ) : (
          <>
            <button className="link" autoFocus onClick={close}>
              {en.undo.later}
            </button>
            <button className="btn btn-1" onClick={() => void (result.reboot === "required" ? restartNow() : signOutNow())}>
              {result.reboot === "required" ? en.waiting.restartNow : en.waiting.signOutNow}
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

export function UndoFailed({ overlay }: { overlay: Extract<Overlay, { name: "undo_failed" }> }) {
  const setOverlay = useFlow((s) => s.setOverlay);
  return (
    <Modal title={en.errors.title} alert onClose={() => setOverlay(null)}>
      <p className="mono">{errorText(overlay.error)}</p>
      <div className="acts">
        <button className="btn btn-1" autoFocus onClick={() => setOverlay(null)}>
          {en.common.close}
        </button>
      </div>
    </Modal>
  );
}
