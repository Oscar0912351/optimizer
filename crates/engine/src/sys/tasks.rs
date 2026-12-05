//! Scheduled tasks through the Task Scheduler COM API, read only. The caller
//! holds a COM scope.

use windows::core::{Error, BSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::{ITaskService, TaskScheduler};
use windows::Win32::System::Variant::VARIANT;

use crate::profile::{failed, ProbeResult};

fn not_found(error: &Error) -> bool {
    error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
        || error.code() == ERROR_PATH_NOT_FOUND.to_hresult()
}

/// Whether the task at a full path such as
/// `\Microsoft\Windows\Defrag\ScheduledDefrag` is enabled, or `None` when it
/// does not exist.
pub(crate) fn enabled(path: &str) -> ProbeResult<Option<bool>> {
    let (folder, name) = path
        .rsplit_once('\\')
        .ok_or_else(|| failed("task path has no folder"))?;
    let folder = if folder.is_empty() { "\\" } else { folder };
    // SAFETY: COM calls on interfaces created here; the caller holds COM.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let local = VARIANT::default();
        service.Connect(&local, &local, &local, &local)?;
        let folder = match service.GetFolder(&BSTR::from(folder)) {
            Ok(folder) => folder,
            Err(error) if not_found(&error) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        match folder.GetTask(&BSTR::from(name)) {
            Ok(task) => Ok(Some(task.Enabled()?.as_bool())),
            Err(error) if not_found(&error) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}
