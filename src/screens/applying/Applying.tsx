import type { ItemStatus } from "../../shared/bindings";
import { planName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { useFlow, type Screen } from "../../app/store";
import { statusText } from "../report/status";
import "../scanning/Scanning.css";
import "./Applying.css";

type Props = { screen: Extract<Screen, { name: "applying" }> };

const finished = (status: ItemStatus) => status !== "pending" && status !== "writing";

/** 07 §5.5: the live list from `apply://progress`, in the order the engine applies. */
export function Applying({ screen }: Props) {
  const stopApply = useFlow((s) => s.stopApply);
  const items = screen.run?.items ?? [];
  const status = (tweak: string): ItemStatus => screen.statuses[tweak] ?? "pending";
  const done = items.filter((i) => finished(status(i.tweak))).length;
  const total = items.length;
  const started = items.some((i) => status(i.tweak) !== "pending");
  const writing = items.find((i) => status(i.tweak) === "writing");
  const phases = [...new Set(items.map((i) => i.phase))].sort() as (1 | 2 | 3)[];
  return (
    <main className="screen apply screen-enter">
      <div className="top">
        <div>
          <h1 className="disp">{en.applying.title(planName(screen.kind))}</h1>
          <p className="sub">{en.applying.sub}</p>
        </div>
        <div className="big disp">
          <span className="n num">{done}</span>
          <span className="u num">{en.applying.of(total)}</span>
        </div>
      </div>
      <div className="track" role="progressbar" aria-valuemin={0} aria-valuemax={total} aria-valuenow={done}>
        <i style={{ width: total ? `${(done / total) * 100}%` : "0%" }} />
      </div>
      <div className="phases">
        <span className={started ? "done" : "on"}>
          {started ? <span className="tick" /> : <span className="dot" />}
          {en.applying.phases.restore}
        </span>
        {phases.map((phase) => {
          const own = items.filter((i) => i.phase === phase);
          const state = own.every((i) => finished(status(i.tweak))) ? "done" : own.some((i) => status(i.tweak) !== "pending") ? "on" : "";
          return (
            <span key={phase} className={state}>
              {state === "done" ? <span className="tick" /> : state === "on" ? <span className="dot" /> : <span className="ring" />}
              {en.applying.phases[phase]}
            </span>
          );
        })}
      </div>
      {!started && <p className="starting">{en.applying.starting}</p>}
      <ul className="st scroll" aria-live="polite">
        {items.map((item) => {
          const s = status(item.tweak);
          const now = item === writing;
          const bad = s === "failed" || s === "failed_not_restored";
          return (
            <li key={item.tweak} className={now ? "now" : finished(s) ? "" : "q"}>
              {now ? <span className="dot" /> : finished(s) && !bad ? <span className="tick" /> : <span className="ring" />}
              <span>{tweakTitle(item.tweak)}</span>
              <span className={bad ? "bad" : undefined}>{statusText(s)}</span>
            </li>
          );
        })}
      </ul>
      <div className="foot">
        <span className="meta">{en.applying.stopNote}</span>
        {screen.stopping ? (
          <span className="meta" role="status">
            {en.applying.stopping}
          </span>
        ) : (
          <button className="link" onClick={() => void stopApply()}>
            {en.applying.stop}
          </button>
        )}
      </div>
    </main>
  );
}
