import type { Cost, OpValue, PlanKind, Plans_Serialize, Probe, SystemProfile_Serialize } from "../../shared/bindings";
import {
  cpuName,
  gpuName,
  hostOf,
  known,
  memorySize,
  opValue,
  pathTail,
  shortDate,
  storageSize,
  targetPlace,
  windowsBuild,
  windowsName,
} from "../../shared/format";
import { en, tweakTitle } from "../../shared/i18n/en";
import { Drawer, Modal } from "../../shared/ui/Overlay";
import { useFlow } from "../../app/store";
import { finishNote } from "./planText";

const dash = en.common.dash;
const onOff = (probe: Probe<boolean>) => {
  const value = known(probe);
  return value === undefined ? dash : value ? en.profile.on : en.profile.off;
};

/** 07 §1.2: the whole profile from the scan. Unknown is `—`. */
export function ProfileDrawer({ profile, onClose }: { profile: SystemProfile_Serialize; onClose: () => void }) {
  const p = en.profile;
  const cpu = profile.cpu;
  const brand = known(cpu.brand);
  const gpus = known(profile.gpus) ?? [];
  const modules = known(profile.memory.modules) ?? [];
  const total = modules.length ? modules.reduce((n, m) => n + m.size_bytes, 0) : known(profile.memory.total_bytes);
  const first = modules[0];
  const kind = first ? known(first.kind) : undefined;
  const speed = first ? (known(first.configured_speed_mts) ?? known(first.speed_mts)) : undefined;
  const disks = known(profile.storage.disks) ?? [];
  const free = known(profile.storage.system_drive_free_bytes);
  const displays = known(profile.displays) ?? [];
  const nets = known(profile.network) ?? [];
  const chassis = known(profile.chassis);
  const source = known(profile.power.source);
  const scheme = known(profile.power.active_scheme);
  const sec = profile.security;
  const vbs = known(sec.vbs);
  const encryption = known(sec.system_drive_encryption);
  const secureBoot = known(sec.secure_boot);
  return (
    <Drawer title={p.title} onClose={onClose}>
      <dl className="dl num">
        <div className="r">
          <dt>{p.windows}</dt>
          <dd>
            {windowsName(profile.os).replace("Windows ", "")}
            <small>
              {windowsBuild(profile.os).replace("build", "Build")} · {profile.os.arch}
            </small>
          </dd>
        </div>
        <div className="r">
          <dt>{p.cpu}</dt>
          <dd>
            {brand ? cpuName(brand) : dash}
            <small>{p.cores(known(cpu.physical_cores), known(cpu.logical_processors))}</small>
          </dd>
        </div>
        <div className="r">
          <dt>{p.gpu}</dt>
          <dd>
            {gpus.length === 0
              ? dash
              : gpus.map((gpu, i) => {
                  const name = known(gpu.name);
                  const memory = known(gpu.dedicated_memory_bytes);
                  const driver = known(gpu.driver_version);
                  const date = known(gpu.driver_date);
                  return (
                    <span key={i}>
                      {name ? gpuName(name) : dash}
                      <small>
                        {[memory ? memorySize(memory) : null, driver ? `driver ${driver}` : null, date ? shortDate(date) : null]
                          .filter(Boolean)
                          .join(" · ") || dash}
                      </small>
                    </span>
                  );
                })}
          </dd>
        </div>
        <div className="r">
          <dt>{p.memory}</dt>
          <dd>
            {total === undefined ? dash : memorySize(total)} {kind && kind !== "other" ? `${kind.toUpperCase()}${speed ? `-${speed}` : ""}` : ""}
            {modules.length > 0 && first && <small>{p.modules(modules.length, memorySize(first.size_bytes))}</small>}
          </dd>
        </div>
        <div className="r">
          <dt>{p.storage}</dt>
          <dd>
            {disks.length === 0
              ? dash
              : disks.map((disk, i) => {
                  const media = known(disk.media);
                  const bus = known(disk.bus);
                  const size = known(disk.size_bytes);
                  return (
                    <span key={i}>
                      {known(disk.model) ?? dash}
                      <small>
                        {[bus?.toUpperCase(), media?.toUpperCase(), size ? storageSize(size) : null, known(disk.is_system) && free !== undefined ? p.free(storageSize(free)) : null]
                          .filter(Boolean)
                          .join(" · ")}
                      </small>
                    </span>
                  );
                })}
          </dd>
        </div>
        <div className="r">
          <dt>{p.displays}</dt>
          <dd>
            {displays.length === 0
              ? dash
              : displays.map((display, i) => {
                  const mode = known(display.mode);
                  const max = known(display.max_refresh_hz);
                  const text = [
                    known(display.name) ?? dash,
                    mode ? `${mode.width} × ${mode.height} · ${mode.refresh_hz} Hz` : null,
                    mode && max && max > mode.refresh_hz ? p.ofMax(max) : null,
                    known(display.primary) ? p.primary : null,
                  ]
                    .filter(Boolean)
                    .join(" · ");
                  return i === 0 ? <span key={i}>{text}</span> : <small key={i}>{text}</small>;
                })}
          </dd>
        </div>
        <div className="r">
          <dt>{p.network}</dt>
          <dd>
            {nets.length === 0
              ? dash
              : nets.map((net, i) => {
                  const speedBps = known(net.link_speed_bps);
                  const speedText = speedBps ? (speedBps >= 1e9 ? `${speedBps / 1e9} Gbps` : `${Math.round(speedBps / 1e6)} Mbps`) : null;
                  return (
                    <span key={i}>
                      {known(net.name) ?? dash}
                      <small>{[p[net.kind], speedText].filter(Boolean).join(" · ")}</small>
                    </span>
                  );
                })}
          </dd>
        </div>
        <div className="r">
          <dt>{p.power}</dt>
          <dd>
            {[chassis ? p[chassis] : null, source ? p[source] : null].filter(Boolean).join(" · ") || dash}
            {scheme && <small>{p.plan(known(scheme.name) ?? scheme.guid)}</small>}
          </dd>
        </div>
        <div className="r">
          <dt>{p.security}</dt>
          <dd>
            {p.defender} {onOff(sec.realtime_protection)} · {p.tamper} {onOff(sec.tamper_protection)}
            <small>
              {p.vbs} {vbs ? p.vbsState[vbs] : dash} · {p.memoryIntegrity} {onOff(sec.memory_integrity_running)} · {p.uac}{" "}
              {onOff(sec.uac.enabled)} · {p.bitlocker} {encryption ? (encryption.protection === "off" ? p.off : p.on) : dash} ·{" "}
              {p.secureBoot} {secureBoot ? (secureBoot === "unsupported" ? p.unsupported : p[secureBoot]) : dash}
            </small>
          </dd>
        </div>
      </dl>
      <p className="drawer-note mute num">
        {p.scanned((profile.duration_ms / 1000).toFixed(1))}
      </p>
    </Drawer>
  );
}

