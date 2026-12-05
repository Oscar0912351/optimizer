//! The process token: elevation, the process user and temporary privileges.

use std::sync::OnceLock;

use windows::core::{Owned, PCWSTR, PWSTR};
use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL, LUID};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, TokenElevation, TokenUser,
    LUID_AND_ATTRIBUTES, PSID, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION,
    TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::profile::ProbeResult;

fn open_process_token(
    access: windows::Win32::Security::TOKEN_ACCESS_MASK,
) -> ProbeResult<Owned<HANDLE>> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle from GetCurrentProcess needs no closing; the
    // token handle is owned and closed by `Owned`.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), access, &mut token)?;
        Ok(Owned::new(token))
    }
}

/// Whether the process runs elevated. Read once; it cannot change.
pub(crate) fn is_elevated() -> bool {
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    *ELEVATED.get_or_init(|| match read_elevation() {
        Ok(elevated) => elevated,
        Err(error) => {
            log::warn!(
                "token: elevation could not be read, treating the process as not elevated: {error}"
            );
            false
        }
    })
}

fn read_elevation() -> ProbeResult<bool> {
    let token = open_process_token(TOKEN_QUERY)?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    // SAFETY: the buffer is a TOKEN_ELEVATION of the size passed.
    unsafe {
        GetTokenInformation(
            *token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )?;
    }
    Ok(elevation.TokenIsElevated != 0)
}

/// The SID of the user the process runs as, in `S-1-5-…` form.
pub(crate) fn process_user_sid() -> ProbeResult<String> {
    let token = open_process_token(TOKEN_QUERY)?;
    let mut needed = 0u32;
    // SAFETY: the first call only asks for the size; the second fills a
    // buffer of that size, aligned for TOKEN_USER.
    unsafe {
        let _ = GetTokenInformation(*token, TokenUser, None, 0, &mut needed);
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        GetTokenInformation(
            *token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )?;
        let user = &*(buffer.as_ptr().cast::<TOKEN_USER>());
        sid_to_string(user.User.Sid)
    }
}

/// # Safety
/// `sid` must point to a valid SID.
pub(crate) unsafe fn sid_to_string(sid: PSID) -> ProbeResult<String> {
    let mut text = PWSTR::null();
    // SAFETY: the caller guarantees the SID; the string is freed with LocalFree.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text)?;
        let result = text
            .to_string()
            .map_err(|_| crate::profile::failed("SID is not valid UTF-16"));
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        result
    }
}

/// Enables one privilege the process already holds for the lifetime of the
/// guard and restores the previous state when dropped. Only the process token
/// changes; nothing on the machine does.
pub(crate) struct PrivilegeGuard {
    token: Owned<HANDLE>,
    previous: TOKEN_PRIVILEGES,
}

impl PrivilegeGuard {
    pub(crate) fn enable(name: PCWSTR) -> ProbeResult<Self> {
        let token = open_process_token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY)?;
        let mut luid = LUID::default();
        // SAFETY: `name` is a static privilege name; the structures are sized
        // for one privilege as declared by TOKEN_PRIVILEGES.
        unsafe {
            LookupPrivilegeValueW(PCWSTR::null(), name, &mut luid)?;
            let wanted = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let mut previous = TOKEN_PRIVILEGES::default();
            let mut returned = 0u32;
            AdjustTokenPrivileges(
                *token,
                false,
                Some(&wanted),
                size_of::<TOKEN_PRIVILEGES>() as u32,
                Some(&mut previous),
                Some(&mut returned),
            )?;
            // AdjustTokenPrivileges succeeds without assigning a privilege the
            // token does not hold; that is reported through the last error.
            let last = windows::Win32::Foundation::GetLastError();
            if last == windows::Win32::Foundation::ERROR_NOT_ALL_ASSIGNED {
                return Err(crate::sys::win32(
                    windows::Win32::Foundation::ERROR_PRIVILEGE_NOT_HELD,
                ));
            }
            Ok(Self { token, previous })
        }
    }
}

impl Drop for PrivilegeGuard {
    fn drop(&mut self) {
        // SAFETY: restores the state AdjustTokenPrivileges returned.
        let restored = unsafe {
            AdjustTokenPrivileges(*self.token, false, Some(&self.previous), 0, None, None)
        };
        if let Err(error) = restored {
            log::warn!("token: privilege could not be restored: {error}");
        }
    }
}
