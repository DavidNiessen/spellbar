//! Windows of other applications: moving and sizing them, and switching between them
//! (WIN-1, WIN-2, WIN-3).
//!
//! | | Windows of other apps | Moving and sizing | Displays | Switching |
//! | --- | --- | --- | --- | --- |
//! | macOS | `CGWindowListCopyWindowInfo` (every Space), titles from the Accessibility API where the list has none | Accessibility API: `AXPosition`, `AXSize`, `AXMinimized`, `AXFullScreen` | `NSScreen` frame and `visibleFrame`, flipped to a top left origin | `AXRaise` and activating the app |
//! | Windows | `EnumWindows`, filtered like the task switcher | `SetWindowPos`, corrected by the invisible resize borders (`DWMWA_EXTENDED_FRAME_BOUNDS`) | `EnumDisplayMonitors`, `rcWork` | `SetForegroundWindow` with the input of the foreground thread attached |
//! | Linux (X11) | EWMH `_NET_CLIENT_LIST_STACKING` | `_NET_MOVERESIZE_WINDOW`, corrected by `_NET_FRAME_EXTENTS`; `ConfigureWindow` without a window manager | `RandR` monitors without the struts of panels | `_NET_CURRENT_DESKTOP`, `_NET_ACTIVE_WINDOW` |
//! | Wayland | not possible: [`Error::Unsupported`] | | | |
//!
//! Frames are the visible outline of a window, title bar and borders included but no
//! shadows, in [desktop coordinates](geometry). [`geometry`] holds the layout math the window
//! commands use, [`region`] the regions of custom commands and layouts, [`history`] the
//! frames Restore puts back.
//!
//! Every function works on windows of other processes: Spellbar's own windows are never listed
//! and never count as the window in front. Windows may close at any time; functions given a
//! window that is gone fail with [`Error::WindowNotFound`].
//!
//! # Permissions
//!
//! macOS needs the Accessibility permission for everything but [`front_window`] and
//! [`displays`]; without it the other functions fail with [`Error::PermissionDenied`]. Window titles of
//! other applications need Screen Recording on macOS 10.15 and later; without it the
//! switcher reads them through the Accessibility API, which only sees windows on the current
//! Space, and shows the application name for the others.
//!
//! # Wayland
//!
//! Wayland gives no client control over the windows of others: there is no protocol to list,
//! move or focus them that compositors share. Every function returns [`Error::Unsupported`]
//! there, also for X applications running through Xwayland. Window commands come to Wayland
//! through compositor-specific backends (a GNOME Shell extension, `KWin` scripts, the
//! wlroots foreign toplevel management protocol) later.

use std::fmt;
use std::path::PathBuf;

#[cfg(doc)]
use crate::Error;
use crate::Result;

pub mod geometry;
pub mod history;
pub mod region;

pub use geometry::{Direction, Display, Layout, Rect, SixthPosition};
pub use history::RestoreHistory;
pub use region::{Length, Region};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unsupported;
#[cfg(windows)]
pub(crate) mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "linux")]
pub(crate) use linux::{can_show_desktop, toggle_showing_desktop};
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use unsupported as sys;
#[cfg(windows)]
use win as sys;

/// Whether [`toggle_fullscreen`] works on this platform. Windows has no full screen mode that
/// applications share.
pub const FULLSCREEN_SUPPORTED: bool = !cfg!(windows);

/// Identifies a top-level window of another application while it is open. Identifiers of
/// closed windows may be reused by the system.
///
/// - macOS: the owning process ID and the window number (`CGWindowID`).
/// - Windows: the window handle.
/// - X11: the client window's resource ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(u64);

impl WindowId {
    /// Wraps a raw identifier, as returned by [`WindowId::raw`].
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The raw identifier, for keeping a window in a string (`{:x}`) or a map.
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:x}", self.0)
    }
}

impl std::str::FromStr for WindowId {
    type Err = std::num::ParseIntError;

    /// Parses the form [`Display`](fmt::Display) writes.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        u64::from_str_radix(s, 16).map(Self)
    }
}

