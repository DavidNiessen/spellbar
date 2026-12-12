//! The operating system's dictionary (DICT-1).
//!
//! macOS has one: Dictionary Services answer with the definition from the dictionaries the
//! user enabled in the Dictionary app. Windows and Linux have no system dictionary, so
//! [`define`] reports [`Error::Unsupported`] there and Spellbar uses its downloadable
//! dictionary instead.

#[cfg(target_os = "macos")]
mod macos;

#[allow(unused_imports, reason = "only macOS answers without it")]
use crate::{Error, Result};

/// Whether this system has a dictionary of its own.
pub fn is_available() -> bool {
    cfg!(target_os = "macos")
}

/// The system dictionary's definition of `word`, as plain text; `None` when it has none.
///
/// # Errors
///
/// [`Error::Unsupported`] on systems without a dictionary.
pub fn define(word: &str) -> Result<Option<String>> {
    #[cfg(target_os = "macos")]
    return Ok(macos::define(word));
    #[cfg(not(target_os = "macos"))]
    {
        let _ = word;
        Err(Error::unsupported("a system dictionary"))
    }
}
