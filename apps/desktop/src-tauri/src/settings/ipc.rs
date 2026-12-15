//! The commands the settings window uses. Each one edits a file in the config folder through
//! the same code the bar's actions use, or reports the state of a feature; nothing here keeps
//! state of its own.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spellbar_builtins::customize::launch;
use spellbar_builtins::customize::{EnvVar, HotkeyMode, LaunchPreset, LaunchSettings, Refusal};
use spellbar_builtins::general::{EditError, SettingChange};
use spellbar_config::SaveError;
use spellbar_core::protocol::Hotkey;
use spellbar_core::providers::Command;
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Icon, Item, ItemId, ItemKind, Outcome, SectionKind,
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_specta::Event as _;

use super::{CommandsChanged, LABEL, SettingsState};
use crate::error::CommandError;
use crate::state::AppState;

/// The "Open Settings" command in root search, which ⌘, also runs in the bar.
pub fn open_settings_command(app: &AppHandle) -> Command {
    let app = app.clone();
    Command::new(
        "settings",
        "Open Settings",
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            let app = app.clone();
            std::thread::spawn(move || super::open(&app, None));
            Ok(ActionOutcome::Close.into())
        },
    )
    .with_subtitle("Spellbar")
    .with_icon(Icon::Glyph {
        name: "settings".into(),
    })
    .with_keywords(&["settings", "preferences", "options", "configure", "hotkey"])
}

/// Tells an open settings window that the commands file or the items changed.
pub fn commands_changed(app: &AppHandle) {
    if app.get_webview_window(LABEL).is_some()
        && let Err(error) = CommandsChanged.emit_to(app, LABEL)
    {
        log::warn!("could not notify the settings window: {error}");
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "called with whatever error a step returns"
)]
fn failed(message: impl ToString) -> CommandError {
    CommandError::Failed(message.to_string())
}

/// Opens the settings window at `page`, or the page it showed last.
#[tauri::command]
pub async fn open_settings(app: AppHandle, page: Option<String>) -> Result<(), CommandError> {
    super::open(&app, page.as_deref());
    Ok(())
}

/// The settings file: its values, problems and path.
#[tauri::command]
pub async fn settings_state(state: State<'_, AppState>) -> Result<SettingsState, CommandError> {
    Ok(state.settings_runtime().state())
}

/// Changes one setting in `settings.toml` and returns the file as it is now. A value the
/// file would not accept, and a bar hotkey another item or application has, are refused
/// with [`CommandError::InvalidArgument`] and the reason.
#[tauri::command]
pub async fn update_setting(
    app: AppHandle,
    state: State<'_, AppState>,
    change: SettingChange,
) -> Result<SettingsState, CommandError> {
    if let SettingChange::Hotkey(text) = &change
        && !text.trim().is_empty()
    {
        check_bar_hotkey(&app, &state, text).map_err(CommandError::InvalidArgument)?;
    }
    let runtime = state.settings_runtime();
    runtime
        .store
        .edit(|file| file.apply(&change))
        .map_err(|error| match error {
            SaveError::Edit(EditError::Invalid(message)) => CommandError::InvalidArgument(message),
            other => failed(other),
        })?;
    Ok(runtime.state())
}

/// Removes this system's override of a setting (`bar.hotkey`), so the value shared by every
/// system applies again (SET-3). Returns the file as it is now.
#[tauri::command]
pub async fn remove_setting_override(
    state: State<'_, AppState>,
    key: String,
) -> Result<SettingsState, CommandError> {
    let runtime = state.settings_runtime();
    runtime
        .store
        .edit(|file| file.remove_override(&key))
        .map_err(|error| match error {
            SaveError::Edit(EditError::Invalid(message)) => CommandError::InvalidArgument(message),
            other => failed(other),
        })?;
    Ok(runtime.state())
}

/// How global hotkeys reach Spellbar here: registered with the system, bound by the desktop
/// portal (Wayland), or not at all (Wayland without the portal), for the hotkey settings.
#[tauri::command]
pub fn hotkey_support() -> crate::portal_hotkeys::HotkeySupport {
    crate::portal_hotkeys::support()
}

/// Opens the desktop's settings for Spellbar's shortcuts (Wayland, portal version 2).
#[tauri::command]
pub async fn configure_desktop_hotkeys() -> Result<(), CommandError> {
    crate::portal_hotkeys::configure().map_err(CommandError::Failed)
}

/// Why `text` cannot be the bar's hotkey, if it cannot.
pub fn check_bar_hotkey(app: &AppHandle, state: &AppState, text: &str) -> Result<(), String> {
    let hotkey: Hotkey = text.parse().map_err(|error| format!("{error}"))?;
    if let Some((_, title)) = state.items().and_then(|items| items.hotkey_owner(&hotkey)) {
        return Err(format!("{hotkey} already runs {title}"));
    }
    crate::bar::check_hotkey(app, &hotkey.to_string())
}

/// One row of the commands table.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommandRow {
    /// Item ID.
    pub id: String,
    /// Title.
    pub title: String,
    /// The line under the title in the bar.
    pub subtitle: Option<String>,
    /// Icon.
    pub icon: Icon,
    /// The alias the item comes with, which the user's replaces.
    pub own_alias: Option<String>,
    /// The user's alias.
    pub alias: Option<String>,
    /// The user's global hotkey, as canonical text.
    pub hotkey: Option<String>,
    /// What the hotkey does to an app that is in front.
    pub hotkey_mode: HotkeyMode,
    /// Whether it shows in root search.
    pub enabled: bool,
    /// An application, whose hotkey can also hide it.
    pub application: bool,
    /// How an application starts; `None` for other items.
    pub launch: Option<LaunchForm>,
}

