import { useEffect, useRef, type ReactNode, type RefObject } from "react";
import { useFlow } from "../../app/store";
import { Check } from "./icons";

const FOCUSABLE = "button:not(:disabled), input:not(:disabled), [href], [tabindex]:not([tabindex=\"-1\"])";

/** Tab and Shift+Tab stay inside an open dialog (07 §6). */
function useFocusTrap(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const onKey = (event: KeyboardEvent) => {
      const box = ref.current;
      if (event.key !== "Tab" || !box) return;
      const items = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)];
      if (items.length === 0) return;
      const first = items[0];
      const last = items[items.length - 1];
      const inside = box.contains(document.activeElement);
      if (event.shiftKey && (!inside || document.activeElement === first)) {
        event.preventDefault();
        last?.focus();
      } else if (!event.shiftKey && (!inside || document.activeElement === last)) {
        event.preventDefault();
        first?.focus();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      if (opener?.isConnected) opener.focus();
    };
  }, [ref]);
}

/** A centred glass dialog over a blurred scrim. Only dialogs without a running task close on the scrim. */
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
  const box = useRef<HTMLDivElement>(null);
  useFocusTrap(box);
  return (
    <>
      <div className="scrim" onClick={onClose} />
      <div ref={box} className={`dialog glass solid${wide ? " wide" : ""}`} role={alert ? "alertdialog" : "dialog"} aria-modal="true" aria-labelledby="dialog-t">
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
    <div className="toast glass solid" role="status">
      <Check />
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

/** At most two, bottom centre (07 §6). Hidden while measuring, so the screen stays still. */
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
