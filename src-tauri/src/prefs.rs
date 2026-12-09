//! `%LOCALAPPDATA%\dk.ossidev.optimizer\ui.json`: the few choices the UI
//! remembers (plan 11 §3, 01 §4). Deselected changes are not here; they are
//! the engine's own preferences (B27).

use std::path::{Path, PathBuf};

use ossi_engine::planner::PlanKind;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UiPrefs {
    /// The idle measurement before the plan and after applying (06 §4).
    pub measure: bool,
    /// The plan shown first once a scan is done.
    pub first_plan: PlanKind,
    /// The sign-in screen was shown at the first start (B44).
    pub welcomed: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            measure: true,
            first_plan: PlanKind::Optimized,
            welcomed: false,
        }
    }
}

/// The file as an older or newer build may have written it: what is missing
/// keeps its default.
#[derive(Deserialize)]
struct Stored {
    measure: Option<bool>,
    first_plan: Option<PlanKind>,
    welcomed: Option<bool>,
}

/// The app's folder for this Windows user: the account and the UI choices.
pub fn local_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("dk.ossidev.optimizer"))
}

pub fn load() -> UiPrefs {
    match local_dir() {
        Ok(dir) => load_from(&dir.join("ui.json")),
        Err(e) => {
            log::warn!("prefs: {e}; using the defaults");
            UiPrefs::default()
        }
    }
}

pub fn save(prefs: &UiPrefs) -> Result<(), String> {
    save_to(&local_dir()?.join("ui.json"), prefs)
}

fn load_from(file: &Path) -> UiPrefs {
    let defaults = UiPrefs::default();
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return defaults,
        Err(e) => {
            log::warn!("prefs: ui.json cannot be read ({e}); using the defaults");
            return defaults;
        }
    };
    match serde_json::from_str::<Stored>(&text) {
        Ok(stored) => UiPrefs {
            measure: stored.measure.unwrap_or(defaults.measure),
            first_plan: stored.first_plan.unwrap_or(defaults.first_plan),
            welcomed: stored.welcomed.unwrap_or(defaults.welcomed),
        },
        Err(e) => {
            log::warn!("prefs: ui.json is damaged ({e}); using the defaults");
            defaults
        }
    }
}

fn save_to(file: &Path, prefs: &UiPrefs) -> Result<(), String> {
    let dir = file.parent().ok_or("no folder for ui.json")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("creating the settings folder: {e}"))?;
    let text = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    let temp = file.with_extension("json.tmp");
    std::fs::write(&temp, text).map_err(|e| format!("writing ui.json: {e}"))?;
    std::fs::rename(&temp, file).map_err(|e| format!("replacing ui.json: {e}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ossi-prefs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("ui.json")
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        assert_eq!(load_from(&temp("missing")), UiPrefs::default());
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let file = temp("round");
        let prefs = UiPrefs {
            measure: false,
            first_plan: PlanKind::AllIn,
            welcomed: true,
        };
        save_to(&file, &prefs).unwrap();
        assert_eq!(load_from(&file), prefs);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_damaged_or_partial_file_keeps_the_defaults_for_the_rest() {
        let file = temp("partial");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"welcomed":true,"later":"field"}"#).unwrap();
        assert_eq!(
            load_from(&file),
            UiPrefs {
                welcomed: true,
                ..UiPrefs::default()
            }
        );
        std::fs::write(&file, "{not json").unwrap();
        assert_eq!(load_from(&file), UiPrefs::default());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
