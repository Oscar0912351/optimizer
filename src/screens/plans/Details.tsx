import type { Change_Serialize, Cost, OpValue, PlanItem_Serialize, SystemProfile_Serialize } from "../../shared/bindings";
import { hostOf, known, opValue, pathTail, targetPlace } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { Arrow } from "../../shared/ui/icons";
import { useFlow } from "../../app/store";

/**
 * 07 §5.4, 07b D11: one change as the catalogue and the scan see it, opened in
 * its row. Nothing can be edited here (04 §2).
 */
export function Details({ item, profile }: { item: PlanItem_Serialize; profile: SystemProfile_Serialize }) {
  const info = useFlow((s) => s.catalog[item.tweak]);
  const openExternal = useFlow((s) => s.openExternal);
  const d = en.detail;
  const schemes = known(profile.power.schemes) ?? [];
  const shown = (change: Change_Serialize, value: OpValue) => {
    if (change.target.type === "power_mode" && value.kind === "guid") return d.powerModes[value.value.toLowerCase()] ?? opValue(change.target, value);
    if (change.target.type !== "active_power_scheme" || (value.kind !== "guid" && value.kind !== "changed_scheme")) return opValue(change.target, value);
    const scheme = schemes.find((s) => s.guid === value.value);
    const name = (scheme && known(scheme.name)) ?? d.newPlan;
    return value.kind === "changed_scheme" ? `${name} (${d.changedSince})` : name;
  };
  const costs = info?.costs ?? item.costs;
  const reboot = info?.reboot ?? item.reboot;
  const irreversible = costs.includes("irreversible");
  const restart = reboot === "required" ? d.restart : reboot === "sign_out" ? d.signOut : d.noRestart;
  const evidence = info?.evidence ?? item.evidence;
  const effect = info?.effect ?? item.effect;
  return (
    <dl className="more">
      {item.changes.map((change, i) => (
        <div key={i} className="ct">
          <dt>{i === 0 ? d.change : ""}</dt>
          <dd>
            <span className="chg">
              <span>{shown(change, change.current)}</span>
              <Arrow />
              <span className="to">{shown(change, change.desired)}</span>
            </span>
            <small className="mono">{targetPlace(change.target)}</small>
          </dd>
        </div>
      ))}
      <dt>{d.cost}</dt>
      <dd className={irreversible ? "red" : undefined}>{costs.length === 0 ? en.costs.none : costs.map((c: Cost) => en.costs[c]).join(" · ")}</dd>
      <dt>{d.evidence}</dt>
      <dd>
        {evidence === "A" ? d.evidenceA : d.evidenceB}
        <small>{evidence === "A" ? d.evidenceABody : d.evidenceBBody}</small>
      </dd>
      <dt>{d.effect}</dt>
      <dd>{effect === "measured" ? d.measured : d.documented}</dd>
      <dt>{d.undo}</dt>
      <dd className={irreversible ? "red" : undefined}>
        {irreversible ? d.irreversible : d.undoable} · {restart}
      </dd>
      {info && info.sources.length > 0 && (
        <>
          <dt>{d.sources}</dt>
          <dd className="srcs">
            {info.sources.map((url, index) => (
              <button key={url} className="link" title={pathTail(url)} onClick={() => void openExternal({ target: "source", tweak: item.tweak, index })}>
                {hostOf(url)}
              </button>
            ))}
          </dd>
        </>
      )}
    </dl>
  );
}
