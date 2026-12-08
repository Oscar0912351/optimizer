//! Active displays: mode, highest refresh rate at that resolution and the
//! adapter they run on (02 §3.1).

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LUID, WIN32_ERROR};
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsExW, DEVMODEW, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_FLAGS,
    ENUM_DISPLAY_SETTINGS_MODE,
};

use super::gpu::Adapter;
use super::{failed, probe, Probe, ProbeResult};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DisplayInfo {
    /// The monitor's own name from its EDID, for example `VG27AQ`.
    pub name: Probe<String>,
    /// Built into the machine (laptop panel).
    pub internal: bool,
    pub primary: Probe<bool>,
    pub mode: Probe<DisplayMode>,
    /// Highest refresh rate the display offers at the current resolution.
    pub max_refresh_hz: Probe<u32>,
    /// Index into `gpus` of the adapter the display runs on.
    #[cfg_attr(feature = "specta", specta(type = Option<specta_typescript::Number>))]
    pub gpu: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

fn active_paths() -> ProbeResult<Vec<DISPLAYCONFIG_PATH_INFO>> {
    loop {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        // SAFETY: the arrays are allocated with the counts the first call
        // reports, and truncated to what the second call fills.
        unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
                .ok()?;
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let status = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            );
            // The topology changed between the two calls.
            if status == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            status.ok()?;
            paths.truncate(path_count as usize);
            return Ok(paths);
        }
    }
}

/// # Safety
/// `T` must start with a `DISPLAYCONFIG_DEVICE_INFO_HEADER` describing it.
unsafe fn device_info<T>(request: &mut T) -> ProbeResult<()> {
    // SAFETY: guaranteed by the caller.
    let status = unsafe {
        DisplayConfigGetDeviceInfo((request as *mut T).cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>())
    };
    let status = WIN32_ERROR(status as u32);
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(crate::sys::win32(status))
    }
}

fn source_name(path: &DISPLAYCONFIG_PATH_INFO) -> ProbeResult<Vec<u16>> {
    let mut request = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the request starts with its header.
    unsafe { device_info(&mut request)? };
    let mut name: Vec<u16> = request
        .viewGdiDeviceName
        .iter()
        .copied()
        .take_while(|&c| c != 0)
        .collect();
    name.push(0);
    Ok(name)
}

fn target_name(path: &DISPLAYCONFIG_PATH_INFO) -> ProbeResult<String> {
    let mut request = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the request starts with its header.
    unsafe { device_info(&mut request)? };
    crate::sys::clean(&crate::sys::from_wide(&request.monitorFriendlyDeviceName))
        .ok_or(super::UnknownReason::NotSupported)
}

fn settings(device: &[u16], index: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: the device name is null-terminated and the mode is sized.
    let found = unsafe {
        EnumDisplaySettingsExW(
            PCWSTR(device.as_ptr()),
            index,
            &mut mode,
            ENUM_DISPLAY_SETTINGS_FLAGS(0),
        )
    };
    found.as_bool().then_some(mode)
}

struct Current {
    mode: DisplayMode,
    primary: bool,
}

fn current(device: &[u16]) -> ProbeResult<Current> {
    let mode = settings(device, ENUM_CURRENT_SETTINGS)
        .ok_or_else(|| failed("current display mode is not available"))?;
    // SAFETY: display devices fill the position member of the union.
    let position = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
    Ok(Current {
        mode: DisplayMode {
            width: mode.dmPelsWidth,
            height: mode.dmPelsHeight,
            refresh_hz: mode.dmDisplayFrequency,
        },
        primary: position.x == 0 && position.y == 0,
    })
}

fn max_refresh(device: &[u16], width: u32, height: u32) -> ProbeResult<u32> {
    let mut highest = 0u32;
    for index in 0.. {
        let Some(mode) = settings(device, ENUM_DISPLAY_SETTINGS_MODE(index)) else {
            break;
        };
        if mode.dmPelsWidth == width && mode.dmPelsHeight == height {
            highest = highest.max(mode.dmDisplayFrequency);
        }
    }
    if highest > 1 {
        Ok(highest)
    } else {
        Err(failed("no display modes at the current resolution"))
    }
}

fn is_internal(technology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> bool {
    [
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
    ]
    .contains(&technology)
}

fn same_luid(a: LUID, b: LUID) -> bool {
    a.LowPart == b.LowPart && a.HighPart == b.HighPart
}

pub(crate) fn read(adapters: &[Adapter]) -> ProbeResult<Vec<DisplayInfo>> {
    let mut displays = Vec::new();
    for path in active_paths()? {
        let device = source_name(&path);
        let current = device
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|d| current(d));
        let max_refresh_hz = match (&device, &current) {
            (Ok(device), Ok(current)) => {
                max_refresh(device, current.mode.width, current.mode.height)
            }
            (Err(reason), _) | (_, Err(reason)) => Err(reason.clone()),
        };
        displays.push(DisplayInfo {
            name: probe("display.name", target_name(&path)),
            internal: is_internal(path.targetInfo.outputTechnology),
            primary: probe(
                "display.primary",
                current.as_ref().map(|c| c.primary).map_err(Clone::clone),
            ),
            mode: probe("display.mode", current.map(|c| c.mode)),
            max_refresh_hz: probe("display.max_refresh_hz", max_refresh_hz),
            gpu: adapters
                .iter()
                .position(|a| same_luid(a.luid, path.sourceInfo.adapterId)),
        });
    }
    Ok(displays)
}
