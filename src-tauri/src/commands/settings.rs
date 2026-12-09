use ossi_engine::store::Store;
use tauri::AppHandle;

use super::{blocking, logged};
use crate::error::CommandError;
use crate::prefs::{self, UiPrefs};

/// What the UI remembers between starts (plan 11 §3). A missing or damaged
/// file gives the defaults.
#[tauri::command]
#[specta::specta]
pub fn ui_prefs() -> UiPrefs {
    prefs::load()
}

#[tauri::command]
#[specta::specta]
pub fn set_ui_prefs(prefs: UiPrefs) -> Result<(), CommandError> {
    logged(
        "set_ui_prefs",
        prefs::save(&prefs).map_err(|message| CommandError::Internal { message }),
    )
}

/// The changes deselected for future plans (B27), for the Settings page.
/// `set_excluded` selects one again.
#[tauri::command]
#[specta::specta]
pub async fn excluded(app: AppHandle) -> Result<Vec<String>, CommandError> {
    let result = blocking(app, |_, _| {
        Ok(Store::system()?
            .preferences()?
            .excluded
            .into_iter()
            .collect())
    })
    .await;
    logged("excluded", result)
}
