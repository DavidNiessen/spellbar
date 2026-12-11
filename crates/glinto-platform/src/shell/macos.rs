use std::path::Path;

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};

use crate::{Error, Result};

/// Selects the item in a Finder window and brings Finder to the front.
pub(super) fn reveal(path: &Path) -> Result<()> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| Error::os("NSURL", format!("invalid path {}", path.display())))?;
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        Ok(())
    })
}

/// Opens a URL with the application registered for its scheme.
pub(super) fn open_url(url: &str) -> Result<()> {
    autoreleasepool(|_| {
        let ns_url = NSURL::URLWithString(&NSString::from_str(url))
            .ok_or_else(|| Error::InvalidUrl(url.to_owned()))?;
        open(&ns_url, url)
    })
}

/// Opens a file or folder with its default application.
pub(super) fn open_path(path: &Path) -> Result<()> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| Error::os("NSURL", format!("invalid path {}", path.display())))?;
        open(&url, &path.display().to_string())
    })
}

fn open(url: &NSURL, target: &str) -> Result<()> {
    if NSWorkspace::sharedWorkspace().openURL(url) {
        Ok(())
    } else {
        Err(Error::launch(target, "no application can open it"))
    }
}
