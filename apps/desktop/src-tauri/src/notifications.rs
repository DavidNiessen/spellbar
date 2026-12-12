//! Desktop notifications, and the alert shown in their place when the system cannot show
//! one.
//!
//! The notification plugin reports success as soon as it hands a notification to a background
//! task, even when nothing will show it (a Linux session without a notification server, a Mac
//! where the user turned the app's notifications off). So every notification goes through
//! [`notify`]: it asks the platform whether a notification can reach the user
//! ([`spellbar_platform::notifications::availability`]) and sends it only then; otherwise, or when
//! sending fails, the [alert window](crate::alert) shows it until dismissed and the alarm sound
//! plays.
//!
//! A positive answer is remembered until a notification fails to send; a negative one is asked
//! again next time, since a notification server can start or the user can allow notifications
//! in the meantime. On macOS the user is asked for permission when a countdown starts
//! ([`prepare`]), not when it ends.

use std::sync::{Arc, Mutex, PoisonError};

use spellbar_platform::notifications::{self as platform, Availability};
use tauri::{AppHandle, Manager};

use crate::alert;

/// The sound a notification plays: a system sound by the name each platform's notification
/// service knows (`NSSound` on macOS, the toast sounds on Windows, the freedesktop sound theme
/// elsewhere).
const SOUND: &str = if cfg!(target_os = "macos") {
    "Glass"
} else if cfg!(windows) {
    "Reminder"
} else {
    "alarm-clock-elapsed"
};

/// Something to tell the user.
#[derive(Clone)]
pub struct Notice {
    /// The first line.
    pub title: String,
    /// The text below it.
    pub body: String,
    /// Whether to play the alarm sound with it.
    pub sound: bool,
    /// A button of the alert window, shown when the notification cannot be.
    pub action: Option<alert::Action>,
}

impl std::fmt::Debug for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notice")
            .field("title", &self.title)
            .field("body", &self.body)
            .field("sound", &self.sound)
            .field("action", &self.action.as_ref().map(|action| &action.label))
            .finish()
    }
}

/// How notifications reach the system; tests use their own.
pub trait Channel: Send + Sync {
    /// Whether a notification sent now would reach the user.
    fn availability(&self) -> Availability;
    /// Asks the user for permission to notify, without waiting for the answer.
    fn request_permission(&self);
    /// Hands `notice` to the system.
    fn send(&self, notice: &Notice) -> Result<(), String>;
}

/// Decides whether a notice can go to the system as a notification.
#[derive(Debug)]
pub struct Notifier<C> {
    channel: C,
    /// The channel said a notification would reach the user, and none failed since.
    available: Mutex<bool>,
}

impl<C: Channel> Notifier<C> {
    /// A notifier that has not asked `channel` anything yet.
    pub fn new(channel: C) -> Self {
        Self {
            channel,
            available: Mutex::new(false),
        }
    }

    fn remembered(&self) -> bool {
        *self
            .available
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn remember(&self, available: bool) {
        *self
            .available
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = available;
    }

    /// Asks the user for permission to notify if they were never asked, so the answer is
    /// there when a notification is due.
    pub fn prepare(&self) {
        if !self.remembered() && self.channel.availability() == Availability::NotDetermined {
            self.channel.request_permission();
        }
    }

    /// Sends `notice` as a notification if one can reach the user; `false` when it was not
    /// sent and the caller must tell the user another way.
    pub fn deliver(&self, notice: &Notice) -> bool {
        // A remembered answer may be stale: after a failure the channel is asked afresh, once.
        let mut fresh = !self.remembered();
        loop {
            if fresh {
                match self.channel.availability() {
                    Availability::Available => self.remember(true),
                    Availability::NotDetermined => {
                        self.channel.request_permission();
                        return false;
                    }
                    Availability::Unavailable => return false,
                }
            }
            match self.channel.send(notice) {
                Ok(()) => return true,
                Err(error) => {
                    log::warn!("could not send the notification: {error}");
                    self.remember(false);
                    if fresh {
                        return false;
                    }
                    fresh = true;
                }
            }
        }
    }
}

/// The platform's notifications: on Linux sent over the session bus by the platform crate,
/// which reports failures; elsewhere through the notification plugin.
struct SystemChannel {
    app: AppHandle,
}

impl Channel for SystemChannel {
    fn availability(&self) -> Availability {
        platform::availability()
    }

