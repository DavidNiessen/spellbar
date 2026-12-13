//! The user's settings for items (favorites, aliases, hotkeys) and the global hotkeys that
//! run items (BAR-8, APP-2).
//!
//! Hotkeys are registered through the same global shortcut plugin as the bar's own hotkey:
//! every press arrives in [`crate::bar::hotkey_plugin`]'s handler, which toggles the bar for
//! its hotkey and hands every other one to [`Hotkeys::pressed`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use spellbar_builtins::customize::{
    CommandsFile, CommandsStore, HotkeyHost, HotkeyMode, ItemSettings,
};
use spellbar_config::{ConfigStore, FileWatch, UserFile};
use spellbar_core::protocol::Hotkey;
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{ActionContext, ActionOutcome, Item, ItemId, ItemKind, SearchEngine};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use tauri_specta::Event as _;

use crate::ipc::{PendingConfirmation, PresentedView, ResultsChanged};
use crate::links::{self, Origin, Plan};
use crate::state::AppState;
use crate::{bar, commands, hud, route};

/// Name of the commands file in the app's config folder.
const COMMANDS_FILE: &str = "commands.toml";
/// The commands file as the app runs it. Dropping it stops following the file.
pub struct CustomizeRuntime {
    /// Favorites, aliases and hotkeys, applied to the engine.
    pub items: Arc<ItemSettings>,
    /// The hotkeys that run items.
    pub hotkeys: Arc<Hotkeys>,
    _watch: Option<FileWatch>,
}

/// Opens the commands file, applies it and registers the item hotkeys.
pub fn start(
    app: &AppHandle,
    engine: &Arc<SearchEngine>,
    apps: &Arc<ApplicationsProvider>,
) -> Result<CustomizeRuntime, Box<dyn std::error::Error>> {
    let dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&dir)?;

    let store: Arc<CommandsStore> = Arc::new(ConfigStore::<CommandsFile>::open(UserFile::new(
        dir.join(COMMANDS_FILE),
    )));
    let watch = store
        .watch()
        .inspect_err(|error| log::warn!("not watching the commands file: {error}"))
        .ok();
    let hotkeys = Arc::new(Hotkeys::new(app.clone()));
    let items = ItemSettings::install(&store, engine, Arc::clone(&hotkeys) as _);
    hotkeys.sync(&items.hotkeys(), false);
    // How applications start (APP-2): Open, aliases and hotkeys all run Open.
    apps.set_launch(store.read(CommandsFile::app_launch));
    let weak_apps = Arc::downgrade(apps);
    let weak_store = Arc::downgrade(&store);
    store.on_change(move || {
        if let (Some(apps), Some(store)) = (weak_apps.upgrade(), weak_store.upgrade()) {
            apps.set_launch(store.read(CommandsFile::app_launch));
        }
    });

    // After the engine took the change (ItemSettings listens first): re-register hotkeys and
    // let the bar search again, so new aliases, favorites and hotkeys show right away.
    let (weak_items, weak_hotkeys, handle) = (
        Arc::downgrade(&items),
        Arc::downgrade(&hotkeys),
        app.clone(),
    );
    store.on_change(move || {
        if let (Some(items), Some(hotkeys)) = (weak_items.upgrade(), weak_hotkeys.upgrade()) {
            hotkeys.sync(&items.hotkeys(), true);
        }
        if let Err(error) = ResultsChanged.emit_to(&handle, bar::LABEL) {
            log::warn!("could not notify the bar: {error}");
        }
        crate::settings::ipc::commands_changed(&handle);
    });

    Ok(CustomizeRuntime {
        items,
        hotkeys,
        _watch: watch,
    })
}

/// The commands file's hotkeys, then the others' whose chord the file does not use.
fn merged(file: &[Wanted], extra: &[Wanted]) -> Vec<Wanted> {
    let mut all = file.to_vec();
    for wanted in extra {
        if all.iter().any(|(_, hotkey, _)| *hotkey == wanted.1) {
            log::warn!(
                "{} is the hotkey of {} in the commands file; not giving it to {}",
                wanted.1,
                all.iter()
                    .find(|(_, hotkey, _)| *hotkey == wanted.1)
                    .map_or("", |(item, _, _)| item.as_str()),
                wanted.0
            );
            continue;
        }
        all.push(wanted.clone());
    }
    all
}

