//! Memory: usable total and the installed modules from SMBIOS type 17 (02 §3.1).

use serde::{Deserialize, Serialize};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use super::{probe, Probe, ProbeResult, UnknownReason};
use crate::sys::smbios::{Smbios, Structure};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct MemoryInfo {
    /// Memory Windows can use.
    #[cfg_attr(feature = "specta", specta(type = Probe<specta_typescript::Number>))]
    pub total_bytes: Probe<u64>,
    /// Populated slots only.
    pub modules: Probe<Vec<MemoryModule>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct MemoryModule {
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub size_bytes: u64,
    pub kind: Probe<MemoryKind>,
    pub form_factor: Probe<FormFactor>,
    /// Highest speed the module supports, in MT/s.
    pub speed_mts: Probe<u32>,
    /// Speed the firmware runs it at, in MT/s.
    pub configured_speed_mts: Probe<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Ddr3,
    Ddr4,
    Ddr5,
    Lpddr3,
    Lpddr4,
    Lpddr5,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum FormFactor {
    Dimm,
    Sodimm,
    Camm,
    /// Soldered to the board.
    Chip,
    Other,
}

fn total() -> ProbeResult<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is sized as the API requires.
    unsafe { GlobalMemoryStatusEx(&mut status)? };
    Ok(status.ullTotalPhys)
}

/// Size in bytes, `None` for an empty slot, `Err` when the firmware does not say.
fn module_size(device: &Structure<'_>) -> Result<Option<u64>, UnknownReason> {
    let size = device.word(0x0C).ok_or(UnknownReason::NotSupported)?;
    match size {
        0 => Ok(None),
        0xFFFF => Err(UnknownReason::NotSupported),
        0x7FFF => {
            let extended = device.dword(0x1C).ok_or(UnknownReason::NotSupported)? & 0x7FFF_FFFF;
            Ok(Some(u64::from(extended) << 20))
        }
        size if size & 0x8000 != 0 => Ok(Some(u64::from(size & 0x7FFF) << 10)),
        size => Ok(Some(u64::from(size) << 20)),
    }
}

/// A speed field with its SMBIOS 3.3 extension; 0 means unknown.
fn speed(device: &Structure<'_>, offset: usize, extended: usize) -> ProbeResult<u32> {
    match device.word(offset) {
        Some(0xFFFF) => device
            .dword(extended)
            .filter(|&s| s != 0)
            .ok_or(UnknownReason::NotSupported),
        Some(0) | None => Err(UnknownReason::NotSupported),
        Some(speed) => Ok(u32::from(speed)),
    }
}

fn kind(code: u8) -> ProbeResult<MemoryKind> {
    Ok(match code {
        0x18 => MemoryKind::Ddr3,
        0x1A => MemoryKind::Ddr4,
        0x22 => MemoryKind::Ddr5,
        0x1D => MemoryKind::Lpddr3,
        0x1E => MemoryKind::Lpddr4,
        0x23 => MemoryKind::Lpddr5,
        0x00..=0x02 => return Err(UnknownReason::NotSupported),
        _ => MemoryKind::Other,
    })
}

fn form_factor(code: u8) -> ProbeResult<FormFactor> {
    Ok(match code {
        0x09 => FormFactor::Dimm,
        0x0D => FormFactor::Sodimm,
        0x11 => FormFactor::Camm,
        0x05 | 0x10 | 0x0B => FormFactor::Chip,
        0x00..=0x02 => return Err(UnknownReason::NotSupported),
        _ => FormFactor::Other,
    })
}

pub(crate) fn modules(smbios: &Smbios) -> ProbeResult<Vec<MemoryModule>> {
    let mut modules = Vec::new();
    for device in smbios.structures().iter().filter(|s| s.kind == 17) {
        let Some(size_bytes) = module_size(device)? else {
            continue;
        };
        modules.push(MemoryModule {
            size_bytes,
            kind: probe(
                "memory.module.kind",
                device
                    .byte(0x12)
                    .ok_or(UnknownReason::NotSupported)
                    .and_then(kind),
            ),
            form_factor: probe(
                "memory.module.form_factor",
                device
                    .byte(0x0E)
                    .ok_or(UnknownReason::NotSupported)
                    .and_then(form_factor),
            ),
            speed_mts: probe("memory.module.speed_mts", speed(device, 0x15, 0x54)),
            configured_speed_mts: probe(
                "memory.module.configured_speed_mts",
                speed(device, 0x20, 0x58),
            ),
        });
    }
    if modules.is_empty() {
        return Err(UnknownReason::NotSupported);
    }
    Ok(modules)
}

pub(crate) fn read(smbios: &ProbeResult<Smbios>) -> MemoryInfo {
    MemoryInfo {
        total_bytes: probe("memory.total_bytes", total()),
        modules: probe(
            "memory.modules",
            smbios.as_ref().map_err(Clone::clone).and_then(modules),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table_with_module(size: u16, extended_size: u32, speed: u16, configured: u16) -> Smbios {
        let mut device = vec![0u8; 0x5C];
        device[0] = 17;
        device[1] = 0x5C;
        device[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
        device[0x0E] = 0x09;
        device[0x12] = 0x22;
        device[0x15..0x17].copy_from_slice(&speed.to_le_bytes());
        device[0x1C..0x20].copy_from_slice(&extended_size.to_le_bytes());
        device[0x20..0x22].copy_from_slice(&configured.to_le_bytes());
        device.extend_from_slice(&[0, 0]);
        device.extend_from_slice(&[127, 4, 0, 0, 0, 0]);
        let mut raw = vec![0, 3, 4, 0];
        raw.extend_from_slice(&(device.len() as u32).to_le_bytes());
        raw.extend_from_slice(&device);
        Smbios::from_raw(&raw).unwrap()
    }

    #[test]
    fn reads_a_ddr5_dimm() {
        let modules = modules(&table_with_module(16384, 0, 5600, 5200)).unwrap();
        assert_eq!(modules.len(), 1);
        let module = &modules[0];
        assert_eq!(module.size_bytes, 16 << 30);
        assert_eq!(module.kind, Probe::Known(MemoryKind::Ddr5));
        assert_eq!(module.form_factor, Probe::Known(FormFactor::Dimm));
        assert_eq!(module.speed_mts, Probe::Known(5600));
        assert_eq!(module.configured_speed_mts, Probe::Known(5200));
    }

    #[test]
    fn reads_extended_size_and_skips_empty_slots() {
        let modules = modules(&table_with_module(0x7FFF, 65536, 4800, 0)).unwrap();
        assert_eq!(modules[0].size_bytes, 64 << 30);
        assert_eq!(
            modules[0].configured_speed_mts,
            Probe::Unknown(UnknownReason::NotSupported)
        );
        assert!(super::modules(&table_with_module(0, 0, 0, 0)).is_err());
    }
}
