use ossi_engine::ops::SystemOps;
use ossi_engine::reboot::{self, Confirmation, WindowsMachine, WindowsReopener};
use ossi_engine::run::Reopen;
use ossi_engine::scan;
use ossi_engine::store::Store;
use ossi_engine::ComScope;
use tauri::AppHandle;

use super::{blocking, logged};
use crate::error::CommandError;

/// The one-time task starts the app with the run id (05 §8.2, 08 §6.1).
pub fn reopener() -> WindowsReopener {
    WindowsReopener::new(|run| format!("--resume {run}"))
}

/// Restarts Windows without forcing programs to close (05 §8.1). Only
/// after the user's click.
#[tauri::command]
#[specta::specta]
pub async fn restart_now(app: AppHandle) -> Result<(), CommandError> {
    let result = blocking(app, |_, _| {
        reboot::restart_now().map_err(|error| CommandError::Restart { error })
    })
    .await;
    logged("restart_now", result)
}

/// Turns the one-time task after the restart on or off (B31).
#[tauri::command]
#[specta::specta]
pub async fn set_reopen_after_restart(
    app: AppHandle,
    run: String,
    on: bool,
) -> Result<Reopen, CommandError> {
    let result = blocking(app, move |_, _| {
        let _com = ComScope::enter();
        let store = Store::system()?;
        Ok(reboot::set_reopen(&store, &mut reopener(), &run, on)?)
    })
    .await;
    logged("set_reopen_after_restart", result)
}

/// Reads a waiting run again after the restart or sign-out (05 §8.3) and
/// removes the one-time task when nothing waits any more.
#[tauri::command]
#[specta::specta]
pub async fn confirm_run(app: AppHandle, run: String) -> Result<Confirmation, CommandError> {
    let result = blocking(app, move |_, state| {
        let _task = state.begin()?;
        let _com = ComScope::enter();
        let scan =
            scan::scan(&state.catalog, |_| {}).map_err(|error| CommandError::Scan { error })?;
        let store = Store::system()?;
        let mut sys = SystemOps::new(&scan.profile);
        let confirmation = reboot::confirm(
            &store,
            &state.catalog,
            &mut sys,
            &mut WindowsMachine,
            &scan.profile,
            &run,
        )?;
        reboot::tidy(&store, &mut reopener())?;
        state.set_scan(scan);
        Ok(confirmation)
    })
    .await;
    logged("confirm_run", result)
}

/// Signs out of Windows without forcing programs to close (05 §8.1), for a
/// run that waits for a sign-out. Only after the user's click.
#[tauri::command]
#[specta::specta]
pub async fn sign_out_now(app: AppHandle) -> Result<(), CommandError> {
    let result = blocking(app, |_, _| {
        reboot::sign_out_now().map_err(|error| CommandError::Restart { error })
    })
    .await;
    logged("sign_out_now", result)
}
