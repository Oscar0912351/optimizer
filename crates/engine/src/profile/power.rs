//! Power source, battery, power plans, Modern Standby and the chassis
//! (02 §3.1).

use serde::{Deserialize, Serialize};
use windows::core::GUID;
use windows::Win32::Foundation::{
    LocalFree, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HLOCAL,
};
use windows::Win32::System::Power::{
    CallNtPowerInformation, GetSystemPowerStatus, PowerDeterminePlatformRoleEx, PowerEnumerate,
    PowerGetActiveScheme, PowerReadACValueIndex, PowerReadFriendlyName, SystemPowerCapabilities,
    ACCESS_SCHEME, POWER_PLATFORM_ROLE_V2, SYSTEM_POWER_CAPABILITIES, SYSTEM_POWER_STATUS,
};

use super::{failed, probe, Probe, ProbeResult, UnknownReason};
use crate::sys::smbios::Smbios;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PowerInfo {
    pub source: Probe<PowerSource>,
    pub has_battery: Probe<bool>,
    pub active_scheme: Probe<PowerScheme>,
    pub schemes: Probe<Vec<PowerScheme>>,
    /// Modern Standby (S0 low power idle). Such machines only allow Balanced
    /// and plans derived from it (03 §4).
    pub modern_standby: Probe<bool>,
    pub platform_role: Probe<PlatformRole>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    Ac,
    Battery,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PowerScheme {
    /// Lower-case GUID without braces.
    pub guid: String,
    pub name: Probe<String>,
    /// The base plan Windows considers the scheme derived from. A copy of
    /// Balanced keeps `balanced` (03 §4.1).
    pub personality: Probe<Personality>,
}

/// `GUID_POWERSCHEME_PERSONALITY` of a scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Personality {
    PowerSaver,
    HighPerformance,
    Balanced,
}

const NO_SUBGROUP: GUID = GUID::from_u128(0xfea3413e_7e05_4911_9a71_700331f1c294);
const PERSONALITY: GUID = GUID::from_u128(0x245d8541_3943_4422_b025_13a784f679b7);

