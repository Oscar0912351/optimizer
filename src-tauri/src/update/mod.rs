//! Updates (08 §7, B57), built like Open Dock's: `latest.json` from the
//! newest GitHub release, compared by build id. A newer build is downloaded
//! in the background and checked against the embedded key; the title bar
//! then offers `Restart to update`, which installs it silently and starts
//! the app again. Never during a task, and never while a run waits.
//!
//! Only release builds made by `scripts/build-release.mjs` carry a build id;
//! every other build is `Dev` and never checks.

mod install;
mod net;
mod notes;
mod verify;

pub use notes::{ReleaseEntry, WhatsNew};

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ossi_engine::store::Store;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::events::{UpdateProgressEvent, UpdateStatusEvent};
use crate::state::AppState;

const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(15);
/// One small manifest request an hour finds a build that came out while the
/// app was open; between them the thread sleeps.
const PERIODIC_CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// While the engine works (a scan, a measurement, an apply), the check waits.
const DEFERRED_CHECK_RETRY: Duration = Duration::from_secs(10 * 60);
/// The installer downloads in about a second; the state stays long enough
/// to be seen instead of flashing past.
const MIN_DOWNLOAD_DISPLAY: Duration = Duration::from_millis(1800);
const MANIFEST_LIMIT: usize = 1 << 20;
const MAX_INSTALLER_BYTES: u64 = 200 * 1024 * 1024;
/// Progress events at most this often, in bytes.
const PROGRESS_STEP: u64 = 256 * 1024;

/// Why a check, a download or an install did not go through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, thiserror::Error)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum UpdateError {
    /// A build without a build id (`npm run dev:app`, `build:tauri:dir`).
    #[error("updates only work in the installed app")]
    NotInstalled,
    /// GitHub has no release yet.
    #[error("no release has been published yet")]
    NoRelease,
    #[error("GitHub could not be reached: {message}")]
    Network { message: String },
    #[error("the release information is invalid: {message}")]
    Manifest { message: String },
    /// The download does not match the hash in the manifest.
    #[error("the download does not match the release")]
    Integrity,
    /// The signature does not verify against the embedded key.
    #[error("the update could not be verified as genuine")]
    NotGenuine,
    /// A check or download already runs.
    #[error("an update check or download is already running")]
    Working,
    /// A scan, apply, undo or confirmation runs, here or in `ossi-opt`.
    #[error("another task is running")]
    TaskRunning,
    /// A run waits for a restart, a sign-out or Windows, or was interrupted.
    #[error("a run waits to be confirmed")]
    RunWaiting,
    /// A file or process on this PC.
    #[error("{message}")]
    Local { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    /// No build id: checks are off.
    Dev,
    /// Not checked yet in this session.
    Unchecked,
    Checking,
    UpToDate,
    /// A newer build exists; the download starts at once.
    Available,
    /// See `update://progress`.
    Downloading,
    /// Downloaded and verified, ready for `Restart to update`.
    Ready,
    /// The app is closing to install.
    Installing,
    /// The last check or download failed; `error` says why.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LatestBuild {
    pub version: String,
    #[specta(type = specta_typescript::Number)]
    pub build_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UpdateStatus {
    pub state: UpdateState,
    /// The running app.
    pub version: String,
    #[specta(type = Option<specta_typescript::Number>)]
    pub build_id: Option<i64>,
    /// The newest published build, once a check succeeded.
    pub latest: Option<LatestBuild>,
    /// Notes for the builds newer than this one, newest first.
    pub pending: Vec<ReleaseEntry>,
    /// Unix seconds of the last check that reached GitHub.
    #[specta(type = Option<specta_typescript::Number>)]
    pub checked_at: Option<i64>,
    pub error: Option<UpdateError>,
}

#[derive(Debug, Clone, Copy, Serialize, Type)]
pub struct UpdateProgress {
    #[specta(type = specta_typescript::Number)]
    pub downloaded: u64,
    #[specta(type = specta_typescript::Number)]
    pub total: u64,
}

/// `latest.json`, written by `scripts/build-release.mjs`.
#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseManifest {
    pub version: String,
    pub build_id: i64,
    pub url: String,
    pub sha256: String,
    /// Detached ed25519 signature (base64) over `verify::signed_message`.
    #[serde(default)]
    pub signature: String,
    pub size: u64,
    #[serde(default, deserialize_with = "notes::lenient_vec")]
    pub releases: Vec<ReleaseEntry>,
}

