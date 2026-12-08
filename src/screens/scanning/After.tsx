import { duration, longDate, planName } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { useFlow, type Screen } from "../../app/store";
import "./Scanning.css";

type Props = { screen: Extract<Screen, { name: "after" }> };

/**
 * 06 §4.2, §4.3: the wait before the after measurement, then the same still
 * screen as before (07 §4). Only the countdown changes, from `measure://progress`.
 */
export function After({ screen }: Props) {
  const skipMeasurement = useFlow((s) => s.skipMeasurement);
  const progress = screen.progress;
  const settling = progress === null || progress.step === "settling";
  const afterRestart = screen.run.confirmed_at !== null;
  const remaining = progress?.remaining_s ?? (afterRestart ? null : 10);
  const title = !settling ? en.after.title : afterRestart ? en.after.startupTitle : en.after.settlingTitle;
  const body = !settling ? en.after.body : afterRestart ? en.after.startupBody : en.after.settlingBody;
  const applied = screen.run.items.filter((i) => i.status === "applied").length;
  return (
    <main className="screen meas">
      <div>
        <div className={`count disp num${progress?.step === "finishing" ? " finishing" : ""}${remaining !== null && remaining >= 60 ? " long" : ""}`} aria-live="off">
          {progress?.step === "finishing" ? (
            en.measure.finishing
          ) : remaining === null ? (
            en.common.dash
          ) : remaining >= 60 ? (
            duration(remaining)
          ) : (
            <>
              {remaining}
              <small>{en.measure.seconds}</small>
            </>
          )}
        </div>
        <h1 className="disp">{title}</h1>
        <p className="sub">{body}</p>
        {settling && afterRestart && remaining !== null && <p className="sub num">{en.after.remaining(duration(remaining))}</p>}
      </div>
      <aside>
        <dl className="facts num">
          <div className="r">
            <dt>{en.after.plan}</dt>
            <dd>{en.report.when(planName(screen.run.plan), longDate(screen.run.started_at))}</dd>
          </div>
          <div className="r">
            <dt>{en.report.groups.applied}</dt>
            <dd>{applied}</dd>
          </div>
        </dl>
        <p className="skip">
          <button className="link" onClick={() => void skipMeasurement()}>
            {settling && afterRestart ? en.after.withoutWaiting : en.after.skip}
          </button>
        </p>
      </aside>
    </main>
  );
}