    fn request_permission(&self) {
        platform::request_permission();
    }

    fn send(&self, notice: &Notice) -> Result<(), String> {
        let sound = notice.sound.then_some(SOUND);
        #[cfg(target_os = "linux")]
        {
            platform::send(&platform::Notification {
                app_name: &self.app_name(),
                title: &notice.title,
                body: &notice.body,
                sound,
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
        }
        #[cfg(not(target_os = "linux"))]
        {
            use tauri_plugin_notification::NotificationExt;

            let mut builder = self
                .app
                .notification()
                .builder()
                .title(&notice.title)
                .body(&notice.body);
            if let Some(sound) = sound {
                builder = builder.sound(sound);
            }
            builder.show().map_err(|error| error.to_string())
        }
    }
}

impl SystemChannel {
    #[cfg(target_os = "linux")]
    fn app_name(&self) -> String {
        self.app
            .config()
            .product_name
            .clone()
            .unwrap_or_else(|| "Spellbar".to_owned())
    }
}

/// The app's notifier, kept in the app's state.
struct Notifications(Arc<Notifier<SystemChannel>>);

/// Sets up notifications; before anything can [`notify`].
pub fn init(app: &AppHandle) {
    app.manage(Notifications(Arc::new(Notifier::new(SystemChannel {
        app: app.clone(),
    }))));
}

fn notifier(app: &AppHandle) -> Option<Arc<Notifier<SystemChannel>>> {
    app.try_state::<Notifications>()
        .map(|notifications| Arc::clone(&notifications.0))
}

/// Tells the user `notice`: as a notification where one reaches them, else in the alert
/// window, with the alarm sound if asked for. Returns at once; the platform is asked on a
/// thread of its own, since the session bus or the notification center may take a moment.
pub fn notify(app: &AppHandle, notice: Notice) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("notification".into())
        .spawn(move || {
            let shown = notifier(&app).is_some_and(|notifier| notifier.deliver(&notice));
            if !shown {
                if notice.sound {
                    platform::play_alert_sound();
                }
                alert::show(&app, notice);
            }
        });
    if let Err(error) = spawned {
        log::error!("could not start telling the user something: {error}");
    }
}

/// Asks the user for permission to notify if they were never asked (macOS), on a thread of
/// its own. Called when something starts that will notify later, such as a countdown.
pub fn prepare(app: &AppHandle) {
    let Some(notifier) = notifier(app) else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("notification-permission".into())
        .spawn(move || notifier.prepare());
    if let Err(error) = spawned {
        log::warn!("could not check the notification permission: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    /// Answers availability from a script, then the last answer again; sends succeed unless
    /// told to fail.
    #[derive(Default)]
    struct FakeChannel {
        answers: Mutex<VecDeque<Availability>>,
        failures: Mutex<VecDeque<bool>>,
        log: Mutex<Vec<String>>,
    }

    impl FakeChannel {
        fn new(answers: &[Availability]) -> Self {
            Self {
                answers: Mutex::new(answers.iter().copied().collect()),
                ..Self::default()
            }
        }

        fn failing(self, failures: &[bool]) -> Self {
            *self.failures.lock().expect("lock") = failures.iter().copied().collect();
            self
        }

        fn log(&self) -> Vec<String> {
            std::mem::take(&mut *self.log.lock().expect("lock"))
        }
    }

    impl Channel for FakeChannel {
        fn availability(&self) -> Availability {
            let mut answers = self.answers.lock().expect("lock");
            let answer = if answers.len() > 1 {
                answers.pop_front()
            } else {
                answers.front().copied()
            }
            .unwrap_or(Availability::Unavailable);
            self.log
                .lock()
                .expect("lock")
                .push(format!("ask {answer:?}"));
            answer
        }

        fn request_permission(&self) {
            self.log.lock().expect("lock").push("request".into());
        }

        fn send(&self, notice: &Notice) -> Result<(), String> {
            let fail = self
                .failures
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or(false);
            self.log.lock().expect("lock").push(format!(
                "send {}{}",
                notice.title,
                if fail { " failed" } else { "" }
            ));
            if fail {
                Err("no server".into())
            } else {
                Ok(())
            }
        }
    }

    fn notice() -> Notice {
        Notice {
            title: "Tea".into(),
            body: "5 min is up.".into(),
            sound: true,
            action: None,
        }
    }

    #[test]
    fn an_available_service_is_asked_once_and_then_trusted() {
        let notifier = Notifier::new(FakeChannel::new(&[Availability::Available]));
        assert!(notifier.deliver(&notice()));
        assert!(notifier.deliver(&notice()));
        assert_eq!(
            notifier.channel.log(),
            ["ask Available", "send Tea", "send Tea"]
        );
    }

    #[test]
    fn without_a_service_nothing_is_sent_and_it_is_asked_again_next_time() {
        let notifier = Notifier::new(FakeChannel::new(&[
            Availability::Unavailable,
            Availability::Available,
        ]));
        assert!(!notifier.deliver(&notice()));
        assert_eq!(notifier.channel.log(), ["ask Unavailable"]);
        // A notification server started meanwhile.
        assert!(notifier.deliver(&notice()));
        assert_eq!(notifier.channel.log(), ["ask Available", "send Tea"]);
    }

    #[test]
    fn a_failed_send_checks_again_and_retries_once() {
        // The service went away and came back (a restarted session bus): the retry succeeds.
        let notifier =
            Notifier::new(FakeChannel::new(&[Availability::Available]).failing(&[true, false]));
        notifier.remember(true);
        assert!(notifier.deliver(&notice()));
        assert_eq!(
            notifier.channel.log(),
            ["send Tea failed", "ask Available", "send Tea"]
        );
    }

    #[test]
    fn a_service_that_stopped_falls_back_and_is_no_longer_trusted() {
        let notifier = Notifier::new(
            FakeChannel::new(&[Availability::Available, Availability::Unavailable])
                .failing(&[false, true]),
        );
        assert!(notifier.deliver(&notice()));
        assert!(!notifier.deliver(&notice()));
        assert_eq!(
            notifier.channel.log(),
            [
                "ask Available",
                "send Tea",
                "send Tea failed",
                "ask Unavailable"
            ]
        );
        assert!(!notifier.deliver(&notice()));
        assert_eq!(notifier.channel.log(), ["ask Unavailable"]);
    }

    #[test]
    fn a_send_that_fails_right_after_the_check_falls_back() {
        let notifier = Notifier::new(FakeChannel::new(&[Availability::Available]).failing(&[true]));
        assert!(!notifier.deliver(&notice()));
        assert_eq!(notifier.channel.log(), ["ask Available", "send Tea failed"]);
    }

    #[test]
    fn permission_is_asked_for_when_a_countdown_starts_and_never_again_once_answered() {
        let notifier = Notifier::new(FakeChannel::new(&[
            Availability::NotDetermined,
            Availability::NotDetermined,
            Availability::Available,
        ]));
        notifier.prepare();
        assert_eq!(notifier.channel.log(), ["ask NotDetermined", "request"]);
        // Not answered by the time the countdown ends: the alert shows it, and the prompt
        // is brought up again.
        assert!(!notifier.deliver(&notice()));
        assert_eq!(notifier.channel.log(), ["ask NotDetermined", "request"]);
        assert!(notifier.deliver(&notice()));
        notifier.channel.log();
        notifier.prepare();
        assert_eq!(notifier.channel.log(), Vec::<String>::new());
    }
}
