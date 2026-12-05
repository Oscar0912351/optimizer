//! The interactive user: whoever is signed in to the session the process runs
//! in, also when UAC was approved with another administrator account
//! (01 §5). User settings are read under `HKEY_USERS\<SID>`, never HKCU.
//!
//! The account and domain names are only used to look up the SID and are
//! never stored or logged (02 §7).

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Security::{LookupAccountNameW, PSID, SID_NAME_USE};
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSDomainName, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName,
    WTS_INFO_CLASS,
};
use windows::Win32::System::Threading::GetCurrentProcessId;

use super::{failed, ProbeResult, UnknownReason};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractiveUser {
    /// `S-1-5-21-…`, the key under `HKEY_USERS`.
    pub sid: String,
}

fn session_text(session: u32, class: WTS_INFO_CLASS) -> ProbeResult<String> {
    let mut buffer = PWSTR::null();
    let mut bytes = 0u32;
    // SAFETY: the buffer is allocated by the API and freed with WTSFreeMemory.
    unsafe {
        WTSQuerySessionInformationW(None, session, class, &mut buffer, &mut bytes)?;
        let text = buffer.to_string();
        WTSFreeMemory(buffer.0.cast());
        text.map_err(|_| failed("session information is not valid UTF-16"))
    }
}

pub fn interactive_user() -> ProbeResult<InteractiveUser> {
    let mut session = 0u32;
    // SAFETY: plain output value.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session)? };
    let user = session_text(session, WTSUserName)?;
    if user.is_empty() {
        // Session 0 (services) has no signed-in user.
        return Err(UnknownReason::NotSupported);
    }
    let domain = session_text(session, WTSDomainName)?;
    let account = crate::sys::wide(&if domain.is_empty() {
        user
    } else {
        format!(r"{domain}\{user}")
    });

    let mut sid_size = 0u32;
    let mut domain_size = 0u32;
    let mut kind = SID_NAME_USE::default();
    // SAFETY: the first call reports both sizes; the second fills buffers of
    // those sizes. The SID buffer is aligned for a SID.
    unsafe {
        let _ = LookupAccountNameW(
            PCWSTR::null(),
            PCWSTR(account.as_ptr()),
            None,
            &mut sid_size,
            None,
            &mut domain_size,
            &mut kind,
        );
        if sid_size == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        let mut sid = vec![0u64; (sid_size as usize).div_ceil(8)];
        let mut referenced_domain = vec![0u16; domain_size as usize];
        LookupAccountNameW(
            PCWSTR::null(),
            PCWSTR(account.as_ptr()),
            Some(PSID(sid.as_mut_ptr().cast())),
            &mut sid_size,
            Some(PWSTR(referenced_domain.as_mut_ptr())),
            &mut domain_size,
            &mut kind,
        )?;
        let sid = crate::sys::token::sid_to_string(PSID(sid.as_mut_ptr().cast()))?;
        Ok(InteractiveUser { sid })
    }
}
