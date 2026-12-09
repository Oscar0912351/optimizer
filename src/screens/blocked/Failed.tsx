import type { CommandError } from "../../shared/bindings";
import { en } from "../../shared/i18n/en";
import { errorText } from "../../shared/ui/parts";
import { useFlow } from "../../app/store";
import { Block } from "./Block";

/** A command failed outside a blocking state (07 §6, Error). */
export function Failed({ error }: { error: CommandError }) {
  const backToStart = useFlow((s) => s.backToStart);
  const scanFailed = error.kind === "scan";
  const unsupported = scanFailed && error.error.error === "unsupported";
  return (
    <Block
      title={unsupported ? en.scan.unsupported : scanFailed ? en.scan.failedTitle : error.kind === "task_running" ? en.errors.taskRunning : en.errors.nothingChanged}
      body={scanFailed || error.kind === "task_running" ? en.errors.nothingChanged : undefined}
      detail={error.kind === "task_running" ? undefined : errorText(error)}
      actions={
        <button className="btn glass" onClick={() => void backToStart()}>
          {en.common.retry}
        </button>
      }
    />
  );
}
