//! `write`, `restore` and the raw snapshot for every operation type on this
//! machine (05 §9). The place always comes from the catalogue; a target from
//! a snapshot only names the instance and has been checked by the engine
//! first (05 §11). Nothing here changes rights to get a write through
//! (05 §2). The caller holds a COM scope.

use std::path::{Path, MAIN_SEPARATOR as SEP};
use std::time::{Duration, Instant};

use time::OffsetDateTime;
use windows::core::GUID;
use windows::Win32::Devices::DeviceAndDriverInstallation::GUID_DEVCLASS_NET;
use windows::Win32::Foundation::{ERROR_SERVICE_DISABLED, ERROR_SUCCESS};
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Variant::VARIANT;

use super::startup::APPROVED;
use super::{overlay, set_string_field, string_field, value_of, OpReader, SystemReader};
use super::{DEFENDER, FILE_SYSTEM};
use crate::apply::{ApplyError, OpFailure, OpSystem, RestorePoints};
use crate::catalog::ops::{Hive, OpRead, OpValue, Operation, RegData, StartupLocation, Target};
use crate::profile::network::NET_CLASS;
use crate::profile::{Conversion, ProbeResult, SystemProfile, UnknownReason};
use crate::run::{Created, FailReason, OpSnapshot, RestoreOutcome, RestorePoint};
use crate::sys::devices::DeviceSet;
use crate::sys::registry::{self, RegValue};
use crate::sys::wmi::Wmi;
use crate::sys::{packages, power, process, restore, shell, tasks, token};

/// Turning an optional feature on or off can take minutes (05 §7.3).
const FEATURE_LIMIT: Duration = Duration::from_secs(15 * 60);
const SCHEME_NAME: &str = "OSSI Optimizer";
const VOLUME_ENCRYPTION: &str = r"ROOT\CIMV2\Security\MicrosoftVolumeEncryption";
const TRIM_VALUE: &str = "DisableDeleteNotification";
/// DISM's exit code for "done, a restart finishes it".
const RESTART_REQUIRED: i32 = 3010;

fn failure(error: windows::core::Error) -> OpFailure {
    let code = error.code().0 as u32;
    let reason = match code {
        0x8007_0005 => FailReason::AccessDenied,
        0x8007_0002 | 0x8007_0003 | 0x8007_0490 => FailReason::NotFound,
        0x8007_0102 | 0x8007_05B4 => FailReason::Timeout,
        _ => FailReason::Other,
    };
    OpFailure::new(reason, code, error.message())
}

fn unreadable(reason: UnknownReason) -> OpFailure {
    OpFailure::new(FailReason::Unreadable, 0, reason.to_string())
}

fn other(message: &str) -> OpFailure {
    OpFailure::new(FailReason::Other, 0, message)
}

fn reg_value(data: &RegData) -> RegValue {
    match data {
        RegData::Dword(v) => RegValue::Dword(*v),
        RegData::Qword(v) => RegValue::Qword(*v),
        RegData::String(v) => RegValue::String(v.clone()),
    }
}

/// A snapshot value as a registry value; `None` for `Absent`.
fn raw(value: &OpValue) -> Result<Option<RegValue>, OpFailure> {
    Ok(Some(match value {
        OpValue::Absent => return Ok(None),
        OpValue::Dword(v) => RegValue::Dword(*v),
        OpValue::Qword(v) => RegValue::Qword(*v),
        OpValue::String(v) | OpValue::Text(v) => RegValue::String(v.clone()),
        OpValue::ExpandString(v) => RegValue::ExpandString(v.clone()),
        OpValue::MultiString(v) => RegValue::MultiString(v.clone()),
        OpValue::Binary(v) => RegValue::Binary(v.clone()),
        _ => return Err(other("the snapshot is not a registry value")),
    }))
}

fn restore_value(root: HKEY, path: &str, name: &str, before: &OpValue) -> Result<(), OpFailure> {
    match raw(before)? {
        None => registry::delete_value(root, path, name),
        Some(value) => registry::set_value(root, path, name, &value),
    }
    .map_err(failure)
}

fn guid(text: &str) -> Result<GUID, OpFailure> {
    power::parse(text).map_err(failure)
}

