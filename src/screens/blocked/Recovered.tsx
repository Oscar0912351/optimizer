import type { RunSummary_Serialize } from "../../shared/bindings";
import { shortDate } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { useFlow } from "../../app/store";
import { Block } from "./Block";

/** 05 §7.4: an interrupted run was cleaned up at start. */
export function Recovered({ runs }: { runs: RunSummary_Serialize[] }) {
  const backToStart = useFlow((s) => s.backToStart);
  const run = runs[0];
  return (
    <Block
      eyebrow={en.recovered.eyebrow}
      title={en.recovered.title}
      body={en.recovered.body}
      actions={
        <button className="btn btn-1" autoFocus onClick={() => void backToStart()}>
          {en.common.continue}
        </button>
      }
      base={
        run && (
          <span className="num">
            {run.plan === "optimized" ? en.plans.optimized : en.plans.allIn} · {shortDate(run.started_at)} ·{" "}
            {en.idle.applied(run.applied)}
          </span>
        )
      }
    />
  );
}
