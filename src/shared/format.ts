import type { Edition, OsInfo, Probe, SystemProfile } from "./bindings";
import { en } from "./i18n/en";

/** The value when the engine knows it. */
export function known<T>(probe: Probe<T>): T | undefined {
  return "known" in probe ? probe.known : undefined;
}

const integer = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });
const oneDecimal = new Intl.NumberFormat("en-US", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
const date = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric" });

const EDITIONS: Record<Edition, string> = {
  home: "Home",
  pro: "Pro",
  education: "Education",
  enterprise: "Enterprise",
  other: "",
};

/** `Windows 11 Pro 26H2` */
export function windowsName(os: OsInfo): string {
  const edition = known(os.edition);
  return [os.build >= 22000 ? "Windows 11" : "Windows 10", edition ? EDITIONS[edition] : "", known(os.display_version) ?? ""]
    .filter(Boolean)
    .join(" ");
}

/** `build 26300.9974` */
export function windowsBuild(os: OsInfo): string {
  const ubr = known(os.ubr);
  return `build ${os.build}${ubr === undefined ? "" : `.${ubr}`}`;
}

export function shortDate(iso: string): string {
  const at = new Date(iso);
  return Number.isNaN(at.getTime()) ? en.common.dash : date.format(at);
}

/** Decimal gigabytes, as drive makers and Windows Settings count storage. */
export function storageSize(bytes: number): string {
  return bytes >= 1e12 ? `${oneDecimal.format(bytes / 1e12)} TB` : `${integer.format(bytes / 1e9)} GB`;
}

/** Binary gigabytes, as memory is sold. */
export function memorySize(bytes: number): string {
  return `${integer.format(bytes / 2 ** 30)} GB`;
}

/** `Ryzen 7 7700X` from `AMD Ryzen 7 7700X 8-Core Processor`. */
export function cpuName(brand: string): string {
  return brand
    .replace(/\((R|TM)\)/gi, "")
    .replace(/^(AMD|Intel)\s+/i, "")
    .replace(/\s+\d+-Core Processor$/i, "")
    .replace(/\s+(CPU\s+)?@.*$/i, "")
    .replace(/\s+Processor$/i, "")
    .replace(/\s{2,}/g, " ")
    .trim();
}

/** `GeForce RTX 4070` from `NVIDIA GeForce RTX 4070`. */
export function gpuName(name: string): string {
  return name.replace(/^(NVIDIA|AMD|Intel\(R\)|Intel)\s+/i, "").trim();
}

/** The compact hardware line on the plan screen (07 §1.2). */
export function hardwareLine(profile: SystemProfile): { cpu?: string; gpu?: string; memory?: string; memoryKind?: string } {
  const brand = known(profile.cpu.brand);
  const gpus = known(profile.gpus) ?? [];
  const gpu = gpus.find((g) => known(g.kind) === "discrete") ?? gpus[0];
  const gpuLabel = gpu ? known(gpu.name) : undefined;
  const modules = known(profile.memory.modules);
  const total = modules?.length ? modules.reduce((sum, m) => sum + m.size_bytes, 0) : known(profile.memory.total_bytes);
  const first = modules?.[0];
  const kind = first ? known(first.kind) : undefined;
  const speed = first ? known(first.configured_speed_mts) ?? known(first.speed_mts) : undefined;
  return {
    cpu: brand ? cpuName(brand) : undefined,
    gpu: gpuLabel ? gpuName(gpuLabel) : undefined,
    memory: total === undefined ? undefined : memorySize(total),
    memoryKind: kind && kind !== "other" ? `${kind.toUpperCase()}${speed ? `-${speed}` : ""}` : undefined,
  };
}
