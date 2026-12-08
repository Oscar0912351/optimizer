use ossi_engine::apply::{self, Warning};
use ossi_engine::catalog::TweakInfo;
use ossi_engine::planner::{self, Plans};
use ossi_engine::store::Store;
use tauri::{AppHandle, State};

use super::{blocking, logged};
use crate::error::CommandError;
use crate::state::AppState;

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

/// What the UI shows about each tweak beside the plan: costs, evidence,
/// restart, what it requires and its sources (07 §5.4).
#[tauri::command]
#[specta::specta]
pub fn catalog_info(state: State<'_, AppState>) -> Vec<TweakInfo> {
    state.catalog.info()
}

/// Shown above the plans, from the latest scan (05 §3): Windows waits for a
/// restart of its own, or the PC is managed.
#[tauri::command]
#[specta::specta]
pub fn plan_warnings(state: State<'_, AppState>) -> Vec<Warning> {
    state
        .scan()
        .map(|scan| apply::warnings(&scan.profile))
        .unwrap_or_default()
}
