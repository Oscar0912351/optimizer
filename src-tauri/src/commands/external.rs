use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use specta::Type;
use tauri::State;

use super::logged;
use crate::error::CommandError;
use crate::state::AppState;

/// What the app may open outside itself. The UI names a place; it never
/// sends an address (01 §1).
#[derive(Debug, Clone, Deserialize, Type)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum External {
    /// Virus & threat protection settings, for Tamper Protection (B28).
    WindowsSecurity,
    /// One of a tweak's sources in the catalogue.
    Source { tweak: String, index: u32 },
}

/// Opens a page in the user's browser or a Windows settings page. Goes
/// through Explorer, so the page opens as the user and not with the app's
/// administrator rights (08 §3.2).
#[tauri::command]
#[specta::specta]
pub fn open_external(state: State<'_, AppState>, target: External) -> Result<(), CommandError> {
    let address = match &target {
        External::WindowsSecurity => Some("windowsdefender://threatsettings".to_owned()),
        External::Source { tweak, index } => state
            .catalog
            .get(tweak)
            .and_then(|t| t.sources.get(*index as usize))
            .filter(|url| url.starts_with("https://"))
            .cloned(),
    };
    let result = match address {
        Some(address) => open(&address),
        None => Err(CommandError::Internal {
            message: format!("there is nothing to open for {target:?}"),
        }),
    };
    logged("open_external", result)
}

/// Also used for the sign-in page (08 §3.2).
pub(crate) fn open(address: &str) -> Result<(), CommandError> {
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    Command::new(windows.join("explorer.exe"))
        .arg(address)
        .spawn()
        .map(drop)
        .map_err(|error| CommandError::Internal {
            message: format!("Explorer could not open {address}: {error}"),
        })
}