#[derive(Default)]
struct Inner {
    status: Option<UpdateStatus>,
    manifest: Option<ReleaseManifest>,
    /// A downloaded, verified installer: build id and path.
    staged: Option<(i64, PathBuf)>,
    /// The last attempt, also a failed one, so checks do not pile up.
    last_attempt: Option<Instant>,
}

/// Managed as Tauri state.
#[derive(Default)]
pub struct Updates {
    inner: Mutex<Inner>,
    /// A check, a download or an install runs.
    working: AtomicBool,
}

struct Working<'a>(&'a AtomicBool);

impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Updates {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) -> Option<Working<'_>> {
        self.working
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Working(&self.working))
    }
}

/// Embedded by `scripts/build-release.mjs` (unix seconds of the build).
pub fn local_build_id() -> Option<i64> {
    option_env!("OSSI_OPTIMIZER_BUILD_ID")
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .filter(|id| *id > 0)
}

fn now_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn initial() -> UpdateStatus {
    let build_id = local_build_id();
    UpdateStatus {
        state: if build_id.is_some() {
            UpdateState::Unchecked
        } else {
            UpdateState::Dev
        },
        version: env!("CARGO_PKG_VERSION").to_owned(),
        build_id,
        latest: None,
        pending: Vec::new(),
        checked_at: None,
        error: None,
    }
}

/// The last known status, without a request.
pub fn status(app: &AppHandle) -> UpdateStatus {
    app.state::<Updates>()
        .lock()
        .status
        .clone()
        .unwrap_or_else(initial)
}

fn set_status(app: &AppHandle, status: &UpdateStatus) {
    app.state::<Updates>().lock().status = Some(status.clone());
    if let Err(error) = UpdateStatusEvent(status.clone()).emit(app) {
        log::warn!("update: the status could not be sent: {error}");
    }
}

fn updates_dir() -> Result<PathBuf, UpdateError> {
    let local = |error: ossi_engine::store::StoreError| UpdateError::Local {
        message: error.to_string(),
    };
    Store::system().map_err(local)?.updates_dir().map_err(local)
}

fn fetch_manifest() -> Result<ReleaseManifest, UpdateError> {
    let body = net::fetch(
        net::MANIFEST_URL,
        "application/json",
        MANIFEST_LIMIT,
        &mut |_, _| {},
    )?;
    let mut manifest: ReleaseManifest =
        serde_json::from_slice(&body).map_err(|error| UpdateError::Manifest {
            message: error.to_string(),
        })?;
    manifest.releases = notes::sanitize(std::mem::take(&mut manifest.releases));
    Ok(manifest)
}

/// Checks, and downloads a newer build at once. Used by `update_check` and
/// the background thread; the status follows on `update://status`.
pub fn check_and_stage(app: &AppHandle) -> Result<UpdateStatus, UpdateError> {
    let Some(current) = local_build_id() else {
        return Ok(initial());
    };
    let updates = app.state::<Updates>();
    let Some(_working) = updates.work() else {
        return Ok(status(app));
    };
    updates.lock().last_attempt = Some(Instant::now());
    let previous = status(app);
    if previous.state != UpdateState::Ready {
        set_status(
            app,
            &UpdateStatus {
                state: UpdateState::Checking,
                error: None,
                ..previous.clone()
            },
        );
    }
    cycle(app, current).inspect_err(|error| {
        log::warn!("update: {error}");
        // A ready installer stays ready when a later check fails, say offline.
        let mut failed = status(app);
        if previous.state == UpdateState::Ready {
            failed.state = UpdateState::Ready;
        } else {
            failed.state = UpdateState::Failed;
            failed.error = Some(error.clone());
        }
        set_status(app, &failed);
    })
}

fn cycle(app: &AppHandle, current: i64) -> Result<UpdateStatus, UpdateError> {
    let manifest = fetch_manifest()?;
    let newer = manifest.build_id > current;
    log::info!(
        "update: this build {current}, published {} ({})",
        manifest.build_id,
        if newer { "newer" } else { "up to date" }
    );
    let updates = app.state::<Updates>();
    let staged = {
        let mut inner = updates.lock();
        inner.manifest = Some(manifest.clone());
        inner.staged.clone()
    };
    let mut status = UpdateStatus {
        state: if newer {
            UpdateState::Available
        } else {
            UpdateState::UpToDate
        },
        latest: Some(LatestBuild {
            version: manifest.version.clone(),
            build_id: manifest.build_id,
        }),
        pending: if newer {
            notes::between(&manifest.releases, current, manifest.build_id)
        } else {
            Vec::new()
        },
        checked_at: Some(now_s()),
        error: None,
        ..initial()
    };
    if !newer {
        set_status(app, &status);
        return Ok(status);
    }
    if staged.is_some_and(|(id, path)| id == manifest.build_id && path.exists()) {
        status.state = UpdateState::Ready;
        set_status(app, &status);
        return Ok(status);
    }
    status.state = UpdateState::Downloading;
    set_status(app, &status);
    let started = Instant::now();
    let path = download(app, &manifest).or_else(|error| {
        // One retry for a connection that dropped in the middle.
        log::info!("update: the download failed ({error}); trying again in 3 s");
        std::thread::sleep(Duration::from_secs(3));
        download(app, &manifest)
    })?;
    if let Some(rest) = MIN_DOWNLOAD_DISPLAY.checked_sub(started.elapsed()) {
        std::thread::sleep(rest);
    }
    log::info!(
        "update: build {} downloaded to {}",
        manifest.build_id,
        path.display()
    );
    updates.lock().staged = Some((manifest.build_id, path));
    status.state = UpdateState::Ready;
    set_status(app, &status);
    Ok(status)
}

