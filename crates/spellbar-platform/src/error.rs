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
    #[error("Couldn't start {target} ({message})")]
    Launch {
        /// The application name, program or file that was launched.
        target: String,
        /// Why it failed.
        message: String,
    },
    /// A program Spellbar runs to do something for it, such as `xdg-open` for opening links
    /// and files on Linux, is not installed.
    #[error(
        "Spellbar needs {program} for this, and it isn't installed.{} ({detail})",
        install_hint(program)
    )]
    MissingProgram {
        /// The program, such as `xdg-open`.
        program: String,
        /// What the system said, for those who want to know.
        detail: String,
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
    /// The user has not granted a permission that the operation needs. Ask for it with the
    /// owning module's request function, or send the user to [`Permission::settings_url`].
    #[error("the {0} permission is not granted")]
    PermissionDenied(Permission),
    /// A window is no longer open.
    #[error("the window is no longer open")]
    WindowNotFound,
    /// An operating system API failed.
    #[error("{api} failed: {message}")]
    Os {
        /// The API or service that failed.
        api: &'static str,
        /// The error reported by the operating system.
        message: String,
    },
}

/// A privacy permission that the user grants to the app in the system settings.
///
/// Only macOS asks for these; on other platforms they count as granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Permission {
    /// Observing keyboard input meant for other applications (macOS: Input Monitoring).
    InputMonitoring,
    /// Controlling the computer, which includes sending synthetic input (macOS:
    /// Accessibility).
    Accessibility,
    /// Reading files in folders the system protects, such as other apps' data (macOS: Full
    /// Disk Access).
    FullDiskAccess,
    /// Reading the address book (macOS: Contacts).
    Contacts,
    /// Reading calendars and their events (macOS: Calendars, full access).
    Calendars,
}

impl Permission {
    /// The deep link that opens this permission's page in macOS System Settings.
    pub fn settings_url(self) -> &'static str {
        match self {
            Self::InputMonitoring => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
            }
            Self::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            Self::FullDiskAccess => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
            }
            Self::Contacts => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Contacts"
            }
            Self::Calendars => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars"
            }
        }
    }
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InputMonitoring => "Input Monitoring",
            Self::Accessibility => "Accessibility",
            Self::FullDiskAccess => "Full Disk Access",
            Self::Contacts => "Contacts",
            Self::Calendars => "Calendars",
        })
    }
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
    /// A helper program that could not be started: missing, or failing otherwise.
    #[cfg(target_os = "linux")]
    pub(crate) fn helper(program: &str, error: &std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::NotFound {
            Self::MissingProgram {
                program: program.to_owned(),
                detail: error.to_string(),
            }
        } else {
            Self::launch(program, error)
        }
    }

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

/// How to install a missing helper program, where one package is the usual answer.
fn install_hint(program: &str) -> &'static str {
    match program {
        "xdg-open" => " Install the xdg-utils package, then try again.",
        _ => "",
    }
}
