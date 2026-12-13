//! Global hotkeys on Wayland through the desktop portal (BAR-1, BAR-8).
//!
//! The global shortcut plugin grabs keys through X11, which a Wayland compositor does not
//! give to an application that is not in front. On Wayland the bar's hotkey and the item
//! hotkeys are bound through the portal's `GlobalShortcuts` instead, in one session: the
//! bar's as `bar`, each item's as `item:<item ID>`, with the user's chords as preferred
//! triggers. The desktop may ask the user to confirm them, or keep a trigger the user chose
//! there before.
//!
//! The session opens on a thread of its own at start; until it is open the wanted hotkeys
//! are only remembered. When the desktop has no such portal (Sway and other wlroots
//! desktops, GNOME before 48), hotkeys go back to the global shortcut plugin, which works
//! for X11 applications only, and Settings and onboarding say to bind `spellbar toggle` in
//! the desktop's keyboard settings.

use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};

use serde::Serialize;
use spellbar_platform::global_shortcuts::{PortalShortcuts, ShortcutRequest};
use spellbar_platform::permissions::{self, Session};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// The portal's shortcut ID of the bar's hotkey.
const BAR: &str = "bar";
/// The prefix of an item hotkey's shortcut ID.
const ITEM: &str = "item:";

/// How global hotkeys reach Spellbar here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum HotkeySupport {
    /// The operating system registers them (macOS, Windows, X11).
    Native,
    /// The desktop portal binds them; the desktop may ask to confirm and can change them.
    Portal,
    /// Wayland without a global shortcuts portal: a desktop shortcut that runs
    /// `spellbar toggle` opens the bar.
    Unavailable,
}

/// Where the session is.
enum Phase {
    /// Not Wayland: the plugin registers hotkeys.
    Off,
    /// Opening the session; hotkeys are remembered until it is open.
    Opening,
    /// The session is open.
    Open(Arc<PortalShortcuts>),
    /// The desktop has no portal for this: the plugin registers hotkeys.
    Unavailable,
}

/// What should be bound.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Wanted {
    /// The bar's hotkey, as text.
    bar: Option<spellbar_core::protocol::Hotkey>,
    /// Item hotkeys: item ID, chord and the item's title.
    items: Vec<(String, spellbar_core::protocol::Hotkey, String)>,
}

impl Wanted {
    fn requests(&self) -> Vec<ShortcutRequest> {
        let product = spellbar_core::brand::CURRENT.name;
        self.bar
            .iter()
            .map(|hotkey| ShortcutRequest {
                id: BAR.to_owned(),
                description: format!("Open {product}"),
                preferred_trigger: hotkey.to_xdg_trigger(),
            })
            .chain(
                self.items
                    .iter()
                    .map(|(item, hotkey, title)| ShortcutRequest {
                        id: format!("{ITEM}{item}"),
                        description: format!("{product}: {title}"),
                        preferred_trigger: hotkey.to_xdg_trigger(),
                    }),
            )
            .collect()
    }
}

struct Portal {
    phase: Mutex<Phase>,
    wanted: Mutex<Wanted>,
    /// Set when `wanted` changed since the last bind; the binder waits on it.
    dirty: Mutex<bool>,
    changed: Condvar,
}

static PORTAL: OnceLock<Portal> = OnceLock::new();

fn portal() -> &'static Portal {
    PORTAL.get_or_init(|| Portal {
        phase: Mutex::new(Phase::Off),
        wanted: Mutex::new(Wanted::default()),
        dirty: Mutex::new(false),
        changed: Condvar::new(),
    })
}

/// Opens the portal session on Wayland, on a thread of its own. Call it before anything
/// registers hotkeys.
pub fn start(app: &AppHandle) {
    if permissions::session() != Session::Wayland {
        return;
    }
    let portal = portal();
    *portal.phase.lock().unwrap_or_else(PoisonError::into_inner) = Phase::Opening;
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("portal-hotkeys".into())
        .spawn(move || run(&app));
    if let Err(error) = spawned {
        log::error!("could not start the hotkey portal thread: {error}");
        *portal.phase.lock().unwrap_or_else(PoisonError::into_inner) = Phase::Unavailable;
    }
}

/// Whether the portal binds hotkeys (or will, once its session is open), so the global
/// shortcut plugin must not.
pub fn handles() -> bool {
    PORTAL.get().is_some_and(|portal| {
        matches!(
            *portal.phase.lock().unwrap_or_else(PoisonError::into_inner),
            Phase::Opening | Phase::Open(_)
        )
    })
}

/// How global hotkeys reach Spellbar here, for Settings and onboarding.
pub fn support() -> HotkeySupport {
    if permissions::session() != Session::Wayland {
        return HotkeySupport::Native;
    }
    match PORTAL.get().map(|portal| {
        matches!(
            *portal.phase.lock().unwrap_or_else(PoisonError::into_inner),
            Phase::Unavailable
        )
    }) {
        Some(true) => HotkeySupport::Unavailable,
        _ => HotkeySupport::Portal,
    }
}

