//! The profile fields a condition may use (04 §5), with their kinds. A
//! condition naming anything else fails the catalogue test (03 §3). The
//! table is checked against the fixed profiles, so it cannot drift from
//! `SystemProfile`.

/// What a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Number,
    /// Text; when the list is not empty, only these values exist.
    Text(&'static [&'static str]),
    TextList,
    /// A list of objects with these fields, used through `any(...)`.
    List(&'static [Field]),
}

pub type Field = (&'static str, Kind);

const GPU_VENDORS: &[&str] = &[
    "amd",
    "intel",
    "nvidia",
    "qualcomm",
    "microsoft",
    "vmware",
    "other",
];
const BUSES: &[&str] = &[
    "nvme",
    "sata",
    "ata",
    "usb",
    "scsi",
    "sas",
    "raid",
    "sd",
    "mmc",
    "ufs",
    "virtual",
    "storage_spaces",
    "other",
];

const GPU: &[Field] = &[
    ("vendor", Kind::Text(GPU_VENDORS)),
    ("kind", Kind::Text(&["integrated", "discrete"])),
    ("dedicated_memory_bytes", Kind::Number),
    ("hags_supported", Kind::Bool),
    // Derived from the name when a condition is evaluated (03 §4.2).
    ("frame_generation", Kind::Bool),
];

const DISPLAY: &[Field] = &[("internal", Kind::Bool), ("max_refresh_hz", Kind::Number)];

const DISK: &[Field] = &[
    ("media", Kind::Text(&["ssd", "hdd"])),
    ("bus", Kind::Text(BUSES)),
    ("size_bytes", Kind::Number),
    ("is_system", Kind::Bool),
];

const NET: &[Field] = &[
    ("kind", Kind::Text(&["wired", "wireless", "mobile"])),
    ("link_speed_bps", Kind::Number),
    ("keywords", Kind::TextList),
];

/// Every field from the root of the profile. `cpu.x3d_dual_ccd` is derived
/// from the L3 caches when a condition is evaluated (04 §5).
pub const ROOT: &[Field] = &[
    ("os.build", Kind::Number),
    (
        "os.edition",
        Kind::Text(&["home", "pro", "education", "enterprise", "other"]),
    ),
    ("os.display_version", Kind::Text(&[])),
    ("cpu.vendor", Kind::Text(&["amd", "intel", "other"])),
    ("cpu.physical_cores", Kind::Number),
    ("cpu.logical_processors", Kind::Number),
    ("cpu.hybrid", Kind::Bool),
    ("cpu.x3d_dual_ccd", Kind::Bool),
    ("gpus", Kind::List(GPU)),
    ("displays", Kind::List(DISPLAY)),
    ("memory.total_bytes", Kind::Number),
    ("storage.disks", Kind::List(DISK)),
    ("storage.system_drive_free_bytes", Kind::Number),
    ("network", Kind::List(NET)),
    ("power.source", Kind::Text(&["ac", "battery"])),
    ("power.has_battery", Kind::Bool),
    ("power.modern_standby", Kind::Bool),
    ("power.active_scheme.guid", Kind::Text(&[])),
    (
        "power.active_scheme.personality",
        Kind::Text(&["power_saver", "high_performance", "balanced"]),
    ),
    ("chassis", Kind::Text(&["desktop", "laptop", "tablet"])),
    ("security.tamper_protection", Kind::Bool),
    ("security.realtime_protection", Kind::Bool),
    ("security.defender_mode", Kind::Text(&[])),
    (
        "security.vbs",
        Kind::Text(&["off", "enabled_not_running", "running"]),
    ),
    ("security.memory_integrity_running", Kind::Bool),
    ("security.uac.enabled", Kind::Bool),
    ("security.uac.admin_prompt", Kind::Number),
    (
        "security.system_drive_encryption.protection",
        Kind::Text(&["off", "on", "locked"]),
    ),
    (
        "security.system_drive_encryption.conversion",
        Kind::Text(&[
            "fully_decrypted",
            "fully_encrypted",
            "encrypting",
            "decrypting",
            "paused",
        ]),
    ),
    ("security.system_drive_encryption.hardware", Kind::Bool),
    (
        "security.secure_boot",
        Kind::Text(&["on", "off", "unsupported"]),
    ),
    ("environment.virtual_machine", Kind::Bool),
    ("environment.domain_joined", Kind::Bool),
    ("environment.entra_joined", Kind::Bool),
    ("environment.mdm_enrolled", Kind::Bool),
    ("apps.edge_installed", Kind::Bool),
    ("apps.packages", Kind::TextList),
];

pub fn lookup(scope: &[Field], path: &str) -> Option<Kind> {
    scope
        .iter()
        .find(|(name, _)| *name == path)
        .map(|(_, kind)| *kind)
}
