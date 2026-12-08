use ossi_engine::startup::{self, Startup};
use ossi_engine::store::Store;
use tauri::AppHandle;

use super::{blocking, logged};
use crate::error::CommandError;

/// The start-up check and the blocking states (07 §5.1). Cleans up an
/// interrupted run first (05 §7.4).
#[tauri::command]
#[specta::specta]
pub async fn startup_check(app: AppHandle) -> Result<Startup, CommandError> {
    let result = blocking(app, |_, state| {
        let startup = startup::check(&state.catalog);
        log::info!("startup: {}", state_name(&startup));
        Ok(startup)
    })
    .await;
    logged("startup_check", result)
}

/// The run the one-time task or a second start asked for (05 §8.2), once.
/// Only an id that exists as a run is returned.
#[tauri::command]
#[specta::specta]
pub async fn launch_run(app: AppHandle) -> Result<Option<String>, CommandError> {
    let result = blocking(app, |_, state| {
        let Some(id) = state.take_launch_run() else {
            return Ok(None);
        };
        let Some(store) = Store::existing()? else {
            log::warn!("launch: run {id} was asked for, but there is no data folder");
            return Ok(None);
        };
        if store.run(&id)?.is_none() {
            log::warn!("launch: run {id} was asked for, but it does not exist");
            return Ok(None);
        }
        Ok(Some(id))
    })
    .await;
    logged("launch_run", result)
}

fn state_name(startup: &Startup) -> &'static str {
    match startup {
        Startup::VersionUnknown { .. } => "the Windows version is unknown",
        Startup::Unsupported { .. } => "unsupported",
        Startup::NotElevated { .. } => "not elevated",
        Startup::DataFolder { .. } => "the data folder cannot be used",
        Startup::Busy => "another apply or undo runs",
        Startup::RecoveryFailed { .. } => "cleaning up failed",
        Startup::Recovered { .. } => "an interrupted run was cleaned up",
        Startup::Waiting { .. } => "a run waits",
        Startup::Ready { .. } => "ready",
    }
}
