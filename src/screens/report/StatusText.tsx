import type { ItemStatus } from "../../shared/bindings";
import { Check, Clock } from "../../shared/ui/icons";
import { statusText } from "./status";

const WAITING: ItemStatus[] = ["pending_reboot", "pending_sign_out", "in_progress"];
const BAD: ItemStatus[] = ["failed", "failed_not_restored", "reverted", "not_effective"];

/** A change's status at the end of its row: green once read back, white while written. */
export function StatusText({ status, text }: { status: ItemStatus; text?: string }) {
  const tone = status === "applied" ? " ok" : status === "writing" ? " now" : BAD.includes(status) ? " bad" : "";
  return (
    <span className={`end st${tone}`}>
      {status === "applied" && <Check />}
      {status === "writing" && <i className="spin" aria-hidden="true" />}
      {WAITING.includes(status) && <Clock />}
      {text ?? statusText(status)}
    </span>
  );
}
