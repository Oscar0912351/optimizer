//! Scheduled tasks through the Task Scheduler COM API. The caller holds a
//! COM scope.

use windows::core::{Error, BSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, VARIANT_BOOL};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::{
    IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE,
    TASK_LOGON_INTERACTIVE_TOKEN,
};
use windows::Win32::System::Variant::VARIANT;

use crate::profile::{failed, ProbeResult};

fn not_found(error: &Error) -> bool {
    error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
        || error.code() == ERROR_PATH_NOT_FOUND.to_hresult()
}

/// The connected folder of a full task path and the task's name in it, or
/// `None` when the folder does not exist.
fn folder(path: &str) -> Result<Option<(ITaskFolder, &str)>, Error> {
    let (folder, name) = path
        .rsplit_once('\\')
        .ok_or_else(|| Error::new(ERROR_PATH_NOT_FOUND.to_hresult(), "task path has no folder"))?;
    let folder = if folder.is_empty() { "\\" } else { folder };
    // SAFETY: COM calls on interfaces created here; the caller holds COM.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let local = VARIANT::default();
        service.Connect(&local, &local, &local, &local)?;
        match service.GetFolder(&BSTR::from(folder)) {
            Ok(folder) => Ok(Some((folder, name))),
            Err(error) if not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// The task at a full path such as
/// `\Microsoft\Windows\Defrag\ScheduledDefrag`, or `None` when it does not
/// exist.
fn task(path: &str) -> Result<Option<IRegisteredTask>, Error> {
    let Some((folder, name)) = folder(path)? else {
        return Ok(None);
    };
    // SAFETY: a COM call on a live folder.
    match unsafe { folder.GetTask(&BSTR::from(name)) } {
        Ok(task) => Ok(Some(task)),
        Err(error) if not_found(&error) => Ok(None),
        Err(error) => Err(error),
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

/// Creates or replaces a task in an existing folder from its XML. The
/// principal in the XML decides who it runs as. It runs with that user's
/// interactive token, so no password is stored.
pub(crate) fn register(path: &str, xml: &str) -> Result<(), Error> {
    let (folder, name) =
        folder(path)?.ok_or_else(|| Error::from(ERROR_PATH_NOT_FOUND.to_hresult()))?;
    let none = VARIANT::default();
    // SAFETY: a COM call on a live folder; the strings live for the call.
    unsafe {
        folder.RegisterTask(
            &BSTR::from(name),
            &BSTR::from(xml),
            TASK_CREATE_OR_UPDATE.0,
            &none,
            &none,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &none,
        )?;
    }
    Ok(())
}

/// Deletes a task. `false` when it did not exist.
pub(crate) fn delete(path: &str) -> Result<bool, Error> {
    let Some((folder, name)) = folder(path)? else {
        return Ok(false);
    };
    // SAFETY: a COM call on a live folder.
    match unsafe { folder.DeleteTask(&BSTR::from(name), 0) } {
        Ok(()) => Ok(true),
        Err(error) if not_found(&error) => Ok(false),
        Err(error) => Err(error),
    }
}
