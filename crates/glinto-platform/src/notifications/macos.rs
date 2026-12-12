//! Notifications on macOS: what the user allowed in the notification center
//! (`UNUserNotificationCenter`).
//!
//! The notification center serves only bundled apps; it raises an exception for a process
//! without a bundle identifier, such as a development build. Those count as available: the
//! notification plugin sends their notifications on behalf of the Terminal.

use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNNotificationSetting, UNNotificationSettings,
    UNUserNotificationCenter,
};

use super::{Authorization, Availability, from_authorization};

/// How long to wait for the notification center's answer.
const TIMEOUT: Duration = Duration::from_secs(2);

/// Whether this process is an app bundle the notification center serves.
fn bundled() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

pub(super) fn availability() -> Availability {
    if !bundled() {
        return Availability::Available;
    }
    let (sender, answer) = mpsc::sync_channel(1);
    let handler = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: the notification center passes valid settings that live for the call.
        let settings = unsafe { settings.as_ref() };
        let authorization = match settings.authorizationStatus() {
            UNAuthorizationStatus::NotDetermined => Authorization::NotDetermined,
            UNAuthorizationStatus::Denied => Authorization::Denied,
            _ => Authorization::Authorized {
                alerts: settings.alertSetting() != UNNotificationSetting::Disabled,
            },
        };
        let _ = sender.try_send(authorization);
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .getNotificationSettingsWithCompletionHandler(&handler);
    answer.recv_timeout(TIMEOUT).map_or_else(
        |_| {
            // Without an answer the notification is sent anyway, as before this check.
            log::debug!("the notification center did not report the notification settings");
            Availability::Available
        },
        from_authorization,
    )
}

pub(super) fn request_permission() {
    if !bundled() {
        return;
    }
    let handler = RcBlock::new(|granted: Bool, error: *mut NSError| {
        if granted.as_bool() {
            log::info!("notifications allowed");
        } else if error.is_null() {
            log::info!("notifications not allowed");
        } else {
            // SAFETY: a non-null error is a valid `NSError` for the duration of the call.
            let error = unsafe { &*error };
            log::warn!("could not ask to send notifications: {error}");
        }
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &handler,
        );
}
