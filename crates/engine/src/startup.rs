//! The start-up check (07 §5.1): what the app may do when it opens. Runs
//! before anything else, so an interrupted run is cleaned up first (05 §7.4).

use serde::{Deserialize, Serialize};

use crate::apply::{self, ApplyError};
use crate::catalog::Catalog;
use crate::ops::{SystemOps, WindowsRestorePoints};
use crate::profile::{self, support, OsInfo, ScanError, UnknownReason, Unsupported};
use crate::reboot;
use crate::run::{Run, RunState, RunSummary};
use crate::scan;
use crate::store::{Store, StoreError};
use crate::sys::token;
use crate::sys::wmi::ComScope;

/// Where the app starts. Every state but `Ready` is a screen of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Startup {
    /// The Windows version itself could not be read.
    VersionUnknown { reason: UnknownReason },
    /// Not Windows 11 24H2 x64 workstation (02 §2).
    Unsupported {
        os: OsInfo,
        reasons: Vec<Unsupported>,
    },
    /// The process is not elevated (01 §5).
    NotElevated { os: OsInfo },
    /// The data folder cannot be trusted or read (05 §11).
    DataFolder { error: StoreError },
    /// Another apply or undo holds the lock, perhaps `ossi-opt` (05 §3).
    Busy,
    /// Cleaning up an interrupted run, or reading which run waits, failed;
    /// nothing else may run. The message is the engine's own error text.
    RecoveryFailed { message: String },
    /// Interrupted runs were cleaned up (05 §7.4), newest first.
    Recovered { os: OsInfo, runs: Vec<RunSummary> },
    /// A run still waits for a restart, a sign-out or Windows (05 §3, §8.3).
    Waiting { os: OsInfo, run: Box<Run> },
    Ready {
        os: OsInfo,
        last: Option<RunSummary>,
    },
}

/// Runs the check. Writes only when an interrupted run must be cleaned up.
pub fn check(catalog: &Catalog) -> Startup {
    let os = match profile::read_os() {
        Ok(os) => os,
        Err(reason) => return Startup::VersionUnknown { reason },
    };
    if let Err(reasons) = support::check(&os) {
        return Startup::Unsupported { os, reasons };
    }
    if !token::is_elevated() {
        return Startup::NotElevated { os };
    }
    let store = match Store::system() {
        Ok(store) => store,
        Err(error) => return Startup::DataFolder { error },
    };
    match store.lock() {
        Ok(lock) => drop(lock),
        Err(StoreError::Busy) => return Startup::Busy,
        Err(error) => return Startup::DataFolder { error },
    }
    let runs = match store.runs() {
        Ok(runs) => runs,
        Err(error) => return Startup::DataFolder { error },
    };
    if runs.iter().any(|run| run.state == RunState::Applying) {
        return match recover(&store, catalog) {
            Ok(runs) => Startup::Recovered { os, runs },
            Err(Failure::Apply(ApplyError::Store {
                store: StoreError::Busy,
            })) => Startup::Busy,
            Err(error) => Startup::RecoveryFailed {
                message: error.to_string(),
            },
        };
    }
    match reboot::waiting(&store) {
        Ok(Some(run)) => {
            return Startup::Waiting {
                os,
                run: Box::new(run),
            }
        }
        Ok(None) => {}
        Err(error) => {
            return Startup::RecoveryFailed {
                message: error.to_string(),
            }
        }
    }
    let last = runs.last().map(Run::summary);
    Startup::Ready { os, last }
}

/// 05 §7.4: the operations need the profile (the user's hive, devices), so
/// this scans first. Returns the closed runs, newest first.
fn recover(store: &Store, catalog: &Catalog) -> Result<Vec<RunSummary>, Failure> {
    let _com = ComScope::enter();
    let result = scan::scan(catalog, |_| {}).map_err(Failure::Scan)?;
    let mut sys = SystemOps::new(&result.profile);
    let closed = apply::recover(store, catalog, &mut sys, &mut WindowsRestorePoints)
        .map_err(Failure::Apply)?;
    let mut runs = Vec::new();
    for id in closed.iter().rev() {
        let run = store
            .run(id)
            .map_err(|store| Failure::Apply(ApplyError::Store { store }))?;
        if let Some(run) = run {
            runs.push(run.summary());
        }
    }
    Ok(runs)
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("the scan before cleaning up failed: {0}")]
    Scan(ScanError),
    #[error("{0}")]
    Apply(ApplyError),
}
