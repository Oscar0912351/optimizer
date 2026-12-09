pub mod account;
pub mod app;
pub mod apply;
pub mod external;
pub mod measure;
pub mod plan;
pub mod reboot;
pub mod scan;
pub mod settings;
pub mod startup;
pub mod update;

use tauri::{AppHandle, Manager};

use crate::error::CommandError;
use crate::state::AppState;

/// Runs engine work off the UI thread (09 fase 8). The engine is blocking
/// and uses COM, so it gets a thread of its own.
pub async fn blocking<T, F>(app: AppHandle, work: F) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(&AppHandle, &AppState) -> Result<T, CommandError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        work(&app, &state)
    })
    .await
    .map_err(|error| {
        log::error!("a background task stopped: {error}");
        CommandError::Internal {
            message: error.to_string(),
        }
    })?
}

/// Logs a failed command with its context before it reaches the UI.
pub fn logged<T>(what: &str, result: Result<T, CommandError>) -> Result<T, CommandError> {
    if let Err(error) = &result {
        log::warn!("{what}: {error}");
    }
    result
}
