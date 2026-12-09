import type { ReactNode } from "react";
import type { ChangeKind, ReleaseEntry_Serialize } from "../../shared/bindings";
import { en } from "../../shared/i18n/en";
import { Modal } from "../../shared/ui/Overlay";
import { useFlow } from "../../app/store";

const KIND_ORDER: ChangeKind[] = ["new", "improved", "fixed"];
const KIND_LABEL: Record<ChangeKind, string> = {
  new: en.whatsNew.kindNew,
  improved: en.whatsNew.kindImproved,
  fixed: en.whatsNew.kindFixed,
};

function buildDate(buildId: number): string {
  return new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "long" }).format(new Date(buildId * 1000));
}

/** The notes, newest build first, grouped by kind. They come unsigned in
    the manifest, so they are only ever shown as plain text. */
function Notes({ releases }: { releases: ReleaseEntry_Serialize[] }) {
  return (
    <div className="scroll notes">
      {releases.map((release) => (
        <section key={release.build_id} className="note">
          {releases.length > 1 && (
            <h3>
              <span>{buildDate(release.build_id)}</span>
              <span className="tag num">v{release.version}</span>
            </h3>
          )}
          {KIND_ORDER.map((kind) => {
            const changes = release.changes.filter((change) => change.kind === kind);
            if (changes.length === 0) return null;
            return (
              <div key={kind} className="kind">
                <b data-kind={kind}>{KIND_LABEL[kind]}</b>
                <ul>
                  {changes.map((change, index) => (
                    <li key={index}>{change.text}</li>
                  ))}
                </ul>
              </div>
            );
          })}
        </section>
      ))}
    </div>
  );
}

function Dialog({
  sub,
  releases,
  progress,
  actions,
  onClose,
}: {
  sub: string;
  releases: ReleaseEntry_Serialize[];
  progress?: number | null;
  actions: ReactNode;
  onClose: () => void;
}) {
  return (
    <Modal title={en.whatsNew.title} onClose={onClose}>
      <p>{sub}</p>
      <Notes releases={releases} />
      {progress != null && (
        <div className="bar-track" aria-hidden="true">
          <span style={{ transform: `scaleX(${progress / 100})` }} />
        </div>
      )}
      <div className="acts">{actions}</div>
    </Modal>
  );
}

/** Shown in two places: when the user asks for the notes of an update that
    is ready (the pill or Settings), and once by itself after the restart,
    until dismissed. Rust deletes the latter when they close. */
export function WhatsNewHost() {
  const update = useFlow((s) => s.update);
  const updatePct = useFlow((s) => s.updatePct);
  const whatsNew = useFlow((s) => s.whatsNew);
  const notesOpen = useFlow((s) => s.updateNotesOpen);
  const setNotesOpen = useFlow((s) => s.setUpdateNotesOpen);
  const installUpdate = useFlow((s) => s.installUpdate);
  const updateBusy = useFlow((s) => s.updateBusy);
  const dismissWhatsNew = useFlow((s) => s.dismissWhatsNew);

  const pending = update?.pending ?? [];
  if (notesOpen && pending.length > 0) {
    const ready = update?.state === "ready";
    const close = () => setNotesOpen(false);
    return (
      <Dialog
        sub={
          ready
            ? en.whatsNew.pendingBody
            : update?.state === "failed"
              ? en.update.failedBody
              : en.whatsNew.pendingBody
        }
        releases={pending}
        progress={update?.state === "downloading" ? updatePct : null}
        onClose={close}
        actions={
          ready ? (
            <>
              <button className="btn glass md" onClick={close}>
                {en.whatsNew.later}
              </button>
              <button className="cta sm" autoFocus disabled={updateBusy !== null} onClick={() => void installUpdate()}>
                {updateBusy === "install" ? en.update.installing : en.update.restart}
              </button>
            </>
          ) : (
            <button className="btn glass md" autoFocus onClick={close}>
              {en.common.close}
            </button>
          )
        }
      />
    );
  }

  if (whatsNew) {
    return (
      <Dialog
        sub={en.whatsNew.installedBody}
        releases={whatsNew.releases}
        onClose={() => void dismissWhatsNew()}
        actions={
          <button className="cta sm" autoFocus onClick={() => void dismissWhatsNew()}>
            {en.whatsNew.done}
          </button>
        }
      />
    );
  }

  return null;
}
