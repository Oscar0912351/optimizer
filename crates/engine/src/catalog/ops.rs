//! Operation types (01 §3.2, 03 §8): what a tweak wants to be true, where
//! it writes and what a read returns. Reading and writing live in
//! `crate::ops`.

use serde::{Deserialize, Serialize};

use crate::profile::Probe;

/// Which registry hive a value lives in. `user` is the signed-in user's
/// hive under `HKEY_USERS\<SID>`, never HKCU (01 §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Hive {
    Machine,
    User,
}

/// A registry value as the catalogue writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum RegData {
    Dword(u32),
    // `number` in TypeScript: the UI only shows it, so a value above 2^53
    // loses precision on screen only; the engine keeps it exact.
    Qword(#[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))] u64),
    String(String),
}

impl RegData {
    pub fn value(&self) -> OpValue {
        match self {
            RegData::Dword(v) => OpValue::Dword(*v),
            RegData::Qword(v) => OpValue::Qword(*v),
            RegData::String(v) => OpValue::String(v.clone()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum PowerSourceKind {
    /// Only the setting for mains power; battery life is not touched (03 §4.1).
    Ac,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum PowerModeKind {
    BestPerformance,
}

impl PowerModeKind {
    /// The overlay scheme of the mode (03 kilde 30, "Customize the Windows
    /// performance power slider").
    pub fn guid(self) -> &'static str {
        match self {
            PowerModeKind::BestPerformance => "ded574b5-45a0-4f42-8737-46345c09c238",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum BaseScheme {
    HighPerformance,
}

impl BaseScheme {
    pub fn guid(self) -> &'static str {
        match self {
            BaseScheme::HighPerformance => "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum DeviceClass {
    /// Network adapters; the keyword applies to every active wired adapter
    /// whose driver offers it.
    Net,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum VolumeSettingKind {
    /// TRIM: delete notifications to the drive (`fsutil behavior
    /// DisableDeleteNotify`, 03 kilde 33). `enabled` means TRIM is on.
    DeleteNotify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum FileSystem {
    Ntfs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Drive {
    System,
}

/// One desired state (01 §3.2). The place it writes always comes from here,
/// never from a snapshot (05 §11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    RegistryValue {
        hive: Hive,
        key: String,
        name: String,
        value: RegData,
        /// What Windows uses when the value is absent, when that is
        /// documented. An absent value then counts as set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<RegData>,
        /// Other values that already give the wanted result and are left
        /// alone, for example a stricter setting.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        accept: Vec<RegData>,
    },
    /// One `field=value;` pair inside a string value; the rest of the
    /// string is left alone (03 §4.2).
    RegistryStringField {
        hive: Hive,
        key: String,
        name: String,
        field: String,
        value: String,
    },
    PowerMode {
        source: PowerSourceKind,
        mode: PowerModeKind,
    },
    /// Our own power plan, copied from `base`, made active. Every processor
    /// and PCI Express setting in it has Windows' own value for `base`, not
    /// what the copy brought along (03 §4.1).
    PowerScheme {
        scheme: String,
        base: BaseScheme,
    },
    DeviceSetting {
        class: DeviceClass,
        keyword: String,
        value: String,
    },
    ScheduledTask {
        path: String,
        enabled: bool,
    },
    VolumeSetting {
        setting: VolumeSettingKind,
        filesystem: FileSystem,
        enabled: bool,
    },
    /// A boolean `MSFT_MpPreference` setting (03 §4.6).
    DefenderPreference {
        name: String,
        value: bool,
    },
    OptionalFeature {
        name: String,
        enabled: bool,
    },
    /// Every startup app Windows lists, except the exceptions in 04 §9.
    /// Only `enabled = false` is supported.
    StartupEntry {
        enabled: bool,
    },
    /// Only `installed = false` (removal) is supported.
    AppPackage {
        family: String,
        installed: bool,
    },
    /// Only `decrypted = true` is supported.
    DiskEncryption {
        drive: Drive,
        decrypted: bool,
    },
}

/// A value an operation reads or wants. Registry values keep their type so a
/// snapshot can restore them exactly (05 §9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum OpValue {
    Absent,
    Dword(u32),
    // `number` in TypeScript: the UI only shows it, so a value above 2^53
    // loses precision on screen only; the engine keeps it exact.
    Qword(#[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))] u64),
    String(String),
    ExpandString(String),
    MultiString(Vec<String>),
    Binary(Vec<u8>),
    /// Text that is not a whole registry value: a string field or a
    /// device keyword.
    Text(String),
    /// A lower-case GUID without braces.
    Guid(String),
    /// Our power plan is active, but a processor or PCI Express setting in
    /// it no longer has Windows' own value for the base plan (03 §4.1).
    ChangedScheme(String),
    Bool(bool),
    /// An installed package by its full name.
    Package(String),
}

/// Where a read or a change happens, expanded per instance. Shown on the
/// plan line (04 §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Target {
    Registry {
        hive: Hive,
        key: String,
        name: String,
    },
    RegistryField {
        hive: Hive,
        key: String,
        name: String,
        field: String,
    },
    PowerMode {
        source: PowerSourceKind,
    },
    ActivePowerScheme,
    Device {
        class: DeviceClass,
        /// The driver's subkey under the device class, for example `0001`.
        instance: String,
        adapter: Probe<String>,
        keyword: String,
    },
    ScheduledTask {
        path: String,
    },
    Volume {
        setting: VolumeSettingKind,
        filesystem: FileSystem,
    },
    DefenderPreference {
        name: String,
    },
    OptionalFeature {
        name: String,
    },
    StartupEntry(StartupEntry),
    AppPackage {
        family: String,
    },
    DiskEncryption {
        drive: Drive,
    },
}

/// A startup app as Windows lists it (04 §9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct StartupEntry {
    /// Stable within the machine: `<location>:<name>`. Used to deselect one
    /// entry (`background.startup-apps/<id>`).
    pub id: String,
    pub name: String,
    pub location: StartupLocation,
    /// The verified signer of the program, when it has one.
    pub publisher: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum StartupLocation {
    RunUser,
    RunMachine,
    RunMachine32,
    FolderUser,
    FolderCommon,
}

impl StartupLocation {
    pub fn code(self) -> &'static str {
        match self {
            StartupLocation::RunUser => "run-user",
            StartupLocation::RunMachine => "run-machine",
            StartupLocation::RunMachine32 => "run-machine32",
            StartupLocation::FolderUser => "folder-user",
            StartupLocation::FolderCommon => "folder-common",
        }
    }
}

/// One expanded read: where, what is there now, and what Windows uses when
/// nothing is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpRead {
    pub target: Target,
    pub current: OpValue,
    pub default: Option<OpValue>,
}

/// The place an operation writes, for the conflict and protection rules
/// (04 §6, 08 §6.1, B8). Registry paths are compared without case.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    Registry {
        hive: Hive,
        key: String,
        name: String,
    },
    RegistryField {
        hive: Hive,
        key: String,
        name: String,
        field: String,
    },
    PowerMode(PowerSourceKind),
    ActivePowerScheme,
    Device(DeviceClass, String),
    ScheduledTask(String),
    Volume(VolumeSettingKind, FileSystem),
    DefenderPreference(String),
    OptionalFeature(String),
    Startup,
    AppPackage(String),
    DiskEncryption(Drive),
}

impl Place {
    /// Whether two places touch the same thing. A whole registry value
    /// overlaps every field inside it.
    pub fn overlaps(&self, other: &Place) -> bool {
        match (self, other) {
            (
                Place::Registry { hive, key, name },
                Place::RegistryField {
                    hive: h,
                    key: k,
                    name: n,
                    ..
                },
            )
            | (
                Place::RegistryField {
                    hive: h,
                    key: k,
                    name: n,
                    ..
                },
                Place::Registry { hive, key, name },
            ) => hive == h && key == k && name == n,
            _ => self == other,
        }
    }
}

impl Operation {
    pub fn kind(&self) -> &'static str {
        match self {
            Operation::RegistryValue { .. } => "registry_value",
            Operation::RegistryStringField { .. } => "registry_string_field",
            Operation::PowerMode { .. } => "power_mode",
            Operation::PowerScheme { .. } => "power_scheme",
            Operation::DeviceSetting { .. } => "device_setting",
            Operation::ScheduledTask { .. } => "scheduled_task",
            Operation::VolumeSetting { .. } => "volume_setting",
            Operation::DefenderPreference { .. } => "defender_preference",
            Operation::OptionalFeature { .. } => "optional_feature",
            Operation::StartupEntry { .. } => "startup_entry",
            Operation::AppPackage { .. } => "app_package",
            Operation::DiskEncryption { .. } => "disk_encryption",
        }
    }

    /// The value the operation wants.
    pub fn desired(&self) -> OpValue {
        match self {
            Operation::RegistryValue { value, .. } => value.value(),
            Operation::RegistryStringField { value, .. } => OpValue::Text(value.clone()),
            Operation::PowerMode { mode, .. } => OpValue::Guid(mode.guid().to_owned()),
            Operation::PowerScheme { scheme, .. } => OpValue::Guid(scheme.to_ascii_lowercase()),
            Operation::DeviceSetting { value, .. } => OpValue::Text(value.clone()),
            Operation::ScheduledTask { enabled, .. }
            | Operation::VolumeSetting { enabled, .. }
            | Operation::OptionalFeature { enabled, .. }
            | Operation::StartupEntry { enabled } => OpValue::Bool(*enabled),
            Operation::DefenderPreference { value, .. } => OpValue::Bool(*value),
            Operation::AppPackage { .. } => OpValue::Absent,
            Operation::DiskEncryption { decrypted, .. } => OpValue::Bool(*decrypted),
        }
    }

    /// Whether a read already gives what the operation wants.
    pub fn matches(&self, read: &OpRead) -> bool {
        let desired = self.desired();
        if read.current == desired
            || (read.current == OpValue::Absent && read.default.as_ref() == Some(&desired))
        {
            return true;
        }
        match self {
            Operation::RegistryValue { accept, .. } => {
                accept.iter().any(|value| value.value() == read.current)
            }
            _ => false,
        }
    }

    pub fn place(&self) -> Place {
        let lower = |text: &str| text.to_ascii_lowercase();
        match self {
            Operation::RegistryValue {
                hive, key, name, ..
            } => Place::Registry {
                hive: *hive,
                key: lower(key),
                name: lower(name),
            },
            Operation::RegistryStringField {
                hive,
                key,
                name,
                field,
                ..
            } => Place::RegistryField {
                hive: *hive,
                key: lower(key),
                name: lower(name),
                field: lower(field),
            },
            Operation::PowerMode { source, .. } => Place::PowerMode(*source),
            Operation::PowerScheme { .. } => Place::ActivePowerScheme,
            Operation::DeviceSetting { class, keyword, .. } => {
                Place::Device(*class, lower(keyword))
            }
            Operation::ScheduledTask { path, .. } => Place::ScheduledTask(lower(path)),
            Operation::VolumeSetting {
                setting,
                filesystem,
                ..
            } => Place::Volume(*setting, *filesystem),
            Operation::DefenderPreference { name, .. } => Place::DefenderPreference(lower(name)),
            Operation::OptionalFeature { name, .. } => Place::OptionalFeature(lower(name)),
            Operation::StartupEntry { .. } => Place::Startup,
            Operation::AppPackage { family, .. } => Place::AppPackage(lower(family)),
            Operation::DiskEncryption { drive, .. } => Place::DiskEncryption(*drive),
        }
    }

    /// The operation cannot be rolled back automatically, so its tweak must
    /// carry `irreversible` (01 §3.2).
    pub fn is_irreversible(&self) -> bool {
        matches!(
            self,
            Operation::AppPackage { .. } | Operation::DiskEncryption { .. }
        )
    }

    /// The desired value is one this operation type can write.
    pub fn supported(&self) -> bool {
        match self {
            Operation::StartupEntry { enabled } => !enabled,
            Operation::AppPackage { installed, .. } => !installed,
            Operation::DiskEncryption { decrypted, .. } => *decrypted,
            _ => true,
        }
    }
}

impl Target {
    /// Identifies the place across reads, without what is only for display
    /// (an adapter's name, a startup app's publisher).
    pub fn place_key(&self) -> String {
        let l = |s: &str| s.to_ascii_lowercase();
        match self {
            Target::Registry { hive, key, name } => {
                format!("registry:{hive:?}:{}:{}", l(key), l(name))
            }
            Target::RegistryField {
                hive,
                key,
                name,
                field,
            } => format!("field:{hive:?}:{}:{}:{}", l(key), l(name), l(field)),
            Target::PowerMode { source } => format!("power_mode:{source:?}"),
            Target::ActivePowerScheme => "power_scheme".into(),
            Target::Device {
                class,
                instance,
                keyword,
                ..
            } => format!("device:{class:?}:{instance}:{}", l(keyword)),
            Target::ScheduledTask { path } => format!("task:{}", l(path)),
            Target::Volume {
                setting,
                filesystem,
            } => format!("volume:{setting:?}:{filesystem:?}"),
            Target::DefenderPreference { name } => format!("defender:{}", l(name)),
            Target::OptionalFeature { name } => format!("feature:{}", l(name)),
            Target::StartupEntry(entry) => format!("startup:{}", l(&entry.id)),
            Target::AppPackage { family } => format!("package:{}", l(family)),
            Target::DiskEncryption { drive } => format!("disk:{drive:?}"),
        }
    }
}

impl StartupEntry {
    /// The value name Windows keeps the entry's state under.
    pub fn value_name(&self) -> Option<&str> {
        let (location, name) = self.id.split_once(':')?;
        (location == self.location.code()
            && !name.is_empty()
            && !name.contains(std::path::is_separator))
        .then_some(name)
    }
}

impl Operation {
    /// Whether a target from a snapshot belongs to this operation: the same
    /// type and the place the catalogue gives. Only the instance comes from
    /// the snapshot, and it is checked too (05 §11).
    pub fn owns_target(&self, target: &Target) -> bool {
        let eq = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        match (self, target) {
            (
                Operation::RegistryValue {
                    hive, key, name, ..
                },
                Target::Registry {
                    hive: h,
                    key: k,
                    name: n,
                },
            ) => hive == h && eq(key, k) && eq(name, n),
            (
                Operation::RegistryStringField {
                    hive,
                    key,
                    name,
                    field,
                    ..
                },
                Target::RegistryField {
                    hive: h,
                    key: k,
                    name: n,
                    field: f,
                },
            ) => hive == h && eq(key, k) && eq(name, n) && eq(field, f),
            (Operation::PowerMode { source, .. }, Target::PowerMode { source: s }) => source == s,
            (Operation::PowerScheme { .. }, Target::ActivePowerScheme) => true,
            (
                Operation::DeviceSetting { class, keyword, .. },
                Target::Device {
                    class: c,
                    instance,
                    keyword: k,
                    ..
                },
            ) => {
                class == c
                    && eq(keyword, k)
                    && instance.len() == 4
                    && instance.bytes().all(|b| b.is_ascii_digit())
            }
            (Operation::ScheduledTask { path, .. }, Target::ScheduledTask { path: p }) => {
                eq(path, p)
            }
            (
                Operation::VolumeSetting {
                    setting,
                    filesystem,
                    ..
                },
                Target::Volume {
                    setting: s,
                    filesystem: f,
                },
            ) => setting == s && filesystem == f,
            (
                Operation::DefenderPreference { name, .. },
                Target::DefenderPreference { name: n },
            )
            | (Operation::OptionalFeature { name, .. }, Target::OptionalFeature { name: n }) => {
                eq(name, n)
            }
            (Operation::StartupEntry { .. }, Target::StartupEntry(entry)) => {
                entry.value_name().is_some()
            }
            (Operation::AppPackage { family, .. }, Target::AppPackage { family: f }) => {
                eq(family, f)
            }
            (Operation::DiskEncryption { drive, .. }, Target::DiskEncryption { drive: d }) => {
                drive == d
            }
            _ => false,
        }
    }

    /// Whether a restore came back to the value it should: the field alone
    /// for a string field (the rest of the text may have changed), the whole
    /// value otherwise.
    pub fn restored(&self, expected: &OpValue, now: &OpValue) -> bool {
        match self {
            Operation::RegistryStringField { field, .. } => {
                let field_of = |value: &OpValue| match value {
                    OpValue::String(text) => crate::ops::string_field(text, field),
                    _ => None,
                };
                field_of(expected) == field_of(now)
            }
            _ => expected == now,
        }
    }
}
