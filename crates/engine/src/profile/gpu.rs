//! Graphics adapters through DXCore, with the driver date from the device
//! itself (02 §3.1).

use serde::{Deserialize, Serialize};
use windows::Win32::Devices::DeviceAndDriverInstallation::GUID_DEVCLASS_DISPLAY;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_DriverDate, DEVPKEY_Device_HardwareIds};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::DXCore::{
    DXCoreAdapterProperty, DXCoreCreateAdapterFactory, DXCoreHardwareID, DedicatedAdapterMemory,
    DriverDescription, DriverVersion, HardwareID, IDXCoreAdapter, IDXCoreAdapterFactory,
    IDXCoreAdapterList, InstanceLuid, IsHardware, IsIntegrated,
    DXCORE_ADAPTER_ATTRIBUTE_D3D11_GRAPHICS,
};

use super::{failed, probe, Probe, ProbeResult, UnknownReason};
use crate::sys::devices::{filetime_date, DeviceSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct GpuInfo {
    pub vendor: GpuVendor,
    pub name: Probe<String>,
    pub kind: Probe<GpuKind>,
    #[cfg_attr(feature = "specta", specta(type = Probe<specta_typescript::Number>))]
    pub dedicated_memory_bytes: Probe<u64>,
    pub driver_version: Probe<String>,
    /// Date of the installed driver. Only its age can be shown; the engine has
    /// no network and cannot know whether a newer one exists (02 §5).
    pub driver_date: Probe<String>,
    /// The adapter and its driver support hardware-accelerated GPU
    /// scheduling (WDDM 2.7 capability, 03 §4.2).
    pub hags_supported: Probe<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Amd,
    Intel,
    Nvidia,
    Qualcomm,
    Microsoft,
    Vmware,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum GpuKind {
    Integrated,
    Discrete,
}

/// A hardware adapter together with the LUID displays refer to. The LUID
/// changes on every boot and is not part of the profile.
pub(crate) struct Adapter {
    pub info: GpuInfo,
    pub luid: LUID,
}

fn vendor_from_id(id: u32) -> GpuVendor {
    match id {
        0x1002 | 0x1022 => GpuVendor::Amd,
        0x8086 => GpuVendor::Intel,
        0x10DE => GpuVendor::Nvidia,
        0x5143 => GpuVendor::Qualcomm,
        0x1414 => GpuVendor::Microsoft,
        0x15AD => GpuVendor::Vmware,
        _ => GpuVendor::Other,
    }
}

/// # Safety
/// `T` must be the plain type DXCore documents for `property`.
unsafe fn property<T: Default>(
    adapter: &IDXCoreAdapter,
    property: DXCoreAdapterProperty,
) -> ProbeResult<T> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        if !adapter.IsPropertySupported(property) {
            return Err(UnknownReason::NotSupported);
        }
        let mut value = T::default();
        adapter.GetProperty(property, size_of::<T>(), (&raw mut value).cast())?;
        Ok(value)
    }
}

fn description(adapter: &IDXCoreAdapter) -> ProbeResult<String> {
    // SAFETY: DriverDescription is a null-terminated char string of the
    // reported size.
    unsafe {
        if !adapter.IsPropertySupported(DriverDescription) {
            return Err(UnknownReason::NotSupported);
        }
        let size = adapter.GetPropertySize(DriverDescription)?;
        let mut buffer = vec![0u8; size];
        adapter.GetProperty(DriverDescription, size, buffer.as_mut_ptr().cast())?;
        let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
        crate::sys::clean(&String::from_utf8_lossy(&buffer[..end]))
            .ok_or_else(|| failed("adapter has no name"))
    }
}

fn version_text(version: u64) -> String {
    format!(
        "{}.{}.{}.{}",
        version >> 48,
        (version >> 32) & 0xFFFF,
        (version >> 16) & 0xFFFF,
        version & 0xFFFF
    )
}

