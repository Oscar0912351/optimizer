import type { ScanProgress, ScanStep } from "../../shared/bindings";
import { en } from "../../shared/i18n/en";
import "./Scanning.css";

const STEPS = Object.keys(en.scan.steps) as ScanStep[];

/** 07 §5.3, phase A. `completed` steps of `total` are done. */
export function Scanning({ progress }: { progress: ScanProgress | null }) {
  const completed = progress?.completed ?? 0;
  const total = progress?.total ?? STEPS.length;
  return (
    <main className="screen scan screen-enter">
      <h1 className="disp">{en.scan.title}</h1>
      <p className="sub">{en.scan.sub}</p>
      <div className="track" role="progressbar" aria-valuemin={0} aria-valuemax={total} aria-valuenow={completed}>
        <i style={{ width: `${(completed / total) * 100}%` }} />
      </div>
      <ul className="steps">
        {STEPS.map((step, index) => {
          const state = index < completed ? "done" : index === completed ? "now" : "wait";
          return (
            <li key={step} className={state}>
              {state === "done" ? <span className="tick" /> : state === "now" ? <span className="dot" /> : <span className="ring" />}
              <span>{en.scan.steps[step]}</span>
              <span className="v">{state === "now" ? en.scan.reading : ""}</span>
            </li>
          );
        })}
      </ul>
    </main>
  );
}
