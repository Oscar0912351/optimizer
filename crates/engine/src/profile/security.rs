//! Defender, other antivirus, VBS, UAC, BitLocker and Secure Boot (02 §3.2).

use serde::{Deserialize, Serialize};
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ENVVAR_NOT_FOUND, ERROR_INVALID_FUNCTION};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::SystemInformation::{
    FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType, FIRMWARE_TYPE,
};
use windows::Win32::System::WindowsProgramming::GetFirmwareEnvironmentVariableW;

use super::{failed, probe, Probe, ProbeResult, UnknownReason};
use crate::sys::registry;
use crate::sys::token::{is_elevated, PrivilegeGuard};
use crate::sys::wmi::Wmi;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SecurityInfo {
    /// Read from Defender's documented status class, not from the registry
    /// value under `Windows Defender\Features` (02 §3.2).
    pub tamper_protection: Probe<bool>,
    pub realtime_protection: Probe<bool>,
    /// Defender's running mode, for example `Normal` or `Passive Mode`.
    pub defender_mode: Probe<String>,
    /// Antivirus products registered with Windows Security.
    pub antivirus: Probe<Vec<AntivirusProduct>>,
    pub vbs: Probe<VbsStatus>,
    pub memory_integrity_running: Probe<bool>,
    pub uac: UacInfo,
    pub system_drive_encryption: Probe<DriveEncryption>,
    pub secure_boot: Probe<SecureBoot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AntivirusProduct {
    pub name: String,
    pub enabled: bool,
    pub is_defender: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum VbsStatus {
    Off,
    EnabledNotRunning,
    Running,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct UacInfo {
    pub enabled: Probe<bool>,
    /// `ConsentPromptBehaviorAdmin`: 0 elevates without asking, 5 is the
    /// Windows default.
    pub admin_prompt: Probe<u32>,
    pub secure_desktop: Probe<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DriveEncryption {
    pub protection: Protection,
    pub conversion: Conversion,
    /// The drive encrypts itself (eDrive). Software encryption is what costs
    /// SSD performance (03 §4.5).
    pub hardware: Probe<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Protection {
    Off,
    On,
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Conversion {
    FullyDecrypted,
    FullyEncrypted,
    Encrypting,
    Decrypting,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum SecureBoot {
    On,
    Off,
    /// Legacy BIOS boot, or firmware without Secure Boot.
    Unsupported,
}

pub(crate) const DEFENDER: &str = r"ROOT\Microsoft\Windows\Defender";
pub(crate) const SECURITY_CENTER: &str = r"ROOT\SecurityCenter2";
const DEVICE_GUARD: &str = r"ROOT\Microsoft\Windows\DeviceGuard";
const VOLUME_ENCRYPTION: &str = r"ROOT\CIMV2\Security\MicrosoftVolumeEncryption";
const UAC_POLICIES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const EFI_GLOBAL_VARIABLE: &str = "{8be4df61-93ca-11d2-aa0d-00e098032b8c}";

fn with_wmi(wmi: &ProbeResult<Wmi>) -> ProbeResult<&Wmi> {
    wmi.as_ref().map_err(Clone::clone)
}

fn required<T>(value: ProbeResult<Option<T>>, what: &str) -> ProbeResult<T> {
    value?.ok_or_else(|| failed(&format!("{what} is not reported")))
}

struct Defender {
    tamper: ProbeResult<bool>,
    realtime: ProbeResult<bool>,
    mode: ProbeResult<String>,
}

fn defender(wmi: &ProbeResult<Wmi>) -> Defender {
    let row = wmi.as_ref().map_err(Clone::clone).and_then(|wmi| {
        wmi.query(DEFENDER, "SELECT IsTamperProtected, RealTimeProtectionEnabled, AMRunningMode FROM MSFT_MpComputerStatus")?
            .into_iter()
            .next()
            .ok_or(UnknownReason::NotSupported)
    });
    match row {
        Ok(row) => Defender {
            tamper: required(row.bool("IsTamperProtected"), "IsTamperProtected"),
            realtime: required(
                row.bool("RealTimeProtectionEnabled"),
                "RealTimeProtectionEnabled",
            ),
            mode: required(row.string("AMRunningMode"), "AMRunningMode"),
        },
        Err(reason) => Defender {
            tamper: Err(reason.clone()),
            realtime: Err(reason.clone()),
            mode: Err(reason),
        },
    }
}

/// `productState` bits 12–15 are the real-time state; 1 means on.
fn product_enabled(state: u32) -> bool {
    (state >> 12) & 0xF == 1
}

fn antivirus(wmi: &Wmi) -> ProbeResult<Vec<AntivirusProduct>> {
    let rows = wmi.query(
        SECURITY_CENTER,
        "SELECT displayName, productState, pathToSignedProductExe FROM AntiVirusProduct",
    )?;
    rows.iter()
        .map(|row| {
            let name = required(row.string("displayName"), "displayName")?;
            let state = required(row.u32("productState"), "productState")?;
            let path = row.string("pathToSignedProductExe")?.unwrap_or_default();
            Ok(AntivirusProduct {
                name,
                enabled: product_enabled(state),
                is_defender: path.to_ascii_lowercase().starts_with("windowsdefender://"),
            })
        })
        .collect()
}

/// Device Guard: VBS status and whether Memory Integrity (service 2) runs.
fn device_guard(wmi: &Wmi) -> ProbeResult<(VbsStatus, bool)> {
    let row = wmi
        .query(DEVICE_GUARD, "SELECT VirtualizationBasedSecurityStatus, SecurityServicesRunning FROM Win32_DeviceGuard")?
        .into_iter()
        .next()
        .ok_or(UnknownReason::NotSupported)?;
    let vbs = match required(
        row.u32("VirtualizationBasedSecurityStatus"),
        "VirtualizationBasedSecurityStatus",
    )? {
        0 => VbsStatus::Off,
        1 => VbsStatus::EnabledNotRunning,
        2 => VbsStatus::Running,
        other => return Err(failed(&format!("unknown VBS status {other}"))),
    };
    let running = row
        .u32_array("SecurityServicesRunning")?
        .unwrap_or_default();
    Ok((vbs, running.contains(&2)))
}

pub(crate) fn encryption(wmi: &Wmi, drive: &str) -> ProbeResult<DriveEncryption> {
    if !is_elevated() {
        return Err(UnknownReason::NeedsElevation);
    }
    let query = format!("SELECT ProtectionStatus, ConversionStatus, EncryptionMethod FROM Win32_EncryptableVolume WHERE DriveLetter = '{drive}'");
    let row = wmi
        .query(VOLUME_ENCRYPTION, &query)?
        .into_iter()
        .next()
        .ok_or(UnknownReason::NotSupported)?;
    let protection = match required(row.u32("ProtectionStatus"), "ProtectionStatus")? {
        0 => Protection::Off,
        1 => Protection::On,
        2 => Protection::Locked,
        other => return Err(failed(&format!("unknown protection status {other}"))),
    };
    let conversion = match required(row.u32("ConversionStatus"), "ConversionStatus")? {
        0 => Conversion::FullyDecrypted,
        1 => Conversion::FullyEncrypted,
        2 => Conversion::Encrypting,
        3 => Conversion::Decrypting,
        4 | 5 => Conversion::Paused,
        other => return Err(failed(&format!("unknown conversion status {other}"))),
    };
    // EncryptionMethod 5 is HARDWARE_ENCRYPTION; 0 means not encrypted.
    let hardware = required(row.u32("EncryptionMethod"), "EncryptionMethod").map(|m| m == 5);
    Ok(DriveEncryption {
        protection,
        conversion,
        hardware: probe("security.system_drive_encryption.hardware", hardware),
    })
}

fn secure_boot() -> ProbeResult<SecureBoot> {
    let mut firmware = FIRMWARE_TYPE::default();
    // SAFETY: plain output value.
    unsafe { GetFirmwareType(&mut firmware)? };
    if firmware == FirmwareTypeBios {
        return Ok(SecureBoot::Unsupported);
    }
    if firmware != FirmwareTypeUefi {
        return Err(failed("firmware type is unknown"));
    }
    if !is_elevated() {
        return Err(UnknownReason::NeedsElevation);
    }
    // Reading a UEFI variable needs SeSystemEnvironmentPrivilege enabled in
    // the process token. It is enabled only for this read.
    let _privilege = PrivilegeGuard::enable(w!("SeSystemEnvironmentPrivilege"))?;
    let name = crate::sys::wide("SecureBoot");
    let namespace = crate::sys::wide(EFI_GLOBAL_VARIABLE);
    let mut value = 0u8;
    // SAFETY: the buffer is one byte, as the size says.
    let read = unsafe {
        GetFirmwareEnvironmentVariableW(
            windows::core::PCWSTR(name.as_ptr()),
            windows::core::PCWSTR(namespace.as_ptr()),
            Some((&raw mut value).cast()),
            1,
        )
    };
    if read == 0 {
        // SAFETY: reads the thread's last error right after the call.
        let error = unsafe { GetLastError() };
        return match error {
            ERROR_ENVVAR_NOT_FOUND | ERROR_INVALID_FUNCTION => Ok(SecureBoot::Unsupported),
            error => Err(crate::sys::win32(error)),
        };
    }
    Ok(if value == 1 {
        SecureBoot::On
    } else {
        SecureBoot::Off
    })
}

fn uac() -> UacInfo {
    let dword = |name: &str| {
        required(
            registry::read_dword(HKEY_LOCAL_MACHINE, UAC_POLICIES, name),
            name,
        )
    };
    UacInfo {
        enabled: probe("security.uac.enabled", dword("EnableLUA").map(|v| v != 0)),
        admin_prompt: probe(
            "security.uac.admin_prompt",
            dword("ConsentPromptBehaviorAdmin"),
        ),
        secure_desktop: probe(
            "security.uac.secure_desktop",
            dword("PromptOnSecureDesktop").map(|v| v != 0),
        ),
    }
}

pub(crate) fn read(system_drive: &ProbeResult<String>) -> SecurityInfo {
    let wmi = Wmi::new();
    if let Err(reason) = &wmi {
        log::warn!("scan: WMI is not available: {reason}");
    }
    let defender = defender(&wmi);
    let guard = with_wmi(&wmi).and_then(device_guard);
    SecurityInfo {
        tamper_protection: probe("security.tamper_protection", defender.tamper),
        realtime_protection: probe("security.realtime_protection", defender.realtime),
        defender_mode: probe("security.defender_mode", defender.mode),
        antivirus: probe("security.antivirus", with_wmi(&wmi).and_then(antivirus)),
        vbs: probe("security.vbs", guard.clone().map(|g| g.0)),
        memory_integrity_running: probe("security.memory_integrity_running", guard.map(|g| g.1)),
        uac: uac(),
        system_drive_encryption: probe(
            "security.system_drive_encryption",
            with_wmi(&wmi)
                .and_then(|wmi| encryption(wmi, system_drive.as_ref().map_err(Clone::clone)?)),
        ),
        secure_boot: probe("security.secure_boot", secure_boot()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_state_reads_the_realtime_nibble() {
        // Windows Defender on and up to date.
        assert!(product_enabled(0x61100));
        // Windows Defender off (another product took over).
        assert!(!product_enabled(0x60100));
        assert!(!product_enabled(0x62100));
    }
}
