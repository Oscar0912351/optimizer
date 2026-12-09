import { en } from "../../shared/i18n/en";
import { Under } from "../../shared/ui/parts";
import { useFlow } from "../../app/store";

/**
 * 07 §5.3, phase B. Completely still (06 §4.1): only the dial's countdown
 * changes, once a second, from `measure://progress`. No animation and no timer.
 */
export function Measuring() {
  const skipMeasurement = useFlow((s) => s.skipMeasurement);
  return (
    <Under main>
      <p className="hint">{en.measure.hint}</p>
      <button className="btn glass" onClick={() => void skipMeasurement()}>
        {en.measure.skip}
      </button>
    </Under>
  );
}
