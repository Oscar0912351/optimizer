//! Read-only registry access. The scan never opens a key for writing.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, KEY_QUERY_VALUE, KEY_WOW64_64KEY,
    REG_ROUTINE_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
};

use super::{wide, win32};
use crate::profile::ProbeResult;

fn get(
    root: HKEY,
    path: &str,
    name: &str,
    flags: REG_ROUTINE_FLAGS,
    data: Option<&mut [u8]>,
) -> (WIN32_ERROR, u32) {
    let path = wide(path);
    let name = wide(name);
    let mut size = data.as_ref().map_or(0, |d| d.len() as u32);
    // SAFETY: path and name are null-terminated and live for the call; the
    // buffer, when given, is `size` bytes long.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            flags | RRF_SUBKEY_WOW6464KEY,
            None,
            data.map(|d| d.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (status, size)
}

/// A DWORD value, or `None` when the key or value does not exist.
pub(crate) fn read_dword(root: HKEY, path: &str, name: &str) -> ProbeResult<Option<u32>> {
    let mut buffer = [0u8; 4];
    match get(root, path, name, RRF_RT_REG_DWORD, Some(&mut buffer)) {
        (ERROR_SUCCESS, _) => Ok(Some(u32::from_le_bytes(buffer))),
        (ERROR_FILE_NOT_FOUND, _) => Ok(None),
        (status, _) => Err(win32(status)),
    }
}

fn read_utf16(
    root: HKEY,
    path: &str,
    name: &str,
    flags: REG_ROUTINE_FLAGS,
) -> ProbeResult<Option<Vec<u16>>> {
    loop {
        let (status, size) = get(root, path, name, flags, None);
        match status {
            ERROR_SUCCESS | ERROR_MORE_DATA => {}
            ERROR_FILE_NOT_FOUND => return Ok(None),
            status => return Err(win32(status)),
        }
        let mut buffer = vec![0u8; size as usize + 2];
        match get(root, path, name, flags, Some(&mut buffer)) {
            (ERROR_SUCCESS, written) => {
                let units = super::utf16_units(&buffer[..written as usize]);
                return Ok(Some(units));
            }
            // The value grew between the two calls.
            (ERROR_MORE_DATA, _) => continue,
            (ERROR_FILE_NOT_FOUND, _) => return Ok(None),
            (status, _) => return Err(win32(status)),
        }
    }
}

/// A REG_SZ or REG_EXPAND_SZ value (unexpanded), or `None` when it does not exist.
pub(crate) fn read_string(root: HKEY, path: &str, name: &str) -> ProbeResult<Option<String>> {
    Ok(read_utf16(root, path, name, RRF_RT_REG_SZ)?.map(|units| super::from_wide(&units)))
}

/// Whether a REG_MULTI_SZ value exists and holds at least one string.
pub(crate) fn multi_string_has_entries(root: HKEY, path: &str, name: &str) -> ProbeResult<bool> {
    Ok(read_utf16(root, path, name, RRF_RT_REG_MULTI_SZ)?
        .is_some_and(|units| units.iter().any(|&c| c != 0)))
}

/// Whether a key exists.
pub(crate) fn key_exists(root: HKEY, path: &str) -> ProbeResult<bool> {
    let path = wide(path);
    let mut key = HKEY::default();
    // SAFETY: the path is null-terminated; an opened key is closed at once.
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(path.as_ptr()),
            None,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    match status {
        ERROR_SUCCESS => {
            // SAFETY: `key` was opened above.
            let _ = unsafe { RegCloseKey(key) };
            Ok(true)
        }
        ERROR_FILE_NOT_FOUND => Ok(false),
        status => Err(win32(status)),
    }
}