/// What a registered hotkey runs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Binding {
    item: ItemId,
    hotkey: Hotkey,
    mode: HotkeyMode,
}

/// A hotkey wanted for an item.
type Wanted = (ItemId, Hotkey, HotkeyMode);

/// The global hotkeys that run items: those of the commands file, and those other features
/// add (workflow hotkey triggers). The commands file wins when both want the same chord.
pub struct Hotkeys {
    app: AppHandle,
    /// Registered hotkeys by shortcut ID.
    bindings: Mutex<HashMap<u32, (Shortcut, Binding)>>,
    /// What the commands file and the other features want: (file, others).
    wanted: Mutex<(Vec<Wanted>, Vec<Wanted>)>,
}

impl std::fmt::Debug for Hotkeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hotkeys").finish_non_exhaustive()
    }
}

/// The shortcut the platform layer registers for a hotkey.
fn shortcut(hotkey: &Hotkey) -> Result<Shortcut, String> {
    hotkey
        .to_string()
        .parse()
        .map_err(|error| format!("{hotkey} cannot be registered: {error}"))
}

impl Hotkeys {
    fn new(app: AppHandle) -> Self {
        Self {
            app,
            bindings: Mutex::new(HashMap::new()),
            wanted: Mutex::new((Vec::new(), Vec::new())),
        }
    }

    /// Sets the hotkeys of the commands file and registers them with the others.
    fn sync(&self, file: &[Wanted], report: bool) {
        let all = {
            let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
            wanted.0 = file.to_vec();
            merged(&wanted.0, &wanted.1)
        };
        self.register(&all, report);
    }

    /// Sets the hotkeys other features want (workflow hotkey triggers) and registers them
    /// with the commands file's.
    pub fn set_extra(&self, extra: Vec<Wanted>, report: bool) {
        let all = {
            let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
            if wanted.1 == extra {
                return;
            }
            wanted.1 = extra;
            merged(&wanted.0, &wanted.1)
        };
        self.register(&all, report);
    }

    /// Registers the wanted hotkeys again, with the global shortcut plugin when the desktop
    /// portal turned out not to bind them (Wayland without the portal).
    pub fn register_again(&self) {
        let all = {
            let wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
            merged(&wanted.0, &wanted.1)
        };
        self.register(&all, false);
    }

    /// Runs the item the desktop portal reports a press for (Wayland).
    pub fn pressed_item(&self, item: &str) {
        let binding = {
            let wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
            merged(&wanted.0, &wanted.1)
                .into_iter()
                .find(|(id, _, _)| id.as_str() == item)
                .map(|(item, hotkey, mode)| Binding { item, hotkey, mode })
        };
        let Some(binding) = binding else {
            log::debug!("the desktop reported a hotkey of {item}, which has none now");
            return;
        };
        let app = self.app.clone();
        let spawned = std::thread::Builder::new()
            .name("item-hotkey".into())
            .spawn(move || run_item(&app, &binding));
        if let Err(error) = spawned {
            log::error!("could not run a hotkey: {error}");
        }
    }