/// One way to start an application, as the settings window edits it: the arguments as one
/// line with shell quoting, the environment as `NAME=value` lines.
#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPresetForm {
    /// The preset's name; `None` for the default one.
    pub name: Option<String>,
    /// Arguments, quoted like a shell command line.
    pub arguments: String,
    /// Environment variables, one `NAME=value` per line.
    pub environment: String,
    /// The working folder, absolute or starting with `~`.
    pub working_directory: Option<String>,
    /// Start it with administrator rights.
    pub administrator: bool,
}

/// How an application starts (APP-2): Open's preset and the named ones.
#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchForm {
    /// What Open, the alias and the hotkey use.
    pub default: LaunchPresetForm,
    /// Named presets, each an "Open with …" action in the bar.
    pub presets: Vec<LaunchPresetForm>,
    /// Whether this computer can start the app with administrator rights (filled in by
    /// Spellbar, ignored when saving).
    pub can_run_elevated: bool,
}

impl LaunchPresetForm {
    fn from_preset(preset: &LaunchPreset) -> Self {
        Self {
            name: preset.name.clone(),
            arguments: launch::join_arguments(&preset.arguments),
            environment: preset
                .environment
                .iter()
                .map(|variable| format!("{}={}", variable.name, variable.value))
                .collect::<Vec<_>>()
                .join("\n"),
            working_directory: preset.working_directory.clone(),
            administrator: preset.administrator,
        }
    }

    fn to_preset(&self) -> Result<LaunchPreset, String> {
        let arguments = launch::split_arguments(&self.arguments)?;
        let mut environment = Vec::new();
        for line in self.environment.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let (name, value) = line.split_once('=').ok_or_else(|| {
                format!(
                    "Write each environment variable as NAME=value, not “{}”",
                    line.trim()
                )
            })?;
            environment.push(EnvVar {
                name: name.trim().to_owned(),
                value: value.to_owned(),
            });
        }
        Ok(LaunchPreset {
            name: self.name.clone(),
            arguments,
            environment,
            working_directory: self.working_directory.clone(),
            administrator: self.administrator,
        })
    }
}

impl LaunchForm {
    fn from_settings(settings: &LaunchSettings, can_run_elevated: bool) -> Self {
        Self {
            default: LaunchPresetForm::from_preset(&settings.default),
            presets: settings
                .presets
                .iter()
                .map(LaunchPresetForm::from_preset)
                .collect(),
            can_run_elevated,
        }
    }

    fn to_settings(&self) -> Result<LaunchSettings, String> {
        Ok(LaunchSettings {
            default: self.default.to_preset()?,
            presets: self
                .presets
                .iter()
                .map(LaunchPresetForm::to_preset)
                .collect::<Result<_, _>>()?,
        })
    }
}

/// The rows of one provider, or of several that belong together (a feature's items and its
/// commands).
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommandGroup {
    /// Stable ID, such as `apps`.
    pub id: String,
    /// Heading, such as "Applications".
    pub title: String,
    /// Rows, sorted by title.
    pub commands: Vec<CommandRow>,
}

/// The group a provider's items are listed in: ID, heading and place.
fn group_of(provider: &str, section: SectionKind) -> (&'static str, &'static str, u8) {
    match provider {
        "apps" => ("apps", "Applications", 0),
        "spellbar" | "web" => ("spellbar", "Spellbar", 1),
        "system" => ("system", "System", 2),
        "settings" => ("settings", "System Settings", 3),
        "window" => ("window", "Window Management", 4),
        "clipboard" => ("clipboard", "Clipboard", 5),
        "files" | "search-files" | "recent" | "recent-files" => ("files", "Files", 6),
        "quicklinks" | "quicklink-commands" => ("quicklinks", "Quicklinks", 7),
        "snippets" | "snippet-commands" => ("snippets", "Snippets", 8),
        "scripts" | "script-commands" => ("scripts", "Scripts", 9),
        _ => match section {
            SectionKind::Plugins => ("plugins", "Plugins", 10),
            _ => ("other", "Other", 11),
        },
    }
}

/// The row of one item: its own settings from `settings` (the commands file's).
pub fn command_row(
    state: &AppState,
    item: &Item,
    settings: &[spellbar_builtins::customize::CommandSettings],
) -> CommandRow {
    let own = settings.iter().find(|command| command.id == item.id);
    CommandRow {
        id: item.id.to_string(),
        title: item.title.clone(),
        subtitle: item.subtitle.clone(),
        icon: item.icon.clone(),
        own_alias: item.alias.clone(),
        alias: own.and_then(|command| command.alias.clone()),
        hotkey: own.and_then(|command| command.hotkey.as_ref().map(ToString::to_string)),
        hotkey_mode: own.map_or(HotkeyMode::Open, |command| command.hotkey_mode),
        enabled: own.is_none_or(|command| command.enabled),
        application: item.kind == ItemKind::Application,
        launch: (item.kind == ItemKind::Application
            && item.id.provider() == spellbar_core::providers::applications::PROVIDER_ID)
            .then(|| {
                LaunchForm::from_settings(
                    &own.map(|command| command.launch.clone())
                        .unwrap_or_default(),
                    state.apps.can_run_elevated(item.id.key()),
                )
            }),
    }
}

