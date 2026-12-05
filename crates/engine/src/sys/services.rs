//! The service control manager, read only.

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_MORE_DATA;
use windows::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    ENUM_SERVICE_STATUS_PROCESSW, SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_ENUMERATE_SERVICE,
    SERVICE_ACTIVE, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_WIN32,
};

use super::wide;
use crate::profile::ProbeResult;

struct Handle(SC_HANDLE);

fn open_manager() -> ProbeResult<Handle> {
    // SAFETY: local manager, enumerate access only; closed by `Handle`.
    Ok(Handle(unsafe {
        OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE)?
    }))
}

/// Whether the service `name` (its short name) is running.
pub(crate) fn is_running(name: &str) -> ProbeResult<bool> {
    let manager = open_manager()?;
    let name = wide(name);
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the name is null-terminated; query access only; both handles
    // are closed by `Handle`.
    unsafe {
        let service = Handle(OpenServiceW(
            manager.0,
            PCWSTR(name.as_ptr()),
            SERVICE_QUERY_STATUS,
        )?);
        QueryServiceStatus(service.0, &mut status)?;
    }
    Ok(status.dwCurrentState == SERVICE_RUNNING)
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed only here.
        if let Err(error) = unsafe { CloseServiceHandle(self.0) } {
            log::warn!("services: manager handle could not be closed: {error}");
        }
    }
}

/// Win32 services that are running right now (06 §3.2).
pub(crate) fn running_count() -> ProbeResult<u32> {
    // SAFETY: local manager, enumerate access only; closed by `Handle`.
    let manager = Handle(unsafe {
        OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE)?
    });
    // ENUM_SERVICE_STATUS_PROCESSW holds pointers; keep the buffer aligned.
    let mut buffer: Vec<u64> = vec![0; 8 * 1024];
    let mut resume = 0u32;
    let mut running = 0u32;
    loop {
        let mut needed = 0u32;
        let mut returned = 0u32;
        // SAFETY: the byte view covers the whole buffer; the API fills it
        // with `returned` structures followed by their strings.
        let result = unsafe {
            let bytes =
                std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), buffer.len() * 8);
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                Some(bytes),
                &mut needed,
                &mut returned,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        let more = match result {
            Ok(()) => false,
            Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => true,
            Err(error) => return Err(error.into()),
        };
        // SAFETY: the API wrote `returned` structures at the start.
        let services = unsafe {
            std::slice::from_raw_parts(
                buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                returned as usize,
            )
        };
        running += services
            .iter()
            .filter(|service| service.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING)
            .count() as u32;
        if !more {
            return Ok(running);
        }
        if returned == 0 {
            buffer.resize((needed as usize).div_ceil(8).max(buffer.len() * 2), 0);
        }
    }
}
