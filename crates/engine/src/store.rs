//! The data folder (01 §4, 05 §11): runs, deselections and the machine-wide
//! lock under `%ProgramData%\OSSI Optimizer`. Every file is written
//! atomically: a temporary file, flushed, then renamed over the old one.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::UI::Shell::FOLDERID_ProgramData;

use crate::planner::Preferences;
use crate::run::{valid_run_id, Run};
use crate::sys::{acl, shell, token};

const FOLDER: &str = "OSSI Optimizer";
const RUNS: &str = "runs";
const PREFERENCES: &str = "preferences.json";
const LOCK: &str = "apply.lock";
const UPDATES: &str = "updates";
/// ERROR_SHARING_VIOLATION: another process holds the lock file.
const SHARING_VIOLATION: i32 = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum StoreError {
    /// The folder exists but is not ours; the engine neither applies nor
    /// restores (05 §11).
    #[error("the data folder {path} cannot be trusted: {why}")]
    NotTrusted { path: String, why: String },
    /// Creating the folder needs elevation.
    #[error("the data folder does not exist, and creating it needs elevation")]
    NeedsElevation,
    /// Another apply or undo is running, perhaps from `ossi-opt` (05 §3).
    #[error("another apply or undo is running on this PC")]
    Busy,
    #[error("{path} could not be {action}: {message}")]
    Io {
        path: String,
        action: String,
        message: String,
    },
    #[error("{path} is damaged: {message}")]
    Corrupt { path: String, message: String },
}

fn io(path: &Path, action: &str, error: impl std::fmt::Display) -> StoreError {
    StoreError::Io {
        path: path.display().to_string(),
        action: action.to_owned(),
        message: error.to_string(),
    }
}

/// The data folder. Opening it checks that it can be trusted.
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

/// Held for as long as an apply or undo runs. Windows releases the file
/// when the process ends, also when it is killed.
#[derive(Debug)]
pub struct StoreLock {
    _file: File,
}

fn folder() -> Result<PathBuf, StoreError> {
    let program_data =
        shell::known_folder(&FOLDERID_ProgramData).map_err(|reason| StoreError::Io {
            path: "%ProgramData%".into(),
            action: "found".into(),
            message: reason.to_string(),
        })?;
    Ok(PathBuf::from(program_data).join(FOLDER))
}

fn check(root: &Path) -> Result<(), StoreError> {
    acl::check_private_dir(&root.to_string_lossy()).map_err(|why| StoreError::NotTrusted {
        path: root.display().to_string(),
        why,
    })
}

impl Store {
    /// The data folder for writing: created with its own access list when
    /// it does not exist, and checked every time (05 §11).
    pub fn system() -> Result<Self, StoreError> {
        let root = folder()?;
        if !root.exists() {
            if !token::is_elevated() {
                return Err(StoreError::NeedsElevation);
            }
            acl::create_private_dir(&root.to_string_lossy())
                .map_err(|e| io(&root, "created", e))?;
        }
        check(&root)?;
        let store = Self { root };
        fs::create_dir_all(store.runs_dir()).map_err(|e| io(&store.runs_dir(), "created", e))?;
        Ok(store)
    }

    /// The data folder for reading only (dry run, history): `None` when it
    /// does not exist yet. It is checked like `system`.
    pub fn existing() -> Result<Option<Self>, StoreError> {
        let root = folder()?;
        if !root.exists() {
            return Ok(None);
        }
        check(&root)?;
        Ok(Some(Self { root }))
    }

    /// A folder that is not checked. Only for tests.
    #[cfg(test)]
    pub(crate) fn unchecked(root: PathBuf) -> Self {
        let store = Self { root };
        let _ = fs::create_dir_all(store.runs_dir());
        store
    }

    /// The check alone, for a folder somewhere else. Only for tests.
    #[cfg(test)]
    pub(crate) fn check_at(root: &Path) -> Result<(), StoreError> {
        check(root)
    }

    fn runs_dir(&self) -> PathBuf {
        self.root.join(RUNS)
    }

    /// The folder the app shell keeps downloaded updates in (08 §7). It
    /// inherits the data folder's access list, so only SYSTEM and
    /// Administrators can put a file there that the elevated app then runs.
    pub fn updates_dir(&self) -> Result<PathBuf, StoreError> {
        let dir = self.root.join(UPDATES);
        fs::create_dir_all(&dir).map_err(|e| io(&dir, "created", e))?;
        Ok(dir)
    }

    pub fn lock(&self) -> Result<StoreLock, StoreError> {
        let path = self.root.join(LOCK);
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&path)
        {
            Ok(file) => Ok(StoreLock { _file: file }),
            Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => Err(StoreError::Busy),
            Err(error) => Err(io(&path, "opened", error)),
        }
    }

    /// Every run, oldest first.
    pub fn runs(&self) -> Result<Vec<Run>, StoreError> {
        let dir = self.runs_dir();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io(&dir, "read", error)),
        };
        let mut runs = Vec::new();
        for entry in entries {
            let path = entry.map_err(|e| io(&dir, "read", e))?.path();
            let Some(id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".json"))
            else {
                continue;
            };
            if !valid_run_id(id) {
                continue;
            }
            runs.push(read_json::<Run>(&path)?);
        }
        runs.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(runs)
    }

    pub fn run(&self, id: &str) -> Result<Option<Run>, StoreError> {
        if !valid_run_id(id) {
            return Ok(None);
        }
        let path = self.runs_dir().join(format!("{id}.json"));
        if !path.exists() {
            return Ok(None);
        }
        read_json(&path).map(Some)
    }

    pub fn save_run(&self, run: &Run) -> Result<(), StoreError> {
        let path = self.runs_dir().join(format!("{}.json", run.id));
        write_json(&path, run)
    }

    pub fn preferences(&self) -> Result<Preferences, StoreError> {
        let path = self.root.join(PREFERENCES);
        if !path.exists() {
            return Ok(Preferences::default());
        }
        read_json(&path)
    }

    pub fn save_preferences(&self, preferences: &Preferences) -> Result<(), StoreError> {
        write_json(&self.root.join(PREFERENCES), preferences)
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, StoreError> {
    let text = fs::read_to_string(path).map_err(|e| io(path, "read", e))?;
    serde_json::from_str(&text).map_err(|e| StoreError::Corrupt {
        path: path.display().to_string(),
        message: e.to_string(),
    })
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), StoreError> {
    let text = serde_json::to_vec_pretty(value).map_err(|e| io(path, "serialised", e))?;
    write_atomic(path, &text)
}

/// The previous version stays until the new one is whole (05 §7.4).
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let mut file = File::create(&temporary).map_err(|e| io(&temporary, "created", e))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| io(&temporary, "written", e))?;
    drop(file);
    fs::rename(&temporary, path).map_err(|e| io(path, "replaced", e))
}
