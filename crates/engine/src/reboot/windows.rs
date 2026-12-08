//! The Windows side of the restart: the one-time task (B31), when Windows
//! and the user's session started, and the restart itself (05 §8.1).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Security::SE_SHUTDOWN_NAME;
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfo, WTSINFOW,
};
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, InitiateSystemShutdownExW, EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_APPLICATION, SHTDN_REASON_MINOR_RECONFIG, SHUTDOWN_REASON,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentProcessId;

use super::{Machine, Refusal, Reopener};
use crate::measure::boot::{from_filetime, kernel_boots};
use crate::profile::user::interactive_user;
use crate::profile::{failed, ProbeResult, UnknownReason};
use crate::run::ReopenState;
use crate::sys::token::{process_user_sid, PrivilegeGuard};
use crate::sys::{acl, tasks, wide};

/// The task's full path. One task at most, because only one run can wait
/// for a restart (05 §3).
pub const TASK: &str = r"\OSSI Optimizer - finish after restart";

/// Reads from this machine.
#[derive(Debug, Default)]
pub struct WindowsMachine;

impl Machine for WindowsMachine {
    fn kernel_started_at(&mut self) -> OffsetDateTime {
        // SAFETY: no arguments.
        let ticks = unsafe { GetTickCount64() };
        OffsetDateTime::now_utc() - Duration::milliseconds(i64::try_from(ticks).unwrap_or(i64::MAX))
    }

    fn started_since(&mut self, since: OffsetDateTime) -> ProbeResult<bool> {
        Ok(kernel_boots()?.iter().any(|(at, _)| *at > since))
    }

    fn signed_in_at(&mut self) -> ProbeResult<OffsetDateTime> {
        let mut session = 0u32;
        let mut buffer = PWSTR::null();
        let mut bytes = 0u32;
        // SAFETY: the buffer is allocated by the API as one WTSINFOW, read
        // only when it is large enough, and freed with WTSFreeMemory.
        let logon = unsafe {
            ProcessIdToSessionId(GetCurrentProcessId(), &mut session)?;
            WTSQuerySessionInformationW(None, session, WTSSessionInfo, &mut buffer, &mut bytes)?;
            let logon = (bytes as usize >= size_of::<WTSINFOW>())
                .then(|| (*buffer.0.cast::<WTSINFOW>()).LogonTime);
            WTSFreeMemory(buffer.0.cast());
            logon
        };
        match logon {
            Some(time) if time > 0 => from_filetime(time.unsigned_abs())
                .ok_or_else(|| failed("the sign-in time is out of range")),
            Some(_) => Err(UnknownReason::NotSupported),
            None => Err(failed("the session information is too short")),
        }
    }
}

/// Creates the task that starts this program once at the user's next
/// sign-in (05 §8.2).
pub struct WindowsReopener {
    /// The task's arguments for a run id, for example `resume <id>`.
    arguments: fn(&str) -> String,
}

impl WindowsReopener {
    pub fn new(arguments: fn(&str) -> String) -> Self {
        Self { arguments }
    }
}

fn refuse(state: ReopenState, detail: impl Into<String>) -> Refusal {
    Refusal {
        state,
        detail: detail.into(),
    }
}

/// The file this process runs from, with links resolved, when only
/// administrators can change it.
fn protected_exe() -> Result<PathBuf, Refusal> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| refuse(ReopenState::Failed, format!("the program file: {e}")))?;
    acl::check_protected_file(&exe).map_err(|why| refuse(ReopenState::UnsafeLocation, why))?;
    let text = exe.to_string_lossy();
    Ok(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)))
}

fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The task: at the sign-in of this user only, with the user's highest
/// rights, no password, expiring and deleting itself after `expires`.
pub(crate) fn task_xml(
    user_sid: &str,
    command: &str,
    arguments: &str,
    expires: OffsetDateTime,
) -> String {
    let expires = expires.to_offset(time::UtcOffset::UTC);
    let end = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        expires.year(),
        u8::from(expires.month()),
        expires.day(),
        expires.hour(),
        expires.minute(),
        expires.second()
    );
    let user = xml_text(user_sid);
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>OSSI Optimizer</Author>
    <Description>Opens OSSI Optimizer once after the restart to confirm the changes and measure the PC. Removed when it has run, and after 7 days.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <EndBoundary>{end}</EndBoundary>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="User">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>false</StartWhenAvailable>
    <ExecutionTimeLimit>PT1H</ExecutionTimeLimit>
    <DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="User">
    <Exec>
      <Command>{}</Command>
      <Arguments>{}</Arguments>
    </Exec>
  </Actions>
</Task>"#,
        xml_text(command),
        xml_text(arguments)
    )
}

