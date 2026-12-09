use ossi_engine::measure::{self, Measurement, Phase};
use tauri::{AppHandle, State};
use tauri_specta::Event;

use super::{blocking, logged};
use crate::error::CommandError;
use crate::events::MeasureProgressEvent;
use crate::state::AppState;

/// Measures for 30 seconds (06 §4.1) with progress once a second on
/// `measure://progress`. A before measurement is kept and stored in the
/// run when it is applied. `cancel_measure` stops it ("Skip measurement").
#[tauri::command]
#[specta::specta]
pub async fn measure(app: AppHandle, phase: Phase) -> Result<Measurement, CommandError> {
    let result = blocking(app, move |app, state| {
        let _measuring = state.measuring();
        let cancel = state.measure_cancel();
        let measurement = measure::measure(phase, None, &cancel, |progress| {
            if let Err(error) = MeasureProgressEvent(progress).emit(app) {
                log::warn!("measure: progress could not be sent: {error}");
            }
        })
        .map_err(|error| CommandError::Measure { error })?;
        if phase == Phase::Before {
            state.set_before(Some(measurement.clone()));
        }
        Ok(measurement)
    })
    .await;
    logged("measure", result)
}

#[tauri::command]
#[specta::specta]
pub fn cancel_measure(state: State<'_, AppState>) {
    state.cancel_measure();
}
