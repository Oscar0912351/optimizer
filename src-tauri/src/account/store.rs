//! `%LOCALAPPDATA%\dk.ossidev.optimizer\account.dat`: the refresh token,
//! handle, display name and picture (B53), sealed with DPAPI for this Windows user and
//! written atomically (08 §3.4, 01 §4).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::crypto;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub refresh_token: String,
    pub handle: String,
    pub display_name: Option<String>,
    /// A `data:` URL. Files from before B53 have none.
    #[serde(default)]
    pub avatar: Option<String>,
}

fn path() -> Result<PathBuf, String> {
    Ok(crate::prefs::local_dir()?.join("account.dat"))
}

/// None when there is no file, or it cannot be opened by this user (another
/// machine, another account): then the app is a guest.
pub fn load() -> Option<Saved> {
    let file = path().ok()?;
    let sealed = match std::fs::read(&file) {
        Ok(sealed) => sealed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            log::warn!("account: the stored sign-in cannot be read: {e}");
            return None;
        }
    };
    let plain = crypto::unprotect(&sealed)
        .map_err(|e| log::warn!("account: the stored sign-in cannot be opened: {e}"))
        .ok()?;
    serde_json::from_slice(&plain)
        .map_err(|e| log::warn!("account: the stored sign-in is damaged: {e}"))
        .ok()
}

pub fn save(saved: &Saved) -> Result<(), String> {
    let file = path()?;
    let dir = file.parent().ok_or("no folder for account.dat")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("creating the account folder: {e}"))?;
    let plain = serde_json::to_vec(saved).map_err(|e| e.to_string())?;
    let sealed = crypto::protect(&plain)?;
    let temp = file.with_extension("dat.tmp");
    std::fs::write(&temp, sealed).map_err(|e| format!("writing account.dat: {e}"))?;
    std::fs::rename(&temp, &file).map_err(|e| format!("replacing account.dat: {e}"))
}

pub fn delete() {
    if let Ok(file) = path() {
        match std::fs::remove_file(file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("account: account.dat could not be deleted: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::Saved;

    #[test]
    fn a_file_from_before_the_picture_still_opens() {
        let saved: Saved =
            serde_json::from_str(r#"{"refresh_token":"r","handle":"oscar","display_name":null}"#)
                .unwrap();
        assert_eq!(saved.handle, "oscar");
        assert_eq!(saved.avatar, None);
    }
}
