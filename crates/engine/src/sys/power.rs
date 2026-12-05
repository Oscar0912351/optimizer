//! Power plans and the power mode, for writing (03 §4.1, 05 §9).

use windows::core::{s, w, Error, Result, GUID};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Power::{
    PowerDeleteScheme, PowerDuplicateScheme, PowerReadFriendlyName, PowerSetActiveScheme,
    PowerWriteFriendlyName,
};

/// The Balanced plan, used when the plan to go back to no longer exists.
pub(crate) const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

fn check(status: windows::Win32::Foundation::WIN32_ERROR) -> Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(status.into())
    }
}

pub(crate) fn parse(text: &str) -> Result<GUID> {
    GUID::try_from(text.trim_matches(|c| c == '{' || c == '}'))
}

pub(crate) fn exists(scheme: &GUID) -> bool {
    let mut size = 0u32;
    // SAFETY: only the size of the name is asked for.
    let status = unsafe { PowerReadFriendlyName(None, Some(scheme), None, None, None, &mut size) };
    status == ERROR_SUCCESS
}

/// Copies `base` to a plan with our GUID and name.
pub(crate) fn duplicate(base: &GUID, scheme: &GUID, name: &str) -> Result<()> {
    let mut destination = *scheme;
    let mut pointer: *mut GUID = &mut destination;
    // SAFETY: a non-null destination tells Windows to use that GUID instead
    // of allocating one.
    check(unsafe { PowerDuplicateScheme(None, base, &mut pointer) })?;
    let bytes: Vec<u8> = name
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: the name is null-terminated UTF-16.
    check(unsafe { PowerWriteFriendlyName(None, scheme, None, None, &bytes) })
}

pub(crate) fn set_active(scheme: &GUID) -> Result<()> {
    // SAFETY: plain call with a GUID that lives for the call.
    check(unsafe { PowerSetActiveScheme(None, Some(scheme)) })
}

pub(crate) fn delete(scheme: &GUID) -> Result<()> {
    // SAFETY: as above.
    check(unsafe { PowerDeleteScheme(None, scheme) })
}

type SetOverlay = unsafe extern "system" fn(GUID) -> u32;

/// Sets the power mode for mains power (B25). `PowerSetActiveOverlayScheme`
/// is exported by `powrprof.dll` but not in Windows' headers, so it is
/// looked up at run time. The zero GUID is the default mode.
pub(crate) fn set_overlay(overlay: &GUID) -> Result<()> {
    // SAFETY: powrprof.dll is a system library; the export has this
    // signature (one GUID by value, a Win32 error code back). On x64 a GUID
    // by value is passed by reference to a copy, as the ABI requires.
    unsafe {
        let module = LoadLibraryExW(w!("powrprof.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let Some(function) = GetProcAddress(module, s!("PowerSetActiveOverlayScheme")) else {
            return Err(Error::from_thread());
        };
        let set: SetOverlay = std::mem::transmute(function);
        check(windows::Win32::Foundation::WIN32_ERROR(set(*overlay)))
    }
}