/// The commands file's settings of every item that has any.
pub fn command_settings(state: &AppState) -> Vec<spellbar_builtins::customize::CommandSettings> {
    state
        .items()
        .map(|items| items.store().read(|file| file.commands().to_vec()))
        .unwrap_or_default()
}

/// Every root item, grouped, with the user's alias, hotkey and whether it is shown.
#[tauri::command]
pub async fn command_list(state: State<'_, AppState>) -> Result<Vec<CommandGroup>, CommandError> {
    let settings = command_settings(&state);
    let mut groups: Vec<(u8, CommandGroup)> = Vec::new();
    for (provider, section, items) in state.engine.catalog() {
        let (id, title, place) = group_of(&provider, section);
        let index = if let Some(index) = groups.iter().position(|(_, group)| group.id == id) {
            index
        } else {
            groups.push((
                place,
                CommandGroup {
                    id: id.to_owned(),
                    title: title.to_owned(),
                    commands: Vec::new(),
                },
            ));
            groups.len() - 1
        };
        let rows = &mut groups[index].1.commands;
        rows.extend(
            items
                .iter()
                .map(|item| command_row(&state, item, &settings)),
        );
    }
    groups.sort_by_key(|(place, _)| *place);
    Ok(groups
        .into_iter()
        .map(|(_, mut group)| {
            group
                .commands
                .sort_by_cached_key(|row| row.title.to_lowercase());
            group
        })
        .collect())
}

fn item_settings(
    state: &AppState,
) -> Result<&std::sync::Arc<spellbar_builtins::customize::ItemSettings>, CommandError> {
    state
        .items()
        .ok_or_else(|| failed("The commands file is not available"))
}

fn refused(refusal: Refusal) -> CommandError {
    match refusal {
        Refusal::Value(message) => CommandError::InvalidArgument(message),
        Refusal::File(message) => failed(message),
    }
}

/// Sets or removes an item's alias, with the checks of the bar's alias form.
#[tauri::command]
pub async fn set_command_alias(
    state: State<'_, AppState>,
    item_id: String,
    alias: Option<String>,
) -> Result<(), CommandError> {
    let items = item_settings(&state)?;
    let id = ItemId::from(item_id);
    match alias {
        Some(alias) => items.save_alias(&id, &alias).map_err(refused),
        None => items.remove_alias(&id).map_err(failed),
    }
}

/// Sets or removes an item's global hotkey, with the checks of the bar's hotkey form.
#[tauri::command]
pub async fn set_command_hotkey(
    state: State<'_, AppState>,
    item_id: String,
    hotkey: Option<String>,
    mode: HotkeyMode,
) -> Result<(), CommandError> {
    let items = item_settings(&state)?;
    let id = ItemId::from(item_id);
    match hotkey {
        Some(hotkey) => items.save_hotkey(&id, &hotkey, mode).map_err(refused),
        None => items.remove_hotkey(&id).map_err(failed),
    }
}

/// Sets how an application starts (APP-2): Open's arguments, environment, working folder
/// and administrator rights, and its named presets. Running as administrator is refused
/// where this computer cannot do it.
#[tauri::command]
pub async fn set_command_launch(
    state: State<'_, AppState>,
    item_id: String,
    launch: LaunchForm,
) -> Result<(), CommandError> {
    let id = ItemId::from(item_id);
    let settings = launch
        .to_settings()
        .map_err(CommandError::InvalidArgument)?;
    let elevated = settings.default.administrator
        || settings.presets.iter().any(|preset| preset.administrator);
    if elevated && !state.apps.can_run_elevated(id.key()) {
        return Err(CommandError::InvalidArgument(
            if cfg!(target_os = "macos") {
                "macOS does not let Spellbar start apps as administrator"
            } else if cfg!(target_os = "linux") {
                "Running as administrator needs pkexec (polkit), and Flatpak and Snap apps can't run elevated"
            } else {
                "This app can't run as administrator"
            }
            .into(),
        ));
    }
    item_settings(&state)?
        .save_launch(&id, settings)
        .map_err(refused)
}

/// Shows or hides an item in root search.
#[tauri::command]
pub async fn set_command_enabled(
    state: State<'_, AppState>,
    item_id: String,
    enabled: bool,
) -> Result<(), CommandError> {
    item_settings(&state)?
        .set_enabled(&ItemId::from(item_id), enabled)
        .map_err(failed)
}

/// A short alias Spellbar suggests for an item the user often finds by typing (BAR-16).
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuickKeyRow {
    /// Item ID.
    pub id: String,
    /// Title.
    pub title: String,
    /// The line under the title in the bar.
    pub subtitle: Option<String>,
    /// Icon.
    pub icon: Icon,
    /// The suggested alias.
    pub alias: String,
    /// What the user usually types to find the item.
    pub typed: String,
    /// How many times the user picked it.
    pub picks: u32,
}

/// How many quick keys Settings suggests at once.
const QUICK_KEY_LIMIT: usize = 5;

/// The quick keys worth suggesting now, most used items first (BAR-16).
#[tauri::command]
pub async fn quick_key_suggestions(
    state: State<'_, AppState>,
) -> Result<Vec<QuickKeyRow>, CommandError> {
    Ok(state
        .engine
        .quick_key_suggestions(QUICK_KEY_LIMIT)
        .into_iter()
        .map(|suggestion| QuickKeyRow {
            id: suggestion.item.id.to_string(),
            title: suggestion.item.title,
            subtitle: suggestion.item.subtitle,
            icon: suggestion.item.icon,
            alias: suggestion.alias,
            typed: suggestion.typed,
            picks: suggestion.picks,
        })
        .collect())
}

