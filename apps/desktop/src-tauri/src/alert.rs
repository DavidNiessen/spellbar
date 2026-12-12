//! The alert window: what a notification would have said, shown when the system cannot show
//! notifications (see [`crate::notifications`]). Unlike the HUD it stays until the user
//! dismisses it, above other windows in the top right corner of the screen with the mouse,
//! one card per alert, newest first, each with an optional action such as restarting the
//! timer that ended.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
use tauri_specta::Event;

use crate::notifications::Notice;

/// Window label of the alert window.
pub const LABEL: &str = "alert";
/// Width of the window, in logical pixels; the cards inside leave room for their shadow.
const WIDTH: f64 = 392.0;
/// Height of one card; must match `.card` in `AlertApp.module.css`.
const CARD_HEIGHT: f64 = 108.0;
/// Space between cards; must match `.list` in `AlertApp.module.css`.
const GAP: f64 = 8.0;
/// Space around the cards, for their shadow; must match `.window` in `AlertApp.module.css`.
const PADDING: f64 = 16.0;
/// Cards shown at once; more scroll.
const MAX_VISIBLE: usize = 3;
/// Distance of the window from the top and right edges of the screen, which leaves panels
/// and menu bars uncovered.
const INSET: (f64, f64) = (8.0, 36.0);

/// A button on an alert, and what it does.
#[derive(Clone)]
pub struct Action {
    /// The button's label, such as "Restart".
    pub label: String,
    /// What it does; the alert is dismissed afterwards.
    pub run: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Action")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// An alert the window shows.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    /// Unique while the app runs.
    pub id: u32,
    /// The first line, such as the timer's name.
    pub title: String,
    /// The text below it.
    pub body: String,
    /// Label of the action button, if the alert has one.
    pub action: Option<String>,
    /// When it was shown, in milliseconds since the Unix epoch.
    pub shown_at_ms: f64,
}

/// The alerts changed. The window shows these, newest first; none hides it.
#[derive(Debug, Clone, Serialize, specta::Type, Event)]
pub struct AlertsChanged {
    /// Every alert shown, newest first.
    pub alerts: Vec<Alert>,
}

/// The alerts shown and their actions.
#[derive(Debug, Default)]
struct Alerts {
    last_id: u32,
    /// Oldest first.
    shown: Vec<(Alert, Option<Action>)>,
}

impl Alerts {
    fn add(&mut self, notice: Notice, now_ms: f64) -> u32 {
        self.last_id += 1;
        let alert = Alert {
            id: self.last_id,
            title: notice.title,
            body: notice.body,
            action: notice.action.as_ref().map(|action| action.label.clone()),
            shown_at_ms: now_ms,
        };
        self.shown.push((alert, notice.action));
        self.last_id
    }

    /// Removes alert `id`; with its action, if it was shown.
    fn remove(&mut self, id: u32) -> Option<(Alert, Option<Action>)> {
        let index = self.shown.iter().position(|(alert, _)| alert.id == id)?;
        Some(self.shown.remove(index))
    }

    fn list(&self) -> Vec<Alert> {
        self.shown
            .iter()
            .rev()
            .map(|(alert, _)| alert.clone())
            .collect()
    }
}

static ALERTS: Mutex<Alerts> = Mutex::new(Alerts {
    last_id: 0,
    shown: Vec::new(),
});

fn alerts() -> MutexGuard<'static, Alerts> {
    ALERTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shows `notice` in the alert window until the user dismisses it.
pub fn show(app: &AppHandle, notice: Notice) {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0);
    let list = {
        let mut alerts = alerts();
        alerts.add(notice, now_ms);
        alerts.list()
    };
    refresh(app, &list);
}

/// Every alert shown, newest first, for a window that loads after they were shown.
pub fn list() -> Vec<Alert> {
    alerts().list()
}

/// Dismisses alert `id`.
pub fn dismiss(app: &AppHandle, id: u32) {
    let (removed, list) = {
        let mut alerts = alerts();
        (alerts.remove(id).is_some(), alerts.list())
    };
    if removed {
        refresh(app, &list);
    }
}