/// Opens the desktop's settings for Spellbar's shortcuts, where the portal can.
///
/// # Errors
///
/// When there is no session, or the portal cannot open them.
pub fn configure() -> Result<(), String> {
    let session = match &*portal()
        .phase
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
    {
        Phase::Open(session) => Arc::clone(session),
        _ => return Err("The desktop portal does not manage Spellbar's hotkeys".into()),
    };
    session.configure().map_err(|error| error.to_string())
}

/// Sets the bar's hotkey the portal binds.
pub fn set_bar(hotkey: Option<spellbar_core::protocol::Hotkey>) {
    update(|wanted| wanted.bar = hotkey);
}

/// Sets the item hotkeys the portal binds: item ID, chord and title.
pub fn set_items(items: Vec<(String, spellbar_core::protocol::Hotkey, String)>) {
    update(|wanted| wanted.items = items);
}

fn update(change: impl FnOnce(&mut Wanted)) {
    let portal = portal();
    let changed = {
        let mut wanted = portal.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        let before = wanted.clone();
        change(&mut wanted);
        *wanted != before
    };
    if changed {
        *portal.dirty.lock().unwrap_or_else(PoisonError::into_inner) = true;
        portal.changed.notify_all();
    }
}

/// Opens the session, then binds whatever is wanted each time it changes.
fn run(app: &AppHandle) {
    let portal = portal();
    let presses = app.clone();
    let app_id = app.config().identifier.clone();
    let session = match PortalShortcuts::open(&app_id, move |id| pressed(&presses, id)) {
        Ok(session) => Arc::new(session),
        Err(error) => {
            log::warn!(
                "global hotkeys on Wayland need the desktop's global shortcuts portal ({error}); \
                 bind `spellbar toggle` in the desktop's keyboard settings instead"
            );
            *portal.phase.lock().unwrap_or_else(PoisonError::into_inner) = Phase::Unavailable;
            fall_back(app);
            return;
        }
    };
    *portal.phase.lock().unwrap_or_else(PoisonError::into_inner) =
        Phase::Open(Arc::clone(&session));
    // Bind what was wanted while the session opened, then every change.
    *portal.dirty.lock().unwrap_or_else(PoisonError::into_inner) = true;
    loop {
        {
            let mut dirty = portal.dirty.lock().unwrap_or_else(PoisonError::into_inner);
            while !*dirty {
                dirty = portal
                    .changed
                    .wait(dirty)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            *dirty = false;
        }
        let requests = portal
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .requests();
        match session.bind(&requests) {
            Ok(bound) => {
                let missing: Vec<&str> = requests
                    .iter()
                    .filter(|request| !bound.iter().any(|shortcut| shortcut.id == request.id))
                    .map(|request| request.description.as_str())
                    .collect();
                if !missing.is_empty() {
                    log::info!("the desktop did not bind: {}", missing.join(", "));
                }
            }
            Err(error) => {
                log::warn!("the desktop did not bind Spellbar's hotkeys: {error}");
                crate::hud::show_failure(app, "Hotkeys Not Confirmed");
            }
        }
    }
}

/// The desktop has no portal: register the wanted hotkeys with the plugin after all.
fn fall_back(app: &AppHandle) {
    let wanted = portal()
        .wanted
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let app = app.clone();
    let main = app.clone();
    let scheduled = main.run_on_main_thread(move || {
        if let Some(hotkey) = &wanted.bar
            && let Err(error) = crate::bar::set_hotkey(&app, Some(&hotkey.to_string()))
        {
            log::warn!("{error}");
        }
        if let Some(state) = app.try_state::<AppState>()
            && let Some(hotkeys) = state.hotkeys()
        {
            hotkeys.register_again();
        }
    });
    if let Err(error) = scheduled {
        log::error!("could not register hotkeys after all: {error}");
    }
}

/// A shortcut of the session was pressed.
fn pressed(app: &AppHandle, id: &str) {
    if id == BAR {
        let handle = app.clone();
        let scheduled = app.run_on_main_thread(move || {
            let tried = crate::bar::hotkey()
                .is_some_and(|text| crate::onboarding::bar_hotkey_pressed(&handle, &text));
            if !tried {
                crate::bar::toggle(&handle);
            }
        });
        if let Err(error) = scheduled {
            log::warn!("could not toggle the bar: {error}");
        }
    } else if let Some(item) = id.strip_prefix(ITEM)
        && let Some(state) = app.try_state::<AppState>()
        && let Some(hotkeys) = state.hotkeys()
    {
        hotkeys.pressed_item(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_the_bar_and_every_item() {
        let hotkey = |text: &str| text.parse().expect("a hotkey");
        let wanted = Wanted {
            bar: Some(hotkey("Alt+Space")),
            items: vec![(
                "apps:firefox.desktop".into(),
                hotkey("Ctrl+Alt+F"),
                "Firefox".into(),
            )],
        };
        let requests = wanted.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].id, "bar");
        assert_eq!(requests[0].preferred_trigger, "ALT+space");
        assert_eq!(requests[1].id, "item:apps:firefox.desktop");
        assert_eq!(requests[1].preferred_trigger, "CTRL+ALT+f");
        assert!(requests[1].description.ends_with(": Firefox"));
        assert!(Wanted::default().requests().is_empty());
    }
}