/// The 12 bytes Windows keeps for a startup app turned off in Settings: an
/// odd first byte and the time it was turned off (05 §13, A25).
fn disabled_now() -> Vec<u8> {
    // SAFETY: plain output value.
    let now = unsafe { GetSystemTimeAsFileTime() };
    let mut bytes = vec![3, 0, 0, 0];
    bytes.extend(now.dwLowDateTime.to_le_bytes());
    bytes.extend(now.dwHighDateTime.to_le_bytes());
    bytes
}

fn bool_of(value: &OpValue) -> Result<bool, OpFailure> {
    match value {
        OpValue::Bool(b) => Ok(*b),
        _ => Err(other("the snapshot is not on/off")),
    }
}

/// Writes and restores on this machine. Refuses to write unless the process
/// is elevated (01 §5).
pub struct SystemOps<'a> {
    reader: SystemReader<'a>,
}

impl<'a> SystemOps<'a> {
    pub fn new(profile: &'a SystemProfile) -> Self {
        Self {
            reader: SystemReader::new(profile),
        }
    }
}

impl OpReader for SystemOps<'_> {
    fn read(&mut self, op: &Operation) -> ProbeResult<Vec<OpRead>> {
        self.reader.read(op)
    }
}

impl SystemOps<'_> {
    fn key(&mut self, hive: Hive, key: &str) -> Result<(HKEY, String), OpFailure> {
        self.reader.key(hive, key).map_err(unreadable)
    }

    /// The keys a write to `key` would create, outermost first.
    fn missing(&mut self, hive: Hive, key: &str) -> Result<Vec<Created>, OpFailure> {
        let mut created = Vec::new();
        let mut current = key.to_owned();
        loop {
            let (root, path) = self.key(hive, &current)?;
            if registry::key_exists(root, &path).map_err(unreadable)? {
                break;
            }
            created.push(Created::RegistryKey {
                hive,
                key: current.clone(),
            });
            match current.rsplit_once(SEP) {
                Some((parent, _)) if !parent.is_empty() => current = parent.to_owned(),
                _ => break,
            }
        }
        created.reverse();
        Ok(created)
    }

    /// Deletes the keys the write created, innermost first, when they are
    /// empty. Only keys on the way to `key` are touched.
    fn remove_created(
        &mut self,
        hive: Hive,
        key: &str,
        created: &[Created],
    ) -> Result<(), OpFailure> {
        let key = key.to_ascii_lowercase();
        for item in created.iter().rev() {
            let Created::RegistryKey { hive: h, key: k } = item else {
                continue;
            };
            let lower = k.to_ascii_lowercase();
            if *h != hive || !(key == lower || key.starts_with(&format!("{lower}{SEP}"))) {
                return Err(other(
                    "the snapshot names a key this operation does not write",
                ));
            }
            let (root, path) = self.key(hive, k)?;
            registry::delete_key_if_empty(root, &path).map_err(failure)?;
        }
        Ok(())
    }

    /// Where Windows keeps a startup app's state (05 §11): only these fixed
    /// keys, with the value name from the snapshot.
    fn startup_place(target: &Target) -> Result<(Hive, String, String), OpFailure> {
        let Target::StartupEntry(entry) = target else {
            return Err(other("not a startup app"));
        };
        let name = entry
            .value_name()
            .ok_or_else(|| other("the startup app has no valid name"))?;
        let (hive, kind) = match entry.location {
            StartupLocation::RunUser => (Hive::User, "Run"),
            StartupLocation::RunMachine => (Hive::Machine, "Run"),
            StartupLocation::RunMachine32 => (Hive::Machine, "Run32"),
            StartupLocation::FolderUser => (Hive::User, "StartupFolder"),
            StartupLocation::FolderCommon => (Hive::Machine, "StartupFolder"),
        };
        Ok((hive, format!("{APPROVED}{SEP}{kind}"), name.to_owned()))
    }

    fn device_path(target: &Target) -> Result<(String, String), OpFailure> {
        match target {
            Target::Device {
                instance, keyword, ..
            } => Ok((format!("{NET_CLASS}{SEP}{instance}"), keyword.clone())),
            _ => Err(other("not a device setting")),
        }
    }

    /// Restarts the adapter whose driver key ends in `instance`.
    fn restart_adapter(target: &Target) -> Result<(), OpFailure> {
        let Target::Device { instance, .. } = target else {
            return Err(other("not a device setting"));
        };
        let started = Instant::now();
        let set = DeviceSet::class(&GUID_DEVCLASS_NET).map_err(unreadable)?;
        for device in set.devices().map_err(unreadable)? {
            let matches = device.driver_key().map_err(unreadable)?.is_some_and(|key| {
                key.rsplit_once(SEP)
                    .is_some_and(|(_, i)| i.eq_ignore_ascii_case(instance))
            });
            if matches {
                device.restart().map_err(failure)?;
                log::info!(
                    "apply: network adapter {instance} restarted in {} ms",
                    started.elapsed().as_millis()
                );
                return Ok(());
            }
        }
        Err(OpFailure::new(
            FailReason::NotFound,
            0,
            "the network adapter is gone",
        ))
    }

    /// The current value of one place, through the normal read.
    fn current(&mut self, op: &Operation, target: &Target) -> Result<OpValue, OpFailure> {
        let key = target.place_key();
        self.reader
            .read(op)
            .map_err(unreadable)?
            .into_iter()
            .find(|read| read.target.place_key() == key)
            .map(|read| read.current)
            .ok_or_else(|| OpFailure::new(FailReason::NotFound, 0, "the place no longer exists"))
    }

    fn defender(&mut self, name: &str, value: bool) -> Result<(), OpFailure> {
        let wmi = self.reader.wmi().map_err(unreadable)?;
        let code = wmi
            .call(
                DEFENDER,
                "MSFT_MpPreference",
                "MSFT_MpPreference",
                "Set",
                &[(name, VARIANT::from(value))],
            )
            .map_err(failure)?;
        match code {
            None | Some(0) => Ok(()),
            Some(code) => Err(OpFailure::new(
                FailReason::Other,
                code,
                "Defender refused the setting",
            )),
        }
    }

    fn feature(name: &str, enabled: bool) -> Result<(), OpFailure> {
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(other("the feature name is not allowed"));
        }
        let dism = Path::new(&shell::expand("%SystemRoot%"))
            .join("System32")
            .join("Dism.exe");
        let feature = format!("/FeatureName:{name}");
        let mut args = vec!["/Online"];
        if enabled {
            args.extend(["/Enable-Feature", &feature, "/All"]);
        } else {
            args.extend(["/Disable-Feature", &feature]);
        }
        args.extend(["/NoRestart", "/Quiet"]);
        match process::run(&dism, &args, FEATURE_LIMIT) {
            Ok(0 | RESTART_REQUIRED) => Ok(()),
            Ok(code) => Err(OpFailure::new(
                FailReason::Other,
                code as u32,
                format!("DISM ended with {code}"),
            )),
            Err(process::RunError::Timeout) => Err(OpFailure::new(
                FailReason::Timeout,
                0,
                "DISM did not finish in time",
            )),
            Err(process::RunError::Start(error)) => Err(other(&error.to_string())),
        }
    }

    fn decrypt(&mut self) -> Result<(), OpFailure> {
        let drive = shell::expand("%SystemDrive%");
        let drive = drive.trim();
        if drive.len() != 2 || !drive.ends_with(':') {
            return Err(other("the system drive is not a drive letter"));
        }
        let wmi = self.reader.wmi().map_err(unreadable)?;
        let path = wmi
            .query(
                VOLUME_ENCRYPTION,
                &format!("SELECT * FROM Win32_EncryptableVolume WHERE DriveLetter = '{drive}'"),
            )
            .map_err(unreadable)?
            .into_iter()
            .next()
            .ok_or_else(|| OpFailure::new(FailReason::NotFound, 0, "the drive is not listed"))?
            .path()
            .map_err(unreadable)?
            .ok_or_else(|| other("the drive has no object path"))?;
        match wmi
            .call(
                VOLUME_ENCRYPTION,
                "Win32_EncryptableVolume",
                &path,
                "Decrypt",
                &[],
            )
            .map_err(failure)?
        {
            None | Some(0) => Ok(()),
            Some(code) => Err(OpFailure::new(
                FailReason::Other,
                code,
                "BitLocker refused to decrypt",
            )),
        }
    }
}