/// Stops suggesting a quick key for an item, until ranking is reset (BAR-16).
#[tauri::command]
pub async fn dismiss_quick_key(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<(), CommandError> {
    state
        .engine
        .dismiss_quick_key(&ItemId::from(item_id))
        .map_err(failed)
}

/// A command as the fallback list shows it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FallbackRow {
    /// Item ID.
    pub id: String,
    /// Title.
    pub title: String,
    /// What it belongs to, such as "Quicklinks".
    pub subtitle: Option<String>,
    /// Icon.
    pub icon: Icon,
    /// Offered for queries.
    pub enabled: bool,
    /// A fallback of its own, rather than a command the user added.
    pub built_in: bool,
}

/// The fallback commands in the user's order, and the commands that could become one.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FallbackList {
    /// The fallbacks, first to last, enabled or not.
    pub fallbacks: Vec<FallbackRow>,
    /// Commands whose first argument takes text and are not in the list yet.
    pub candidates: Vec<FallbackRow>,
}

fn fallback_row(item: &Item, enabled: bool, built_in: bool) -> FallbackRow {
    FallbackRow {
        id: item.id.to_string(),
        title: item.title.clone(),
        subtitle: item.subtitle.clone(),
        icon: item.icon.clone(),
        enabled,
        built_in,
    }
}

/// The fallback list (BAR-7) as the settings file orders it.
#[tauri::command]
pub async fn fallback_list(state: State<'_, AppState>) -> Result<FallbackList, CommandError> {
    let choice = state.settings().fallbacks;
    // Defaults the user's own order predates are offered to add, as other commands are.
    let withheld: Vec<&str> = choice.withheld().collect();
    let own: Vec<Item> = state
        .engine
        .default_fallbacks()
        .into_iter()
        .filter(|item| !withheld.contains(&item.id.as_str()))
        .collect();
    let catalog: Vec<Item> = state
        .engine
        .catalog()
        .into_iter()
        .flat_map(|(_, _, items)| items.to_vec())
        .collect();
    let takes_text = |item: &Item| {
        item.arguments
            .first()
            .is_some_and(|argument| argument.kind == spellbar_core::ArgumentKind::Text)
    };
    let enabled = |id: &str| !choice.disabled.iter().any(|disabled| disabled == id);
    let mut fallbacks: Vec<FallbackRow> = Vec::new();
    for id in &choice.order {
        if fallbacks.iter().any(|row| row.id == *id) {
            continue;
        }
        if let Some(item) = own.iter().find(|item| item.id.as_str() == id) {
            fallbacks.push(fallback_row(item, enabled(id), true));
        } else if let Some(item) = catalog
            .iter()
            .find(|item| item.id.as_str() == id && takes_text(item))
        {
            fallbacks.push(fallback_row(item, enabled(id), false));
        }
    }
    for item in &own {
        if !fallbacks.iter().any(|row| row.id == item.id.as_str()) {
            fallbacks.push(fallback_row(item, enabled(item.id.as_str()), true));
        }
    }
    let mut candidates: Vec<FallbackRow> = catalog
        .iter()
        .filter(|item| takes_text(item) && !fallbacks.iter().any(|row| row.id == item.id.as_str()))
        .map(|item| fallback_row(item, true, false))
        .collect();
    candidates.sort_by_cached_key(|row| row.title.to_lowercase());
    Ok(FallbackList {
        fallbacks,
        candidates,
    })
}

/// The clipboard history at a glance.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardStatus {
    /// The history could be opened (it needs its encryption key).
    pub available: bool,
    /// Copies are being recorded.
    pub watching: bool,
    /// Clips in the history.
    pub clips: u32,
    /// Pinned clips among them.
    pub pinned: u32,
}

/// How many clips the history holds and whether it records copies.
#[tauri::command]
pub async fn clipboard_status(state: State<'_, AppState>) -> Result<ClipboardStatus, CommandError> {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Ok(match &state.clipboard {
        Some(service) => {
            let (clips, pinned) = service.counts();
            ClipboardStatus {
                available: true,
                watching: service.is_watching(),
                clips: count(clips),
                pinned: count(pinned),
            }
        }
        None => ClipboardStatus {
            available: false,
            watching: false,
            clips: 0,
            pinned: 0,
        },
    })
}

/// Deletes the clipboard history, or every unpinned clip. Returns how many were deleted.
#[tauri::command]
pub async fn clear_clipboard_history(
    state: State<'_, AppState>,
    keep_pinned: bool,
) -> Result<u32, CommandError> {
    let service = state
        .clipboard
        .as_ref()
        .ok_or_else(|| failed("Clipboard history is not available"))?;
    let deleted = service.clear(keep_pinned)?;
    Ok(u32::try_from(deleted).unwrap_or(u32::MAX))
}

/// An installed application, to pick for a list.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppChoice {
    /// What goes into the list: the bundle identifier on macOS, the name elsewhere, which
    /// is how windows and copies name their application there.
    pub value: String,
    /// The app's name.
    pub name: String,
    /// Its icon.
    pub icon: Icon,
}

