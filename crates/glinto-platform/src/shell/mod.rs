//! Handing things to the desktop: opening URLs and files with their default application,
//! and revealing files in the file manager.

use std::path::Path;

use crate::{Error, Result};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(windows)]
use win as sys;

/// Opens the file manager at the folder containing `path`, with the item selected.
///
/// - macOS: Finder via `NSWorkspace activateFileViewerSelectingURLs:`.
/// - Windows: Explorer via `SHOpenFolderAndSelectItems`, falling back to `explorer /select,`.
/// - Linux: the `org.freedesktop.FileManager1.ShowItems` D-Bus method, which most file
///   managers implement, falling back to opening the parent folder with `xdg-open`.
pub fn reveal(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::io(path, std::io::ErrorKind::NotFound.into()));
    }
    let path = std::path::absolute(path).map_err(|err| Error::io(path, err))?;
    reveal_impl(&path)
}

/// The longest URL [`open_url`] accepts. Browsers handle more, but nothing a launcher opens
/// legitimately comes close, and some platform APIs fail silently on very long input.
pub const MAX_URL_LEN: usize = 32 * 1024;

/// Opens a URL with the application registered for its scheme: web pages in the default
/// browser, `mailto:` in the mail app, custom schemes in the app that claims them.
///
/// The URL must be absolute (`scheme:rest`) and already percent-encoded: no spaces or control
/// characters. Schemes have at least two characters, so a Windows path such as `C:\x` is
/// rejected instead of being opened as a file.
///
/// - macOS: `NSWorkspace openURL:`.
/// - Windows: `ShellExecuteExW` with the `open` verb.
/// - Linux: `xdg-open`.
pub fn open_url(url: &str) -> Result<()> {
    let url = validate_url(url)?;
    open_url_impl(url)
}

/// Opens a file or folder with its default application (folders in the file manager).
pub fn open_path(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::io(path, std::io::ErrorKind::NotFound.into()));
    }
    let path = std::path::absolute(path).map_err(|err| Error::io(path, err))?;
    open_path_impl(&path)
}

/// Opens a text file for editing, never running it, which [`open_path`] may do with
/// scripts and batch files.
///
/// - macOS: the default text editor (`open -t`).
/// - Windows: the file type's `edit` verb, which opens scripts in an editor, else Notepad.
/// - Linux: `xdg-open`; desktops open scripts in the text editor that handles their type.
pub fn edit_file(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(Error::io(path, std::io::ErrorKind::NotFound.into()));
    }
    let path = std::path::absolute(path).map_err(|err| Error::io(path, err))?;
    edit_file_impl(&path)
}

/// Checks that `url` is an absolute, percent-encoded URL and returns it trimmed.
pub fn validate_url(url: &str) -> Result<&str> {
    let url = url.trim();
    let invalid = |why: &str| Err(Error::InvalidUrl(format!("{why}: {url:?}")));
    if url.len() > MAX_URL_LEN {
        return Err(Error::InvalidUrl(format!(
            "longer than {MAX_URL_LEN} bytes"
        )));
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return invalid("no scheme");
    };
    let mut chars = scheme.chars();
    let starts_with_letter = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    if !starts_with_letter
        || scheme.len() < 2
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return invalid("no valid scheme");
    }
    if rest.is_empty() {
        return invalid("nothing after the scheme");
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return invalid("spaces and control characters must be percent-encoded");
    }
    Ok(url)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn reveal_impl(path: &Path) -> Result<()> {
    sys::reveal(path)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn open_url_impl(url: &str) -> Result<()> {
    sys::open_url(url)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn open_path_impl(path: &Path) -> Result<()> {
    sys::open_path(path)
}

#[cfg(target_os = "linux")]
fn edit_file_impl(path: &Path) -> Result<()> {
    sys::open_path(path)
}

#[cfg(any(target_os = "macos", windows))]
fn edit_file_impl(path: &Path) -> Result<()> {
    sys::edit_file(path)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn edit_file_impl(_path: &Path) -> Result<()> {
    Err(Error::unsupported("editing files on this platform"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn reveal_impl(_path: &Path) -> Result<()> {
    Err(Error::unsupported("revealing files on this platform"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_url_impl(_url: &str) -> Result<()> {
    Err(Error::unsupported("opening URLs on this platform"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_path_impl(_path: &Path) -> Result<()> {
    Err(Error::unsupported("opening files on this platform"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_rejects_missing_paths() {
        let err = reveal(Path::new("/nonexistent/glinto/file")).expect_err("must fail");
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }

    #[test]
    fn edit_file_rejects_missing_files_and_folders() {
        let err = edit_file(Path::new("/nonexistent/glinto/file")).expect_err("must fail");
        assert!(matches!(err, Error::Io { .. }), "{err}");
        let dir = std::env::temp_dir();
        assert!(edit_file(&dir).is_err());
    }

    #[test]
    fn open_path_rejects_missing_paths() {
        let err = open_path(Path::new("/nonexistent/glinto/file")).expect_err("must fail");
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }

    #[test]
    fn accepts_absolute_urls() {
        for url in [
            "https://example.com/a?b=c#d",
            "  http://localhost:8080/  ",
            "mailto:someone@example.com",
            "x-custom+app.v2:open?id=1",
            "file:///tmp/a%20b",
        ] {
            assert_eq!(validate_url(url).expect(url), url.trim());
        }
    }

    #[test]
    fn rejects_what_is_not_an_absolute_url() {
        for url in [
            "",
            "example.com",
            "C:\\Windows\\notepad.exe",
            "1http://x",
            "ht tp://x",
            "https:",
            "https://example.com/a b",
            "https://example.com/\nx",
            "-https://x",
        ] {
            let err = validate_url(url).expect_err(url);
            assert!(matches!(err, Error::InvalidUrl(_)), "{url}: {err}");
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
        assert!(validate_url(&long).is_err());
    }
}
