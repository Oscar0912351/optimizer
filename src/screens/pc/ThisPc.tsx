import type { ReactNode } from "react";
import type { Probe, ScanResult_Serialize } from "../../shared/bindings";
import { cpuName, gpuName, known, longDate, memorySize, shortDate, storageSize, windowsName } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { Arrow } from "../../shared/ui/icons";
import { Sheet, Under } from "../../shared/ui/parts";
import { useFlow, type Screen } from "../../app/store";

const dash = en.common.dash;
const p = en.profile;

const onOff = (probe: Probe<boolean>) => {
  const value = known(probe);
  return value === undefined ? dash : value ? p.on : p.off;
};

/** A new scan may start from these screens; elsewhere the engine is busy or a run waits. */
const CAN_SCAN: Screen["name"][] = ["idle", "plan_ready", "report"];

type Row = [label: string, value: ReactNode];

function Section({ title, rows }: { title: string; rows: Row[] }) {
  return (
    <section>
      <h2>{title}</h2>
      <dl className="kv">
        {rows.map(([label, value], i) => (
          <div className="ct" key={i}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

/**
 * 07 §1.2, 07b D11: the whole profile from the newest scan, as a page. What the
 * scan could not read is `—`.
 */
export function ThisPc({ scan }: { scan: ScanResult_Serialize | null }) {
  const scanThisPc = useFlow((s) => s.scanThisPc);
  const canScan = useFlow((s) => CAN_SCAN.includes(s.screen.name));

  if (!scan) {
    return (
      <Under main>
        {canScan && (
          <button className="cta" onClick={() => void scanThisPc()}>
            {en.idle.cta} <Arrow />
          </button>
        )}
      </Under>
    );
  }

  const profile = scan.profile;
  const os = profile.os;
  const ubr = known(os.ubr);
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

  const storage: Row[] = disks.flatMap((disk): Row[] => {
    const media = known(disk.media);
    const bus = known(disk.bus);
    const size = known(disk.size_bytes);
    return [
      [p.drive, known(disk.model) ?? dash],
      [p.type, [bus?.toUpperCase(), media?.toUpperCase(), size ? storageSize(size) : null].filter(Boolean).join(" · ") || dash],
      ...(known(disk.is_system) ? [[p.freeLabel, free === undefined ? dash : storageSize(free)] as Row] : []),
    ];
  });
  const graphics: Row[] = [
    ...gpus.flatMap((gpu): Row[] => {
      const name = known(gpu.name);
      const memory = known(gpu.dedicated_memory_bytes);
      const driver = known(gpu.driver_version);
      const date = known(gpu.driver_date);
      return [
        [p.gpu, [name ? gpuName(name) : dash, memory ? memorySize(memory) : null].filter(Boolean).join(" · ")],
        [
          p.driver,
          <>
            {driver ?? dash} {date && <span>{shortDate(date)}</span>}
          </>,
        ],
      ];
    }),
    ...displays.map((display): Row => {
      const mode = known(display.mode);
      const max = known(display.max_refresh_hz);
      const extra = [mode && max ? p.ofMax(max) : null, known(display.primary) ? p.primary : null].filter(Boolean).join(" · ");
      return [
        known(display.name) ?? p.display,
        <>
          {mode ? `${mode.width} × ${mode.height} · ${mode.refresh_hz} Hz` : dash} {extra && <span>{extra}</span>}
        </>,
      ];
    }),
  ];
  const network: Row[] = nets.map((net): Row => {
    const bps = known(net.link_speed_bps);
    const speedText = bps ? (bps >= 1e9 ? `${bps / 1e9} Gbps` : `${Math.round(bps / 1e6)} Mbps`) : null;
    return [
      p.adapter,
      <>
        {known(net.name) ?? dash} <span>{[p[net.kind], speedText].filter(Boolean).join(" · ")}</span>
      </>,
    ];
  });

  return (
    <>
      <Under>
        <p className="hint num">{p.scannedAt(longDate(profile.scanned_at), (scan.duration_ms / 1000).toFixed(1))}</p>
        {canScan && (
          <button className="btn glass" onClick={() => void scanThisPc()}>
            {en.report.scanAgain}
          </button>
        )}
      </Under>
      <Sheet title={p.title} sub={p.sub}>
        <div className="pc num">
          <div>
            <Section
              title={p.windows}
              rows={[
                [p.edition, windowsName(os)],
                [p.build, `${os.build}${ubr === undefined ? "" : `.${ubr}`}`],
                [p.architecture, os.arch],
              ]}
            />
            <Section
              title={p.cpu}
              rows={[
                [p.processor, brand ? cpuName(brand) : dash],
                [p.coresLabel, p.cores(known(cpu.physical_cores), known(cpu.logical_processors))],
              ]}
            />
            <Section
              title={p.memory}
              rows={[
                [p.installed, total === undefined ? dash : `${memorySize(total)}${kind && kind !== "other" ? ` ${kind.toUpperCase()}${speed ? `-${speed}` : ""}` : ""}`],
                [p.modulesLabel, first ? p.modules(modules.length, memorySize(first.size_bytes)) : dash],
              ]}
            />
            <Section title={p.storage} rows={storage.length > 0 ? storage : [[p.drive, dash]]} />
          </div>
          <div>
            <Section title={p.gpuAndDisplays} rows={graphics.length > 0 ? graphics : [[p.gpu, dash]]} />
            <Section title={p.network} rows={network.length > 0 ? network : [[p.adapter, dash]]} />
            <Section
              title={p.power}
              rows={[
                [p.source, [source ? p[source] : null, chassis ? p[chassis] : null].filter(Boolean).join(" · ") || dash],
                [p.planLabel, scheme ? (known(scheme.name) ?? scheme.guid) : dash],
              ]}
            />
            <Section
              title={p.security}
              rows={[
                [p.defender, `${onOff(sec.realtime_protection)} · ${p.tamper} ${onOff(sec.tamper_protection)}`],
                [p.vbs, `${vbs ? p.vbsState[vbs] : dash} · ${p.memoryIntegrity} ${onOff(sec.memory_integrity_running)}`],
                [p.uac, onOff(sec.uac.enabled)],
                [p.bitlocker, encryption ? (encryption.protection === "off" ? p.off : p.on) : dash],
                [p.secureBoot, secureBoot ? (secureBoot === "unsupported" ? p.unsupported : p[secureBoot]) : dash],
              ]}
            />
          </div>
        </div>
      </Sheet>
    </>
  );
}
