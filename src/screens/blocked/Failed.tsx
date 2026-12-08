import type { CommandError } from "../../shared/bindings";
import { en } from "../../shared/i18n/en";
import { useFlow } from "../../app/store";
import { Block } from "./Block";

/** The engine's own error text, for support; the title stays plain English. */
export function errorText(error: CommandError): string {
  switch (error.kind) {
    case "task_running":
      return en.errors.taskRunning;
    case "internal":
      return `${en.errors.internal} ${error.message}`;
    case "no_scan":
      return en.scan.failedTitle;
    case "scan":
    case "measure":
    case "apply":
    case "restart":
      return JSON.stringify(error.error);
  }
}

/** A command failed outside a blocking state (07 §6, Error). */
export function Failed({ error }: { error: CommandError }) {
  const backToStart = useFlow((s) => s.backToStart);
  const scanFailed = error.kind === "scan";
  const unsupported = scanFailed && error.error.error === "unsupported";
  return (
    <Block
      eyebrow={en.errors.title}
      title={unsupported ? en.scan.unsupported : scanFailed ? en.scan.failedTitle : en.errors.title}
      body={error.kind === "task_running" ? en.errors.taskRunning : en.errors.nothingChanged}
      detail={errorText(error)}
      actions={
        <button className="btn btn-1" autoFocus onClick={() => void backToStart()}>
          {en.common.retry}
        </button>
      }
    />
  );
}
