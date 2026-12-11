//! macOS: the focused element's `AXSelectedText`, asked through the system-wide
//! accessibility element, with the copy shortcut as the fallback.

use std::ptr::NonNull;

use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement};
use objc2_core_foundation::{CFRetained, CFString, CFType};

use super::{Fallback, copy_fallback};
use crate::{Error, Permission, Result};

/// How long an application gets to answer an accessibility request before it counts as not
/// answering, in seconds. The system default is six seconds.
const MESSAGING_TIMEOUT: f32 = 1.0;

/// What the accessibility layer says about the selection.
enum Answer {
    /// The focused element exposes its selection: this text, or nothing selected.
    Selection(Option<String>),
    /// No focused element, or one that does not expose a selection.
    Unknown,
}

pub(super) fn selected_text(fallback: Fallback) -> Result<Option<String>> {
    // SAFETY: takes no arguments.
    if !unsafe { AXIsProcessTrusted() } {
        return Err(Error::PermissionDenied(Permission::Accessibility));
    }
    match accessibility_selection()? {
        Answer::Selection(text) => Ok(text),
        Answer::Unknown => match fallback {
            Fallback::Never => Ok(None),
            Fallback::CopyShortcut => copy_fallback(),
        },
    }
}

fn accessibility_selection() -> Result<Answer> {
    // SAFETY: creating the system-wide element has no preconditions.
    let system = unsafe { AXUIElement::new_system_wide() };
    // On the system-wide element this sets the timeout for every element of this process.
    // SAFETY: a plain setter on a valid element.
    let _ = unsafe { system.set_messaging_timeout(MESSAGING_TIMEOUT) };
    let focused = match attribute(&system, "AXFocusedUIElement") {
        Ok(value) => value.downcast::<AXUIElement>().ok(),
        Err(err) => return unknown_unless_denied(err),
    };
    let Some(focused) = focused else {
        return Ok(Answer::Unknown);
    };
    match attribute(&focused, "AXSelectedText") {
        Ok(value) => Ok(match value.downcast::<CFString>() {
            Ok(text) => Answer::Selection(Some(text.to_string()).filter(|text| !text.is_empty())),
            Err(_) => Answer::Unknown,
        }),
        // The element knows the attribute and has nothing selected.
        Err(AXError::NoValue) => Ok(Answer::Selection(None)),
        Err(err) => unknown_unless_denied(err),
    }
}

/// An error that leaves the selection unknown, except a disabled accessibility API, which
/// means the permission was taken away.
fn unknown_unless_denied(err: AXError) -> Result<Answer> {
    if err == AXError::APIDisabled {
        return Err(Error::PermissionDenied(Permission::Accessibility));
    }
    Ok(Answer::Unknown)
}

/// The value of an element's attribute.
fn attribute(element: &AXUIElement, name: &str) -> Result<CFRetained<CFType>, AXError> {
    let name = CFString::from_str(name);
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a valid place for the result, which the call leaves null or sets to
    // a value the caller owns.
    let err = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut value)) };
    if err != AXError::Success {
        return Err(err);
    }
    let value = NonNull::new(value.cast_mut()).ok_or(AXError::NoValue)?;
    // SAFETY: a "copy" function returns a value with a reference the caller owns.
    Ok(unsafe { CFRetained::from_raw(value) })
}