fn installer_path(dir: &std::path::Path, build_id: i64) -> PathBuf {
    dir.join(format!("ossi-optimizer-update-{build_id}.exe"))
}

/// Downloads and verifies the installer into the protected updates folder,
/// or reuses one that is already there and still verifies.
fn download(app: &AppHandle, manifest: &ReleaseManifest) -> Result<PathBuf, UpdateError> {
    if manifest.url.is_empty() || manifest.sha256.is_empty() || manifest.signature.is_empty() {
        return Err(UpdateError::Manifest {
            message: "the address, hash or signature is missing".into(),
        });
    }
    if manifest.size > MAX_INSTALLER_BYTES {
        return Err(UpdateError::Manifest {
            message: format!("the installer is larger than {MAX_INSTALLER_BYTES} bytes"),
        });
    }
    let dir = updates_dir()?;
    let path = installer_path(&dir, manifest.build_id);
    if let Ok(bytes) = std::fs::read(&path) {
        if verify::verify_installer(&bytes, manifest).is_ok() {
            log::info!("update: reusing {}", path.display());
            return Ok(path);
        }
        let _ = std::fs::remove_file(&path);
    }
    if let Some(current) = local_build_id() {
        install::tidy(&dir, current);
    }
    let total = manifest.size;
    let mut sent = 0u64;
    let bytes = net::fetch(
        &manifest.url,
        "application/octet-stream",
        MAX_INSTALLER_BYTES as usize,
        &mut |downloaded, announced| {
            if downloaded >= sent + PROGRESS_STEP || Some(downloaded) == announced {
                sent = downloaded;
                let progress = UpdateProgress {
                    downloaded,
                    total: announced.unwrap_or(total).max(downloaded),
                };
                if let Err(error) = UpdateProgressEvent(progress).emit(app) {
                    log::warn!("update: progress could not be sent: {error}");
                }
            }
        },
    )?;
    verify::verify_installer(&bytes, manifest)?;
    let temp = path.with_extension("download");
    let local = |error: std::io::Error| UpdateError::Local {
        message: format!("{} could not be written: {error}", path.display()),
    };
    std::fs::write(&temp, &bytes).map_err(local)?;
    std::fs::rename(&temp, &path).map_err(local)?;
    Ok(path)
}

fn version_badge(target: &str) -> String {
    let current = env!("CARGO_PKG_VERSION");
    match target.trim() {
        "" => format!("v{current}"),
        t if t == current => format!("v{t}"),
        t => format!("v{current} \u{2192} v{t}"),
    }
}

/// `Restart to update`: checks that nothing runs or waits, verifies the
/// installer again just before it runs, keeps the notes for after the
/// restart, starts the install chain and exits.
pub fn install(app: &AppHandle) -> Result<(), UpdateError> {
    let current = local_build_id().ok_or(UpdateError::NotInstalled)?;
    let updates = app.state::<Updates>();
    let Some(_working) = updates.work() else {
        return Err(UpdateError::Working);
    };
    let state = app.state::<AppState>();
    let _task = state.begin().map_err(|_| UpdateError::TaskRunning)?;
    install::ensure_nothing_waits()?;

    let (staged, manifest) = {
        let inner = updates.lock();
        (inner.staged.clone(), inner.manifest.clone())
    };
    let manifest = match manifest {
        Some(manifest) if manifest.build_id > current => manifest,
        _ => fetch_manifest()?,
    };
    if manifest.build_id <= current {
        return Err(UpdateError::Manifest {
            message: "there is no newer build".into(),
        });
    }
    // Verified again right before it runs, not only when it was downloaded.
    let installer = match staged {
        Some((id, path))
            if id == manifest.build_id
                && std::fs::read(&path)
                    .is_ok_and(|bytes| verify::verify_installer(&bytes, &manifest).is_ok()) =>
        {
            path
        }
        _ => download(app, &manifest)?,
    };
    notes::persist(
        current,
        manifest.build_id,
        &manifest.version,
        &manifest.releases,
    );
    let previous = status(app);
    set_status(
        app,
        &UpdateStatus {
            state: UpdateState::Installing,
            error: None,
            ..previous.clone()
        },
    );
    if let Err(error) = install::spawn(
        &updates_dir()?,
        &installer,
        &version_badge(&manifest.version),
    ) {
        set_status(
            app,
            &UpdateStatus {
                error: Some(error.clone()),
                ..previous
            },
        );
        return Err(error);
    }
    log::info!("update: closing to install build {}", manifest.build_id);
    app.exit(0);
    Ok(())
}

