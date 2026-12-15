//! Applies `settings.toml` to the running app: at start, and after every change from the
//! settings window or by hand. Only what changed is touched.

use std::collections::HashSet;

use spellbar_builtins::general::Settings;
use spellbar_builtins::window::WindowPreferences;
use spellbar_core::{FallbackOrder, ItemId};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_specta::Event as _;

use super::SettingsChanged;
use crate::state::AppState;
use crate::{bar, hud, tray};

/// The bar's size and compact mode, search history, context awareness and the hyper key.
fn apply_bar(app: &AppHandle, state: &AppState, settings: &Settings, before: Option<&Settings>) {
    let changed = |same: fn(&Settings, &Settings) -> bool| {
        before.is_none_or(|before| !same(before, settings))
    };
    if changed(|a, b| a.bar.size == b.bar.size && a.bar.compact == b.bar.compact) {
        bar::set_layout(app, settings.bar.size, settings.bar.compact);
    }
    if changed(|a, b| a.bar.search_history == b.bar.search_history)
        && let Err(error) = state.engine.set_search_history(settings.bar.search_history)
    {
        log::warn!("could not forget the search history: {error}");
    }
    if changed(|a, b| a.bar.context_awareness == b.bar.context_awareness)
        && let Err(error) = state
            .engine
            .set_context_awareness(settings.bar.context_awareness)
    {
        log::warn!("could not forget what was learned in contexts: {error}");
    }
    if changed(|a, b| a.hyper_key == b.hyper_key) {
        state.hyper.apply(settings.hyper_key);
    }
}

/// Applies the settings file as it is now. Does nothing before the app state exists.
pub fn apply(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let runtime = state.settings_runtime();
    let settings = runtime.settings();
    let before = runtime.swap_applied(settings.clone());
    let starting = before.is_none();
    let changed = |same: fn(&Settings, &Settings) -> bool| {
        before
            .as_ref()
            .is_none_or(|before| !same(before, &settings))
    };

    if changed(|a, b| a.bar.hotkey == b.bar.hotkey) {
        let hotkey = settings.bar.hotkey().map(|hotkey| hotkey.to_string());
        if let Err(message) = bar::set_hotkey(app, hotkey.as_deref())
            && !starting
        {
            hud::show_failure(app, &message);
        }
    }
    apply_bar(app, &state, &settings, before.as_ref());
    // The tray menu shows the hotkey.
    if changed(|a, b| {
        a.general.show_in_tray == b.general.show_in_tray && a.bar.hotkey == b.bar.hotkey
    }) {
        tray::update(app, settings.general.show_in_tray);
    }
    if changed(|a, b| a.general.launch_at_login == b.general.launch_at_login) {
        launch_at_login(app, settings.general.launch_at_login);
    }
    if changed(|a, b| a.advanced == b.advanced) {
        log::set_max_level(settings.advanced.log_level.filter());
    }
    if changed(|a, b| a.fallbacks == b.fallbacks) {
        state.engine.set_fallback_order(FallbackOrder {
            order: settings
                .fallbacks
                .order
                .iter()
                .map(|id| ItemId::from(id.as_str()))
                .collect(),
            // Defaults the user's own order predates count as left out.
            disabled: settings
                .fallbacks
                .disabled
                .iter()
                .map(|id| ItemId::from(id.as_str()))
                .chain(settings.fallbacks.withheld().map(ItemId::from))
                .collect::<HashSet<_>>(),
        });
    }
    if changed(|a, b| a.window_management == b.window_management) {
        state.windows.manager.set_preferences(WindowPreferences {
            gap: settings.window_management.gap,
        });
        state
            .windows
            .menus
            .set_in_root(settings.window_management.menu_items_in_root);
    }
    if changed(|a, b| a.clipboard == b.clipboard) {
        state.apply_clipboard(&settings.clipboard);
    }
    if changed(|a, b| a.browsers == b.browsers) {
        crate::browsers::apply(&state.browsers, &settings.browsers);
    }
    if changed(|a, b| a.automations == b.automations) {
        state
            .automations
            .set_in_root(settings.automations.shortcuts_in_root);
    }
    if changed(|a, b| a.developer == b.developer) {
        state.developer.apply(&settings.developer);
    }
    if changed(|a, b| a.contacts == b.contacts && a.calendar == b.calendar) {
        state
            .pim
            .apply(&state.engine, &settings.contacts, &settings.calendar);
    }
    apply_utilities(app, &state, &settings, before.as_ref());
    if changed(|a, b| a.files == b.files) {
        state.apply_files(&settings.files);
    }
    if !starting
        && changed(|a, b| a.ai == b.ai)
        && let Some(ai) = &state.ai
    {
        ai.apply(&settings.ai);
    }
    // At start the plugins loaded with these settings already.
    if !starting
        && changed(|a, b| a.plugins == b.plugins)
        && let Some(plugins) = &state.plugins
    {
        crate::plugins::apply(plugins, &settings.plugins);
    }

    if !starting && let Err(error) = SettingsChanged(runtime.state()).emit(app) {
        log::warn!("could not announce the new settings: {error}");
    }
}

/// Starts Spellbar at login, or stops doing so, when that is not so already.
fn launch_at_login(app: &AppHandle, wanted: bool) {
    let autostart = app.autolaunch();
    match autostart.is_enabled() {
        Ok(enabled) if enabled == wanted => {}
        Ok(_) => {
            let result = if wanted {
                autostart.enable()
            } else {
                autostart.disable()
            };
            if let Err(error) = result {
                log::warn!("could not change launching at login: {error}");
                hud::show_failure(app, "Could Not Change Launch at Login");
            }
        }
        Err(error) => log::warn!("cannot tell whether Spellbar launches at login: {error}"),
    }
}

/// Notes and focus sessions (NOTE-1, FOCUS-1) follow their settings once the app runs; they
/// read them when they start.
fn apply_utilities(
    app: &AppHandle,
    state: &AppState,
    settings: &Settings,
    before: Option<&Settings>,
) {
    let Some(before) = before else {
        return;
    };
    if before.notes != settings.notes
        && let Some(notes) = &state.notes
    {
        notes.apply(app, &settings.notes);
    }
    if before.focus != settings.focus
        && let Some(focus) = &state.focus
    {
        focus.apply(app, &settings.focus);
    }
}
