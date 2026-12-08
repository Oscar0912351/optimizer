//! Physical disks through storage IOCTLs that need no read access, and free
//! space on the system drive (02 §3.1). Serial numbers are never read.

use serde::{Deserialize, Serialize};
use windows::core::{Owned, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
    DISK_GEOMETRY_EX, GUID_DEVINTERFACE_DISK, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_NUMBER,
    STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::IO::DeviceIoControl;

use super::{failed, probe, Probe, ProbeResult, UnknownReason};
use crate::sys::devices::DeviceSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct StorageInfo {
    pub disks: Probe<Vec<DiskInfo>>,
    #[cfg_attr(feature = "specta", specta(type = Probe<specta_typescript::Number>))]
    pub system_drive_free_bytes: Probe<u64>,
    #[cfg_attr(feature = "specta", specta(type = Probe<specta_typescript::Number>))]
    pub system_drive_total_bytes: Probe<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DiskInfo {
    pub model: Probe<String>,
    pub media: Probe<Media>,
    pub bus: Probe<Bus>,
    #[cfg_attr(feature = "specta", specta(type = Probe<specta_typescript::Number>))]
    pub size_bytes: Probe<u64>,
    /// Holds the Windows partition.
    pub is_system: Probe<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Media {
    Ssd,
    Hdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Bus {
    Nvme,
    Sata,
    Ata,
    Usb,
    Scsi,
    Sas,
    Raid,
    Sd,
    Mmc,
    Ufs,
    Virtual,
    StorageSpaces,
    Other,
}

fn bus(code: u32) -> Bus {
    match code {
        17 => Bus::Nvme,
        11 => Bus::Sata,
        3 => Bus::Ata,
        7 => Bus::Usb,
        1 => Bus::Scsi,
        10 => Bus::Sas,
        8 => Bus::Raid,
        12 => Bus::Sd,
        13 => Bus::Mmc,
        19 => Bus::Ufs,
        14 | 15 => Bus::Virtual,
        16 => Bus::StorageSpaces,
        _ => Bus::Other,
    }
}

/// Opens a device for queries only. No read or write access is requested.
fn open_query(path: PCWSTR) -> ProbeResult<Owned<HANDLE>> {
    // SAFETY: the path is null-terminated; the handle is owned.
    unsafe {
        let handle = CreateFileW(
            path,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )?;
        Ok(Owned::new(handle))
    }
}

fn ioctl(device: HANDLE, code: u32, input: &[u8], output: &mut [u8]) -> ProbeResult<usize> {
    let mut returned = 0u32;
    // SAFETY: both buffers are valid for their lengths.
    unsafe {
        DeviceIoControl(
            device,
            code,
            (!input.is_empty()).then_some(input.as_ptr().cast()),
            input.len() as u32,
            Some(output.as_mut_ptr().cast()),
            output.len() as u32,
            Some(&mut returned),
            None,
        )?;
    }
    Ok(returned as usize)
}

fn as_bytes<T>(value: &T) -> &[u8] {
    // SAFETY: plain-old-data IOCTL structures viewed as bytes.
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) }
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let b = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn query_property(device: HANDLE, property: STORAGE_PROPERTY_ID) -> ProbeResult<Vec<u8>> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: property,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut output = vec![0u8; 1024];
    let written = ioctl(
        device,
        IOCTL_STORAGE_QUERY_PROPERTY,
        as_bytes(&query),
        &mut output,
    )?;
    output.truncate(written);
    Ok(output)
}

struct Descriptor {
    model: ProbeResult<String>,
    bus: Bus,
}

/// Reads `STORAGE_DEVICE_DESCRIPTOR` from bytes: the bus type at offset 28
/// and the vendor and product strings at the offsets in fields 12 and 16.
/// The serial number offset (24) is never followed.
fn descriptor(bytes: &[u8]) -> ProbeResult<Descriptor> {
    let bus_code = read_u32(bytes, 28).ok_or_else(|| failed("storage descriptor is too short"))?;
    let text = |field: usize| -> Option<String> {
        let start = read_u32(bytes, field)? as usize;
        if start == 0 || start >= bytes.len() {
            return None;
        }
        let end = bytes[start..]
            .iter()
            .position(|&b| b == 0)
            .map_or(bytes.len(), |p| start + p);
        crate::sys::clean(&String::from_utf8_lossy(&bytes[start..end]))
    };
    let model = match (text(12), text(16)) {
        (Some(vendor), Some(product)) if !product.starts_with(&vendor) => {
            Ok(format!("{vendor} {product}"))
        }
        (_, Some(product)) => Ok(product),
        (Some(vendor), None) => Ok(vendor),
        (None, None) => Err(UnknownReason::NotSupported),
    };
    Ok(Descriptor {
        model,
        bus: bus(bus_code),
    })
}

fn media(device: HANDLE) -> ProbeResult<Media> {
    let bytes = query_property(device, StorageDeviceSeekPenaltyProperty)?;
    let penalty = *bytes
        .get(8)
        .ok_or_else(|| failed("seek penalty descriptor is too short"))?;
    Ok(if penalty != 0 { Media::Hdd } else { Media::Ssd })
}

fn disk_size(device: HANDLE) -> ProbeResult<u64> {
    let mut output = vec![0u8; size_of::<DISK_GEOMETRY_EX>() + 256];
    let written = ioctl(device, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut output)?;
    let offset = std::mem::offset_of!(DISK_GEOMETRY_EX, DiskSize);
    if written < offset + 8 {
        return Err(failed("disk geometry is too short"));
    }
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&output[offset..offset + 8]);
    u64::try_from(i64::from_le_bytes(raw)).map_err(|_| failed("disk size is negative"))
}

fn device_number(device: HANDLE) -> ProbeResult<u32> {
    let mut output = vec![0u8; size_of::<STORAGE_DEVICE_NUMBER>()];
    let written = ioctl(device, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], &mut output)?;
    read_u32(&output[..written], 4).ok_or_else(|| failed("device number is too short"))
}

