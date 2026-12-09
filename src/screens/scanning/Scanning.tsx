import type { ScanProgress } from "../../shared/bindings";
import { en } from "../../shared/i18n/en";
import { Check } from "../../shared/ui/icons";
import { Dot, Sheet, Under } from "../../shared/ui/parts";
import { SCAN_STEPS } from "../../app/dial";

/** 07 §5.3, phase A: one row and one segment on the dial per step. */
export function Scanning({ progress }: { progress: ScanProgress | null }) {
  const completed = progress?.completed ?? 0;
  return (
    <>
      <Under>
        <p className="hint">{en.scan.sub}</p>
      </Under>
      <Sheet title={en.scan.title} sub={en.scan.what} busy>
        <ul className="list">
          {SCAN_STEPS.map((step, index) => {
            const state = index < completed ? "done" : index === completed ? "now" : "wait";
            return (
              <li key={step} className={`row one${state === "wait" ? " q" : ""}`}>
                <Dot color={state === "done" ? "ember" : state === "now" ? "hot" : "dim"} />
                <span className="t">{en.scan.steps[step]}</span>
                {state === "done" && (
                  <span className="end st ok">
                    <Check />
                    <span className="sr">{en.scan.stepRead}</span>
                  </span>
                )}
                {state === "now" && (
                  <span className="end st now">
                    <i className="spin" aria-hidden="true" />
                    {en.scan.reading}
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      </Sheet>
    </>
  );
}
