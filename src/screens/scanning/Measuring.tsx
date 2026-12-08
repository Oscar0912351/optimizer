import type { MeasureProgress, ScanResult_Serialize } from "../../shared/bindings";
import { hardwareLine, known, windowsBuild, windowsName } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { useFlow } from "../../app/store";
import "./Scanning.css";

type Props = { scan: ScanResult_Serialize; progress: MeasureProgress | null };

/**
 * 07 §5.3, phase B. Completely still (06 §4.1): only the countdown changes,
 * once a second, from `measure://progress`. No animation and no timer.
 */
export function Measuring({ scan, progress }: Props) {
  const skipMeasurement = useFlow((s) => s.skipMeasurement);
  const hw = hardwareLine(scan.profile);
  const power = known(scan.profile.power.source);
  const finishing = progress?.step === "finishing";
  return (
    <main className="screen meas">
      <div>
        <div className={`count disp num${finishing ? " finishing" : ""}`} aria-live="off">
          {finishing ? (
            en.measure.finishing
          ) : (
            <>
              {progress?.remaining_s ?? 30}
              <small>{en.measure.seconds}</small>
            </>
          )}
        </div>
        <h1 className="disp">{en.measure.title}</h1>
        <p className="sub">{en.measure.body}</p>
      </div>
      <aside>
        <dl className="facts num">
          <div className="r">
            <dt>{en.measure.thisPc}</dt>
            <dd>{[hw.cpu, hw.gpu].filter(Boolean).join(" · ") || en.common.dash}</dd>
          </div>
          <div className="r">
            <dt>{en.scan.steps.memory}</dt>
            <dd>{[hw.memory, hw.memoryKind].filter(Boolean).join(" ") || en.common.dash}</dd>
          </div>
          <div className="r">
            <dt>{en.measure.power}</dt>
            <dd>{power === "ac" ? en.measure.ac : power === "battery" ? en.measure.battery : en.common.dash}</dd>
          </div>
          <div className="r">
            <dt>{en.scan.steps.windows}</dt>
            <dd>
              {windowsName(scan.profile.os).replace("Windows ", "")} · {windowsBuild(scan.profile.os).replace("build ", "")}
            </dd>
          </div>
        </dl>
        <p className="skip">
          <button className="link" onClick={() => void skipMeasurement()}>
            {en.measure.skip}
          </button>
        </p>
      </aside>
    </main>
  );
}
