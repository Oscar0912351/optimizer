import type { RunSummary_Serialize } from "../../shared/bindings";
import { planName, shortDate } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { Arrow } from "../../shared/ui/icons";
import { useFlow } from "../../app/store";
import { Block } from "./Block";

/** 05 §7.4: an interrupted run was cleaned up at start; its report says so (07 §5.1). */
export function Recovered({ runs }: { runs: RunSummary_Serialize[] }) {
  const backToStart = useFlow((s) => s.backToStart);
  const showRecoveredReport = useFlow((s) => s.showRecoveredReport);
  const run = runs[0];
  return (
    <Block
      title={en.recovered.title}
      body={en.recovered.body}
      actions={
        <>
          <button className="btn glass md" onClick={() => void backToStart()}>
            {en.common.continue}
          </button>
          {run && (
            <button className="cta sm" onClick={() => void showRecoveredReport()}>
              {en.recovered.viewReport} <Arrow />
            </button>
          )}
        </>
      }
      base={run && `${planName(run.plan)} · ${shortDate(run.started_at)} · ${en.idle.applied(run.applied)}`}
    />
  );
}
