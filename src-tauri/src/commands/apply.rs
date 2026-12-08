use ossi_engine::apply::{self, ApplyUpdate, History, RunReport, UndoReport};
use ossi_engine::ops::{SystemOps, WindowsRestorePoints};
use ossi_engine::planner::PlanKind;
use ossi_engine::reboot;
use ossi_engine::run::{Run, RunState};
use ossi_engine::scan;
use ossi_engine::store::Store;
use ossi_engine::ComScope;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use super::reboot::reopener;
use super::{blocking, logged};
use crate::error::CommandError;
use crate::events::{ApplyProgressEvent, ApplyStartedEvent, MeasureProgressEvent};
use crate::state::AppState;

/// Applies a plan from the latest scan (05). `excluded` are tweak ids, or
/// `<tweak>/<entry>` for one startup app; the UI never sends an operation.
/// Progress goes to `apply://progress`. A run that waits for a restart gets
/// the one-time task (B31); `set_reopen_after_restart` turns it off.
#[tauri::command]
#[specta::specta]
pub async fn apply(
    app: AppHandle,
    kind: PlanKind,
    excluded: Vec<String>,
) -> Result<Run, CommandError> {
    let result = blocking(app, move |app, state| {
        let _task = state.begin_apply()?;
        let scan = state.scan().ok_or(CommandError::NoScan)?;
        let _com = ComScope::enter();
        let store = Store::system()?;
        let cancel = state.apply_cancel();
        let mut sys = SystemOps::new(&scan.profile);
        let run = apply::apply(
            &store,
            &state.catalog,
            &mut sys,
            &mut WindowsRestorePoints,
            &scan,
            kind,
            &excluded,
            &cancel,
            |update| {
                let sent = match update {
                    ApplyUpdate::Started(run) => ApplyStartedEvent(run.clone()).emit(app),
                    ApplyUpdate::Progress(progress) => {
                        ApplyProgressEvent(progress.clone()).emit(app)
                    }
                };
                if let Err(error) = sent {
                    log::warn!("apply: progress could not be sent: {error}");
                }
            },
        )?;
        log::info!("apply: run {} is {:?}", run.id, run.state);
        let run = match state.take_before() {
            Some(before) => apply::record_measurement(&store, &run.id, before)?,
            None => run,
        };
        if run.state == RunState::PendingReboot {
            let reopen = reboot::set_reopen(&store, &mut reopener(), &run.id, true)?;
            log::info!("apply: after the restart: {:?}", reopen.state);
            return Ok(store.run(&run.id)?.unwrap_or(run));
        }
        Ok(run)
    })
    .await;
    logged("apply", result)
}

/// Stops after the change that is being written (05 §7.4).
#[tauri::command]
#[specta::specta]
pub fn cancel_apply(state: State<'_, AppState>) {
    state.cancel_apply();
}

/// Undoes a run, or only some of its tweaks (05 §10). `force` is "Restore
/// original anyway" for one tweak changed by something else.
#[tauri::command]
#[specta::specta]
pub async fn undo(
    app: AppHandle,
    run: String,
    only: Option<Vec<String>>,
    force: bool,
) -> Result<UndoReport, CommandError> {
    let result = blocking(app, move |_, state| {
        let _task = state.begin_apply()?;
        undo_with(state, |store, catalog, sys| {
            apply::undo(store, catalog, sys, &run, only.as_deref(), force)
        })
    })
    .await;
    logged("undo", result)
}

/// Everything the app owns, newest run first (05 §10.1).
#[tauri::command]
#[specta::specta]
pub async fn undo_all(app: AppHandle) -> Result<UndoReport, CommandError> {
    let result = blocking(app, |_, state| {
        let _task = state.begin_apply()?;
        undo_with(state, |store, catalog, sys| {
            apply::undo_all(store, catalog, sys)
        })
    })
    .await;
    logged("undo_all", result)
}

/// Undo reads the system now, so it scans first, like `ossi-opt undo`.
fn undo_with(
    state: &AppState,
    undo: impl FnOnce(
        &Store,
        &ossi_engine::catalog::Catalog,
        &mut SystemOps,
    ) -> Result<UndoReport, ossi_engine::apply::ApplyError>,
) -> Result<UndoReport, CommandError> {
    let _com = ComScope::enter();
    let scan = scan::scan(&state.catalog, |_| {}).map_err(|error| CommandError::Scan { error })?;
    let store = Store::system()?;
    let mut sys = SystemOps::new(&scan.profile);
    let report = undo(&store, &state.catalog, &mut sys)?;
    reboot::tidy(&store, &mut reopener())?;
    state.set_scan(scan);
    Ok(report)
}

/// Every run, newest first, and what each still owns (07 §5.8).
#[tauri::command]
#[specta::specta]
pub async fn history(app: AppHandle) -> Result<History, CommandError> {
    let result = blocking(app, |_, state| match Store::existing()? {
        Some(store) => Ok(apply::overview(&store, &state.catalog)?),
        None => Ok(History {
            runs: Vec::new(),
            owned: Default::default(),
        }),
    })
    .await;
    logged("history", result)
}

/// One run, as stored.
#[tauri::command]
#[specta::specta]
pub async fn run(app: AppHandle, id: String) -> Result<Option<Run>, CommandError> {
    let result = blocking(app, move |_, _| match Store::existing()? {
        Some(store) => Ok(store.run(&id)?),
        None => Ok(None),
    })
    .await;
    logged("run", result)
}

/// A run with its comparison and what the app still owns (07 §5.7).
#[tauri::command]
#[specta::specta]
pub async fn report(app: AppHandle, run: String) -> Result<Option<RunReport>, CommandError> {
    let result = blocking(app, move |_, state| match Store::existing()? {
        Some(store) => Ok(apply::report(&store, &state.catalog, &run)?),
        None => Ok(None),
    })
    .await;
    logged("report", result)
}

/// The after measurement of a finished run (06 §4.2, §4.3): waits first,
/// then measures for 30 seconds with progress on `measure://progress`.
/// `cancel_measure` skips it ("View report without waiting"). Does nothing
/// when the run has no before measurement or is measured already.
#[tauri::command]
#[specta::specta]
pub async fn measure_after(app: AppHandle, run: String) -> Result<Option<RunReport>, CommandError> {
    let result = blocking(app, move |app, state| {
        let _task = state.begin()?;
        let store = Store::system()?;
        let cancel = state.measure_cancel();
        apply::measure_after(&store, &run, &cancel, |progress| {
            if let Err(error) = MeasureProgressEvent(progress).emit(app) {
                log::warn!("measure_after: progress could not be sent: {error}");
            }
        })?;
        Ok(apply::report(&store, &state.catalog, &run)?)
    })
    .await;
    logged("measure_after", result)
}
