//! Registry access. Reads open keys read-only; the write functions at the
//! end are only called by `ops::write` for places from the catalogue.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW,
    RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW, HKEY, KEY_QUERY_VALUE, KEY_READ,
    KEY_SET_VALUE, KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ,
    REG_OPTION_NON_VOLATILE, REG_QWORD, REG_ROUTINE_FLAGS, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
    RRF_NOEXPAND, RRF_RT_ANY, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6464KEY,
};

use super::{wide, win32};
use crate::profile::ProbeResult;

pub(crate) type WinResult<T> = windows::core::Result<T>;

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

/// A registry value with its type. Expandable strings are not expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RegValue {
    Dword(u32),
    Qword(u64),
    String(String),
    ExpandString(String),
    MultiString(Vec<String>),
    Binary(Vec<u8>),
    /// Any other type, kept as raw bytes.
    Other {
        kind: u32,
        bytes: Vec<u8>,
    },
}

fn decode(kind: REG_VALUE_TYPE, bytes: &[u8]) -> RegValue {
    let text = |bytes: &[u8]| super::from_wide(&super::utf16_units(bytes));
    match kind {
        REG_DWORD if bytes.len() >= 4 => {
            RegValue::Dword(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        }
        REG_QWORD if bytes.len() >= 8 => {
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&bytes[..8]);
            RegValue::Qword(u64::from_le_bytes(raw))
        }
        REG_SZ => RegValue::String(text(bytes)),
        REG_EXPAND_SZ => RegValue::ExpandString(text(bytes)),
        REG_MULTI_SZ => RegValue::MultiString(
            super::utf16_units(bytes)
                .split(|&c| c == 0)
                .filter(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect(),
        ),
        REG_BINARY => RegValue::Binary(bytes.to_vec()),
        other => RegValue::Other {
            kind: other.0,
            bytes: bytes.to_vec(),
        },
    }
}

/// Any value with its type, or `None` when the key or value does not exist.
pub(crate) fn read_value(root: HKEY, path: &str, name: &str) -> ProbeResult<Option<RegValue>> {
    let path = wide(path);
    let name = wide(name);
    let flags = RRF_RT_ANY | RRF_NOEXPAND | RRF_SUBKEY_WOW6464KEY;
    loop {
        let mut size = 0u32;
        // SAFETY: path and name are null-terminated; the first call only
        // reports the size.
        let status = unsafe {
            RegGetValueW(
                root,
                PCWSTR(path.as_ptr()),
                PCWSTR(name.as_ptr()),
                flags,
                None,
                None,
                Some(&mut size),
            )
        };
        match status {
            ERROR_SUCCESS | ERROR_MORE_DATA => {}
            ERROR_FILE_NOT_FOUND => return Ok(None),
            status => return Err(win32(status)),
        }
        let mut buffer = vec![0u8; size as usize];
        let mut kind = REG_VALUE_TYPE::default();
        // SAFETY: the buffer is `size` bytes long.
        let status = unsafe {
            RegGetValueW(
                root,
                PCWSTR(path.as_ptr()),
                PCWSTR(name.as_ptr()),
                flags,
                Some(&mut kind),
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        match status {
            ERROR_SUCCESS => return Ok(Some(decode(kind, &buffer[..size as usize]))),
            // The value grew between the two calls.
            ERROR_MORE_DATA => continue,
            ERROR_FILE_NOT_FOUND => return Ok(None),
            status => return Err(win32(status)),
        }
    }
}

/// An open key, closed on drop.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `open`.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(root: HKEY, path: &str) -> ProbeResult<Option<Key>> {
    let path = wide(path);
    let mut key = HKEY::default();
    // SAFETY: the path is null-terminated; the key is closed by `Key`.
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(path.as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(Some(Key(key))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        status => Err(win32(status)),
    }
}

/// Names of the direct subkeys, or `None` when the key does not exist.
pub(crate) fn subkeys(root: HKEY, path: &str) -> ProbeResult<Option<Vec<String>>> {
    let Some(key) = open(root, path)? else {
        return Ok(None);
    };
    let mut names = Vec::new();
    // Key names are at most 255 characters.
    let mut buffer = [0u16; 256];
    for index in 0.. {
        let mut length = buffer.len() as u32;
        // SAFETY: the buffer holds `length` characters.
        let status = unsafe {
            RegEnumKeyExW(
                key.0,
                index,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut length,
                None,
                None,
                None,
                None,
            )
        };
        match status {
            ERROR_SUCCESS => names.push(String::from_utf16_lossy(&buffer[..length as usize])),
            ERROR_NO_MORE_ITEMS => break,
            status => return Err(win32(status)),
        }
    }
    Ok(Some(names))
}

/// Every value of a key with its name, or `None` when the key does not exist.
pub(crate) fn values(root: HKEY, path: &str) -> ProbeResult<Option<Vec<(String, RegValue)>>> {
    let Some(key) = open(root, path)? else {
        return Ok(None);
    };
    let mut max_name = 0u32;
    let mut max_data = 0u32;
    // SAFETY: only the two maximum lengths are requested.
    let status = unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut max_name),
            Some(&mut max_data),
            None,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(win32(status));
    }
    let mut found = Vec::new();
    let mut name = vec![0u16; max_name as usize + 1];
    let mut data = vec![0u8; max_data as usize];
    for index in 0.. {
        let mut name_length = name.len() as u32;
        let mut data_length = data.len() as u32;
        let mut kind = 0u32;
        // SAFETY: both buffers have the lengths passed with them.
        let status = unsafe {
            RegEnumValueW(
                key.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_length,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_length),
            )
        };
        match status {
            ERROR_SUCCESS => found.push((
                String::from_utf16_lossy(&name[..name_length as usize]),
                decode(
                    REG_VALUE_TYPE(kind),
                    &data[..(data_length as usize).min(data.len())],
                ),
            )),
            ERROR_NO_MORE_ITEMS => break,
            // A value was added or grew while enumerating; start over larger.
            ERROR_MORE_DATA => return values(root, path),
            status => return Err(win32(status)),
        }
    }
    Ok(Some(found))
}