/** 07 §5.4: one tweak, as the catalogue and the scan see it. Nothing can be edited (04 §2). */
export function TweakDrawer({
  plans,
  profile,
  tweak,
  plan,
  onClose,
}: {
  plans: Plans_Serialize;
  profile: SystemProfile_Serialize;
  tweak: string;
  plan: PlanKind;
  onClose: () => void;
}) {
  const schemes = known(profile.power.schemes) ?? [];
  const shown = (change: Plans_Serialize["all_in"]["items"][number]["changes"][number], value: OpValue) => {
    if (change.target.type !== "active_power_scheme" || value.kind !== "guid") return opValue(change.target, value);
    const scheme = schemes.find((s) => s.guid === value.value);
    return (scheme && known(scheme.name)) ?? en.detail.newPlan;
  };
  const info = useFlow((s) => s.catalog[tweak]);
  const openExternal = useFlow((s) => s.openExternal);
  const item = (plan === "optimized" ? plans.optimized : plans.all_in).items.find((i) => i.tweak === tweak);
  const d = en.detail;
  const costs = info?.costs ?? item?.costs ?? [];
  const reboot = info?.reboot ?? item?.reboot ?? "none";
  const irreversible = costs.includes("irreversible");
  const restart = reboot === "required" ? d.restart : reboot === "sign_out" ? d.signOut : d.noRestart;
  const evidence = info?.evidence ?? item?.evidence;
  const effect = info?.effect ?? item?.effect;
  return (
    <Drawer title={tweakTitle(tweak)} onClose={onClose}>
      <p className="drawer-lede">{en.tweaks[tweak]?.body}</p>
      <dl className="dl drawer-dl">
        <div className="r">
          <dt>{d.cost}</dt>
          <dd className={irreversible ? "bad" : undefined}>
            {costs.length === 0 ? en.costs.none : costs.map((c: Cost) => en.costs[c]).join(" · ")}
          </dd>
        </div>
        {evidence && (
          <div className="r">
            <dt>{d.evidence}</dt>
            <dd>
              {evidence === "A" ? d.evidenceA : d.evidenceB}
              <small>{evidence === "A" ? d.evidenceABody : d.evidenceBBody}</small>
            </dd>
          </div>
        )}
        {effect && (
          <div className="r">
            <dt>{d.effect}</dt>
            <dd>{effect === "measured" ? d.measured : d.documented}</dd>
          </div>
        )}
        <div className="r">
          <dt>{d.undo}</dt>
          <dd className={irreversible ? "bad" : undefined}>
            {irreversible ? d.irreversible : d.undoable} · {restart}
          </dd>
        </div>
        {item?.changes.map((change, i) => (
          <div className="r" key={i}>
            <dt>{i === 0 ? `${d.now} → ${d.after}` : ""}</dt>
            <dd>
              {shown(change, change.current)} → {shown(change, change.desired)}
              <small className="mono">{targetPlace(change.target)}</small>
            </dd>
          </div>
        ))}
      </dl>
      {info && info.sources.length > 0 && (
        <>
          <div className="grp-t">{d.sources}</div>
          <ul className="rows sources">
            {info.sources.map((url, index) => (
              <li key={url}>
                <button className="link" onClick={() => void openExternal({ target: "source", tweak, index })}>
                  {hostOf(url)}
                </button>
                <span className="mono">{pathTail(url)}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </Drawer>
  );
}

const CONFIRM_ROWS: { cost: Cost; label: string }[] = [
  { cost: "security", label: en.confirm.lowersSecurity },
  { cost: "feature", label: en.confirm.costsFeatures },
  { cost: "power", label: en.confirm.morePower },
  { cost: "stability", label: en.confirm.lessStable },
];

/** 04 §8: one confirmation for All in, never one per tweak. What cannot be undone is always shown. */
export function ConfirmAllIn({ plans, onClose }: { plans: Plans_Serialize; onClose: () => void }) {
  const applyPlan = useFlow((s) => s.applyPlan);
  const plan = plans.all_in;
  const selected = plan.items.filter((i) => i.selected);
  const irreversible = selected.filter((i) => i.costs.includes("irreversible"));
  const finish = plan.summary.reboot === "required" ? en.confirm.restart : plan.summary.reboot === "sign_out" ? en.confirm.signOut : null;
  const ids = new Set(selected.map((i) => i.tweak));
  return (
    <Modal title={en.confirm.title} wide alert onClose={onClose}>
      <p className="num">{en.confirm.lede(plan.summary.changes, finish ?? finishNote(plan))}</p>
      <div className="scroll">
        <dl className="dl">
          {CONFIRM_ROWS.map(({ cost, label }) => {
            const items = selected.filter((i) => i.costs.includes(cost) && !i.costs.includes("irreversible"));
            if (items.length === 0) return null;
            return (
              <div className="r" key={cost}>
                <dt>{label}</dt>
                <dd>{items.map((i) => tweakTitle(i.tweak)).join(", ")}</dd>
              </div>
            );
          })}
          {irreversible.length > 0 && (
            <div className="r">
              <dt className="bad">{en.confirm.cannotBeUndone}</dt>
              <dd className="num">
                {irreversible.map((i) => tweakTitle(i.tweak)).join(", ")}
                {irreversible.every((i) => i.tweak.startsWith("apps.remove.")) && <small>{en.report.reinstall}</small>}
              </dd>
            </div>
          )}
        </dl>
        {ids.has("security.defender-realtime.off") && <p>{en.confirm.defenderNote}</p>}
        {ids.has("security.bitlocker.off") && <p>{en.confirm.bitlockerNote}</p>}
      </div>
      <div className="acts">
        <button className="link" autoFocus onClick={onClose}>
          {en.confirm.cancel}
        </button>
        <button className="btn btn-1" onClick={() => void applyPlan("all_in")}>
          {en.confirm.apply}
        </button>
      </div>
    </Modal>
  );
}
