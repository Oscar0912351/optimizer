//! Restarting into the new build (08 §7.2): a detached PowerShell chain waits
//! for the app to close, runs the verified installer silently (`/S`) and
//! starts the app again, while a small window shows how far it is. The app
//! is elevated, so the chain is too, and no extra UAC prompt appears.
//!
//! Every file the chain runs lies in `%ProgramData%\OSSI Optimizer\updates`,
//! which only SYSTEM and Administrators can write (05 §11). A file in a
//! folder the user can write could be swapped before the elevated chain runs.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ossi_engine::reboot;
use ossi_engine::run::RunState;
use ossi_engine::store::{Store, StoreError};

use super::UpdateError;

const RUNNER: &str = include_str!("runner.ps1");
const SPLASH: &str = include_str!("splash.ps1");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Run folders older than this are left over from an update that finished.
const STALE_RUN: Duration = Duration::from_secs(24 * 60 * 60);

fn local(error: impl std::fmt::Display) -> UpdateError {
    UpdateError::Local {
        message: error.to_string(),
    }
}

/// Never in the middle of something (08 §7.2): no apply or undo holds the
/// lock, no run was interrupted, and no run waits for a restart, a sign-out
/// or Windows. The confirmation after a restart thus runs with the build
/// that wrote the changes.
pub fn ensure_nothing_waits() -> Result<(), UpdateError> {
    let Some(store) = Store::existing().map_err(local)? else {
        return Ok(());
    };
    let lock = store.lock().map_err(|error| match error {
        StoreError::Busy => UpdateError::TaskRunning,
        error => local(error),
    })?;
    let runs = store.runs().map_err(local)?;
    let interrupted = runs.iter().any(|run| run.state == RunState::Applying);
    let waiting = reboot::waiting(&store).map_err(local)?.is_some();
    drop(lock);
    if interrupted || waiting {
        return Err(UpdateError::RunWaiting);
    }
    Ok(())
}

fn ps_quote(value: &str) -> String {
    value.replace('\'', "''")
}

fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Where the installer puts the app (`installMode: perMachine`, 08 §6.1).
fn installed_exe(current: &Path) -> Option<PathBuf> {
    let program_files =
        std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))?;
    Some(
        PathBuf::from(program_files)
            .join("OSSI Optimizer")
            .join(current.file_name()?),
    )
}

/// Removes run folders and installers no longer needed: older builds than
/// `current`, and run folders from a finished update.
pub fn tidy(dir: &Path, current: i64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let old_installer = name
            .strip_prefix("ossi-optimizer-update-")
            .and_then(|rest| rest.split('.').next())
            .and_then(|id| id.parse::<i64>().ok())
            .is_some_and(|id| id <= current);
        let stale_run = name.starts_with("run-")
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age > STALE_RUN);
        let result = if old_installer {
            fs::remove_file(&path)
        } else if stale_run {
            fs::remove_dir_all(&path)
        } else {
            continue;
        };
        if let Err(error) = result {
            log::warn!("update: {} could not be removed: {error}", path.display());
        }
    }
}

fn write_new(path: &Path, text: &str) -> Result<(), UpdateError> {
    use std::io::Write;
    // UTF-8 with a BOM, so Windows PowerShell 5.1 reads every character.
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| local(format!("{} could not be written: {e}", path.display())))?;
    file.write_all(format!("\u{feff}{text}").as_bytes())
        .map_err(|e| local(format!("{} could not be written: {e}", path.display())))
}

fn script(path: &Path) -> Command {
    let mut command = Command::new(powershell());
    command
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// Starts the chain. The app must exit right after; the runner waits for
/// this process to end before the installer runs.
pub fn spawn(updates_dir: &Path, installer: &Path, badge: &str) -> Result<(), UpdateError> {
    let current = std::env::current_exe().map_err(|e| local(format!("the app's path: {e}")))?;
    let installed = installed_exe(&current).unwrap_or_else(|| current.clone());
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let run_dir = updates_dir.join(format!("run-{stamp}-{}", std::process::id()));
    fs::create_dir(&run_dir).map_err(|e| local(format!("{}: {e}", run_dir.display())))?;
    let result = (|| {
        let stage = run_dir.join("stage.txt");
        let splash = run_dir.join("splash.ps1");
        let runner = run_dir.join("run.ps1");
        // The stage exists before the window starts, so its first read is "closing".
        fs::write(&stage, "closing").map_err(|e| local(format!("{}: {e}", stage.display())))?;
        let quoted = |p: &Path| ps_quote(&p.display().to_string());
        write_new(
            &splash,
            &SPLASH
                .replace("__STAGE_FILE__", &quoted(&stage))
                .replace("__VERSION_BADGE__", &ps_quote(badge)),
        )?;
        write_new(
            &runner,
            &RUNNER
                .replace("__APP_PID__", &std::process::id().to_string())
                .replace("__INSTALLER__", &quoted(installer))
                .replace("__CURRENT__", &quoted(&current))
                .replace("__INSTALLED__", &quoted(&installed))
                .replace("__STAGE_FILE__", &quoted(&stage))
                .replace("__RUN_DIR__", &quoted(&run_dir)),
        )?;
        log::info!(
            "update: installing {} silently, then starting {}",
            installer.display(),
            installed.display()
        );
        // The window starts first, so it is up while the app closes. Without
        // it the update still runs.
        let mut window = match script(&splash).spawn() {
            Ok(child) => Some(child),
            Err(error) => {
                log::warn!("update: the progress window could not start: {error}");
                None
            }
        };
        if let Err(error) = script(&runner).spawn() {
            if let Some(child) = window.as_mut() {
                let _ = child.kill();
            }
            return Err(local(format!("the installer could not start: {error}")));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&run_dir);
    }
    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn quotes_are_doubled_for_powershell() {
        assert_eq!(ps_quote(r"C:\it's\here"), r"C:\it''s\here");
    }

    #[test]
    fn every_placeholder_is_known() {
        for (script, names) in [
            (
                RUNNER,
                &[
                    "__APP_PID__",
                    "__INSTALLER__",
                    "__CURRENT__",
                    "__INSTALLED__",
                    "__STAGE_FILE__",
                    "__RUN_DIR__",
                ][..],
            ),
            (SPLASH, &["__STAGE_FILE__", "__VERSION_BADGE__"][..]),
        ] {
            let mut rest = script.to_owned();
            for name in names {
                assert!(rest.contains(name), "{name}");
                rest = rest.replace(name, "");
            }
            assert!(!rest.contains("__"), "an unknown placeholder is left");
        }
    }

    #[test]
    fn tidy_removes_older_builds_only() {
        let dir = std::env::temp_dir().join(format!("ossi-update-tidy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "ossi-optimizer-update-10.exe",
            "ossi-optimizer-update-20.exe",
            "ossi-optimizer-update-30.download",
            "other.exe",
        ] {
            fs::write(dir.join(name), b"x").unwrap();
        }
        fs::create_dir(dir.join("run-1-2")).unwrap();
        tidy(&dir, 20);
        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            ["ossi-optimizer-update-30.download", "other.exe", "run-1-2"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
