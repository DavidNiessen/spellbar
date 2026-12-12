//! Errors returned to the UI.

use serde::Serialize;

/// An error a command returns to the UI. Serialised as `{ kind, message }` so the UI can
/// choose how to present it and always has a human-readable message.
#[derive(Debug, thiserror::Error, Serialize, specta::Type)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum CommandError {
    /// The item or action no longer exists, for example after an app was uninstalled.
    #[error("{0}")]
    NotFound(String),
    /// The operation isn't available on this platform or for this item.
    #[error("{0}")]
    Unsupported(String),
    /// An argument value is missing or not allowed; the message says which and why.
    #[error("{0}")]
    InvalidArgument(String),
    /// Anything else.
    #[error("{0}")]
    Failed(String),
}

impl From<spellbar_core::ActionError> for CommandError {
    fn from(error: spellbar_core::ActionError) -> Self {
        use spellbar_core::ActionError;
        match error {
            ActionError::ItemNotFound(_) | ActionError::ViewNotFound(_) => {
                Self::NotFound(error.to_string())
            }
            ActionError::Unsupported { .. } => Self::Unsupported(error.to_string()),
            ActionError::InvalidArgument { .. } => Self::InvalidArgument(error.to_string()),
            _ => Self::Failed(error.to_string()),
        }
    }
}
