use ossi_engine::scan::{self, ScanResult};
use tauri::AppHandle;
use tauri_specta::Event;

use super::{blocking, logged};
use crate::error::CommandError;
use crate::events::ScanProgressEvent;

/// Scans this PC (read-only) with progress on `scan://progress`. The result
/// is kept for plans and apply.
#[tauri::command]
#[specta::specta]
pub async fn scan(app: AppHandle) -> Result<ScanResult, CommandError> {
    let result = blocking(app, |app, state| {
        let _task = state.begin()?;
        let result = scan::scan(&state.catalog, |progress| {
            if let Err(error) = ScanProgressEvent(progress).emit(app) {
                log::warn!("scan: progress could not be sent: {error}");
            }
        })
        .map_err(|error| CommandError::Scan { error })?;
        log::info!("scan: done in {} ms", result.duration_ms);
        state.set_scan(result.clone());
        state.set_before(None);
        Ok(result)
    })
    .await;
    logged("scan", result)
}