/// Where a window is and how it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowState {
    /// The visible frame, in desktop coordinates. For a minimized window this is where it
    /// shows when restored, where the platform knows it.
    pub frame: Rect,
    /// Maximized by the system (not just sized like it).
    pub maximized: bool,
    /// In full screen mode.
    pub fullscreen: bool,
    /// Minimized (iconified).
    pub minimized: bool,
}

/// The application a window belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WindowApp {
    /// A name to show.
    pub name: String,
    /// A stable identifier, the same [`SourceApp::id`](crate::clipboard::SourceApp::id) uses:
    /// the bundle identifier on macOS, the executable's path on Windows, the `WM_CLASS`
    /// class on X11.
    pub id: String,
    /// The `WM_CLASS` instance name on X11, which often names the program in lower case
    /// (`xterm`, `org.gnome.Nautilus`); `None` elsewhere.
    pub instance: Option<String>,
    /// The process ID, where known.
    pub pid: Option<u32>,
    /// The application bundle on macOS, the executable elsewhere, where known.
    pub path: Option<PathBuf>,
}

/// A window the switcher lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WindowInfo {
    /// The window.
    pub id: WindowId,
    /// The title; may be empty.
    pub title: String,
    /// Its application.
    pub app: WindowApp,
    /// Whether it is minimized.
    pub minimized: bool,
    /// The name of the desktop (workspace, Space) it is on, when that is not the current one
    /// and the platform tells. `None` on the current desktop, on every desktop, or unknown.
    pub other_desktop: Option<String>,
}

/// The window that has the keyboard focus, if it belongs to another application. `None`
/// when no window has it (the desktop is in front) or one of Spellbar's own windows has it.
/// Cheap enough to call every time the bar opens: it asks only the window server.
pub fn front_window() -> Result<Option<WindowId>> {
    sys::front_window()
}

/// The windows of other applications a user can switch to, most recently used (or front
/// most) first, across all desktops where the platform allows. Leaves out windows without a
/// presence in the task bar or Dock: panels, tool windows, menus, Spellbar's own windows.
pub fn windows() -> Result<Vec<WindowInfo>> {
    sys::windows()
}

/// Where `window` is and how it is shown.
pub fn state(window: WindowId) -> Result<WindowState> {
    sys::state(window)
}

/// Moves and sizes `window` so its visible frame is `frame`. A maximized or full screen
/// window leaves that state first; a minimized one stays minimized where the platform
/// cannot move it hidden. The application may adjust the size: windows have minimum sizes,
/// and terminals size in steps of a character cell.
pub fn set_frame(window: WindowId, frame: Rect) -> Result<()> {
    sys::set_frame(window, frame)
}

/// The displays, with the primary display first.
pub fn displays() -> Result<Vec<Display>> {
    let mut displays = sys::displays()?;
    if displays.is_empty() {
        return Err(crate::Error::os("displays", "no display found"));
    }
    displays.dedup();
    Ok(displays)
}

/// Minimizes `window`.
pub fn minimize(window: WindowId) -> Result<()> {
    sys::minimize(window)
}

/// Puts `window` into full screen mode, or takes it out.
pub fn toggle_fullscreen(window: WindowId) -> Result<()> {
    sys::toggle_fullscreen(window)
}

/// Asks `window` to close, as its close button does: the application may ask to save first.
pub fn close(window: WindowId) -> Result<()> {
    sys::close(window)
}

/// Brings `window` to the front and gives it the keyboard focus, switching to its desktop
/// and restoring it when it is minimized. Call it with Spellbar's own windows hidden: macOS
/// and Windows do not let a background application take the focus from the application
/// in front otherwise.
pub fn focus(window: WindowId) -> Result<()> {
    sys::focus(window)
}

/// Asks the application of `window` to quit, as its Quit command does: on macOS the
/// application terminates; on Windows and X11, which have no such request, every top-level
/// window of the process is asked to close.
pub fn quit_app(window: WindowId) -> Result<()> {
    sys::quit_app(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_ids_round_trip_through_strings() {
        for raw in [0, 1, 0x1a0_0007, u64::MAX] {
            let id = WindowId::from_raw(raw);
            assert_eq!(id.to_string().parse::<WindowId>(), Ok(id));
        }
        assert!("not hex".parse::<WindowId>().is_err());
    }
}
