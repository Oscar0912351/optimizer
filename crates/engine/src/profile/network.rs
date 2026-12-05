//! Active physical network adapters (02 §3.1). Addresses (MAC and IP) are
//! never copied out of the interface table (02 §7).

use serde::{Deserialize, Serialize};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

use super::{failed, probe, Probe, ProbeResult, UnknownReason};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetAdapter {
    pub kind: NetKind,
    /// The adapter's model, for example `Intel(R) Ethernet Controller I225-V`.
    /// The user-editable alias is not read.
    pub name: Probe<String>,
    pub link_speed_bps: Probe<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

fn adapter(row: &MIB_IF_ROW2) -> Option<NetAdapter> {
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
    Some(NetAdapter {
        kind,
        name: probe("network.adapter.name", name),
        link_speed_bps: probe("network.adapter.link_speed_bps", link_speed),
    })
}

pub(crate) fn read() -> ProbeResult<Vec<NetAdapter>> {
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
        let adapters = rows.iter().filter_map(adapter).collect();
        FreeMibTable(table.cast());
        Ok(adapters)
    }
}