/// The installed applications, by name.
#[tauri::command]
pub async fn installed_apps(state: State<'_, AppState>) -> Result<Vec<AppChoice>, CommandError> {
    let mut apps: Vec<AppChoice> = state
        .apps
        .entries()
        .into_iter()
        .map(|entry| AppChoice {
            value: if cfg!(target_os = "macos") {
                entry.id.as_str().to_owned()
            } else {
                entry.name.clone()
            },
            icon: Icon::App {
                app_id: entry.id.as_str().to_owned(),
            },
            name: entry.name,
        })
        .collect();
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.value == b.value);
    Ok(apps)
}

/// A browser profile Spellbar reads bookmarks from.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSource {
    /// The browser's name.
    pub browser: String,
    /// The profile, empty when the browser has only one.
    pub profile: String,
    /// Bookmarks read from it.
    pub bookmarks: u32,
    /// Why it could not be read, if it could not.
    pub problem: Option<String>,
}

/// The browser profiles bookmarks were read from at the last reading.
#[tauri::command]
pub async fn browser_sources(
    state: State<'_, AppState>,
) -> Result<Vec<BrowserSource>, CommandError> {
    Ok(state
        .browsers
        .sources()
        .into_iter()
        .map(|source| BrowserSource {
            browser: source.browser.name().to_owned(),
            profile: source.profile,
            bookmarks: u32::try_from(source.bookmarks).unwrap_or(u32::MAX),
            problem: source.problem,
        })
        .collect())
}

/// The browsers Spellbar reads on this system, by name, whether installed or not.
#[tauri::command]
pub async fn readable_browsers() -> Result<Vec<String>, CommandError> {
    Ok(
        spellbar_builtins::browsers::Browser::on(spellbar_builtins::browsers::Os::current())
            .map(|browser| browser.name().to_owned())
            .collect(),
    )
}

/// Whether Spellbar may read a source of contacts or calendars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PimAccess {
    /// It can be read.
    Granted,
    /// The user has not been asked yet.
    NotDetermined,
    /// The user said no; only the system settings can change that.
    Denied,
    /// This system or build cannot read it.
    Unavailable,
}

/// A source of contacts or calendars, for the settings window.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PimSource {
    /// Its name: "Contacts", "vCard Files", "Evolution Data Server".
    pub name: String,
    /// Whether Spellbar may read it.
    pub access: PimAccess,
    /// Contacts, or calendars, read from it.
    pub count: u32,
    /// Why it cannot be read, if it cannot.
    pub problem: Option<String>,
}

/// A calendar the user can hide from the schedule.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CalendarChoice {
    /// Its ID, as `[calendar] hidden` lists it.
    pub id: String,
    /// Its name.
    pub title: String,
    /// The account or folder it belongs to.
    pub account: String,
    /// Its color as `#rrggbb`, when it has one.
    pub color: Option<String>,
    /// Left out of the schedule.
    pub hidden: bool,
}

/// What contacts and calendars read, for their settings page.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PimStatus {
    /// Where contacts come from.
    pub contact_sources: Vec<PimSource>,
    /// Where calendars come from.
    pub calendar_sources: Vec<PimSource>,
    /// Every calendar read, hidden ones too.
    pub calendars: Vec<CalendarChoice>,
    /// The folders read for vCard files when the settings name none.
    pub default_contact_folders: Vec<String>,
    /// The folders read for iCalendar files when the settings name none.
    pub default_calendar_folders: Vec<String>,
}

/// Contacts or calendars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PimKind {
    /// The address book.
    Contacts,
    /// The calendars.
    Calendars,
}

fn pim_access(access: &spellbar_platform::pim::Access) -> (PimAccess, Option<String>) {
    use spellbar_platform::pim::Access;
    match access {
        Access::Granted => (PimAccess::Granted, None),
        Access::NotDetermined => (PimAccess::NotDetermined, None),
        Access::Denied => (PimAccess::Denied, None),
        Access::Unavailable(why) => (PimAccess::Unavailable, Some(why.clone())),
    }
}

fn pim_status_of(state: &AppState) -> PimStatus {
    let source = |name: String,
                  access: spellbar_platform::pim::Access,
                  count: usize,
                  problem: Option<String>| {
        let (access, why) = pim_access(&access);
        PimSource {
            name,
            access,
            count: u32::try_from(count).unwrap_or(u32::MAX),
            problem: problem.or(why),
        }
    };
    let hidden = state.settings().calendar.hidden;
    PimStatus {
        contact_sources: state
            .pim
            .contacts
            .sources()
            .into_iter()
            .map(|found| source(found.name, found.access, found.contacts, found.problem))
            .collect(),
        calendar_sources: state
            .pim
            .calendars
            .sources()
            .into_iter()
            .map(|found| source(found.name, found.access, found.calendars, found.problem))
            .collect(),
        calendars: state
            .pim
            .calendars
            .calendars()
            .into_iter()
            .map(|calendar| CalendarChoice {
                hidden: hidden.contains(&calendar.id),
                id: calendar.id,
                title: calendar.title,
                account: calendar.account,
                color: calendar.color,
            })
            .collect(),
        default_contact_folders: crate::pim::default_contact_folders(),
        default_calendar_folders: crate::pim::default_calendar_folders(),
    }
}

/// The sources of contacts and calendars as read last, and every calendar.
#[tauri::command]
pub async fn pim_status(state: State<'_, AppState>) -> Result<PimStatus, CommandError> {
    Ok(pim_status_of(&state))
}

