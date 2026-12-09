//! `read` for every operation type (01 §3.2, 03 §8). `write`, `restore` and
//! the raw snapshot are in `write` (05 §9).

mod startup;
mod write;

pub use write::{SystemOps, WindowsRestorePoints};

use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, HKEY_USERS};

use crate::catalog::ops::{Hive, OpRead, OpValue, Operation, Target};
use crate::profile::network::{self, NET_CLASS};
use crate::profile::user::{interactive_user, InteractiveUser};
use crate::profile::{
    apps, failed, Conversion, NetKind, Probe, ProbeResult, SystemProfile, UnknownReason,
};
use crate::sys::registry::{self, RegValue};
use crate::sys::wmi::Wmi;
use crate::sys::{packages, power, tasks};

/// Reads what an operation's place holds now, expanded per instance.
pub trait OpReader {
    fn read(&mut self, op: &Operation) -> ProbeResult<Vec<OpRead>>;
}

const POWER_SCHEMES: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
const FILE_SYSTEM: &str = r"SYSTEM\CurrentControlSet\Control\FileSystem";
const DEFENDER: &str = r"ROOT\Microsoft\Windows\Defender";
const CIMV2: &str = r"ROOT\CIMV2";

/// Reads from this machine. Caches what several operations share. The
/// caller holds a COM scope.
pub struct SystemReader<'a> {
    profile: &'a SystemProfile,
    user: Option<ProbeResult<InteractiveUser>>,
    wmi: Option<ProbeResult<Wmi>>,
    adapters: Option<ProbeResult<Vec<network::Adapter>>>,
}

impl<'a> SystemReader<'a> {
    pub fn new(profile: &'a SystemProfile) -> Self {
        Self {
            profile,
            user: None,
            wmi: None,
            adapters: None,
        }
    }

    fn user(&mut self) -> ProbeResult<InteractiveUser> {
        self.user.get_or_insert_with(interactive_user).clone()
    }

    fn wmi(&mut self) -> ProbeResult<&Wmi> {
        self.wmi
            .get_or_insert_with(Wmi::new)
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The system drive's BitLocker conversion, read now.
    fn encryption(&mut self) -> ProbeResult<Conversion> {
        let drive = crate::sys::shell::expand("%SystemDrive%");
        let wmi = self.wmi()?;
        Ok(crate::profile::security::encryption(wmi, drive.trim())?.conversion)
    }

    /// The root and path of a registry key in a hive. `user` is the signed-in
    /// user's hive, never HKCU (01 §5).
    fn key(&mut self, hive: Hive, key: &str) -> ProbeResult<(HKEY, String)> {
        match hive {
            Hive::Machine => Ok((HKEY_LOCAL_MACHINE, key.to_owned())),
            Hive::User => Ok((HKEY_USERS, format!(r"{}\{key}", self.user()?.sid))),
        }
    }
}

fn value_of(value: Option<RegValue>) -> OpValue {
    match value {
        None => OpValue::Absent,
        Some(RegValue::Dword(v)) => OpValue::Dword(v),
        Some(RegValue::Qword(v)) => OpValue::Qword(v),
        Some(RegValue::String(v)) => OpValue::String(v),
        Some(RegValue::ExpandString(v)) => OpValue::ExpandString(v),
        Some(RegValue::MultiString(v)) => OpValue::MultiString(v),
        Some(RegValue::Binary(v)) | Some(RegValue::Other { bytes: v, .. }) => OpValue::Binary(v),
    }
}

/// The zero GUID is Windows' default power mode, the same as no overlay.
const NO_OVERLAY: &str = "00000000-0000-0000-0000-000000000000";

/// The power mode for mains power, as a lower-case GUID, or `Absent` for
/// the default mode.
fn overlay() -> ProbeResult<OpValue> {
    match registry::read_value(
        HKEY_LOCAL_MACHINE,
        POWER_SCHEMES,
        "ActiveOverlayAcPowerScheme",
    )? {
        Some(RegValue::String(guid)) => {
            let guid = guid
                .trim()
                .trim_matches(|c| c == '{' || c == '}')
                .to_ascii_lowercase();
            Ok(if guid.is_empty() || guid == NO_OVERLAY {
                OpValue::Absent
            } else {
                OpValue::Guid(guid)
            })
        }
        None => Ok(OpValue::Absent),
        Some(_) => Err(failed("the power mode is not a string")),
    }
}

/// `text` with `field` set to `value`, or removed when `value` is `None`.
/// The other pairs and their order are kept.
pub(crate) fn set_string_field(text: &str, field: &str, value: Option<&str>) -> String {
    let mut found = false;
    let mut out = String::new();
    for pair in text.split(';').filter(|p| !p.trim().is_empty()) {
        let name = pair.split_once('=').map_or(pair, |(n, _)| n).trim();
        if name.eq_ignore_ascii_case(field) {
            found = true;
            if let Some(value) = value {
                out.push_str(&format!("{field}={value};"));
            }
        } else {
            out.push_str(pair);
            out.push(';');
        }
    }
    if let (false, Some(value)) = (found, value) {
        out.push_str(&format!("{field}={value};"));
    }
    out
}

/// The value of `field` in a `name=value;name=value;` string.
pub fn string_field(text: &str, field: &str) -> Option<String> {
    text.split(';').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name.trim().eq_ignore_ascii_case(field)).then(|| value.trim().to_owned())
    })
}

