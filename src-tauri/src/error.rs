use std::error::Error as StdError;

/// Shell error: what failed (`context`) plus the underlying cause.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{context}: {source}")]
    Tauri {
        context: &'static str,
        #[source]
        source: tauri::Error,
    },
    /// The embedded catalogue breaks its own rules; nothing may run.
    #[error("the tweak catalogue is invalid: {errors}")]
    Catalog { errors: String },
}

impl AppError {
    /// Stable machine-readable code, sent to the UI with the message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Tauri { .. } => "tauri",
            Self::Catalog { .. } => "catalog",
        }
    }

    /// The full cause chain, for logs.
    pub fn chain(&self) -> String {
        let mut out = self.to_string();
        let mut cause = self.source().and_then(StdError::source);
        while let Some(inner) = cause {
            out.push_str(": ");
            out.push_str(&inner.to_string());
            cause = inner.source();
        }
        out
    }
}

/// Attaches a context to a fallible Tauri call.
pub trait Context<T> {
    fn context(self, context: &'static str) -> Result<T, AppError>;
}

impl<T> Context<T> for Result<T, tauri::Error> {
    fn context(self, context: &'static str) -> Result<T, AppError> {
        self.map_err(|source| AppError::Tauri { context, source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_is_part_of_the_message() {
        let error = Err::<(), _>(tauri::Error::WindowNotFound)
            .context("Opening the main window")
            .unwrap_err();
        assert_eq!(error.code(), "tauri");
        assert!(error.to_string().starts_with("Opening the main window: "));
        assert!(error.chain().starts_with(&error.to_string()));
    }
}

/// What a command returns when it fails. The engine's own errors keep
/// their shape, so the UI can tell them apart.
#[derive(Debug, Clone, serde::Serialize, specta::Type, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CommandError {
    #[error("{error}")]
    Scan {
        error: ossi_engine::profile::ScanError,
    },
    #[error("{error}")]
    Measure {
        error: ossi_engine::measure::MeasureError,
    },
    #[error("{error}")]
    Apply {
        error: ossi_engine::apply::ApplyError,
    },
    #[error("{error}")]
    Restart {
        error: ossi_engine::reboot::RestartError,
    },
    /// Plans and apply need a scan first.
    #[error("scan this PC first")]
    NoScan,
    /// Another scan, apply, undo or confirmation runs.
    #[error("another task is running")]
    TaskRunning,
    #[error("{error}")]
    Update { error: crate::update::UpdateError },
    /// The background thread stopped unexpectedly.
    #[error("{message}")]
    Internal { message: String },
}

impl From<ossi_engine::apply::ApplyError> for CommandError {
    fn from(error: ossi_engine::apply::ApplyError) -> Self {
        Self::Apply { error }
    }
}

impl From<ossi_engine::store::StoreError> for CommandError {
    fn from(store: ossi_engine::store::StoreError) -> Self {
        Self::Apply {
            error: ossi_engine::apply::ApplyError::Store { store },
        }
    }
}

impl From<crate::update::UpdateError> for CommandError {
    fn from(error: crate::update::UpdateError) -> Self {
        Self::Update { error }
    }
}

impl From<tauri::Error> for CommandError {
    fn from(error: tauri::Error) -> Self {
        Self::Internal {
            message: error.to_string(),
        }
    }
}
