//! Windows version, edition and architecture (02 §2).

use serde::{Deserialize, Serialize};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64,
    IMAGE_FILE_MACHINE_I386, OSVERSIONINFOEXW, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};

use super::{failed, probe, Probe, ProbeResult};
use crate::sys::registry;

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct OsInfo {
    pub build: u32,
    /// Update build revision, the number after the dot in 26100.xxxx.
    pub ubr: Probe<u32>,
    /// Version name such as `24H2`.
    pub display_version: Probe<String>,
    /// `EditionID` as Windows stores it, for example `Professional` or `Core`.
    pub edition_id: Probe<String>,
    pub edition: Probe<Edition>,
    pub product_type: ProductType,
    pub arch: Arch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Edition {
    Home,
    Pro,
    Education,
    Enterprise,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ProductType {
    Workstation,
    Server,
    DomainController,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Arch {
    X64,
    Arm64,
    X86,
    Other,
}

pub(crate) fn read() -> ProbeResult<OsInfo> {
    let version = rtl_version()?;
    let product_type = match version.wProductType {
        1 => ProductType::Workstation,
        2 => ProductType::DomainController,
        _ => ProductType::Server,
    };
    let edition_id = probe("os.edition_id", required_string("EditionID"));
    let edition = match &edition_id {
        Probe::Known(id) => Probe::Known(edition_family(id)),
        Probe::Unknown(reason) => Probe::Unknown(reason.clone()),
    };
    Ok(OsInfo {
        build: version.dwBuildNumber,
        ubr: probe(
            "os.ubr",
            registry::read_dword(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "UBR")
                .and_then(|v| v.ok_or_else(|| failed("UBR is missing"))),
        ),
        display_version: probe("os.display_version", required_string("DisplayVersion")),
        edition_id,
        edition,
        product_type,
        arch: native_arch()?,
    })
}

fn required_string(name: &str) -> ProbeResult<String> {
    registry::read_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, name)?
        .and_then(|v| crate::sys::clean(&v))
        .ok_or_else(|| failed(&format!("{name} is missing")))
}

fn rtl_version() -> ProbeResult<OSVERSIONINFOEXW> {
    let mut info = OSVERSIONINFOEXW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOEXW>() as u32,
        ..Default::default()
    };
    // SAFETY: RtlGetVersion accepts the extended structure when its size says so.
    let status = unsafe { RtlGetVersion((&raw mut info).cast::<OSVERSIONINFOW>()) };
    status.ok()?;
    Ok(info)
}

/// The machine's own architecture, also when the process is emulated.
fn native_arch() -> ProbeResult<Arch> {
    let mut process = IMAGE_FILE_MACHINE::default();
    let mut native = IMAGE_FILE_MACHINE::default();
    // SAFETY: the pseudo handle needs no closing; both outputs are plain values.
    unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native))? };
    Ok(match native {
        IMAGE_FILE_MACHINE_AMD64 => Arch::X64,
        IMAGE_FILE_MACHINE_ARM64 => Arch::Arm64,
        IMAGE_FILE_MACHINE_I386 => Arch::X86,
        _ => Arch::Other,
    })
}

pub(crate) fn edition_family(edition_id: &str) -> Edition {
    let id = edition_id.to_ascii_lowercase();
    if id.starts_with("core") {
        Edition::Home
    } else if id.starts_with("professional") {
        Edition::Pro
    } else if id.starts_with("education") {
        Edition::Education
    } else if id.starts_with("enterprise") || id.starts_with("iotenterprise") {
        Edition::Enterprise
    } else {
        Edition::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editions_map_to_families() {
        assert_eq!(edition_family("Core"), Edition::Home);
        assert_eq!(edition_family("CoreSingleLanguage"), Edition::Home);
        assert_eq!(edition_family("Professional"), Edition::Pro);
        assert_eq!(edition_family("ProfessionalWorkstation"), Edition::Pro);
        assert_eq!(edition_family("EducationN"), Edition::Education);
        assert_eq!(edition_family("EnterpriseS"), Edition::Enterprise);
        assert_eq!(edition_family("IoTEnterprise"), Edition::Enterprise);
        assert_eq!(edition_family("ServerStandard"), Edition::Other);
    }
}
