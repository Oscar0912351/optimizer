import type { RunSummary_Serialize } from "../../shared/bindings";
import { planName, shortDate } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { Under } from "../../shared/ui/parts";
import { useFlow } from "../../app/store";

/** 07b §10.2: the dial is the button. Under it stand one line and the last run. */
export function Idle({ last }: { last: RunSummary_Serialize | null }) {
  const openHistoryRun = useFlow((s) => s.openHistoryRun);
  return (
    <Under main>
      <p className="hint wide">{en.idle.hint}</p>
      {last && (
        <p className="last num">
          <span>
            {en.idle.lastRun}: {planName(last.plan)} · {shortDate(last.started_at)} · {en.idle.applied(last.applied)}
            {last.state === "interrupted" && ` · ${en.idle.interrupted}`}
          </span>
          <button className="link" onClick={() => void openHistoryRun(last.id)}>
            {en.recovered.viewReport}
          </button>
        </p>
      )}
    </Under>
  );
}
