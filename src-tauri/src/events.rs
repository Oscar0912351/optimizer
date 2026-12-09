//! Events to the UI (01 §6). Names are fixed with `event_name`.

use ossi_engine::apply::ApplyProgress;
use ossi_engine::measure::MeasureProgress;
use ossi_engine::profile::ScanProgress;
use ossi_engine::run::Run;
use serde::Serialize;
use specta::Type;
use tauri_specta::Event;

#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "scan://progress")]
pub struct ScanProgressEvent(pub ScanProgress);

/// Once a second while a measurement runs (06 §4.1).
#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "measure://progress")]
pub struct MeasureProgressEvent(pub MeasureProgress);

/// The run with every item, in the order it is applied, before the restore
/// point (07 §5.5).
#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "apply://started")]
pub struct ApplyStartedEvent(pub Run);

#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "apply://progress")]
pub struct ApplyProgressEvent(pub ApplyProgress);

/// A second start passed a run id, for example from the one-time task
/// (08 §6.1). The UI runs the start-up check again.
#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "app://resume")]
pub struct ResumeEvent {
    pub run: String,
}

/// The account changed, with a calm notice to show once (08 §3.7, 07 §5.9).
#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "account://changed")]
pub struct AccountChangedEvent {
    pub status: crate::account::AccountStatus,
    pub notice: Option<crate::account::AccountNotice>,
}

/// The update status changed (08 §7.2).
#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "update://status")]
pub struct UpdateStatusEvent(pub crate::update::UpdateStatus);

/// While an update downloads.
#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "update://progress")]
pub struct UpdateProgressEvent(pub crate::update::UpdateProgress);

/// The window was asked to close while an apply runs (05 §7.4).
#[derive(Debug, Clone, Serialize, Type, Event)]
#[tauri_specta(event_name = "app://close-requested")]
pub struct CloseRequestedEvent;
