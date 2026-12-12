//! Whether a desktop notification sent now would reach the user, and the alert sound to play
//! when one cannot (TIMER-1).
//!
//! Sending a notification through the usual libraries reports success even when nothing shows
//! it: they hand the notification to a background task and drop its errors. So the app asks
//! [`availability`] first and shows an alert of its own when the answer is not
//! [`Availability::Available`]:
//!
//! | Platform | Available when | Not determined | Unavailable when |
//! | --- | --- | --- | --- |
//! | Linux and the BSDs | a service owns `org.freedesktop.Notifications` on the session bus, or the bus can start one | never | no session bus, or no notification server on it |
//! | macOS | the user allowed notifications with alerts (`UNUserNotificationCenter`), or the app runs unbundled in development | the user was not asked yet: [`request_permission`] asks | the user denied notifications, or turned their alerts off |
//! | Windows | always: toasts need nothing to be running | never | never |
//!
//! Linux also sends through [`send`], on a session bus connection kept open (some servers
//! close a notification once the connection that sent it goes away), so a failure that
//! [`availability`] could not foresee is reported too. Elsewhere [`send`] is unsupported and
//! the app uses the notification plugin.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod sound;

pub use sound::play_alert_sound;

#[cfg(not(target_os = "linux"))]
use crate::Error;
use crate::Result;

/// Whether a notification sent now would reach the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Availability {
    /// The notification service is there and the app may use it.
    Available,
    /// The user has not been asked whether the app may send notifications (macOS);
    /// [`request_permission`] asks.
    NotDetermined,
    /// Nothing would show a notification: no notification server (Linux), or the user turned
    /// notifications of the app off (macOS).
    Unavailable,
}

/// A notification to [`send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notification<'a> {
    /// Name of the sending application.
    pub app_name: &'a str,
    /// The first line, in bold where the server styles it.
    pub title: &'a str,
    /// The text below the title.
    pub body: &'a str,
    /// A sound of the freedesktop sound theme to play with it, such as
    /// `alarm-clock-elapsed`.
    pub sound: Option<&'a str>,
}

/// Whether a notification sent now would reach the user. May wait for the session bus or
/// the notification center for a moment; call it off the main thread.
pub fn availability() -> Availability {
    #[cfg(target_os = "linux")]
    return linux::availability();
    #[cfg(target_os = "macos")]
    return macos::availability();
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Availability::Available
}

/// Asks the user whether the app may send notifications, where the system asks (macOS),
/// without waiting for the answer. Does nothing once the user answered, and nothing
/// elsewhere.
pub fn request_permission() {
    #[cfg(target_os = "macos")]
    macos::request_permission();
}

/// Shows `notification` and returns the id the notification server gave it.
///
/// # Errors
///
/// Linux: when there is no session bus, no notification server on it, or the server
/// refused the notification. Elsewhere [`Error::Unsupported`]: the notification plugin sends
/// them there.
pub fn send(notification: &Notification<'_>) -> Result<u32> {
    #[cfg(target_os = "linux")]
    return linux::send(notification);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = notification;
        Err(Error::Unsupported(
            "sending notifications without the notification plugin".into(),
        ))
    }
}

/// What macOS says about the app's notifications.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Authorization {
    /// The user was not asked yet.
    NotDetermined,
    /// The user said no, or turned notifications off later.
    Denied,
    /// Allowed, for good or provisionally (quietly, to the notification center only).
    Authorized {
        /// Whether notifications show as banners or alerts on screen, rather than only in
        /// the notification center.
        alerts: bool,
    },
}

/// Whether a notification would reach the user, given what macOS says about the app's
/// notifications. One the notification center only collects would be missed, so it counts as
/// unavailable.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn from_authorization(authorization: Authorization) -> Availability {
    match authorization {
        Authorization::NotDetermined => Availability::NotDetermined,
        Authorization::Authorized { alerts: true } => Availability::Available,
        Authorization::Denied | Authorization::Authorized { alerts: false } => {
            Availability::Unavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_reach_the_user_only_when_allowed_on_screen() {
        assert_eq!(
            from_authorization(Authorization::NotDetermined),
            Availability::NotDetermined
        );
        assert_eq!(
            from_authorization(Authorization::Denied),
            Availability::Unavailable
        );
        assert_eq!(
            from_authorization(Authorization::Authorized { alerts: true }),
            Availability::Available
        );
        assert_eq!(
            from_authorization(Authorization::Authorized { alerts: false }),
            Availability::Unavailable
        );
    }
}