fn personality(scheme: &GUID) -> ProbeResult<Personality> {
    let mut index = 0u32;
    // SAFETY: plain output value.
    let status = unsafe {
        PowerReadACValueIndex(
            None,
            Some(scheme),
            Some(&NO_SUBGROUP),
            Some(&PERSONALITY),
            &mut index,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(crate::sys::win32(status));
    }
    match index {
        0 => Ok(Personality::PowerSaver),
        1 => Ok(Personality::HighPerformance),
        2 => Ok(Personality::Balanced),
        other => Err(failed(&format!("unknown power plan personality {other}"))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum PlatformRole {
    Desktop,
    Mobile,
    Workstation,
    Slate,
    Server,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Chassis {
    Desktop,
    Laptop,
    Tablet,
}

pub(crate) fn guid_text(guid: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7]
    )
}

struct Capabilities {
    battery: bool,
    modern_standby: bool,
}

fn capabilities() -> ProbeResult<Capabilities> {
    // The structure holds BOOLEANs; it is read as bytes so no value is
    // reinterpreted as a Rust bool.
    let mut raw = vec![0u8; size_of::<SYSTEM_POWER_CAPABILITIES>()];
    // SAFETY: the output buffer is exactly the structure's size.
    unsafe {
        CallNtPowerInformation(
            SystemPowerCapabilities,
            None,
            0,
            Some(raw.as_mut_ptr().cast()),
            raw.len() as u32,
        )
        .ok()?;
    }
    let battery = raw[std::mem::offset_of!(SYSTEM_POWER_CAPABILITIES, SystemBatteriesPresent)] != 0;
    let modern_standby = raw[std::mem::offset_of!(SYSTEM_POWER_CAPABILITIES, AoAc)] != 0;
    Ok(Capabilities {
        battery,
        modern_standby,
    })
}

pub(crate) fn source() -> ProbeResult<PowerSource> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: plain output structure.
    unsafe { GetSystemPowerStatus(&mut status)? };
    match status.ACLineStatus {
        0 => Ok(PowerSource::Battery),
        1 => Ok(PowerSource::Ac),
        _ => Err(failed("power source is reported as unknown")),
    }
}

fn friendly_name(scheme: &GUID) -> ProbeResult<String> {
    let mut size = 0u32;
    // SAFETY: the first call reports the size in bytes; the second fills a
    // buffer of that size with UTF-16.
    unsafe {
        let status = PowerReadFriendlyName(None, Some(scheme), None, None, None, &mut size);
        if status != ERROR_SUCCESS && status != ERROR_MORE_DATA {
            return Err(crate::sys::win32(status));
        }
        let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
        let status = PowerReadFriendlyName(
            None,
            Some(scheme),
            None,
            None,
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
        );
        if status != ERROR_SUCCESS {
            return Err(crate::sys::win32(status));
        }
        crate::sys::clean(&crate::sys::from_wide(&buffer))
            .ok_or_else(|| failed("power plan has no name"))
    }
}

fn scheme(guid: &GUID) -> PowerScheme {
    PowerScheme {
        guid: guid_text(guid),
        name: probe("power.scheme.name", friendly_name(guid)),
        personality: probe("power.scheme.personality", personality(guid)),
    }
}

pub(crate) fn active_scheme() -> ProbeResult<PowerScheme> {
    let mut active: *mut GUID = std::ptr::null_mut();
    // SAFETY: the GUID is allocated by the API and freed with LocalFree.
    unsafe {
        let status = PowerGetActiveScheme(None, &mut active);
        if status != ERROR_SUCCESS {
            return Err(crate::sys::win32(status));
        }
        if active.is_null() {
            return Err(failed("no active power plan"));
        }
        let guid = *active;
        let _ = LocalFree(Some(HLOCAL(active.cast())));
        Ok(scheme(&guid))
    }
}

fn schemes() -> ProbeResult<Vec<PowerScheme>> {
    let mut found = Vec::new();
    for index in 0.. {
        let mut guid = GUID::zeroed();
        let mut size = size_of::<GUID>() as u32;
        // SAFETY: the buffer is one GUID, as the size says.
        let status = unsafe {
            PowerEnumerate(
                None,
                None,
                None,
                ACCESS_SCHEME,
                index,
                Some((&raw mut guid).cast()),
                &mut size,
            )
        };
        match status {
            ERROR_SUCCESS => found.push(scheme(&guid)),
            ERROR_NO_MORE_ITEMS => break,
            status => return Err(crate::sys::win32(status)),
        }
    }
    Ok(found)
}

fn platform_role() -> PlatformRole {
    // SAFETY: no arguments besides the version.
    match unsafe { PowerDeterminePlatformRoleEx(POWER_PLATFORM_ROLE_V2) }.0 {
        1 => PlatformRole::Desktop,
        2 => PlatformRole::Mobile,
        3 => PlatformRole::Workstation,
        4 | 5 | 7 => PlatformRole::Server,
        8 => PlatformRole::Slate,
        _ => PlatformRole::Other,
    }
}

pub(crate) fn read() -> PowerInfo {
    let capabilities = capabilities();
    PowerInfo {
        source: probe("power.source", source()),
        has_battery: probe(
            "power.has_battery",
            capabilities
                .as_ref()
                .map(|c| c.battery)
                .map_err(Clone::clone),
        ),
        active_scheme: probe("power.active_scheme", active_scheme()),
        schemes: probe("power.schemes", schemes()),
        modern_standby: probe(
            "power.modern_standby",
            capabilities.map(|c| c.modern_standby),
        ),
        platform_role: Probe::Known(platform_role()),
    }
}

/// The chassis class the SMBIOS type 3 enclosure type names.
fn enclosure(code: u8) -> Option<Chassis> {
    match code & 0x7F {
        3..=7 | 13 | 15 | 16 | 24 | 35 | 36 => Some(Chassis::Desktop),
        8..=10 | 14 | 31 | 32 => Some(Chassis::Laptop),
        30 => Some(Chassis::Tablet),
        _ => None,
    }
}

fn role_chassis(role: PlatformRole) -> Option<Chassis> {
    match role {
        PlatformRole::Desktop | PlatformRole::Workstation => Some(Chassis::Desktop),
        PlatformRole::Mobile => Some(Chassis::Laptop),
        PlatformRole::Slate => Some(Chassis::Tablet),
        PlatformRole::Server | PlatformRole::Other => None,
    }
}

/// Desktop, laptop or tablet from the enclosure type, the platform role and
/// the battery. When they disagree in a way the battery cannot settle, the
/// chassis is unknown rather than guessed.
pub(crate) fn chassis_from(
    enclosure_code: Option<u8>,
    role: Option<PlatformRole>,
    battery: Option<bool>,
) -> ProbeResult<Chassis> {
    let from_enclosure = enclosure_code.and_then(enclosure);
    let from_role = role.and_then(role_chassis);
    let portable = |c: Chassis| c != Chassis::Desktop;
    let fits_battery = |c: Chassis| battery.is_none_or(|b| b == portable(c));
    match (from_enclosure, from_role) {
        (Some(a), Some(b)) if a == b => Ok(a),
        (Some(a), Some(b)) if portable(a) && portable(b) => Ok(a),
        (Some(a), _) if fits_battery(a) => Ok(a),
        (None, Some(b)) if fits_battery(b) => Ok(b),
        (None, None) => Err(UnknownReason::NotSupported),
        _ => Err(failed("enclosure type, platform role and battery disagree")),
    }
}

pub(crate) fn chassis(smbios: &ProbeResult<Smbios>, power: &PowerInfo) -> ProbeResult<Chassis> {
    let enclosure_code = smbios.as_ref().ok().and_then(|s| {
        s.structures()
            .into_iter()
            .find(|s| s.kind == 3)
            .and_then(|s| s.byte(0x05))
    });
    chassis_from(
        enclosure_code,
        power.platform_role.known().copied(),
        power.has_battery.known().copied(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chassis_agrees_or_stays_unknown() {
        assert_eq!(
            chassis_from(Some(3), Some(PlatformRole::Desktop), Some(false)),
            Ok(Chassis::Desktop)
        );
        assert_eq!(
            chassis_from(Some(10), Some(PlatformRole::Mobile), Some(true)),
            Ok(Chassis::Laptop)
        );
        assert_eq!(
            chassis_from(Some(31), Some(PlatformRole::Slate), Some(true)),
            Ok(Chassis::Laptop)
        );
        // A VM often reports "Other" as enclosure.
        assert_eq!(
            chassis_from(Some(1), Some(PlatformRole::Desktop), Some(false)),
            Ok(Chassis::Desktop)
        );
        // A desktop with a UPS reported as battery and a desktop role.
        assert!(chassis_from(Some(1), Some(PlatformRole::Desktop), Some(true)).is_err());
        assert_eq!(
            chassis_from(None, None, None),
            Err(UnknownReason::NotSupported)
        );
    }

    #[test]
    fn guid_text_is_lower_case_without_braces() {
        let balanced = GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e);
        assert_eq!(guid_text(&balanced), "381b4222-f694-41f0-9685-ff5bb260df2e");
    }
}
