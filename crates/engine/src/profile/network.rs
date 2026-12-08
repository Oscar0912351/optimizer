//! Active physical network adapters (02 §3.1). Addresses (MAC and IP) are
//! never copied out of the interface table (02 §7).

use serde::{Deserialize, Serialize};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use super::{failed, probe, Probe, ProbeResult, UnknownReason};
use crate::sys::registry;

/// The network adapter device class. Each adapter driver has a numbered
/// subkey with its advanced properties (03 §4.4).
pub(crate) const NET_CLASS: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct NetAdapter {
    pub kind: NetKind,
    /// The adapter's model, for example `Intel(R) Ethernet Controller I225-V`.
    /// The user-editable alias is not read.
    pub name: Probe<String>,
    #[cfg_attr(feature = "specta", specta(type = Probe<specta_typescript::Number>))]
    pub link_speed_bps: Probe<u64>,
    /// Standardized advanced-property keywords the driver offers, for
    /// example `*EEE` or `*InterruptModeration` (03 §4.4, kilde 20).
    pub keywords: Probe<Vec<String>>,
}

/// An adapter with the subkey of its driver under `NET_CLASS`, for example
/// `0001`. The subkey is not part of the profile.
pub(crate) struct Adapter {
    pub info: NetAdapter,
    pub class_key: ProbeResult<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum NetKind {
    Wired,
    Wireless,
    Mobile,
}

/// `NDIS_PHYSICAL_MEDIUM` values. The physical medium, not the interface
/// type, tells a real adapter from a driver that only looks like Ethernet
/// (for example a capture loopback adapter, medium "unspecified").
const MEDIUM_WIRELESS_LAN: i32 = 1;
const MEDIUM_WIRELESS_WAN: i32 = 8;
const MEDIUM_NATIVE_802_11: i32 = 9;
const MEDIUM_802_3: i32 = 14;

/// Bits of `InterfaceAndOperStatusFlags`.
const HARDWARE_INTERFACE: u8 = 1 << 0;
const FILTER_INTERFACE: u8 = 1 << 1;

fn kind(medium: i32) -> Option<NetKind> {
    match medium {
        MEDIUM_802_3 => Some(NetKind::Wired),
        MEDIUM_WIRELESS_LAN | MEDIUM_NATIVE_802_11 => Some(NetKind::Wireless),
        MEDIUM_WIRELESS_WAN => Some(NetKind::Mobile),
        _ => None,
    }
}

/// The driver subkey whose `NetCfgInstanceId` is the interface GUID.
fn class_keys() -> ProbeResult<Vec<(String, String)>> {
    let keys = registry::subkeys(HKEY_LOCAL_MACHINE, NET_CLASS)?.unwrap_or_default();
    let mut found = Vec::new();
    for key in keys
        .into_iter()
        .filter(|k| k.bytes().all(|b| b.is_ascii_digit()))
    {
        let path = format!(r"{NET_CLASS}\{key}");
        if let Ok(Some(id)) = registry::read_string(HKEY_LOCAL_MACHINE, &path, "NetCfgInstanceId") {
            found.push((
                id.trim_matches(|c| c == '{' || c == '}')
                    .to_ascii_lowercase(),
                key,
            ));
        }
    }
    Ok(found)
}

/// Keywords under `Ndi\params` that start with `*`, sorted.
pub(crate) fn keywords(class_key: &str) -> ProbeResult<Vec<String>> {
    let path = format!(r"{NET_CLASS}\{class_key}\Ndi\params");
    let mut found: Vec<String> = registry::subkeys(HKEY_LOCAL_MACHINE, &path)?
        .unwrap_or_default()
        .into_iter()
        .filter(|k| k.starts_with('*'))
        .collect();
    found.sort();
    Ok(found)
}

fn adapter(row: &MIB_IF_ROW2, keys: &ProbeResult<Vec<(String, String)>>) -> Option<Adapter> {
    let flags = row.InterfaceAndOperStatusFlags._bitfield;
    if flags & HARDWARE_INTERFACE == 0
        || flags & FILTER_INTERFACE != 0
        || row.OperStatus != IfOperStatusUp
    {
        return None;
    }
    let kind = kind(row.PhysicalMediumType.0)?;
    let speed = row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed);
    let link_speed = if speed == 0 || speed == u64::MAX {
        Err(UnknownReason::NotSupported)
    } else {
        Ok(speed)
    };
    let name = crate::sys::clean(&crate::sys::from_wide(&row.Description))
        .ok_or_else(|| failed("adapter has no name"));
    let guid = super::power::guid_text(&row.InterfaceGuid);
    let class_key = keys.as_ref().map_err(Clone::clone).and_then(|keys| {
        keys.iter()
            .find(|(id, _)| *id == guid)
            .map(|(_, key)| key.clone())
            .ok_or_else(|| failed("adapter has no driver key"))
    });
    let keywords = class_key.clone().and_then(|key| keywords(&key));
    Some(Adapter {
        info: NetAdapter {
            kind,
            name: probe("network.adapter.name", name),
            link_speed_bps: probe("network.adapter.link_speed_bps", link_speed),
            keywords: probe("network.adapter.keywords", keywords),
        },
        class_key,
    })
}

pub(crate) fn read() -> ProbeResult<Vec<NetAdapter>> {
    Ok(adapters()?.into_iter().map(|a| a.info).collect())
}

/// The active physical adapters with their driver subkeys.
pub(crate) fn adapters() -> ProbeResult<Vec<Adapter>> {
    let keys = class_keys();
    if let Err(reason) = &keys {
        log::warn!("scan: network driver keys could not be read: {reason}");
    }
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: GetIfTable2 allocates the table, which is read within its
    // entry count and freed with FreeMibTable.
    unsafe {
        GetIfTable2(&mut table).ok()?;
        if table.is_null() {
            return Err(failed("interface table is empty"));
        }
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let adapters = rows.iter().filter_map(|row| adapter(row, &keys)).collect();
        FreeMibTable(table.cast());
        Ok(adapters)
    }
}
