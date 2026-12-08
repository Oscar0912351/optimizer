//! The machine's surroundings: virtual machine, organisation management,
//! pending restart and who the process runs as (02 §3.3, 01 §5).

use serde::{Deserialize, Serialize};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Management::MobileDeviceManagementRegistration::IsDeviceRegisteredWithManagement;
use windows::Win32::NetworkManagement::NetManagement::{
    NetApiBufferFree, NetFreeAadJoinInformation, NetGetAadJoinInformation, NetGetJoinInformation,
    NetSetupDomainName, DSREG_DEVICE_JOIN, NETSETUP_JOIN_STATUS,
};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use super::user;
use super::{failed, probe, Probe, ProbeResult};
use crate::sys::registry;
use crate::sys::smbios::Smbios;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct EnvInfo {
    pub virtual_machine: Probe<bool>,
    /// Joined to an Active Directory domain.
    pub domain_joined: Probe<bool>,
    /// Joined to Microsoft Entra ID as a device (not only a work account).
    pub entra_joined: Probe<bool>,
    /// Enrolled in device management (MDM).
    pub mdm_enrolled: Probe<bool>,
    /// Windows' own markers for a restart that is already pending.
    pub reboot_pending: Probe<Vec<RebootReason>>,
    pub elevated: bool,
    /// The process runs as the signed-in user. False when UAC was approved
    /// with another administrator account (01 §5, 08 §3.3).
    pub process_is_interactive_user: Probe<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum RebootReason {
    /// Component Based Servicing (Windows updates and features).
    ComponentServicing,
    WindowsUpdate,
    /// Files queued to be replaced at the next start.
    FileRenames,
}

const VM_MARKERS: [&str; 8] = [
    "vmware",
    "virtualbox",
    "innotek",
    "qemu",
    "kvm",
    "xen",
    "parallels",
    "bochs",
];

/// Whether SMBIOS system manufacturer and product name a virtual machine.
pub(crate) fn smbios_names_vm(manufacturer: &str, product: &str) -> bool {
    let manufacturer = manufacturer.to_ascii_lowercase();
    let product = product.to_ascii_lowercase();
    VM_MARKERS
        .iter()
        .any(|m| manufacturer.contains(m) || product.contains(m))
        || (manufacturer.contains("microsoft corporation") && product.contains("virtual machine"))
}

/// Combines SMBIOS with the hypervisor CPUID leaves. The hypervisor bit is
/// also set on a physical machine running Hyper-V or VBS, so it cannot decide
/// alone (02 §3.3).
pub(crate) fn virtual_machine_from(
    smbios_vm: Option<bool>,
    hypervisor: Option<&str>,
) -> ProbeResult<bool> {
    match (smbios_vm, hypervisor) {
        (Some(true), _) => Ok(true),
        (_, None) => Ok(false),
        // Hyper-V guests always report "Virtual Machine" in SMBIOS; without
        // it, Microsoft's hypervisor is the host's own (Hyper-V or VBS).
        (Some(false), Some("Microsoft Hv")) => Ok(false),
        (Some(false), Some(_)) => Err(failed(
            "a hypervisor is present but SMBIOS names a physical machine",
        )),
        (None, Some(_)) => Err(failed(
            "a hypervisor is present and SMBIOS is not available",
        )),
    }
}

fn virtual_machine(smbios: &ProbeResult<Smbios>) -> ProbeResult<bool> {
    let smbios_vm = smbios.as_ref().ok().and_then(|s| {
        let structures = s.structures();
        let system = structures.iter().find(|s| s.kind == 1)?;
        Some(smbios_names_vm(
            &system.string(0x04).unwrap_or_default(),
            &system.string(0x05).unwrap_or_default(),
        ))
    });
    virtual_machine_from(smbios_vm, super::cpu::hypervisor().as_deref())
}

fn domain_joined() -> ProbeResult<bool> {
    let mut name = PWSTR::null();
    let mut status = NETSETUP_JOIN_STATUS::default();
    // SAFETY: the name buffer is allocated by the API and freed at once; only
    // the join status is used.
    unsafe {
        let result = NetGetJoinInformation(PCWSTR::null(), &mut name, &mut status);
        if !name.is_null() {
            NetApiBufferFree(Some(name.0.cast()));
        }
        if result != 0 {
            return Err(crate::sys::win32(windows::Win32::Foundation::WIN32_ERROR(
                result,
            )));
        }
    }
    Ok(status == NetSetupDomainName)
}

fn entra_joined() -> ProbeResult<bool> {
    // SAFETY: the join information is freed with its own function; only the
    // join type is read.
    unsafe {
        let info = NetGetAadJoinInformation(PCWSTR::null())?;
        if info.is_null() {
            return Ok(false);
        }
        let joined = (*info).joinType == DSREG_DEVICE_JOIN;
        NetFreeAadJoinInformation(Some(info));
        Ok(joined)
    }
}

fn mdm_enrolled() -> ProbeResult<bool> {
    let mut registered = windows::core::BOOL::default();
    // The API also returns the enrolling account's UPN. It is written to a
    // local buffer that is cleared and never read.
    let mut upn = [0u16; 512];
    // SAFETY: both outputs are valid for the call.
    let result = unsafe { IsDeviceRegisteredWithManagement(&mut registered, Some(&mut upn)) };
    upn.fill(0);
    result?;
    Ok(registered.as_bool())
}

fn reboot_pending() -> ProbeResult<Vec<RebootReason>> {
    let mut reasons = Vec::new();
    if registry::key_exists(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
    )? {
        reasons.push(RebootReason::ComponentServicing);
    }
    if registry::key_exists(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
    )? {
        reasons.push(RebootReason::WindowsUpdate);
    }
    if registry::multi_string_has_entries(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Session Manager",
        "PendingFileRenameOperations",
    )? {
        reasons.push(RebootReason::FileRenames);
    }
    Ok(reasons)
}

/// Whether this process runs as the user signed in at the machine, not as
/// another administrator who approved UAC (01 §5, 08 §3.3).
pub fn process_is_interactive_user() -> ProbeResult<bool> {
    let interactive = user::interactive_user()?;
    let process = crate::sys::token::process_user_sid()?;
    Ok(interactive.sid.eq_ignore_ascii_case(&process))
}

pub(crate) fn read(smbios: &ProbeResult<Smbios>) -> EnvInfo {
    EnvInfo {
        virtual_machine: probe("environment.virtual_machine", virtual_machine(smbios)),
        domain_joined: probe("environment.domain_joined", domain_joined()),
        entra_joined: probe("environment.entra_joined", entra_joined()),
        mdm_enrolled: probe("environment.mdm_enrolled", mdm_enrolled()),
        reboot_pending: probe("environment.reboot_pending", reboot_pending()),
        elevated: crate::sys::token::is_elevated(),
        process_is_interactive_user: probe(
            "environment.process_is_interactive_user",
            process_is_interactive_user(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::UnknownReason;

    #[test]
    fn smbios_names_common_hypervisors() {
        assert!(smbios_names_vm("VMware, Inc.", "VMware20,1"));
        assert!(smbios_names_vm("innotek GmbH", "VirtualBox"));
        assert!(smbios_names_vm("QEMU", "Standard PC (Q35 + ICH9, 2009)"));
        assert!(smbios_names_vm("Microsoft Corporation", "Virtual Machine"));
        assert!(!smbios_names_vm(
            "Microsoft Corporation",
            "Surface Laptop 7"
        ));
        assert!(!smbios_names_vm(
            "Micro-Star International Co., Ltd.",
            "MS-7E12"
        ));
    }

    #[test]
    fn hypervisor_bit_alone_does_not_decide() {
        assert_eq!(
            virtual_machine_from(Some(true), Some("VMwareVMware")),
            Ok(true)
        );
        assert_eq!(virtual_machine_from(Some(false), None), Ok(false));
        assert_eq!(
            virtual_machine_from(Some(false), Some("Microsoft Hv")),
            Ok(false)
        );
        assert!(virtual_machine_from(Some(false), Some("KVMKVMKVM")).is_err());
        assert!(virtual_machine_from(None, Some("Microsoft Hv")).is_err());
        assert_eq!(virtual_machine_from(None, None), Ok(false));
        assert!(matches!(
            virtual_machine_from(None, Some("x")),
            Err(UnknownReason::Failed(_))
        ));
    }
}