/// Asks for access to the system's contacts or calendars where the system asks, and reads
/// them again. The window asks for the status again a moment later.
#[tauri::command]
pub async fn request_pim_access(
    state: State<'_, AppState>,
    kind: PimKind,
) -> Result<PimStatus, CommandError> {
    let access = match kind {
        PimKind::Contacts => state.pim.contacts.request_access(),
        PimKind::Calendars => state.pim.calendars.request_access(),
    };
    if access == Some(spellbar_platform::pim::Access::Denied) {
        let permission = match kind {
            PimKind::Contacts => spellbar_platform::Permission::Contacts,
            PimKind::Calendars => spellbar_platform::Permission::Calendars,
        };
        if let Some(url) = spellbar_platform::permissions::settings_url(permission) {
            spellbar_platform::shell::open_url(url)
                .map_err(|error| CommandError::Failed(error.to_string()))?;
        }
    }
    Ok(pim_status_of(&state))
}

/// The editor and terminal developer commands use, and the usual project folders.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DeveloperTools {
    /// The editor projects open in: the one the settings name, else a known one.
    pub editor: Option<AppChoice>,
    /// The terminal: the one the settings name, else a known one.
    pub terminal: Option<AppChoice>,
    /// The folders searched for projects when the settings name none.
    pub default_roots: Vec<String>,
}

/// The editor and terminal in use, and the default project folders.
#[tauri::command]
pub async fn developer_tools(state: State<'_, AppState>) -> Result<DeveloperTools, CommandError> {
    let choice = |entry: spellbar_platform::apps::AppEntry| AppChoice {
        value: if cfg!(target_os = "macos") {
            entry.id.as_str().to_owned()
        } else {
            entry.name.clone()
        },
        icon: Icon::App {
            app_id: entry.id.as_str().to_owned(),
        },
        name: entry.name,
    };
    let (editor, terminal) = state.developer.tools();
    Ok(DeveloperTools {
        editor: editor.map(choice),
        terminal: terminal.map(choice),
        default_roots: crate::developer::default_roots(),
    })
}

/// What the file index is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum IndexPhase {
    /// File search could not start.
    Unavailable,
    /// Reading the saved index.
    Loading,
    /// Reading the folders for the first time, or again after a change of settings.
    Crawling,
    /// Checking the saved index against the folders.
    Verifying,
    /// Complete and following changes.
    Ready,
}

/// The file index at a glance.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileIndexStatus {
    /// What it is doing.
    pub phase: IndexPhase,
    /// Files and folders indexed.
    pub entries: u32,
    /// Every indexed folder is watched for changes.
    pub watching: bool,
    /// The index is full and stopped growing.
    pub limit_reached: bool,
    /// The folders indexed when the settings name none.
    pub default_roots: Vec<String>,
    /// The ignore file's path.
    pub ignore_path: Option<String>,
    /// The system's index of file contents (FILE-6); `None` while file search is unavailable.
    pub content_index: Option<ContentIndexStatus>,
    /// Spellbar's own content index (FILE-3); `None` while file search is unavailable.
    pub own_content_index: Option<OwnContentIndexStatus>,
    /// Text recognition for images and screenshots (FILE-5, CLIP-3).
    pub ocr: OcrStatus,
}

/// What Spellbar's content index is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ContentPhase {
    /// Turned off.
    Off,
    /// Waiting for the file index.
    Waiting,
    /// Reading files.
    Indexing,
    /// Waiting for a charger.
    PausedOnBattery,
    /// Complete and following changes.
    Ready,
}

/// Spellbar's own content index at a glance.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OwnContentIndexStatus {
    /// What it is doing.
    pub phase: ContentPhase,
    /// Files in the index.
    pub indexed: f64,
    /// Files waiting to be read.
    pub pending: f64,
    /// Files whose text could not be read.
    pub failed: f64,
    /// Bytes on disk.
    pub disk_bytes: f64,
}

/// Text recognition on this computer.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OcrStatus {
    /// The engine: "Vision", "Windows OCR", "Tesseract".
    pub engine: String,
    /// It can recognise text.
    pub available: bool,
    /// Why it cannot, and what to do.
    pub problem: Option<String>,
}

impl OcrStatus {
    fn now() -> Self {
        let status = spellbar_platform::ocr::status();
        Self {
            engine: status.engine.to_owned(),
            available: status.available,
            problem: status.problem,
        }
    }
}

/// A count as a JavaScript number.
#[expect(clippy::cast_precision_loss, reason = "counts stay far below 2^53")]
fn count(value: u64) -> f64 {
    value as f64
}

/// The system's index of file contents.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ContentIndexStatus {
    /// Its name: "Windows Search", "LocalSearch"…
    pub name: String,
    /// It can answer.
    pub available: bool,
    /// Why it cannot, when it cannot.
    pub problem: Option<String>,
}

