use std::path::Path;

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSURL};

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
