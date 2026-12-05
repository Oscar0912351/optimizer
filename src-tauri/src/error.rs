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
}

impl AppError {
    /// Stable machine-readable code, sent to the UI with the message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Tauri { .. } => "tauri",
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
