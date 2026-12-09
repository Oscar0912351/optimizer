import { useEffect, useRef } from "react";
import type { ItemStatus } from "../../shared/bindings";
import { planName } from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { Dot, Group, Sheet, Under } from "../../shared/ui/parts";
import { statusSeg } from "../../app/dial";
import { useFlow, type Screen } from "../../app/store";
import { StatusText } from "../report/StatusText";

type Props = { screen: Extract<Screen, { name: "applying" }> };

/** 07 §5.5: the live list from `apply://progress`, in the order the engine applies. */
export function Applying({ screen }: Props) {
  const stopApply = useFlow((s) => s.stopApply);
  const items = screen.run?.items ?? [];
  const status = (tweak: string): ItemStatus => screen.statuses[tweak] ?? "pending";
  const started = items.some((i) => status(i.tweak) !== "pending");
  const writing = items.find((i) => status(i.tweak) === "writing");
  const phases = [...new Set(items.map((i) => i.phase))].sort() as (1 | 2 | 3)[];
  const now = useRef<HTMLLIElement>(null);

  // The change being written stays in view.
  useEffect(() => {
    now.current?.scrollIntoView({ block: "nearest" });
  }, [writing?.tweak]);

  return (
    <>
      <Under>
        <p className="hint">{en.applying.sub}</p>
        {screen.stopping ? (
          <p className="hint" role="status">
            {en.applying.stopping}
          </p>
        ) : (
          <button className="btn glass" onClick={() => void stopApply()}>
            {en.applying.stop}
          </button>
        )}
      </Under>
      <Sheet title={en.applying.title(planName(screen.kind))} sub={!started ? en.applying.starting : en.applying.phases[(writing?.phase ?? phases[phases.length - 1] ?? 1) as 1 | 2 | 3]} busy>
        <div className="list" aria-live="polite">
          {phases.map((phase) => {
            const own = items.filter((i) => i.phase === phase);
            return (
              <section key={phase}>
                <Group title={en.applying.phases[phase]} note={own.length} />
                <ul>
                  {own.map((item) => {
                    const s = status(item.tweak);
                    return (
                      <li key={item.tweak} ref={item === writing ? now : undefined} className={`row${s === "pending" ? " q" : ""}`}>
                        <Dot color={statusSeg(s)} />
                        <span className="t">{tweakTitle(item.tweak)}</span>
                        <StatusText status={s} />
                        <span className="b">{en.tweaks[item.tweak]?.body}</span>
                      </li>
                    );
                  })}
                </ul>
              </section>
            );
          })}
        </div>
        <div className="sf">{en.applying.stopNote}</div>
      </Sheet>
    </>
  );
}
