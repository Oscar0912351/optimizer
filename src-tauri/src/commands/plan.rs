use ossi_engine::planner::{self, Plans};
use ossi_engine::store::Store;
use tauri::AppHandle;

use super::{blocking, logged};
use crate::error::CommandError;

/// Both plans from the latest scan and the saved deselections (04).
#[tauri::command]
#[specta::specta]
pub async fn build_plans(app: AppHandle) -> Result<Plans, CommandError> {
    let result = blocking(app, |_, state| {
        let scan = state.scan().ok_or(CommandError::NoScan)?;
        let preferences = Store::system()?.preferences()?;
        Ok(planner::build_plans(&scan, &state.catalog, &preferences))
    })
    .await;
    logged("build_plans", result)
}

/// Deselects a tweak (or one startup app as `<tweak>/<entry>`) for future
/// plans, or selects it again (B27, B33).
#[tauri::command]
#[specta::specta]
pub async fn set_excluded(app: AppHandle, id: String, excluded: bool) -> Result<(), CommandError> {
    let result = blocking(app, move |_, _| {
        let store = Store::system()?;
        let mut preferences = store.preferences()?;
        let changed = if excluded {
            preferences.excluded.insert(id)
        } else {
            preferences.excluded.remove(&id)
        };
        if changed {
            store.save_preferences(&preferences)?;
        }
        Ok(())
    })
    .await;
    logged("set_excluded", result)
}