// Writing (05 §9). Only `ops::write` calls these, and only for places that
// come from the catalogue.

fn set_key(root: HKEY, path: &str, access: REG_SAM_FLAGS, create: bool) -> WinResult<Option<Key>> {
    let wide_path = wide(path);
    let mut key = HKEY::default();
    // SAFETY: the path is null-terminated; the key is closed by `Key`.
    let status = unsafe {
        if create {
            RegCreateKeyExW(
                root,
                PCWSTR(wide_path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                access | KEY_WOW64_64KEY,
                None,
                &mut key,
                None,
            )
        } else {
            RegOpenKeyExW(
                root,
                PCWSTR(wide_path.as_ptr()),
                None,
                access | KEY_WOW64_64KEY,
                &mut key,
            )
        }
    };
    match status {
        ERROR_SUCCESS => Ok(Some(Key(key))),
        ERROR_FILE_NOT_FOUND if !create => Ok(None),
        status => Err(status.into()),
    }
}

fn encode(value: &RegValue) -> (REG_VALUE_TYPE, Vec<u8>) {
    let text = |s: &str| -> Vec<u8> {
        s.encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    match value {
        RegValue::Dword(v) => (REG_DWORD, v.to_le_bytes().to_vec()),
        RegValue::Qword(v) => (REG_QWORD, v.to_le_bytes().to_vec()),
        RegValue::String(v) => (REG_SZ, text(v)),
        RegValue::ExpandString(v) => (REG_EXPAND_SZ, text(v)),
        RegValue::MultiString(items) => {
            let mut bytes: Vec<u8> = items.iter().flat_map(|s| text(s)).collect();
            bytes.extend([0, 0]);
            (REG_MULTI_SZ, bytes)
        }
        RegValue::Binary(v) => (REG_BINARY, v.clone()),
        RegValue::Other { kind, bytes } => (REG_VALUE_TYPE(*kind), bytes.clone()),
    }
}

/// Writes a value, creating the key when it does not exist.
pub(crate) fn set_value(root: HKEY, path: &str, name: &str, value: &RegValue) -> WinResult<()> {
    let key = set_key(root, path, KEY_SET_VALUE, true)?
        .ok_or_else(|| windows::core::Error::from(ERROR_FILE_NOT_FOUND.to_hresult()))?;
    let name = wide(name);
    let (kind, bytes) = encode(value);
    // SAFETY: the name is null-terminated; the data is the encoded value.
    unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, kind, Some(&bytes)) }.ok()
}

/// Deletes a value. A missing key or value is not an error.
pub(crate) fn delete_value(root: HKEY, path: &str, name: &str) -> WinResult<()> {
    let Some(key) = set_key(root, path, KEY_SET_VALUE, false)? else {
        return Ok(());
    };
    let name = wide(name);
    // SAFETY: the name is null-terminated.
    match unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        status => Err(status.into()),
    }
}

/// Deletes a key when it has neither values nor subkeys. Returns whether it
/// is gone.
pub(crate) fn delete_key_if_empty(root: HKEY, path: &str) -> WinResult<bool> {
    let Some(key) = set_key(root, path, KEY_READ, false)? else {
        return Ok(true);
    };
    let mut subkeys = 0u32;
    let mut values = 0u32;
    // SAFETY: only the two counts are requested.
    let status = unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            Some(&mut subkeys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(status.into());
    }
    drop(key);
    if subkeys > 0 || values > 0 {
        return Ok(false);
    }
    let path = wide(path);
    // SAFETY: the path is null-terminated.
    match unsafe { RegDeleteKeyExW(root, PCWSTR(path.as_ptr()), KEY_WOW64_64KEY.0, None) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(true),
        status => Err(status.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_encode_as_windows_stores_them() {
        assert_eq!(encode(&RegValue::Dword(1)), (REG_DWORD, vec![1, 0, 0, 0]));
        assert_eq!(
            encode(&RegValue::String("A".into())),
            (REG_SZ, vec![65, 0, 0, 0])
        );
        assert_eq!(
            encode(&RegValue::MultiString(vec!["A".into(), "B".into()])),
            (REG_MULTI_SZ, vec![65, 0, 0, 0, 66, 0, 0, 0, 0, 0])
        );
        for value in [
            RegValue::Dword(7),
            RegValue::Qword(1 << 40),
            RegValue::String("x=1;".into()),
            RegValue::ExpandString("%SystemRoot%".into()),
            RegValue::MultiString(vec!["a".into(), "b".into()]),
            RegValue::Binary(vec![3, 0, 0, 0, 9]),
        ] {
            let (kind, bytes) = encode(&value);
            assert_eq!(decode(kind, &bytes), value);
        }
    }
}
