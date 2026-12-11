//! File manager integration.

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

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn reveal_impl(path: &Path) -> Result<()> {
    sys::reveal(path)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn reveal_impl(_path: &Path) -> Result<()> {
    Err(Error::unsupported("revealing files on this platform"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_rejects_missing_paths() {
        let err = reveal(Path::new("/nonexistent/glinto/file")).expect_err("must fail");
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }
}