/// The notes of the update that just finished, if not seen yet.
pub fn whats_new() -> Option<WhatsNew> {
    notes::read(local_build_id()?)
}

pub fn dismiss_whats_new() -> Result<(), UpdateError> {
    notes::dismiss().map_err(|message| UpdateError::Local { message })
}

fn auto_check_enabled() -> bool {
    local_build_id().is_some() && !cfg!(debug_assertions)
}

/// How long the thread sleeps before the next round. The answer is the
/// whole interval exactly when it should check now; otherwise it waits
/// shorter and asks again. While the engine works, the check waits, and a
/// recent attempt (a manual check) counts as this round's.
fn next_wait(busy: bool, last_attempt_age: Option<Duration>) -> Duration {
    if busy {
        return DEFERRED_CHECK_RETRY;
    }
    match last_attempt_age {
        Some(age) if age < PERIODIC_CHECK_INTERVAL => {
            (PERIODIC_CHECK_INTERVAL - age).max(Duration::from_secs(1))
        }
        _ => PERIODIC_CHECK_INTERVAL,
    }
}

/// Checks 15 seconds after start, then once an hour, only in release builds
/// with a build id. A failed check (offline) is tried again next round.
pub fn start(app: &AppHandle) {
    if !auto_check_enabled() {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("update".into())
        .spawn(move || {
            if let (Ok(dir), Some(current)) = (updates_dir(), local_build_id()) {
                install::tidy(&dir, current);
            }
            let mut wait = STARTUP_CHECK_DELAY;
            loop {
                std::thread::sleep(wait);
                let busy = app.state::<AppState>().is_busy();
                let age = app
                    .state::<Updates>()
                    .lock()
                    .last_attempt
                    .map(|at| at.elapsed());
                wait = next_wait(busy, age);
                if wait != PERIODIC_CHECK_INTERVAL {
                    continue;
                }
                if let Err(error) = check_and_stage(&app) {
                    log::info!("update: the background check failed: {error}");
                }
            }
        });
    if let Err(error) = spawned {
        log::error!("update: the background thread could not start: {error}");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn the_background_check_waits_and_skips_recent_attempts() {
        let minutes = |m: u64| Duration::from_secs(m * 60);
        assert_eq!(next_wait(false, None), PERIODIC_CHECK_INTERVAL);
        assert_eq!(next_wait(false, Some(minutes(61))), PERIODIC_CHECK_INTERVAL);
        assert_eq!(next_wait(true, None), DEFERRED_CHECK_RETRY);
        assert_eq!(next_wait(false, Some(minutes(45))), minutes(15));
        let just_before = PERIODIC_CHECK_INTERVAL - Duration::from_millis(1);
        assert_ne!(next_wait(false, Some(just_before)), PERIODIC_CHECK_INTERVAL);
    }

    #[test]
    fn the_manifest_keeps_good_notes_and_needs_no_signature_to_parse() {
        let manifest: ReleaseManifest = serde_json::from_str(
            r#"{"version":"0.2.0","build_id":5,"url":"https://github.com/x","sha256":"",
                "size":1,"releases":[{"version":"0.2.0","build_id":5,"changes":[
                {"kind":"new","text":"ok"}]}, 42]}"#,
        )
        .unwrap();
        assert_eq!(manifest.releases.len(), 1);
        assert!(manifest.signature.is_empty());
    }

    #[test]
    fn the_badge_shows_the_step() {
        let current = env!("CARGO_PKG_VERSION");
        assert_eq!(version_badge(""), format!("v{current}"));
        assert_eq!(version_badge(current), format!("v{current}"));
        assert_eq!(
            version_badge("9.9.9"),
            format!("v{current} \u{2192} v9.9.9")
        );
    }
}
