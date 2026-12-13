//! Global shortcuts through the XDG desktop portal (`org.freedesktop.portal.GlobalShortcuts`),
//! the only way a Wayland client hears keys pressed while another application has the focus
//! (BAR-1, SET-7).
//!
//! An application opens a [`PortalShortcuts`] session and binds a list of shortcuts, each with
//! an ID, a description and a preferred trigger (the XDG shortcuts spec's `CTRL+ALT+t`). The
//! desktop decides: it may show the user a dialog to confirm or change the triggers, keep its
//! own choice from an earlier session, or refuse. Presses arrive as `Activated` signals with
//! the shortcut's ID, which the session hands to its callback on a thread of its own.
//!
//! The portal is offered by KDE Plasma (5.27 and later), GNOME (48 and later) and Hyprland,
//! among others; wlroots desktops such as Sway have none yet. [`portal_available`] tells, so
//! the app can explain the fallback: a desktop shortcut that runs `spellbar toggle`.
//!
//! Other systems register shortcuts with the operating system directly and have no portal;
//! there everything here fails with [`crate::Error::Unsupported`].

#[cfg(target_os = "linux")]
mod linux;

use crate::Result;

/// A shortcut to bind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutRequest {
    /// The shortcut's ID, which presses report. Stable across sessions, so the desktop
    /// remembers the user's choice for it.
    pub id: String,
    /// What it does, for the desktop's dialog and settings ("Open Spellbar").
    pub description: String,
    /// The trigger the app would like, in the XDG shortcuts spec's notation
    /// (`spellbar_protocol::Hotkey::to_xdg_trigger`).
    pub preferred_trigger: String,
}

/// A shortcut as the desktop bound it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundShortcut {
    /// The shortcut's ID.
    pub id: String,
    /// The trigger the desktop assigned, as it describes it to the user ("Ctrl+Alt+T"), if it
    /// says.
    pub trigger: Option<String>,
}

/// Whether the session is Wayland and its desktop portal offers global shortcuts.
///
/// Reads the interface's version from the portal; call it from a background thread.
pub fn portal_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::available()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// An open global shortcuts session. Dropping it closes the session, which releases every
/// shortcut it bound.
pub struct PortalShortcuts {
    #[cfg(target_os = "linux")]
    inner: linux::Session,
}

impl std::fmt::Debug for PortalShortcuts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PortalShortcuts").finish_non_exhaustive()
    }
}

impl PortalShortcuts {
    /// Opens a session for the application `app_id` (its desktop file's name without
    /// `.desktop`, such as `io.github.example.App`), and calls `on_press` with a shortcut's
    /// ID each time one of its shortcuts is pressed. The callback runs on a thread of the
    /// session's.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Unsupported`] off Linux, outside Wayland and when the portal has no
    /// global shortcuts; an OS error when the portal refuses the session.
    pub fn open(app_id: &str, on_press: impl Fn(&str) + Send + Sync + 'static) -> Result<Self> {
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                inner: linux::Session::open(app_id, Box::new(on_press))?,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (app_id, on_press);
            Err(crate::Error::unsupported(
                "global shortcuts through the desktop portal",
            ))
        }
    }

    /// Binds exactly `shortcuts`, replacing what the session had bound. The desktop may ask
    /// the user first, so this can block until they answer: call it from a worker thread.
    ///
    /// Returns the shortcuts as the desktop bound them, which may have other triggers than
    /// the preferred ones, or fewer shortcuts.
    ///
    /// # Errors
    ///
    /// When the user dismissed the desktop's dialog, or the portal failed.
    pub fn bind(&self, shortcuts: &[ShortcutRequest]) -> Result<Vec<BoundShortcut>> {
        #[cfg(target_os = "linux")]
        {
            self.inner.bind(shortcuts)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = shortcuts;
            Err(crate::Error::unsupported(
                "global shortcuts through the desktop portal",
            ))
        }
    }

    /// Opens the desktop's own settings for this application's shortcuts, where the portal
    /// supports it (version 2 and later).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Unsupported`] when the portal is older, or an OS error.
    pub fn configure(&self) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            self.inner.configure()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(crate::Error::unsupported(
                "global shortcuts through the desktop portal",
            ))
        }
    }
}