/// Runs the action of alert `id`, then dismisses it.
pub fn perform(app: &AppHandle, id: u32) {
    let (action, list) = {
        let mut alerts = alerts();
        (
            alerts.remove(id).and_then(|(_, action)| action),
            alerts.list(),
        )
    };
    if let Some(action) = action {
        (action.run)();
    }
    refresh(app, &list);
}

/// Shows `list` in the window, sized to fit, or hides the window when it is empty.
fn refresh(app: &AppHandle, list: &[Alert]) {
    if list.is_empty() {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.hide();
        }
    } else if let Err(error) = show_window(app, list.len()) {
        log::error!("could not show the alert window: {error}");
    }
    let changed = AlertsChanged {
        alerts: list.to_vec(),
    };
    if let Err(error) = changed.emit_to(app, LABEL) {
        log::warn!("could not update the alert window: {error}");
    }
}

/// Height of the window for `count` alerts, in logical pixels.
fn height(count: usize) -> f64 {
    let visible = count.clamp(1, MAX_VISIBLE);
    #[expect(
        clippy::cast_precision_loss,
        reason = "at most MAX_VISIBLE cards, a tiny number"
    )]
    let visible = visible as f64;
    PADDING * 2.0 + CARD_HEIGHT * visible + GAP * (visible - 1.0)
}

fn show_window(app: &AppHandle, count: usize) -> tauri::Result<()> {
    let window = match app.get_webview_window(LABEL) {
        Some(window) => window,
        None => WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
            .title("Spellbar")
            .inner_size(WIDTH, height(count))
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            // Shown without taking the keyboard from what the user is typing in.
            .focused(false)
            .visible(false)
            .initialization_script(crate::bar::initialization_script(app, "alert"))
            .build()?,
    };
    if let Some(monitor) = crate::bar::monitor_with_cursor(app) {
        let scale = monitor.scale_factor();
        let origin = monitor.position();
        let x = f64::from(origin.x) + f64::from(monitor.size().width)
            - (WIDTH + (INSET.0 - PADDING).max(0.0)) * scale;
        let y = f64::from(origin.y) + (INSET.1 - PADDING).max(0.0) * scale;
        window.set_size(LogicalSize::new(WIDTH, height(count)))?;
        // Wayland doesn't let clients place windows; the compositor decides there.
        let _ = window.set_position(PhysicalPosition::new(x.round(), y.round()));
    }
    window.show()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn notice(title: &str, action: Option<Action>) -> Notice {
        Notice {
            title: title.into(),
            body: "5 min is up.".into(),
            sound: true,
            action,
        }
    }

    #[test]
    fn alerts_stay_until_dismissed_newest_first() {
        let mut alerts = Alerts::default();
        let tea = alerts.add(notice("Tea", None), 1.0);
        let eggs = alerts.add(notice("Eggs", None), 2.0);
        assert_ne!(tea, eggs);
        let titles = |alerts: &Alerts| -> Vec<String> {
            alerts.list().into_iter().map(|alert| alert.title).collect()
        };
        assert_eq!(titles(&alerts), ["Eggs", "Tea"]);

        assert!(alerts.remove(eggs).is_some());
        assert!(alerts.remove(eggs).is_none(), "dismissed twice");
        assert_eq!(titles(&alerts), ["Tea"]);
    }

    #[test]
    fn an_alert_hands_over_its_action_when_removed() {
        let runs = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&runs);
        let restart = Action {
            label: "Restart".into(),
            run: Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        };
        let mut alerts = Alerts::default();
        let id = alerts.add(notice("Tea", Some(restart)), 1.0);
        assert_eq!(alerts.list()[0].action.as_deref(), Some("Restart"));

        let action = alerts
            .remove(id)
            .and_then(|(_, action)| action)
            .expect("has an action");
        (action.run)();
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(alerts.list().is_empty());
    }

    #[test]
    fn the_window_grows_with_the_alerts_up_to_three() {
        assert!((height(1) - 140.0).abs() < f64::EPSILON);
        assert!((height(2) - 256.0).abs() < f64::EPSILON);
        assert!((height(3) - height(7)).abs() < f64::EPSILON);
    }
}