impl Reopener for WindowsReopener {
    fn schedule(&mut self, run: &str, expires: OffsetDateTime) -> Result<(), Refusal> {
        let user = interactive_user()
            .map_err(|r| refuse(ReopenState::Failed, format!("the signed-in user: {r}")))?;
        let process = process_user_sid()
            .map_err(|r| refuse(ReopenState::Failed, format!("the process user: {r}")))?;
        if !user.sid.eq_ignore_ascii_case(&process) {
            // A task for the signed-in user cannot start elevated for them,
            // and one for the other account would not run at their sign-in.
            return Err(refuse(
                ReopenState::OtherAccount,
                "UAC was approved with another account than the signed-in user's",
            ));
        }
        let exe = protected_exe()?;
        let xml = task_xml(
            &user.sid,
            &exe.to_string_lossy(),
            &(self.arguments)(run),
            expires,
        );
        tasks::register(TASK, &xml).map_err(|e| refuse(ReopenState::Failed, e.to_string()))
    }

    fn remove(&mut self) -> Result<bool, String> {
        tasks::delete(TASK).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[error("Windows did not restart: {message}")]
pub struct RestartError {
    pub message: String,
}

/// Asks Windows to restart now (05 §8.1): without forcing programs to
/// close, so Windows asks the user about unsaved work, and with the reason
/// "planned application reconfiguration". Only after the user's click.
pub fn restart_now() -> Result<(), RestartError> {
    let error = |message: String| RestartError { message };
    let _privilege = PrivilegeGuard::enable(SE_SHUTDOWN_NAME)
        .map_err(|r| error(format!("the shutdown privilege: {r}")))?;
    let message = wide("OSSI Optimizer restarts Windows to finish the changes.");
    let reason = SHUTDOWN_REASON(
        SHTDN_REASON_MAJOR_APPLICATION.0
            | SHTDN_REASON_MINOR_RECONFIG.0
            | SHTDN_REASON_FLAG_PLANNED.0,
    );
    // SAFETY: the message is null-terminated and lives for the call.
    unsafe {
        InitiateSystemShutdownExW(
            PCWSTR::null(),
            PCWSTR(message.as_ptr()),
            0,
            false,
            true,
            reason,
        )
    }
    .map_err(|e| error(e.to_string()))
}

/// Signs the user out of Windows now (05 §8.1) without forcing programs
/// to close, so they can ask about unsaved work. Only after the user's
/// click.
pub fn sign_out_now() -> Result<(), RestartError> {
    let reason = SHUTDOWN_REASON(
        SHTDN_REASON_MAJOR_APPLICATION.0
            | SHTDN_REASON_MINOR_RECONFIG.0
            | SHTDN_REASON_FLAG_PLANNED.0,
    );
    // SAFETY: no pointers; signs out the session of this process.
    unsafe { ExitWindowsEx(EWX_LOGOFF, reason) }.map_err(|e| RestartError {
        message: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;
    use time::macros::datetime;

    #[test]
    fn the_task_runs_once_for_one_user_and_expires() {
        let xml = task_xml(
            "S-1-5-21-1-2-3-1001",
            r"C:\Program Files\OSSI & Co\ossi-opt.exe",
            "resume 0123456789abcdef",
            datetime!(2026-12-13 10:20:30 +1),
        );
        assert!(xml.contains("<EndBoundary>2026-12-13T09:20:30Z</EndBoundary>"));
        assert_eq!(
            xml.matches("<UserId>S-1-5-21-1-2-3-1001</UserId>").count(),
            2
        );
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter>"));
        assert!(xml.contains(r"<Command>C:\Program Files\OSSI &amp; Co\ossi-opt.exe</Command>"));
        assert!(xml.contains("<Arguments>resume 0123456789abcdef</Arguments>"));
        assert!(!xml.contains("<Password"));
    }

    /// Reads only: Windows' own program files are protected, and the test
    /// binary in the user's build folder is not.
    #[test]
    fn only_a_file_ordinary_users_cannot_change_is_protected() {
        let notepad = std::fs::canonicalize(r"C:\Windows\System32\notepad.exe").unwrap();
        assert_eq!(acl::check_protected_file(&notepad), Ok(()));
        let own = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let profile = std::env::var("USERPROFILE").unwrap_or_default();
        if own.to_string_lossy().contains(&profile) && !profile.is_empty() {
            assert!(acl::check_protected_file(&own).is_err());
        }
        assert!(acl::check_protected_file(std::path::Path::new(r"C:\Windows")).is_err());
    }

    #[test]
    fn the_kernel_start_is_in_the_past() {
        let started = WindowsMachine.kernel_started_at();
        assert!(started < OffsetDateTime::now_utc());
    }
}
