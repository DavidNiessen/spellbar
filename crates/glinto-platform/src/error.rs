use std::io;
use std::path::PathBuf;

/// Errors returned by platform services.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The operation is not available on this platform or for this kind of item.
    #[error("not supported: {0}")]
    Unsupported(String),
    /// A file or directory could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path that was accessed.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// A file exists but its contents could not be understood.
    #[error("invalid file {}: {message}", path.display())]
    Parse {
        /// The file that failed to parse.
        path: PathBuf,
        /// What was wrong with it.
        message: String,
    },
    /// An application or helper program could not be started.
    #[error("failed to launch {target}: {message}")]
    Launch {
        /// The application name, program or file that was launched.
        target: String,
        /// Why it failed.
        message: String,
    },
    /// An image could not be decoded, rendered or encoded.
    #[error("icon error: {0}")]
    Icon(String),
    /// The file system watcher failed.
    #[error("file watcher error: {0}")]
    Watch(#[from] notify::Error),
    /// A URL is malformed or not absolute.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    /// An operating system API failed.
    #[error("{api} failed: {message}")]
    Os {
        /// The API or service that failed.
        api: &'static str,
        /// The error reported by the operating system.
        message: String,
    },
}

/// Result type used throughout this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub(crate) fn unsupported(what: impl Into<String>) -> Self {
        Self::Unsupported(what.into())
    }

    #[allow(
        clippy::needless_pass_by_value,
        reason = "accepts errors and strings alike"
    )]
    pub(crate) fn launch(target: impl Into<String>, message: impl ToString) -> Self {
        Self::Launch {
            target: target.into(),
            message: message.to_string(),
        }
    }

    #[allow(
        clippy::needless_pass_by_value,
        reason = "accepts errors and strings alike"
    )]
    pub(crate) fn os(api: &'static str, message: impl ToString) -> Self {
        Self::Os {
            api,
            message: message.to_string(),
        }
    }
}