    /// Registers exactly these hotkeys: new ones are registered, removed and changed ones
    /// unregistered. Hotkeys the operating system refuses are logged, and shown in the HUD
    /// when `report` is set (after an edit, rather than at start). On Wayland the desktop
    /// portal binds them instead.
    fn register(&self, wanted: &[Wanted], report: bool) {
        if crate::portal_hotkeys::handles() {
            let engine = self
                .app
                .try_state::<AppState>()
                .map(|state| Arc::clone(&state.engine));
            crate::portal_hotkeys::set_items(
                wanted
                    .iter()
                    .map(|(item, hotkey, _)| {
                        let title = engine
                            .as_ref()
                            .and_then(|engine| engine.item(item))
                            .map_or_else(|| item.to_string(), |found| found.title);
                        (item.to_string(), hotkey.clone(), title)
                    })
                    .collect(),
            );
            return;
        }
        let mut wanted_by_id: HashMap<u32, (Shortcut, Binding)> = HashMap::new();
        for (item, hotkey, mode) in wanted {
            match shortcut(hotkey) {
                Ok(shortcut) => {
                    wanted_by_id.insert(
                        shortcut.id(),
                        (
                            shortcut,
                            Binding {
                                item: item.clone(),
                                hotkey: hotkey.clone(),
                                mode: *mode,
                            },
                        ),
                    );
                }
                Err(message) => log::warn!("{message}"),
            }
        }
        let manager = self.app.global_shortcut();
        let mut bindings = self.bindings.lock().unwrap_or_else(PoisonError::into_inner);
        let stale: Vec<u32> = bindings
            .keys()
            .filter(|id| !wanted_by_id.contains_key(id))
            .copied()
            .collect();
        for id in stale {
            if let Some((shortcut, binding)) = bindings.remove(&id)
                && let Err(error) = manager.unregister(shortcut)
            {
                log::warn!("could not unregister {}: {error}", binding.hotkey);
            }
        }
        let mut refused = Vec::new();
        for (id, (shortcut, binding)) in wanted_by_id {
            if let Some(existing) = bindings.get_mut(&id) {
                // Same chord: only what it runs may have changed.
                existing.1 = binding;
                continue;
            }
            if bar::is_bar_shortcut(&shortcut) {
                log::warn!(
                    "{} is Spellbar's own hotkey; not giving it to {}",
                    binding.hotkey,
                    binding.item
                );
                refused.push(binding.hotkey.to_string());
                continue;
            }
            match manager.register(shortcut) {
                Ok(()) => {
                    log::info!("registered {} for {}", binding.hotkey, binding.item);
                    bindings.insert(id, (shortcut, binding));
                }
                Err(error) => {
                    log::warn!(
                        "could not register {} for {}: {error}",
                        binding.hotkey,
                        binding.item
                    );
                    refused.push(binding.hotkey.to_string());
                }
            }
        }
        drop(bindings);
        if report && !refused.is_empty() {
            hud::show_failure(
                &self.app,
                &format!("Could Not Register {}", refused.join(", ")),
            );
        }
    }

    /// Runs what `shortcut` is bound to, if anything. Called on the main thread; the work
    /// happens on a worker thread.
    pub fn pressed(&self, shortcut: &Shortcut) {
        let binding = self
            .bindings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&shortcut.id())
            .map(|(_, binding)| binding.clone());
        let Some(binding) = binding else {
            return;
        };
        let app = self.app.clone();
        let spawned = std::thread::Builder::new()
            .name("item-hotkey".into())
            .spawn(move || run_item(&app, &binding));
        if let Err(error) = spawned {
            log::error!("could not run a hotkey: {error}");
        }
    }
}

impl HotkeyHost for Hotkeys {
    fn check(&self, item: &ItemId, hotkey: &Hotkey) -> Result<(), String> {
        let shortcut = shortcut(hotkey)?;
        if bar::is_bar_shortcut(&shortcut) {
            return Err(format!("{hotkey} opens Spellbar"));
        }
        if crate::portal_hotkeys::handles() {
            // On Wayland the desktop decides when it binds the hotkey.
            return Ok(());
        }
        let owner = self
            .bindings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&shortcut.id())
            .map(|(_, binding)| binding.item.clone());
        if let Some(owner) = owner {
            // Ours already: the commands file decides who may have it.
            log::debug!("{hotkey} is registered for {owner}, asked for {item}");
            return Ok(());
        }
        // Ask the operating system: another application may have taken the chord.
        let manager = self.app.global_shortcut();
        match manager.register(shortcut) {
            Ok(()) => {
                if let Err(error) = manager.unregister(shortcut) {
                    log::warn!("could not unregister {hotkey} after checking it: {error}");
                }
                Ok(())
            }
            Err(error) => {
                log::info!("{hotkey} cannot be registered: {error}");
                let message = error.to_string();
                Err(if message.contains("already registered") {
                    format!("{hotkey} is taken by another application")
                } else {
                    format!("{hotkey} cannot be registered here: {message}")
                })
            }
        }
    }
}

