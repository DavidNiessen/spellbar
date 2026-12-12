//! macOS: `DCSCopyTextDefinition` from Dictionary Services.

use std::ptr::NonNull;

use objc2_core_foundation::{CFRange, CFRetained, CFString};

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    /// Looks up `text` in the user's dictionaries; `dictionary` null for all of them. Returns
    /// a string the caller owns, or null.
    fn DCSCopyTextDefinition(
        dictionary: *const std::ffi::c_void,
        text: &CFString,
        range: CFRange,
    ) -> *mut CFString;
}

pub(super) fn define(word: &str) -> Option<String> {
    let text = CFString::from_str(word);
    let length = isize::try_from(word.encode_utf16().count()).ok()?;
    // SAFETY: `text` lives through the call, the range covers it, and a null dictionary means
    // every active one.
    let definition = unsafe {
        DCSCopyTextDefinition(
            std::ptr::null(),
            &text,
            CFRange {
                location: 0,
                length,
            },
        )
    };
    let definition = NonNull::new(definition)?;
    // SAFETY: a "copy" function returns a string the caller owns.
    let definition = unsafe { CFRetained::from_raw(definition) };
    Some(definition.to_string())
}