impl OpSystem for SystemOps<'_> {
    fn ensure_writable(&self) -> Result<(), ApplyError> {
        if token::is_elevated() {
            Ok(())
        } else {
            Err(ApplyError::NotElevated)
        }
    }

    fn snapshot(
        &mut self,
        op: &Operation,
        target: &Target,
    ) -> Result<(OpValue, Vec<Created>), OpFailure> {
        match op {
            Operation::RegistryValue {
                hive, key, name, ..
            } => {
                let (root, path) = self.key(*hive, key)?;
                let value = value_of(registry::read_value(root, &path, name).map_err(unreadable)?);
                Ok((value, self.missing(*hive, key)?))
            }
            Operation::RegistryStringField {
                hive, key, name, ..
            } => {
                let (root, path) = self.key(*hive, key)?;
                let value = match registry::read_value(root, &path, name).map_err(unreadable)? {
                    None => OpValue::Absent,
                    Some(RegValue::String(text)) => OpValue::String(text),
                    Some(_) => return Err(other("the value is not a string")),
                };
                Ok((value, self.missing(*hive, key)?))
            }
            Operation::PowerMode { .. } => Ok((overlay().map_err(unreadable)?, Vec::new())),
            Operation::PowerScheme { scheme, .. } => {
                let active = crate::profile::active_scheme().map_err(unreadable)?;
                let created = if power::exists(&guid(scheme)?) {
                    Vec::new()
                } else {
                    vec![Created::PowerScheme {
                        guid: scheme.to_ascii_lowercase(),
                    }]
                };
                Ok((OpValue::Guid(active.guid.to_ascii_lowercase()), created))
            }
            Operation::DeviceSetting { .. } => {
                let (path, keyword) = Self::device_path(target)?;
                let value = value_of(
                    registry::read_value(HKEY_LOCAL_MACHINE, &path, &keyword)
                        .map_err(unreadable)?,
                );
                Ok((value, Vec::new()))
            }
            Operation::ScheduledTask { path, .. } => {
                let enabled = tasks::enabled(path)
                    .map_err(unreadable)?
                    .ok_or_else(|| OpFailure::new(FailReason::NotFound, 0, "the task is gone"))?;
                Ok((OpValue::Bool(enabled), Vec::new()))
            }
            Operation::VolumeSetting { .. } => {
                let value = value_of(
                    registry::read_value(HKEY_LOCAL_MACHINE, FILE_SYSTEM, TRIM_VALUE)
                        .map_err(unreadable)?,
                );
                Ok((value, Vec::new()))
            }
            Operation::StartupEntry { .. } => {
                let (hive, key, name) = Self::startup_place(target)?;
                let (root, path) = self.key(hive, &key)?;
                let value = value_of(registry::read_value(root, &path, &name).map_err(unreadable)?);
                Ok((value, self.missing(hive, &key)?))
            }
            Operation::DefenderPreference { .. }
            | Operation::OptionalFeature { .. }
            | Operation::AppPackage { .. }
            | Operation::DiskEncryption { .. } => Ok((self.current(op, target)?, Vec::new())),
        }
    }

    fn write(&mut self, op: &Operation, target: &Target) -> Result<(), OpFailure> {
        match op {
            Operation::RegistryValue {
                hive,
                key,
                name,
                value,
                ..
            } => {
                let (root, path) = self.key(*hive, key)?;
                registry::set_value(root, &path, name, &reg_value(value)).map_err(failure)
            }
            Operation::RegistryStringField {
                hive,
                key,
                name,
                field,
                value,
            } => {
                let (root, path) = self.key(*hive, key)?;
                let text = match registry::read_value(root, &path, name).map_err(unreadable)? {
                    None => String::new(),
                    Some(RegValue::String(text)) => text,
                    Some(_) => return Err(other("the value is not a string")),
                };
                let text = set_string_field(&text, field, Some(value));
                registry::set_value(root, &path, name, &RegValue::String(text)).map_err(failure)
            }
            Operation::PowerMode { mode, .. } => {
                power::set_overlay(&guid(mode.guid())?).map_err(failure)
            }
            Operation::PowerScheme { scheme, base } => {
                let ours = guid(scheme)?;
                let base = guid(base.guid())?;
                if !power::exists(&ours) {
                    power::duplicate(&base, &ours, SCHEME_NAME).map_err(failure)?;
                }
                // 03 §4.1: the copy brings along whatever another program
                // left in the base plan; Windows' own values replace it.
                let deviations = power::deviations(&ours, &base).map_err(failure)?;
                if !deviations.is_empty() {
                    log::info!(
                        "apply: {} settings in our power plan set to Windows' own values",
                        deviations.len()
                    );
                }
                for d in &deviations {
                    log::debug!("apply: {:?} {:?} -> {:?}", d.setting, d.now, d.windows);
                    power::set_value(&ours, &d.subgroup, &d.setting, d.windows).map_err(failure)?;
                }
                power::set_active(&ours).map_err(failure)
            }
            Operation::DeviceSetting { value, .. } => {
                let (path, keyword) = Self::device_path(target)?;
                registry::set_value(
                    HKEY_LOCAL_MACHINE,
                    &path,
                    &keyword,
                    &RegValue::String(value.clone()),
                )
                .map_err(failure)?;
                Self::restart_adapter(target)
            }
            Operation::ScheduledTask { path, enabled } => {
                tasks::set_enabled(path, *enabled).map_err(failure)
            }
            Operation::VolumeSetting { enabled, .. } => registry::set_value(
                HKEY_LOCAL_MACHINE,
                FILE_SYSTEM,
                TRIM_VALUE,
                &RegValue::Dword(u32::from(!enabled)),
            )
            .map_err(failure),
            Operation::DefenderPreference { name, value } => self.defender(name, *value),
            Operation::OptionalFeature { name, enabled } => Self::feature(name, *enabled),
            Operation::StartupEntry { enabled: false } => {
                let (hive, key, name) = Self::startup_place(target)?;
                let (root, path) = self.key(hive, &key)?;
                registry::set_value(root, &path, &name, &RegValue::Binary(disabled_now()))
                    .map_err(failure)
            }
            Operation::AppPackage {
                family,
                installed: false,
            } => match packages::installed(family).map_err(unreadable)? {
                Some(full_name) => packages::remove(&full_name).map_err(failure),
                None => Ok(()),
            },
            Operation::DiskEncryption {
                decrypted: true, ..
            } => self.decrypt(),
            Operation::StartupEntry { .. }
            | Operation::AppPackage { .. }
            | Operation::DiskEncryption { .. } => Err(other("this value cannot be written")),
        }
    }

    fn restore(
        &mut self,
        op: &Operation,
        snapshot: &OpSnapshot,
    ) -> Result<Option<OpValue>, OpFailure> {
        let before = &snapshot.before;
        match op {
            Operation::RegistryValue {
                hive, key, name, ..
            } => {
                let (root, path) = self.key(*hive, key)?;
                restore_value(root, &path, name, before)?;
                self.remove_created(*hive, key, &snapshot.created)?;
            }
            Operation::RegistryStringField {
                hive,
                key,
                name,
                field,
                ..
            } => {
                let (root, path) = self.key(*hive, key)?;
                let text = match registry::read_value(root, &path, name).map_err(unreadable)? {
                    None => String::new(),
                    Some(RegValue::String(text)) => text,
                    Some(_) => return Err(other("the value is not a string")),
                };
                let old = match before {
                    OpValue::String(text) => string_field(text, field),
                    _ => None,
                };
                let text = set_string_field(&text, field, old.as_deref());
                if text.is_empty() && *before == OpValue::Absent {
                    registry::delete_value(root, &path, name).map_err(failure)?;
                } else {
                    registry::set_value(root, &path, name, &RegValue::String(text))
                        .map_err(failure)?;
                }
                self.remove_created(*hive, key, &snapshot.created)?;
            }
            Operation::PowerMode { .. } => {
                let overlay = match before {
                    OpValue::Guid(g) => guid(g)?,
                    OpValue::Absent => GUID::zeroed(),
                    _ => return Err(other("the snapshot is not a power mode")),
                };
                power::set_overlay(&overlay).map_err(failure)?;
            }
            Operation::PowerScheme { scheme, .. } => {
                let OpValue::Guid(previous) = before else {
                    return Err(other("the snapshot is not a power plan"));
                };
                let previous = guid(previous)?;
                // 05 §9: when the plan to go back to is gone, Balanced.
                let substitute = if power::exists(&previous) {
                    power::set_active(&previous).map_err(failure)?;
                    None
                } else {
                    log::warn!("undo: the earlier power plan is gone; choosing Balanced");
                    power::set_active(&guid(power::BALANCED)?).map_err(failure)?;
                    Some(OpValue::Guid(power::BALANCED.to_owned()))
                };
                let created_ours = snapshot.created.iter().any(|c| {
                    matches!(c, Created::PowerScheme { guid } if guid.eq_ignore_ascii_case(scheme))
                });
                if created_ours {
                    power::delete(&guid(scheme)?).map_err(failure)?;
                }
                return Ok(substitute);
            }
            Operation::DeviceSetting { .. } => {
                let (path, keyword) = Self::device_path(&snapshot.target)?;
                restore_value(HKEY_LOCAL_MACHINE, &path, &keyword, before)?;
                Self::restart_adapter(&snapshot.target)?;
            }
            Operation::ScheduledTask { path, .. } => {
                tasks::set_enabled(path, bool_of(before)?).map_err(failure)?;
            }
            Operation::VolumeSetting { .. } => {
                restore_value(HKEY_LOCAL_MACHINE, FILE_SYSTEM, TRIM_VALUE, before)?;
            }
            Operation::DefenderPreference { name, .. } => self.defender(name, bool_of(before)?)?,
            Operation::OptionalFeature { name, .. } => Self::feature(name, bool_of(before)?)?,
            Operation::StartupEntry { .. } => {
                let (hive, key, name) = Self::startup_place(&snapshot.target)?;
                let (root, path) = self.key(hive, &key)?;
                restore_value(root, &path, &name, before)?;
                self.remove_created(hive, &key, &snapshot.created)?;
            }
            Operation::AppPackage { .. } | Operation::DiskEncryption { .. } => {
                return Err(OpFailure::new(
                    FailReason::NotRestorable,
                    0,
                    "this change cannot be undone automatically",
                ))
            }
        }
        Ok(None)
    }

    fn in_progress(&mut self, op: &Operation, _target: &Target) -> bool {
        matches!(op, Operation::DiskEncryption { .. })
            && self
                .reader
                .encryption()
                .is_ok_and(|c| c == Conversion::Decrypting)
    }
}