/// Runs an item whose hotkey was pressed: its primary action, or for an application in
/// toggle mode, hides it when it is in front. An item that needs input first opens the bar
/// on it.
fn run_item(app: &AppHandle, binding: &Binding) {
    let state = app.state::<AppState>();
    let engine = &state.engine;
    let Some(item) = engine.item(&binding.item) else {
        log::warn!(
            "the hotkey {} runs {}, which is gone",
            binding.hotkey,
            binding.item
        );
        hud::show_failure(app, "The Command Is No Longer Available");
        return;
    };
    if binding.mode == HotkeyMode::Toggle
        && item.kind == ItemKind::Application
        && hide_if_in_front(&state, &item)
    {
        return;
    }
    // A command that needs its arguments opens the bar on them, prefilled with the values it
    // last ran with, as a link without values would.
    // A workflow's hotkey trigger runs it as such, unless its keyword wants arguments.
    if item.id.provider() == spellbar_builtins::workflows::PROVIDER
        && item.arguments.is_empty()
        && let Some(workflows) = &state.workflows
    {
        match workflows.workflows.run_by_hotkey(item.id.key()) {
            Ok(spellbar_core::Outcome::Push(view)) => {
                let view = engine.views().open(view);
                bar::present(
                    app,
                    PresentedView {
                        view,
                        icon: item.icon.clone(),
                    },
                );
            }
            Ok(_) => {}
            Err(error) => hud::show_failure(app, &error.to_string()),
        }
        return;
    }
    let remembered = engine.remembered_arguments(&item.id);
    if let Ok(Plan::Present {
        arguments, missing, ..
    }) = links::plan(&item, &[], Origin::CommandLine, &remembered)
    {
        route::present_item(app, engine, &item, arguments, missing, None);
        return;
    }
    let Some(action) = item.primary_action() else {
        return;
    };
    // Window commands act on the window in front, as when the bar opens.
    if !bar::is_visible(app) {
        state.windows.manager.note_front_window();
    }
    match engine.perform(&item.id, &action.id, &ActionContext::default()) {
        Ok(ActionOutcome::Confirm { confirmation }) => {
            // Ask in the bar; agreeing runs the action confirmed.
            let pending = PendingConfirmation {
                confirmation,
                from_action: true,
            };
            let arguments = vec![String::new(); item.arguments.len()];
            route::present_item(app, engine, &item, arguments, None, Some(pending));
        }
        Ok(outcome) => {
            if let Err(error) = engine.record_selection("", &item.id) {
                log::warn!("could not record the use of {}: {error}", item.id);
            }
            show_outcome(app, &state, &item, outcome);
        }
        Err(error) => hud::show_failure(app, &error.to_string()),
    }
}

/// Does what an action run by a hotkey asks for, with the bar hidden.
fn show_outcome(app: &AppHandle, state: &AppState, item: &Item, outcome: ActionOutcome) {
    match outcome {
        ActionOutcome::Push { view } => bar::present(
            app,
            PresentedView {
                view,
                icon: item.icon.clone(),
            },
        ),
        ActionOutcome::Toast { style, message } => match style {
            spellbar_core::ToastStyle::Success => hud::show(app, &message),
            spellbar_core::ToastStyle::Failure => hud::show_failure(app, &message),
        },
        ActionOutcome::Invalid { errors } => {
            let message = errors
                .message
                .or_else(|| errors.fields.first().map(|field| field.message.clone()))
                .unwrap_or_else(|| "Invalid Input".into());
            hud::show_failure(app, &message);
        }
        other => {
            if let Err(error) = commands::carry_out(app, state, &other) {
                hud::show_failure(app, &error.to_string());
            }
        }
    }
}

/// Hides an application whose window is in front, by minimizing its windows. Returns
/// whether it was in front.
fn hide_if_in_front(state: &AppState, item: &Item) -> bool {
    use spellbar_platform::window;

    let Some(entry) = state.apps.entry(&item.id) else {
        return false;
    };
    let front = match window::front_window() {
        Ok(Some(front)) => front,
        Ok(None) => return false,
        Err(error) => {
            log::debug!("cannot tell the window in front: {error}");
            return false;
        }
    };
    let windows = match window::windows() {
        Ok(windows) => windows,
        Err(error) => {
            log::debug!("cannot list windows: {error}");
            return false;
        }
    };
    let is_app =
        |info: &window::WindowInfo| spellbar_builtins::window::is_installed_app(&entry, &info.app);
    if !windows.iter().any(|info| info.id == front && is_app(info)) {
        return false;
    }
    for info in windows
        .iter()
        .filter(|info| is_app(info) && !info.minimized)
    {
        if let Err(error) = window::minimize(info.id) {
            log::warn!("could not hide a window of {}: {error}", item.title);
        }
    }
    true
}