/// `C:` for the drive Windows runs from.
pub(crate) fn system_drive() -> ProbeResult<String> {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut buffer)) } as usize;
    if length < 2 || length > buffer.len() || buffer[1] != u16::from(b':') {
        return Err(failed("Windows directory has no drive letter"));
    }
    Ok(String::from_utf16_lossy(&buffer[..2]))
}

/// Disk numbers the system volume lies on.
fn system_disks(drive: &str) -> ProbeResult<Vec<u32>> {
    let path = crate::sys::wide(&format!(r"\\.\{drive}"));
    let volume = open_query(PCWSTR(path.as_ptr()))?;
    let mut output = vec![0u8; 8 + 24 * 32];
    let written = ioctl(
        *volume,
        IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
        &[],
        &mut output,
    )?;
    let output = &output[..written];
    let count = read_u32(output, 0).ok_or_else(|| failed("volume extents are too short"))? as usize;
    // Each DISK_EXTENT is 24 bytes, starting at offset 8 (aligned for its i64).
    (0..count)
        .map(|i| read_u32(output, 8 + i * 24).ok_or_else(|| failed("volume extents are truncated")))
        .collect()
}

fn disks(system: &ProbeResult<Vec<u32>>) -> ProbeResult<Vec<DiskInfo>> {
    let set = DeviceSet::interfaces(&GUID_DEVINTERFACE_DISK)?;
    let mut disks = Vec::new();
    for path in set.interface_paths(&GUID_DEVINTERFACE_DISK)? {
        let device = match open_query(PCWSTR(path.as_ptr())) {
            Ok(device) => device,
            Err(reason) => {
                log::warn!("scan: a disk could not be opened for queries: {reason}");
                continue;
            }
        };
        let (model, bus) =
            match query_property(*device, StorageDeviceProperty).and_then(|b| descriptor(&b)) {
                Ok(d) => (d.model, Ok(d.bus)),
                Err(reason) => (Err(reason.clone()), Err(reason)),
            };
        let is_system = match system {
            Ok(system) => device_number(*device).map(|number| system.contains(&number)),
            Err(reason) => Err(reason.clone()),
        };
        disks.push(DiskInfo {
            model: probe("storage.disk.model", model),
            media: probe("storage.disk.media", media(*device)),
            bus: probe("storage.disk.bus", bus),
            size_bytes: probe("storage.disk.size_bytes", disk_size(*device)),
            is_system: probe("storage.disk.is_system", is_system),
        });
    }
    Ok(disks)
}

fn free_space(drive: &str) -> ProbeResult<(u64, u64)> {
    let root = crate::sys::wide(&format!(r"{drive}\"));
    let mut free = 0u64;
    let mut total = 0u64;
    // SAFETY: the root path is null-terminated.
    unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            None,
            Some(&mut total),
            Some(&mut free),
        )?
    };
    Ok((free, total))
}

pub(crate) fn read(drive: &ProbeResult<String>) -> StorageInfo {
    let system = drive.clone().and_then(|d| system_disks(&d));
    if let Err(reason) = &system {
        log::warn!("scan: the system disk could not be identified: {reason}");
    }
    let space = drive.clone().and_then(|d| free_space(&d));
    StorageInfo {
        disks: probe("storage.disks", disks(&system)),
        system_drive_free_bytes: probe(
            "storage.system_drive_free_bytes",
            space.clone().map(|s| s.0),
        ),
        system_drive_total_bytes: probe("storage.system_drive_total_bytes", space.map(|s| s.1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor_bytes(bus: u32, vendor: Option<&str>, product: &str) -> Vec<u8> {
        let mut bytes = vec![0u8; 40];
        let mut strings = Vec::new();
        for (field, text) in [(12usize, vendor), (16, Some(product))] {
            let Some(text) = text else { continue };
            let offset = 40 + strings.len();
            strings.extend_from_slice(text.as_bytes());
            strings.push(0);
            bytes[field..field + 4].copy_from_slice(&(offset as u32).to_le_bytes());
        }
        bytes[28..32].copy_from_slice(&bus.to_le_bytes());
        bytes.extend_from_slice(&strings);
        bytes
    }

    #[test]
    fn descriptor_reads_bus_and_model() {
        let parsed = descriptor(&descriptor_bytes(17, None, "KINGSTON SNV2S2000G  ")).unwrap();
        assert_eq!(parsed.bus, Bus::Nvme);
        assert_eq!(parsed.model.unwrap(), "KINGSTON SNV2S2000G");
        let parsed = descriptor(&descriptor_bytes(11, Some("WDC"), "WD40EFRX")).unwrap();
        assert_eq!(parsed.bus, Bus::Sata);
        assert_eq!(parsed.model.unwrap(), "WDC WD40EFRX");
        assert!(descriptor(&[0u8; 10]).is_err());
    }
}