/// Windows' restore points (05 §4). Never turns System Protection on and
/// never changes how often Windows creates points (B32).
#[derive(Debug, Default)]
pub struct WindowsRestorePoints;

impl RestorePoints for WindowsRestorePoints {
    fn begin(&mut self, description: &str) -> RestorePoint {
        let newest = Wmi::new()
            .and_then(|wmi| restore::newest(&wmi))
            .unwrap_or_else(|reason| {
                log::warn!("apply: existing restore points could not be read: {reason}");
                None
            });
        let started = Instant::now();
        let (status, sequence) = restore::begin(description);
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        log::info!("apply: restore point answered in {duration_ms} ms with {status:?}");
        let point = |outcome, created_at, code| RestorePoint {
            outcome,
            sequence: (status == ERROR_SUCCESS).then_some(sequence),
            created_at,
            code,
            duration_ms: Some(duration_ms),
        };
        match status {
            ERROR_SUCCESS => match newest {
                // Windows skipped creating and returned an existing point.
                Some((existing, created)) if sequence <= existing => {
                    point(RestoreOutcome::Reused, created, None)
                }
                _ => point(
                    RestoreOutcome::Created,
                    Some(OffsetDateTime::now_utc()),
                    None,
                ),
            },
            ERROR_SERVICE_DISABLED => point(RestoreOutcome::Disabled, None, Some(status.0)),
            other => {
                log::warn!("apply: no restore point: {other:?}");
                point(RestoreOutcome::Failed, None, Some(other.0))
            }
        }
    }

    fn end(&mut self, point: &RestorePoint) {
        if point.outcome != RestoreOutcome::Created {
            return;
        }
        if let Some(sequence) = point.sequence {
            let status = restore::end(sequence);
            if status != ERROR_SUCCESS {
                log::warn!("apply: the restore point could not be closed: {status:?}");
            }
        }
    }
}
