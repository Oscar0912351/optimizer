//! Power plans and the power mode (03 §4.1, 05 §9).

use windows::core::{s, w, Error, Result, GUID};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Power::{
    PowerDeleteScheme, PowerDuplicateScheme, PowerEnumerate, PowerReadACDefaultIndex,
    PowerReadACValueIndex, PowerReadDCDefaultIndex, PowerReadDCValueIndex, PowerReadFriendlyName,
    PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex, PowerWriteFriendlyName,
    ACCESS_INDIVIDUAL_SETTING,
};

/// The Balanced plan, used when the plan to go back to no longer exists.
pub(crate) const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

/// The groups whose settings decide how fast the processor and the PCI
/// Express links are allowed to go: processor power management and PCI
/// Express. Our plan gets Windows' own value for every setting in them
/// (03 §4.1), so nothing another program left in the base plan, such as idle
/// states turned off, comes along. The other groups (display, sleep, USB,
/// disk) are left as the copy has them, because Settings writes the screen
/// and sleep timeouts there.
pub(crate) const SUBGROUPS: [GUID; 2] = [
    GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00),
    GUID::from_u128(0x501a4d13_42af_4429_9fd1_a8218c268e20),
];

/// One setting in a plan, plugged in and on battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Values {
    pub ac: u32,
    pub dc: u32,
}

/// A setting in our plan that does not have Windows' own value for the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Deviation {
    pub subgroup: GUID,
    pub setting: GUID,
    pub now: Values,
    pub windows: Values,
}

fn check(status: WIN32_ERROR) -> Result<()> {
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

/// The settings Windows knows in a group.
pub(crate) fn settings(scheme: &GUID, subgroup: &GUID) -> Result<Vec<GUID>> {
    let mut found = Vec::new();
    for index in 0.. {
        let mut setting = GUID::zeroed();
        let mut size = size_of::<GUID>() as u32;
        // SAFETY: the buffer is one GUID, as the size says.
        let status = unsafe {
            PowerEnumerate(
                None,
                Some(scheme),
                Some(subgroup),
                ACCESS_INDIVIDUAL_SETTING,
                index,
                Some((&raw mut setting).cast()),
                &mut size,
            )
        };
        match status {
            ERROR_SUCCESS => found.push(setting),
            ERROR_NO_MORE_ITEMS => break,
            status => return Err(status.into()),
        }
    }
    Ok(found)
}

/// What a plan has for a setting.
pub(crate) fn value(scheme: &GUID, subgroup: &GUID, setting: &GUID) -> Result<Values> {
    let (mut ac, mut dc) = (0u32, 0u32);
    // SAFETY: plain output values.
    unsafe {
        check(PowerReadACValueIndex(
            None,
            Some(scheme),
            Some(subgroup),
            Some(setting),
            &mut ac,
        ))?;
        check(WIN32_ERROR(PowerReadDCValueIndex(
            None,
            Some(scheme),
            Some(subgroup),
            Some(setting),
            &mut dc,
        )))?;
    }
    Ok(Values { ac, dc })
}

/// Windows' own value for a setting in the plans with `personality`, the
/// one "Restore default settings for this plan" goes back to. `None` when
/// Windows has none for that plan.
pub(crate) fn windows_value(
    personality: &GUID,
    subgroup: &GUID,
    setting: &GUID,
) -> Result<Option<Values>> {
    let (mut ac, mut dc) = (0u32, 0u32);
    // SAFETY: plain output values.
    let (a, d) = unsafe {
        (
            WIN32_ERROR(PowerReadACDefaultIndex(
                None,
                personality,
                Some(subgroup),
                setting,
                &mut ac,
            )),
            WIN32_ERROR(PowerReadDCDefaultIndex(
                None,
                personality,
                Some(subgroup),
                setting,
                &mut dc,
            )),
        )
    };
    match (a, d) {
        (ERROR_SUCCESS, ERROR_SUCCESS) => Ok(Some(Values { ac, dc })),
        (ERROR_FILE_NOT_FOUND, _) | (_, ERROR_FILE_NOT_FOUND) => Ok(None),
        (ERROR_SUCCESS, status) | (status, _) => Err(status.into()),
    }
}

pub(crate) fn set_value(scheme: &GUID, subgroup: &GUID, setting: &GUID, to: Values) -> Result<()> {
    // SAFETY: plain values; the GUIDs live for the call.
    unsafe {
        check(PowerWriteACValueIndex(
            None,
            scheme,
            Some(subgroup),
            Some(setting),
            to.ac,
        ))?;
        check(WIN32_ERROR(PowerWriteDCValueIndex(
            None,
            scheme,
            Some(subgroup),
            Some(setting),
            to.dc,
        )))
    }
}

/// Every setting in `SUBGROUPS` where `scheme` differs from Windows' own
/// value for `base`. Built-in plans use their own GUID as personality.
pub(crate) fn deviations(scheme: &GUID, base: &GUID) -> Result<Vec<Deviation>> {
    let mut found = Vec::new();
    for subgroup in &SUBGROUPS {
        for setting in settings(scheme, subgroup)? {
            let Some(windows) = windows_value(base, subgroup, &setting)? else {
                continue;
            };
            let now = value(scheme, subgroup, &setting)?;
            if now != windows {
                found.push(Deviation {
                    subgroup: *subgroup,
                    setting,
                    now,
                    windows,
                });
            }
        }
    }
    Ok(found)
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

#[cfg(test)]
mod tests {
    use super::*;

    const HIGH_PERFORMANCE: GUID = GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c);
    /// "Processor idle disable", hidden in Windows' power options.
    const IDLE_DISABLE: GUID = GUID::from_u128(0x5d76a2ca_e8c0_402f_a133_2158492d58ad);

    /// Read only. The hidden settings are enumerated too, and Windows' own
    /// High performance keeps idle states on.
    #[test]
    fn high_performance_can_be_compared_with_windows_values() {
        if !exists(&HIGH_PERFORMANCE) {
            eprintln!("skipped: this machine has no High performance plan");
            return;
        }
        let processor = SUBGROUPS[0];
        assert!(settings(&HIGH_PERFORMANCE, &processor)
            .unwrap()
            .contains(&IDLE_DISABLE));
        value(&HIGH_PERFORMANCE, &processor, &IDLE_DISABLE).unwrap();
        assert_eq!(
            windows_value(&HIGH_PERFORMANCE, &processor, &IDLE_DISABLE).unwrap(),
            Some(Values { ac: 0, dc: 0 })
        );
        deviations(&HIGH_PERFORMANCE, &HIGH_PERFORMANCE).unwrap();
    }
}
