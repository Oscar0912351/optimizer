import { useEffect, type ReactNode } from "react";
import { en } from "../i18n/en";
import { useFlow } from "../../app/store";

function CloseIcon() {
  return (
    <svg viewBox="0 0 12 12" aria-hidden="true">
      <path d="M1 1l10 10M11 1L1 11" />
    </svg>
  );
}

/** A drawer from the right over a scrim (07 §4). Esc and the scrim close it. */
export function Drawer({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  return (
    <>
      <div className="scrim" onClick={onClose} />
      <aside className="drawer" role="dialog" aria-modal="true" aria-labelledby="drawer-t">
        <div className="drawer-h">
          <h2 id="drawer-t">{title}</h2>
          <button className="close" aria-label={en.common.close} autoFocus onClick={onClose}>
            <CloseIcon />
          </button>
        </div>
        <div className="drawer-b">{children}</div>
      </aside>
    </>
  );
}

/** A centred dialog over a scrim. Only dialogs without a running task close on the scrim. */
export function Modal({
  title,
  children,
  wide,
  alert,
  onClose,
}: {
  title: string;
  children: ReactNode;
  wide?: boolean;
  alert?: boolean;
  onClose?: () => void;
}) {
  return (
    <>
      <div className="scrim" onClick={onClose} />
      <div className={`dialog${wide ? " wide" : ""}`} role={alert ? "alertdialog" : "dialog"} aria-modal="true" aria-labelledby="dialog-t">
        <h2 id="dialog-t">{title}</h2>
        {children}
      </div>
    </>
  );
}

function ToastItem({ id, text, action }: { id: number; text: string; action?: { label: string; run: () => void } }) {
  const dismiss = useFlow((s) => s.dismissToast);
  useEffect(() => {
    const timer = window.setTimeout(() => dismiss(id), action ? 6000 : 4000);
    return () => window.clearTimeout(timer);
  }, [id, action, dismiss]);
  return (
    <div className="toast" role="status">
      <span>{text}</span>
      {action && (
        <button
          onClick={() => {
            dismiss(id);
            action.run();
          }}
        >
          {action.label}
        </button>
      )}
    </div>
  );
}

/** At most two, bottom right (07 §6). Hidden while measuring, so the screen stays still. */
export function Toasts() {
  const toasts = useFlow((s) => s.toasts);
  const screen = useFlow((s) => s.screen.name);
  if (screen === "measuring" || screen === "after" || toasts.length === 0) return null;
  return (
    <div className="toasts">
      {toasts.map((t) => (
        <ToastItem key={t.id} {...t} />
      ))}
    </div>
  );
}