fn one(target: Target, current: OpValue, default: Option<OpValue>) -> Vec<OpRead> {
    vec![OpRead {
        target,
        current,
        default,
    }]
}

/// Only plain names reach a WMI query.
fn wql_name(name: &str) -> ProbeResult<&str> {
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        Ok(name)
    } else {
        Err(failed("name is not allowed in a query"))
    }
}

impl OpReader for SystemReader<'_> {
    fn read(&mut self, op: &Operation) -> ProbeResult<Vec<OpRead>> {
        match op {
            Operation::RegistryValue {
                hive,
                key,
                name,
                default,
                ..
            } => {
                let (root, path) = self.key(*hive, key)?;
                let current = value_of(registry::read_value(root, &path, name)?);
                Ok(one(
                    Target::Registry {
                        hive: *hive,
                        key: key.clone(),
                        name: name.clone(),
                    },
                    current,
                    default.as_ref().map(|d| d.value()),
                ))
            }
            Operation::RegistryStringField {
                hive,
                key,
                name,
                field,
                ..
            } => {
                let (root, path) = self.key(*hive, key)?;
                let current = match registry::read_value(root, &path, name)? {
                    None => OpValue::Absent,
                    Some(RegValue::String(text)) => {
                        string_field(&text, field).map_or(OpValue::Absent, OpValue::Text)
                    }
                    Some(_) => return Err(failed("the value is not a string")),
                };
                Ok(one(
                    Target::RegistryField {
                        hive: *hive,
                        key: key.clone(),
                        name: name.clone(),
                        field: field.clone(),
                    },
                    current,
                    None,
                ))
            }
            Operation::PowerMode { source, .. } => {
                Ok(one(Target::PowerMode { source: *source }, overlay()?, None))
            }
            Operation::PowerScheme { scheme, base } => {
                let active = crate::profile::active_scheme()?;
                let changed = active.guid.eq_ignore_ascii_case(scheme)
                    && !power::deviations(&power::parse(scheme)?, &power::parse(base.guid())?)?
                        .is_empty();
                let current = if changed {
                    OpValue::ChangedScheme(active.guid)
                } else {
                    OpValue::Guid(active.guid)
                };
                Ok(one(Target::ActivePowerScheme, current, None))
            }
            Operation::DeviceSetting { class, keyword, .. } => {
                let adapters = self
                    .adapters
                    .get_or_insert_with(network::adapters)
                    .as_ref()
                    .map_err(Clone::clone)?;
                let mut reads = Vec::new();
                for adapter in adapters.iter().filter(|a| a.info.kind == NetKind::Wired) {
                    let instance = adapter.class_key.clone()?;
                    let offers = match &adapter.info.keywords {
                        Probe::Known(keywords) => keywords.iter().any(|k| k == keyword),
                        Probe::Unknown(reason) => return Err(reason.clone()),
                    };
                    if !offers {
                        continue;
                    }
                    let path = format!(r"{NET_CLASS}\{instance}");
                    let text = |value: Option<RegValue>| match value {
                        Some(RegValue::String(v)) => OpValue::Text(v),
                        other => value_of(other),
                    };
                    let current = text(registry::read_value(HKEY_LOCAL_MACHINE, &path, keyword)?);
                    let default = registry::read_value(
                        HKEY_LOCAL_MACHINE,
                        &format!(r"{path}\Ndi\params\{keyword}"),
                        "default",
                    )?
                    .map(|v| text(Some(v)));
                    reads.push(OpRead {
                        target: Target::Device {
                            class: *class,
                            instance,
                            adapter: adapter.info.name.clone(),
                            keyword: keyword.clone(),
                        },
                        current,
                        default,
                    });
                }
                Ok(reads)
            }
            Operation::ScheduledTask { path, .. } => {
                let enabled = tasks::enabled(path)?.ok_or(UnknownReason::NotSupported)?;
                Ok(one(
                    Target::ScheduledTask { path: path.clone() },
                    OpValue::Bool(enabled),
                    None,
                ))
            }
            Operation::VolumeSetting {
                setting,
                filesystem,
                ..
            } => {
                // `fsutil behavior DisableDeleteNotify` for NTFS is this value;
                // 0 or absent means TRIM is on (03 kilde 33).
                let current = match registry::read_value(
                    HKEY_LOCAL_MACHINE,
                    FILE_SYSTEM,
                    "DisableDeleteNotification",
                )? {
                    None => OpValue::Absent,
                    Some(RegValue::Dword(v)) => OpValue::Bool(v == 0),
                    Some(_) => return Err(failed("DisableDeleteNotification is not a DWORD")),
                };
                Ok(one(
                    Target::Volume {
                        setting: *setting,
                        filesystem: *filesystem,
                    },
                    current,
                    Some(OpValue::Bool(true)),
                ))
            }
            Operation::DefenderPreference { name, .. } => {
                let name = wql_name(name)?;
                let row = self
                    .wmi()?
                    .query(DEFENDER, &format!("SELECT {name} FROM MSFT_MpPreference"))?
                    .into_iter()
                    .next()
                    .ok_or(UnknownReason::NotSupported)?;
                let value = row
                    .bool(name)?
                    .ok_or_else(|| failed(&format!("{name} is not reported")))?;
                Ok(one(
                    Target::DefenderPreference {
                        name: name.to_owned(),
                    },
                    OpValue::Bool(value),
                    None,
                ))
            }
            Operation::OptionalFeature { name, .. } => {
                let name = wql_name(name)?;
                let row = self
                    .wmi()?
                    .query(
                        CIMV2,
                        &format!(
                            "SELECT InstallState FROM Win32_OptionalFeature WHERE Name = '{name}'"
                        ),
                    )?
                    .into_iter()
                    .next();
                // 1 enabled, 2 disabled, 3 absent (cannot be enabled either).
                let enabled = match row.map(|r| r.u32("InstallState")).transpose()?.flatten() {
                    Some(1) => true,
                    None | Some(2) | Some(3) => false,
                    Some(other) => return Err(failed(&format!("unknown feature state {other}"))),
                };
                Ok(one(
                    Target::OptionalFeature {
                        name: name.to_owned(),
                    },
                    OpValue::Bool(enabled),
                    None,
                ))
            }
            Operation::StartupEntry { .. } => {
                apps::same_user(&self.profile.environment)?;
                let user = self.user()?;
                let wmi = self.wmi().ok();
                startup::read(&user, wmi)
            }
            Operation::AppPackage { family, .. } => {
                apps::same_user(&self.profile.environment)?;
                let current =
                    packages::installed(family)?.map_or(OpValue::Absent, OpValue::Package);
                Ok(one(
                    Target::AppPackage {
                        family: family.clone(),
                    },
                    current,
                    None,
                ))
            }
            Operation::DiskEncryption { drive, .. } => {
                // Read live: apply verifies with this, and the profile can be
                // minutes old.
                let conversion = self.encryption()?;
                Ok(one(
                    Target::DiskEncryption { drive: *drive },
                    OpValue::Bool(conversion == Conversion::FullyDecrypted),
                    None,
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::string_field;

    #[test]
    fn a_field_is_set_and_removed_without_touching_the_rest() {
        use super::set_string_field;
        let text = "GpuPreference=2;";
        assert_eq!(
            set_string_field(text, "SwapEffectUpgradeEnable", Some("1")),
            "GpuPreference=2;SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(set_string_field("A=1;B=2;", "a", Some("0")), "a=0;B=2;");
        assert_eq!(set_string_field("A=1;B=2;", "A", None), "B=2;");
        assert_eq!(set_string_field("", "A", None), "");
        assert_eq!(set_string_field("A=1", "B", Some("2")), "A=1;B=2;");
    }

    #[test]
    fn a_field_is_found_in_its_string() {
        let text = "GpuPreference=2;SwapEffectUpgradeEnable=1;";
        assert_eq!(
            string_field(text, "SwapEffectUpgradeEnable").as_deref(),
            Some("1")
        );
        assert_eq!(string_field(text, "VRROptimizeEnable"), None);
        assert_eq!(string_field("", "GpuPreference"), None);
    }
}
