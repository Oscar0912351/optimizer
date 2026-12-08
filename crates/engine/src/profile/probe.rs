//! `Probe<T>`: a field that is either known or unknown with a reason (02 §1).

use serde::{Deserialize, Serialize};

/// A value the scan read, or the reason it could not be read. Never a guess
/// and never a default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Probe<T> {
    Known(T),
    Unknown(UnknownReason),
}

/// Why a field is unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum UnknownReason {
    /// The source needs administrator rights and the process is not elevated.
    #[error("needs elevation")]
    NeedsElevation,
    /// The machine, its firmware or its Windows edition does not provide the value.
    #[error("not supported on this machine")]
    NotSupported,
    /// Windows has not recorded the value (yet), e.g. an empty event log or
    /// a boot whose event is written only once the machine has settled.
    #[error("not recorded by Windows")]
    NotRecorded,
    /// The value belongs to the signed-in user, and the process runs as
    /// another account (UAC approved with another administrator, 01 §5).
    #[error("the process runs as another user")]
    OtherUser,
    /// The user skipped the measurement (06 §4.1).
    #[error("skipped")]
    Skipped,
    /// The source failed. The text is for logs and support, not for decisions.
    #[error("{0}")]
    Failed(String),
}

impl<T> Probe<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            Probe::Known(value) => Some(value),
            Probe::Unknown(_) => None,
        }
    }

    pub fn is_known(&self) -> bool {
        matches!(self, Probe::Known(_))
    }
}

pub(crate) type ProbeResult<T> = Result<T, UnknownReason>;

/// Turns a probe result into a profile field and logs why it is unknown.
pub(crate) fn probe<T>(field: &str, result: ProbeResult<T>) -> Probe<T> {
    probe_in("scan", field, result)
}

/// As `probe`, for another part of the engine (`area` prefixes the log line).
pub(crate) fn probe_in<T>(area: &str, field: &str, result: ProbeResult<T>) -> Probe<T> {
    match result {
        Ok(value) => Probe::Known(value),
        Err(reason) => {
            match &reason {
                UnknownReason::Failed(message) => {
                    log::warn!("{area}: {field} is unknown: {message}");
                }
                other => log::info!("{area}: {field} is unknown: {other}"),
            }
            Probe::Unknown(reason)
        }
    }
}

pub(crate) fn failed(context: &str) -> UnknownReason {
    UnknownReason::Failed(context.to_owned())
}

impl From<windows::core::Error> for UnknownReason {
    fn from(error: windows::core::Error) -> Self {
        crate::sys::reason(error.code(), &error.message())
    }
}
