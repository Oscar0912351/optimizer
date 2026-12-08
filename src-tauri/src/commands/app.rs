use serde::Serialize;
use specta::Type;
use tauri::AppHandle;

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

/// Product name and version, as built into the binary.
#[tauri::command]
#[specta::specta]
pub fn app_info(app: AppHandle) -> AppInfo {
    let package = app.package_info();
    AppInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
    }
}

/// Closes the app at once. The UI calls it after the user confirmed closing
/// during an apply (05 §7.4); the next start cleans up the run.
#[tauri::command]
#[specta::specta]
pub fn quit(app: AppHandle) {
    log::warn!("quit: closing at the user's request");
    app.exit(0);
}
