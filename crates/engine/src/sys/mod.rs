//! Thin, safe wrappers over the Windows APIs the engine reads.

pub(crate) mod acl;
pub(crate) mod d3dkmt;
pub(crate) mod devices;
pub(crate) mod eventlog;
pub(crate) mod packages;
pub(crate) mod pdh;
pub(crate) mod power;
pub(crate) mod process;
pub(crate) mod registry;
pub(crate) mod restore;
pub(crate) mod services;
pub(crate) mod shell;
pub(crate) mod signature;
pub(crate) mod smbios;
pub(crate) mod tasks;
pub(crate) mod token;
pub(crate) mod wmi;

use windows::core::HRESULT;
use windows::Win32::Foundation::{ERROR_PRIVILEGE_NOT_HELD, E_ACCESSDENIED, WIN32_ERROR};
use windows::Win32::System::Wmi::WBEM_E_ACCESS_DENIED;

use crate::profile::UnknownReason;

/// Null-terminated UTF-16 for `PCWSTR` arguments.
pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// UTF-16 up to the first null.
pub(crate) fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// UTF-16 code units from little-endian bytes; an odd last byte is dropped.
pub(crate) fn utf16_units(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect()
}

/// Trimmed text, or `None` when nothing is left.
pub(crate) fn clean(text: &str) -> Option<String> {
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Maps a failure to an unknown reason. Access denied in a process that is
/// not elevated means the source needs elevation (02 §1).
pub(crate) fn reason(code: HRESULT, message: &str) -> UnknownReason {
    let denied = [
        E_ACCESSDENIED,
        ERROR_PRIVILEGE_NOT_HELD.to_hresult(),
        HRESULT(WBEM_E_ACCESS_DENIED.0),
    ];
    if denied.contains(&code) && !token::is_elevated() {
        return UnknownReason::NeedsElevation;
    }
    let message = message.trim();
    if message.is_empty() {
        UnknownReason::Failed(format!("{:#010x}", code.0))
    } else {
        UnknownReason::Failed(format!("{message} ({:#010x})", code.0))
    }
}

pub(crate) fn win32(error: WIN32_ERROR) -> UnknownReason {
    let error = windows::core::Error::from(error.to_hresult());
    reason(error.code(), &error.message())
}