/// What the file index is doing.
#[tauri::command]
pub async fn file_index_status(
    state: State<'_, AppState>,
) -> Result<FileIndexStatus, CommandError> {
    let default_roots = spellbar_index::IndexPreferences::default()
        .roots
        .iter()
        .map(|root| root.display().to_string())
        .collect();
    let Some(files) = &state.files else {
        return Ok(FileIndexStatus {
            phase: IndexPhase::Unavailable,
            entries: 0,
            watching: false,
            limit_reached: false,
            default_roots,
            ignore_path: None,
            content_index: None,
            own_content_index: None,
            ocr: OcrStatus::now(),
        });
    };
    let own = files.content_index.status();
    let (available, problem) = match files.system_index.availability() {
        spellbar_platform::content_search::Availability::Available => (true, None),
        spellbar_platform::content_search::Availability::Unavailable(reason) => {
            (false, Some(reason))
        }
    };
    let status = files.index.status();
    Ok(FileIndexStatus {
        phase: match status.phase {
            spellbar_index::IndexPhase::Loading => IndexPhase::Loading,
            spellbar_index::IndexPhase::Crawling => IndexPhase::Crawling,
            spellbar_index::IndexPhase::Verifying => IndexPhase::Verifying,
            spellbar_index::IndexPhase::Ready => IndexPhase::Ready,
        },
        entries: u32::try_from(status.entries).unwrap_or(u32::MAX),
        watching: status.watching,
        limit_reached: status.limit_reached,
        default_roots,
        ignore_path: Some(files.ignore_path().display().to_string()),
        content_index: Some(ContentIndexStatus {
            name: files.system_index.name().to_owned(),
            available,
            problem,
        }),
        own_content_index: Some(OwnContentIndexStatus {
            phase: match own.phase {
                spellbar_content::ContentPhase::Off => ContentPhase::Off,
                spellbar_content::ContentPhase::Waiting => ContentPhase::Waiting,
                spellbar_content::ContentPhase::Indexing => ContentPhase::Indexing,
                spellbar_content::ContentPhase::PausedOnBattery => ContentPhase::PausedOnBattery,
                spellbar_content::ContentPhase::Ready => ContentPhase::Ready,
            },
            indexed: count(own.indexed),
            pending: count(own.pending),
            failed: count(own.failed),
            disk_bytes: count(own.disk_bytes),
        }),
        ocr: OcrStatus::now(),
    })
}

fn files(state: &AppState) -> Result<&crate::files::FilesRuntime, CommandError> {
    state
        .files
        .as_ref()
        .ok_or_else(|| failed("File search is not available"))
}

/// Reads every indexed folder again from scratch.
#[tauri::command]
pub async fn rebuild_file_index(state: State<'_, AppState>) -> Result<(), CommandError> {
    files(&state)?.index.rebuild();
    Ok(())
}

/// Reads every file's contents again for Spellbar's content index.
#[tauri::command]
pub async fn rebuild_content_index(state: State<'_, AppState>) -> Result<(), CommandError> {
    files(&state)?.content_index.rebuild();
    Ok(())
}

/// The text of `file-index.ignore`.
#[tauri::command]
pub async fn file_ignore_rules(state: State<'_, AppState>) -> Result<String, CommandError> {
    Ok(files(&state)?.ignore_rules())
}

/// Saves `file-index.ignore`; the index follows its new rules.
#[tauri::command]
pub async fn save_file_ignore_rules(
    state: State<'_, AppState>,
    rules: String,
) -> Result<(), CommandError> {
    files(&state)?.save_ignore_rules(&rules).map_err(failed)
}

/// Asks for a folder with the system's dialog, attached to the window that asks. `None`
/// when the user cancelled.
#[tauri::command]
pub async fn pick_folder(
    app: AppHandle,
    window: tauri::WebviewWindow,
    title: String,
) -> Result<Option<String>, CommandError> {
    let mut dialog = app.dialog().file().set_title(title).set_parent(&window);
    if let Ok(home) = app.path().home_dir() {
        dialog = dialog.set_directory(home);
    }
    Ok(dialog
        .blocking_pick_folder()
        .and_then(|path| path.into_path().ok())
        .map(|path| path.display().to_string()))
}

/// A folder of script commands.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScriptFolder {
    /// Where it is.
    pub path: String,
    /// The `scripts` folder in the config folder, which is always read.
    pub is_default: bool,
    /// Why it could not be read, if it could not.
    pub problem: Option<String>,
}

/// Snippets, quicklinks and script commands at a glance.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySummary {
    /// Snippets in `snippets.toml`.
    pub snippets: u32,
    /// Quicklinks in `quicklinks.toml`.
    pub quicklinks: u32,
    /// Script commands in all folders.
    pub scripts: u32,
    /// The script folders, the default one first.
    pub script_folders: Vec<ScriptFolder>,
    /// Problems of the three files, such as a file that does not parse.
    pub problems: Vec<String>,
}

/// Counts of snippets, quicklinks and scripts, and the script folders.
#[tauri::command]
pub async fn library_summary(state: State<'_, AppState>) -> Result<LibrarySummary, CommandError> {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut problems = Vec::new();
    let snippets = state.snippets.as_ref().map_or(0, |runtime| {
        if let Some(error) = runtime
            .store
            .problems()
            .into_iter()
            .find(|p| p.entry.is_none())
        {
            problems.push(format!("snippets.toml: {}", error.message));
        }
        count(runtime.store.snippets().len())
    });
    let quicklinks = state.quicklinks.as_ref().map_or(0, |runtime| {
        let store = runtime.quicklinks.store();
        if let Some(error) = store.error() {
            problems.push(format!("quicklinks.toml: {error}"));
        }
        count(store.entries().len())
    });
    let (scripts, script_folders) = state.scripts.as_ref().map_or((0, Vec::new()), |runtime| {
        let library = runtime.scripts.library();
        if let Some(error) = library.config_error() {
            problems.push(format!("scripts.toml: {error}"));
        }
        let folders = library
            .folders()
            .into_iter()
            .map(|folder| ScriptFolder {
                path: folder.path.display().to_string(),
                is_default: folder.is_default,
                problem: folder.problem,
            })
            .collect();
        (count(library.scripts().len()), folders)
    });
    Ok(LibrarySummary {
        snippets,
        quicklinks,
        scripts,
        script_folders,
        problems,
    })
}

