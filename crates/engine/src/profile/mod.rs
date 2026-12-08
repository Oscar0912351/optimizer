//! The read-only system scan (02). Produces a `SystemProfile`; writes nothing.

pub(crate) mod apps;
mod cpu;
mod display;
mod environment;
pub use environment::process_is_interactive_user;
mod gpu;
mod memory;
pub(crate) mod network;
mod os;
mod power;
mod probe;
pub(crate) mod security;
mod storage;
pub mod support;
pub mod user;

use std::time::Instant;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

pub use apps::AppsInfo;
pub use cpu::{CpuInfo, CpuVendor};
pub use display::{DisplayInfo, DisplayMode};
pub use environment::{EnvInfo, RebootReason};
pub use gpu::{GpuInfo, GpuKind, GpuVendor};
pub use memory::{FormFactor, MemoryInfo, MemoryKind, MemoryModule};
pub use network::{NetAdapter, NetKind};
pub use os::{Arch, Edition, OsInfo, ProductType};
pub(crate) use power::{active_scheme, source as power_source};
pub use power::{Chassis, Personality, PlatformRole, PowerInfo, PowerScheme, PowerSource};
pub(crate) use probe::{failed, probe, probe_in, ProbeResult};
pub use probe::{Probe, UnknownReason};
pub use security::{
    AntivirusProduct, Conversion, DriveEncryption, Protection, SecureBoot, SecurityInfo, UacInfo,
    VbsStatus,
};
pub use storage::{Bus, DiskInfo, Media, StorageInfo};
pub use support::Unsupported;

use crate::sys::smbios::Smbios;
use crate::sys::wmi::ComScope;

/// Raised whenever the profile's JSON shape changes.
pub const SCHEMA: u32 = 2;

/// The Windows version alone, for the start-up check (07 §5.1).
pub(crate) fn read_os() -> ProbeResult<OsInfo> {
    os::read()
}

/// Everything the scan knows about the machine (02 §6). Fields that can be
/// missing are `Probe`s. Contains no computer name, user name, serial
/// number, MAC or IP address (02 §7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SystemProfile {
    pub schema: u32,
    #[serde(with = "time::serde::rfc3339")]
    #[cfg_attr(feature = "specta", specta(type = String))]
    pub scanned_at: OffsetDateTime,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub duration_ms: u64,
    pub os: OsInfo,
    pub cpu: CpuInfo,
    pub gpus: Probe<Vec<GpuInfo>>,
    pub displays: Probe<Vec<DisplayInfo>>,
    pub memory: MemoryInfo,
    pub storage: StorageInfo,
    pub network: Probe<Vec<NetAdapter>>,
    pub power: PowerInfo,
    pub chassis: Probe<Chassis>,
    pub security: SecurityInfo,
    pub environment: EnvInfo,
    pub apps: AppsInfo,
}

/// Steps reported while scanning (02 §8). The last, tweak state, is
/// reported by `crate::scan::scan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ScanStep {
    Windows,
    Cpu,
    Memory,
    Storage,
    GpuAndDisplays,
    Network,
    Power,
    Security,
    TweakState,
}

impl ScanStep {
    pub const ALL: [ScanStep; 9] = [
        ScanStep::Windows,
        ScanStep::Cpu,
        ScanStep::Memory,
        ScanStep::Storage,
        ScanStep::GpuAndDisplays,
        ScanStep::Network,
        ScanStep::Power,
        ScanStep::Security,
        ScanStep::TweakState,
    ];
}

/// Sent when a step starts. `completed` steps of `total` are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ScanProgress {
    pub step: ScanStep,
    pub completed: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ScanError {
    /// The machine is not supported; nothing else was scanned (02 §2).
    #[error("this PC is not supported")]
    Unsupported { reasons: Vec<Unsupported> },
    /// The Windows version itself could not be read.
    #[error("the Windows version could not be read: {reason}")]
    Version { reason: UnknownReason },
}

/// Scans the machine. Reads only. A failing source makes its field unknown
/// and the scan continues; it stops only when the system is not supported.
/// `package_families` are the packaged apps the catalogue asks about.
pub fn scan(
    package_families: &[String],
    mut on_progress: impl FnMut(ScanProgress),
) -> Result<SystemProfile, ScanError> {
    let started = Instant::now();
    let scanned_at = OffsetDateTime::now_utc();
    let _com = ComScope::enter();
    let total = ScanStep::ALL.len() as u32;
    let mut step = |step: ScanStep| {
        let completed = ScanStep::ALL.iter().position(|s| *s == step).unwrap_or(0) as u32;
        on_progress(ScanProgress {
            step,
            completed,
            total,
        });
    };

    step(ScanStep::Windows);
    let os = os::read().map_err(|reason| ScanError::Version { reason })?;
    support::check(&os).map_err(|reasons| ScanError::Unsupported { reasons })?;
    let smbios = Smbios::read();
    if let Err(reason) = &smbios {
        log::warn!("scan: SMBIOS could not be read: {reason}");
    }
    let environment = environment::read(&smbios);
    let apps = apps::read(package_families, &environment);

    step(ScanStep::Cpu);
    let cpu = cpu::read();

    step(ScanStep::Memory);
    let memory = memory::read(&smbios);

    step(ScanStep::Storage);
    let system_drive = storage::system_drive();
    let storage = storage::read(&system_drive);

    step(ScanStep::GpuAndDisplays);
    let adapters = gpu::read();
    let displays = match &adapters {
        Ok(adapters) => display::read(adapters),
        Err(_) => display::read(&[]),
    };
    let gpus = probe(
        "gpus",
        adapters.map(|a| a.into_iter().map(|a| a.info).collect()),
    );
    let displays = probe("displays", displays);

    step(ScanStep::Network);
    let network = probe("network", network::read());

    step(ScanStep::Power);
    let power = power::read();
    let chassis = probe("chassis", power::chassis(&smbios, &power));

    step(ScanStep::Security);
    let security = security::read(&system_drive);

    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    log::info!("scan: finished in {duration_ms} ms");
    Ok(SystemProfile {
        schema: SCHEMA,
        scanned_at,
        duration_ms,
        os,
        cpu,
        gpus,
        displays,
        memory,
        storage,
        network,
        power,
        chassis,
        security,
        environment,
        apps,
    })
}
