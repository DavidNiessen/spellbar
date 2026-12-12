//! Spellbar's own windows that live on the desktop: desktop widgets (EXT-5).
//!
//! Windows and Linux keep such a window below the others with the toolkit's "always on
//! bottom" (the bottom of the window order on Windows, `_NET_WM_STATE_BELOW` on X11). macOS
//! has a window level for the desktop itself, which keeps a window under every app's windows,
//! on every Space and out of the window cycle; [`set_desktop_level`] puts a window there.
//! Wayland lets no app place its windows or keep them below others: there desktop widgets are
//! ordinary windows the compositor places.

/// Puts an `NSWindow` (`ns_window`, from the toolkit) on the desktop level, just above the
/// wallpaper and below the desktop's icons, on every Space; or back to the normal level.
/// Call it on the main thread.
///
/// # Safety
///
/// `ns_window` must be a live `NSWindow`, and the call must be on the main thread.
#[cfg(target_os = "macos")]
pub unsafe fn set_desktop_level(ns_window: *mut std::ffi::c_void, desktop: bool) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_core_graphics::{CGWindowLevelForKey, CGWindowLevelKey};

    /// `NSWindowCollectionBehavior`: `CanJoinAllSpaces`, `Stationary`, `IgnoresCycle`.
    const ON_DESKTOP: usize = (1 << 0) | (1 << 4) | (1 << 6);
    /// `NSWindowCollectionBehavior`: the default.
    const NORMAL: usize = 0;

    if ns_window.is_null() {
        return;
    }
    // SAFETY: the caller passes a live NSWindow on the main thread.
    let window = unsafe { &*ns_window.cast::<AnyObject>() };
    let level: isize = if desktop {
        isize::try_from(CGWindowLevelForKey(CGWindowLevelKey::DesktopWindowLevelKey)).unwrap_or(0)
            + 1
    } else {
        0
    };
    let behavior = if desktop { ON_DESKTOP } else { NORMAL };
    // SAFETY: `setLevel:` takes an NSInteger and `setCollectionBehavior:` an NSUInteger.
    unsafe {
        let () = msg_send![window, setLevel: level];
        let () = msg_send![window, setCollectionBehavior: behavior];
    }
}