fn script_library(
    state: &AppState,
) -> Result<&std::sync::Arc<spellbar_builtins::scripts::ScriptLibrary>, CommandError> {
    state
        .scripts
        .as_ref()
        .map(|runtime| runtime.scripts.library())
        .ok_or_else(|| failed("Script commands are not available"))
}

/// Adds a folder of script commands to `scripts.toml`.
#[tauri::command]
pub async fn add_script_folder(
    state: State<'_, AppState>,
    path: String,
) -> Result<(), CommandError> {
    script_library(&state)?
        .add_folder(Path::new(&path))
        .map(drop)
        .map_err(failed)
}

/// Removes a folder of script commands from `scripts.toml`; its files stay.
#[tauri::command]
pub async fn remove_script_folder(
    state: State<'_, AppState>,
    path: String,
) -> Result<(), CommandError> {
    script_library(&state)?
        .remove_folder(Path::new(&path))
        .map(drop)
        .map_err(failed)
}

/// A file or folder in the config folder the window can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConfigFile {
    /// The config folder itself.
    Folder,
    /// `settings.toml`.
    Settings,
    /// `commands.toml`.
    Commands,
    /// `snippets.toml`.
    Snippets,
    /// `quicklinks.toml`.
    Quicklinks,
    /// `scripts.toml`.
    Scripts,
    /// `file-index.ignore`.
    FileIgnore,
    /// `ai-commands.toml`.
    AiCommands,
    /// The folder with the downloaded AI models.
    Models,
    /// The folder with the app's log files.
    Logs,
}

/// How to show a [`ConfigFile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OpenMode {
    /// Select it in the file manager.
    Reveal,
    /// Open it in the default editor (folders in the file manager).
    Edit,
}

fn ai(state: &AppState) -> Result<std::sync::Arc<crate::ai::AiRuntime>, CommandError> {
    state
        .ai
        .clone()
        .ok_or_else(|| failed("On-device AI is not available"))
}

fn config_path(
    app: &AppHandle,
    state: &AppState,
    file: ConfigFile,
) -> Result<PathBuf, CommandError> {
    let dir = crate::paths::config_dir().map_err(failed)?;
    Ok(match file {
        ConfigFile::Folder => dir,
        ConfigFile::Settings => state.settings_runtime().store.path().to_path_buf(),
        ConfigFile::Commands => item_settings(state)?.store().path().to_path_buf(),
        ConfigFile::Snippets => state
            .snippets
            .as_ref()
            .map(|runtime| runtime.store.path().to_path_buf())
            .ok_or_else(|| failed("Snippets are not available"))?,
        ConfigFile::Quicklinks => state
            .quicklinks
            .as_ref()
            .map(|runtime| runtime.quicklinks.store().path().to_path_buf())
            .ok_or_else(|| failed("Quicklinks are not available"))?,
        ConfigFile::Scripts => script_library(state)?.config_path().to_path_buf(),
        ConfigFile::FileIgnore => files(state)?.ignore_path().to_path_buf(),
        ConfigFile::AiCommands => ai(state)?.ai.store().path().to_path_buf(),
        ConfigFile::Models => ai(state)?.models_dir().to_path_buf(),
        ConfigFile::Logs => app.path().app_log_dir().map_err(failed)?,
    })
}

/// Shows one of the config files: selected in the file manager, or open in the editor. A
/// file that does not exist yet is created empty first, so there is something to show.
#[tauri::command]
pub async fn open_config_file(
    app: AppHandle,
    state: State<'_, AppState>,
    file: ConfigFile,
    mode: OpenMode,
) -> Result<(), CommandError> {
    let path = config_path(&app, &state, file)?;
    let folder = matches!(
        file,
        ConfigFile::Folder | ConfigFile::Logs | ConfigFile::Models
    );
    if folder {
        std::fs::create_dir_all(&path).map_err(failed)?;
    } else if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        std::fs::write(&path, "").map_err(failed)?;
    }
    let result = match (mode, folder) {
        (OpenMode::Reveal, _) => spellbar_platform::shell::reveal(&path),
        (OpenMode::Edit, true) => spellbar_platform::shell::open_path(&path),
        (OpenMode::Edit, false) => spellbar_platform::shell::edit_file(&path),
    };
    result.map_err(failed)
}

/// Puts `text` on the clipboard, such as a path the settings window shows as `~/…`.
#[tauri::command]
pub async fn copy_text(state: State<'_, AppState>, text: String) -> Result<(), CommandError> {
    state.output.copy_text(&text).map_err(failed)
}

/// Forgets everything Spellbar learned about which results the user picks (BAR-3).
#[tauri::command]
pub async fn reset_all_ranking(state: State<'_, AppState>) -> Result<(), CommandError> {
    state.engine.reset_all_ranking().map_err(failed)
}

/// About the app.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// The version, such as `0.4.0`.
    pub version: String,
    /// The config folder.
    pub config_dir: String,
    /// The data folder (history, index, clipboard).
    pub data_dir: String,
}

/// The app's version and folders.
#[tauri::command]
pub async fn app_info(app: AppHandle) -> Result<AppInfo, CommandError> {
    let path = |result: std::io::Result<PathBuf>| {
        result
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    };
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        config_dir: path(crate::paths::config_dir()),
        data_dir: path(crate::paths::data_dir()),
    })
}