/// Driver dates of the display devices, keyed by their hardware IDs.
fn driver_dates() -> ProbeResult<Vec<(Vec<String>, Probe<String>)>> {
    let set = DeviceSet::class(&GUID_DEVCLASS_DISPLAY)?;
    let mut found = Vec::new();
    for device in set.devices()? {
        let ids = device
            .strings(&DEVPKEY_Device_HardwareIds)?
            .into_iter()
            .map(|id| id.to_ascii_uppercase())
            .collect();
        let date = match device.filetime(&DEVPKEY_Device_DriverDate) {
            Ok(Some(time)) => filetime_date(time).map_or_else(
                || Probe::Unknown(failed("driver date is out of range")),
                Probe::Known,
            ),
            Ok(None) => Probe::Unknown(UnknownReason::NotSupported),
            Err(reason) => Probe::Unknown(reason),
        };
        found.push((ids, date));
    }
    Ok(found)
}

fn driver_date(
    dates: &ProbeResult<Vec<(Vec<String>, Probe<String>)>>,
    id: &DXCoreHardwareID,
) -> ProbeResult<String> {
    let dates = dates.as_ref().map_err(Clone::clone)?;
    let device = format!("VEN_{:04X}&DEV_{:04X}", id.vendorID, id.deviceID);
    let subsystem = format!("{device}&SUBSYS_{:08X}", id.subSysID);
    let matching: Vec<&Probe<String>> = dates
        .iter()
        .filter(|(ids, _)| ids.iter().any(|hw| hw.contains(&subsystem)))
        .chain(
            dates
                .iter()
                .filter(|(ids, _)| ids.iter().any(|hw| hw.contains(&device))),
        )
        .map(|(_, date)| date)
        .collect();
    match matching.first() {
        Some(Probe::Known(date)) => Ok(date.clone()),
        Some(Probe::Unknown(reason)) => Err(reason.clone()),
        None => Err(failed("no display device matches the adapter")),
    }
}

pub(crate) fn read() -> ProbeResult<Vec<Adapter>> {
    // SAFETY: COM-style calls on interfaces returned by DXCore; property
    // types match the DXCore documentation.
    unsafe {
        let factory: IDXCoreAdapterFactory = DXCoreCreateAdapterFactory()?;
        let list: IDXCoreAdapterList =
            factory.CreateAdapterList(&[DXCORE_ADAPTER_ATTRIBUTE_D3D11_GRAPHICS])?;
        let dates = driver_dates();
        if let Err(reason) = &dates {
            log::warn!("scan: display driver dates could not be read: {reason}");
        }
        let mut adapters = Vec::new();
        for index in 0..list.GetAdapterCount() {
            let adapter: IDXCoreAdapter = list.GetAdapter(index)?;
            // The software renderer is not a GPU.
            if !property::<u8>(&adapter, IsHardware).is_ok_and(|v| v != 0) {
                continue;
            }
            let luid = property::<LUID>(&adapter, InstanceLuid)?;
            let hardware = property::<DXCoreHardwareID>(&adapter, HardwareID);
            let vendor = hardware
                .as_ref()
                .map_or(GpuVendor::Other, |id| vendor_from_id(id.vendorID));
            let driver_date = match &hardware {
                Ok(id) => driver_date(&dates, id),
                Err(reason) => Err(reason.clone()),
            };
            let kind = property::<u8>(&adapter, IsIntegrated).map(|integrated| {
                if integrated != 0 {
                    GpuKind::Integrated
                } else {
                    GpuKind::Discrete
                }
            });
            adapters.push(Adapter {
                luid,
                info: GpuInfo {
                    vendor,
                    name: probe("gpu.name", description(&adapter)),
                    kind: probe("gpu.kind", kind),
                    dedicated_memory_bytes: probe(
                        "gpu.dedicated_memory_bytes",
                        property::<u64>(&adapter, DedicatedAdapterMemory),
                    ),
                    driver_version: probe(
                        "gpu.driver_version",
                        property::<u64>(&adapter, DriverVersion).map(version_text),
                    ),
                    driver_date: probe("gpu.driver_date", driver_date),
                    hags_supported: probe(
                        "gpu.hags_supported",
                        crate::sys::d3dkmt::hags_supported(luid),
                    ),
                },
            });
        }
        Ok(adapters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_version_uses_four_16_bit_parts() {
        let version = (32u64 << 48) | (16 << 16) | 2140;
        assert_eq!(version_text(version), "32.0.16.2140");
    }
}
