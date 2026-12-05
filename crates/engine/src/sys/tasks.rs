//! Scheduled tasks through the Task Scheduler COM API. The caller holds a
//! COM scope.

use windows::core::{Error, BSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, VARIANT_BOOL};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::{IRegisteredTask, ITaskService, TaskScheduler};
use windows::Win32::System::Variant::VARIANT;

use crate::profile::{failed, ProbeResult};

fn not_found(error: &Error) -> bool {
    error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
        || error.code() == ERROR_PATH_NOT_FOUND.to_hresult()
}

/// The task at a full path such as
/// `\Microsoft\Windows\Defrag\ScheduledDefrag`, or `None` when it does not
/// exist.
fn task(path: &str) -> Result<Option<IRegisteredTask>, Error> {
    let (folder, name) = path
        .rsplit_once('\\')
        .ok_or_else(|| Error::new(ERROR_PATH_NOT_FOUND.to_hresult(), "task path has no folder"))?;
    let folder = if folder.is_empty() { "\\" } else { folder };
    // SAFETY: COM calls on interfaces created here; the caller holds COM.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let local = VARIANT::default();
        service.Connect(&local, &local, &local, &local)?;
        let folder = match service.GetFolder(&BSTR::from(folder)) {
            Ok(folder) => folder,
            Err(error) if not_found(&error) => return Ok(None),
            Err(error) => return Err(error),
        };
        match folder.GetTask(&BSTR::from(name)) {
            Ok(task) => Ok(Some(task)),
            Err(error) if not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Whether the task is enabled, or `None` when it does not exist.
pub(crate) fn enabled(path: &str) -> ProbeResult<Option<bool>> {
    if !path.contains('\\') {
        return Err(failed("task path has no folder"));
    }
    match task(path)? {
        // SAFETY: a COM call on a live task.
        Some(task) => Ok(Some(unsafe { task.Enabled()? }.as_bool())),
        None => Ok(None),
    }
}

/// Turns the task on or off.
pub(crate) fn set_enabled(path: &str, enabled: bool) -> Result<(), Error> {
    let task = task(path)?.ok_or_else(|| Error::from(ERROR_FILE_NOT_FOUND.to_hresult()))?;
    // SAFETY: a COM call on a live task.
    unsafe { task.SetEnabled(VARIANT_BOOL::from(enabled)) }
}
