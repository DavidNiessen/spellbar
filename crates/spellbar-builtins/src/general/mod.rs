//! The settings file, `settings.toml` (SET-1, SET-3): Spellbar's own settings, edited by hand or
//! in the settings window, which edits this file and nothing else.
//!
//! ```toml
//! [general]
//! launch-at-login = true
//! show-in-tray = true
//! check-for-updates = true    # look for a new version once a day
//!
//! [appearance]
//! theme = "system"            # "light" or "dark"
//! theme-id = "spellbar.paper" # the theme (EXT-10): built in, installed or in the themes folder
//! reduce-motion = false       # on top of the system's setting
//!
//! [bar]
//! hotkey = "Alt+Space"        # "" for none: bind `spellbar toggle` in your desktop instead
//! pop-to-root-after = 90      # seconds hidden before the bar opens at root search again
//! size = "default"            # "large" or "larger": the whole bar, text included (BAR-11)
//! compact = false             # only the search field until something is typed (BAR-11)
//! search-history = true       # ↑ on an empty search brings back earlier searches (BAR-12)
//! context-awareness = true    # rank by the app, site or repository in front (BAR-15)
//!
//! [hyper-key]
//! enabled = false             # turn a key into Control, Option, Shift and Command at once (BAR-14)
//! key = "caps-lock"           # "right-control", "right-alt" or "right-meta"
//! quick-press = "escape"      # "none": what pressing it alone, briefly, does
//!
//! [fallbacks]
//! order = ["web:search", "search-files:search"]  # "Use … with" commands, first to last
//! disabled = []
//!
//! [clipboard]
//! history = true
//! keep-days = 30              # 0 keeps clips until max-items pushes them out
//! max-items = 1000
//! exclude-apps = ["org.keepassxc.KeePassXC"]
//! ignore-passwords = true     # skip concealed copies and password managers
//! recognize-text = true       # read the text and QR codes in copied images (CLIP-3)
//!
//! [files]
//! roots = ["~"]               # folders file search indexes; the home folder by default
//! include-hidden = false
//! contents-in-root = false    # also look inside files in root search
//! content-index = true        # Spellbar's own index of what is inside files (FILE-3)
//! system-content-search = true  # also ask the system's index (FILE-6)
//! content-kinds = ["text", "code", "pdf", "office", "images"]  # images: text recognition
//! content-max-mb = 25         # larger files are not read
//! content-excluded = ["~/Private"]  # folders whose contents are not read
//! pause-on-battery = true     # the content index waits for a charger
//!
//! [browsers]
//! bookmarks-in-root = true    # browser bookmarks in root search
//! history-in-root = false     # visited pages in root search; off for privacy
//!
//! [automations]
//! shortcuts-in-root = true    # macOS: every shortcut is a command in root search
//!
//! [developer]
//! project-roots = ["~/code"]  # folders searched for git repositories; usual ones by default
//! editor = "Zed"              # app name or ID projects open in; a known editor by default
//! terminal = "kitty"          # app name or ID for projects and SSH hosts
//!
//! [contacts]
//! enabled = true              # the address book in root search and Search Contacts
//! folders = ["~/.contacts"]   # folders of vCard files; usual sync folders by default
//!
//! [calendar]
//! enabled = true              # My Schedule and Join Next Meeting
//! folders = ["~/.calendars"]  # folders of iCalendar files; usual sync folders by default
//! hidden = []                 # IDs of calendars left out of the schedule
//!
//! [window-management]
//! gap = 8                     # pixels between windows and around the screen
//!
//! [notes]
//! folder = "~/Notes"          # where notes are kept, as Markdown files; the data folder's `notes` by default
//! in-root = true              # notes in root search, by title and by the words inside (NOTE-1)
//!
//! [focus]
//! default-minutes = 25        # length of a focus session started without one (FOCUS-1)
//! preset = "deep-work"        # the preset sessions block with unless another is picked; "none" for none
//! blocked-apps = "minimize"   # "quit" asks a blocked app to quit; "warn" only says so
//! do-not-disturb = true       # turn Do Not Disturb on during sessions, where the system lets apps
//! focus-bar = true            # the floating bar with the goal and the time left
//!
//! [ai]
//! download-model = false      # download the recommended on-device model (asked in onboarding)
//! model = "chat-small"        # the model answers come from; the best installed one by default
//! context-length = 8192       # tokens the model reads and writes per answer (1024-131072)
//! threads = 0                 # CPU threads for inference; 0 chooses
//! gpu = true                  # use the GPU where the AI runtime has a backend for it
//! idle-minutes = 5            # stop the AI runtime and free its memory after this long unused
//! memory-limit-gb = 0         # refuse models needing more memory; 0: 80% of the computer's
//! keep-chats = true           # keep chat history; false deletes conversations when closed
//! translate-to = "German"     # the language Translate writes; the system's language by default
//!
//! [plugins]
//! dev-folders = ["~/code/my-plugin"]  # plugins in development: a plugin folder, or a folder of them
//!
//! [advanced]
//! log-level = "info"
//! ```
//!
//! **Overrides** (SET-3, SET-4). `[os.<macos|windows|linux>.<table>]` and
//! `[machine.<name>.<table>]` hold values for one system or one computer (the name is the
//! computer's host name, lowercase with dashes, see [`machine_key`]). A key there wins over
//! the same key in `[<table>]`; the computer's value wins over the system's, which wins over
//! the shared one. Other systems' and computers' tables are kept but not used:
//!
//! ```toml
//! [bar]
//! hotkey = "Alt+Space"
//!
//! [os.macos.bar]
//! hotkey = "Super+Space"      # only on macOS
//!
//! [machine.ada-s-laptop.files]
//! roots = ["~/Work"]          # only on the computer called "Ada's Laptop"
//! ```
//!
//! A table pinned to this computer ([`SettingsFile::pin`]) keeps every edit of its settings
//! on this computer, so a synced settings file can hold the hotkey or the file search folders
//! of each computer. Otherwise an edit goes where this computer's value comes from: the
//! override that has the key, else the shared table. The settings window marks settings
//! whose value comes from an override ([`SettingsFile::overrides`]) and can remove the
//! override ([`SettingsFile::remove_override`]) so the shared value applies again.
//!
//! Reading never fails as a whole once the TOML parses: a setting with a problem keeps its
//! default and the problem is reported with the setting's key, so the settings window can
//! show it next to the control. Unknown keys are kept and reported. Edits change one value in
//! place through `toml_edit`, so comments and formatting survive, and an edit is checked by
//! reading the edited file again: a value the reader would refuse is never written.

#[cfg(test)]
mod tests;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use spellbar_config::ConfigDocument;
use spellbar_core::protocol::Hotkey;
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value};

/// How long the bar may stay hidden before it opens at root search again, by default.
pub const DEFAULT_POP_TO_ROOT_AFTER: Duration = Duration::from_secs(90);
/// The bar's hotkey until the user picks another one.
pub const DEFAULT_HOTKEY: &str = "Alt+Space";
/// Longest pop-to-root delay, in seconds: a day.
pub const MAX_POP_TO_ROOT_AFTER: f64 = 86_400.0;
/// Days of clipboard history kept by default.
pub const DEFAULT_KEEP_DAYS: u32 = 30;
/// Longest clipboard retention, in days.
pub const MAX_KEEP_DAYS: u32 = 3650;
/// Clips kept by default.
pub const DEFAULT_MAX_ITEMS: u32 = 1000;
/// Most clips the history may keep.
pub const MAX_MAX_ITEMS: u32 = 100_000;
/// Widest gap between windows, in pixels.
pub const MAX_GAP: u32 = 64;
/// The theme windows show until the user picks another one.
pub const DEFAULT_THEME_ID: &str = "spellbar.default";

/// The tables of the file, which [`SettingsFile::pin`] can keep for one computer.
pub fn tables() -> Vec<&'static str> {
    let mut tables: Vec<&'static str> = Vec::new();
    for (table, _) in keys::ALL {
        if !tables.contains(table) {
            tables.push(table);
        }
    }
    tables
}

/// The table of values for one computer.
const MACHINE_TABLE: &str = "machine";
/// The table of values for one system.
const OS_TABLE: &str = "os";
/// The systems that can have overrides.
pub const SYSTEMS: [&str; 3] = ["macos", "windows", "linux"];

/// The system this build runs on, as its override table is named.
pub const CURRENT_OS: &str = if cfg!(target_os = "macos") {
    "macos"
} else if cfg!(windows) {
    "windows"
} else {
    "linux"
};

static MACHINE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Names this computer for `[machine.<name>]` tables; once, at start, before the settings
/// file is read.
pub fn set_machine(host_name: &str) {
    let _ = MACHINE.set(machine_key(host_name));
}

/// This computer's name in `[machine.<name>]` tables, once set.
pub fn machine() -> Option<&'static str> {
    MACHINE
        .get()
        .map(String::as_str)
        .filter(|name| !name.is_empty())
}

/// A host name as a key: lowercase letters, digits and dashes (`Ada's MacBook.local` is
/// `ada-s-macbook`).
pub fn machine_key(host_name: &str) -> String {
    let name = host_name.trim();
    let name = name.strip_suffix(".local").unwrap_or(name);
    let mut key = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            key.push(character.to_ascii_lowercase());
        } else if !key.ends_with('-') {
            key.push('-');
        }
    }
    key.trim_matches('-').to_owned()
}

/// Where a value for this computer comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum OverrideLayer {
    /// `[machine.<this computer>.<table>]`.
    Machine,
    /// `[os.<this system>.<table>]`.
    Os,
}

/// A setting whose value for this computer comes from an override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Override {
    /// The setting, as `table.key`.
    pub key: String,
    /// Where its value comes from.
    pub layer: OverrideLayer,
}

/// The override tables that apply on `os`, most specific first: `["machine", name]`,
/// `["os", os]`.
fn overlay_paths(os: &'static str) -> Vec<(OverrideLayer, [&'static str; 2])> {
    let mut paths = Vec::new();
    if let Some(machine) = machine() {
        paths.push((OverrideLayer::Machine, [MACHINE_TABLE, machine]));
    }
    paths.push((OverrideLayer::Os, [OS_TABLE, os]));
    paths
}

/// The table at `path` of `document`, if each part is a table.
fn nested<'d>(document: &'d DocumentMut, path: &[&str]) -> Option<&'d dyn TableLike> {
    let mut table: &dyn TableLike = document.as_table();
    for part in path {
        table = table.get(part)?.as_table_like()?;
    }
    Some(table)
}

/// The table at `path`, created (with implicit parents) when `create`.
fn nested_mut<'d>(
    document: &'d mut DocumentMut,
    path: &[&str],
    create: bool,
) -> Result<Option<&'d mut dyn TableLike>, EditError> {
    let mut table: &mut dyn TableLike = document.as_table_mut();
    for (index, part) in path.iter().enumerate() {
        if table.get(part).is_none() {
            if !create {
                return Ok(None);
            }
            let mut new = Table::new();
            new.set_implicit(index + 1 < path.len());
            table.insert(part, Item::Table(new));
        }
        table = table
            .get_mut(part)
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| {
                EditError::Malformed(format!(
                    "`{}` in the settings file is not a table; fix it by hand first",
                    path[..=index].join(".")
                ))
            })?;
    }
    Ok(Some(table))
}

/// The override of `table.key` that applies on `os`, with its layer and where it is
/// (`os.linux.bar`).
fn overlay_value<'d>(
    document: &'d DocumentMut,
    os: &'static str,
    table: &str,
    key: &str,
) -> Option<(OverrideLayer, String, &'d Value)> {
    overlay_paths(os).into_iter().find_map(|(layer, path)| {
        let value = nested(document, &[path[0], path[1], table])?
            .get(key)?
            .as_value()?;
        Some((layer, format!("{}.{}.{table}", path[0], path[1]), value))
    })
}

/// Header of a new settings file.
const HEADER: &str = "\
# Spellbar settings. Edit this file by hand or in the settings window (Open Settings in
# the bar, or the tray menu); changes apply right away. Settings left out keep defaults.
";

/// The tables and keys of the file, each as `table.key`.
mod keys {
    pub const LAUNCH_AT_LOGIN: (&str, &str) = ("general", "launch-at-login");
    pub const SHOW_IN_TRAY: (&str, &str) = ("general", "show-in-tray");
    pub const CHECK_FOR_UPDATES: (&str, &str) = ("general", "check-for-updates");
    pub const THEME: (&str, &str) = ("appearance", "theme");
    pub const THEME_ID: (&str, &str) = ("appearance", "theme-id");
    pub const REDUCE_MOTION: (&str, &str) = ("appearance", "reduce-motion");
    pub const HOTKEY: (&str, &str) = ("bar", "hotkey");
    pub const POP_TO_ROOT_AFTER: (&str, &str) = ("bar", "pop-to-root-after");
    pub const BAR_SIZE: (&str, &str) = ("bar", "size");
    pub const COMPACT: (&str, &str) = ("bar", "compact");
    pub const SEARCH_HISTORY: (&str, &str) = ("bar", "search-history");
    pub const CONTEXT_AWARENESS: (&str, &str) = ("bar", "context-awareness");
    pub const HYPER_ENABLED: (&str, &str) = ("hyper-key", "enabled");
    pub const HYPER_KEY: (&str, &str) = ("hyper-key", "key");
    pub const HYPER_QUICK_PRESS: (&str, &str) = ("hyper-key", "quick-press");
    pub const FALLBACK_ORDER: (&str, &str) = ("fallbacks", "order");
    pub const FALLBACKS_DISABLED: (&str, &str) = ("fallbacks", "disabled");
    pub const CLIPBOARD_HISTORY: (&str, &str) = ("clipboard", "history");
    pub const KEEP_DAYS: (&str, &str) = ("clipboard", "keep-days");
    pub const MAX_ITEMS: (&str, &str) = ("clipboard", "max-items");
    pub const EXCLUDE_APPS: (&str, &str) = ("clipboard", "exclude-apps");
    pub const IGNORE_PASSWORDS: (&str, &str) = ("clipboard", "ignore-passwords");
    pub const RECOGNIZE_TEXT: (&str, &str) = ("clipboard", "recognize-text");
    pub const ROOTS: (&str, &str) = ("files", "roots");
    pub const INCLUDE_HIDDEN: (&str, &str) = ("files", "include-hidden");
    pub const CONTENTS_IN_ROOT: (&str, &str) = ("files", "contents-in-root");
    pub const CONTENT_INDEX: (&str, &str) = ("files", "content-index");
    pub const SYSTEM_CONTENT_SEARCH: (&str, &str) = ("files", "system-content-search");
    pub const CONTENT_KINDS: (&str, &str) = ("files", "content-kinds");
    pub const CONTENT_MAX_MB: (&str, &str) = ("files", "content-max-mb");
    pub const CONTENT_EXCLUDED: (&str, &str) = ("files", "content-excluded");
    pub const PAUSE_ON_BATTERY: (&str, &str) = ("files", "pause-on-battery");
    pub const BOOKMARKS_IN_ROOT: (&str, &str) = ("browsers", "bookmarks-in-root");
    pub const HISTORY_IN_ROOT: (&str, &str) = ("browsers", "history-in-root");
    pub const SHORTCUTS_IN_ROOT: (&str, &str) = ("automations", "shortcuts-in-root");
    pub const PROJECT_ROOTS: (&str, &str) = ("developer", "project-roots");
    pub const EDITOR: (&str, &str) = ("developer", "editor");
    pub const TERMINAL: (&str, &str) = ("developer", "terminal");
    pub const CONTACTS_ENABLED: (&str, &str) = ("contacts", "enabled");
    pub const CONTACT_FOLDERS: (&str, &str) = ("contacts", "folders");
    pub const CALENDAR_ENABLED: (&str, &str) = ("calendar", "enabled");
    pub const CALENDAR_FOLDERS: (&str, &str) = ("calendar", "folders");
    pub const HIDDEN_CALENDARS: (&str, &str) = ("calendar", "hidden");
    pub const GAP: (&str, &str) = ("window-management", "gap");
    pub const MENU_ITEMS_IN_ROOT: (&str, &str) = ("window-management", "menu-items-in-root");
    pub const NOTES_FOLDER: (&str, &str) = ("notes", "folder");
    pub const NOTES_IN_ROOT: (&str, &str) = ("notes", "in-root");
    pub const FOCUS_MINUTES: (&str, &str) = ("focus", "default-minutes");
    pub const FOCUS_PRESET: (&str, &str) = ("focus", "preset");
    pub const FOCUS_BLOCKED_APPS: (&str, &str) = ("focus", "blocked-apps");
    pub const FOCUS_DND: (&str, &str) = ("focus", "do-not-disturb");
    pub const FOCUS_BAR: (&str, &str) = ("focus", "focus-bar");
    pub const DOWNLOAD_MODEL: (&str, &str) = ("ai", "download-model");
    pub const AI_MODEL: (&str, &str) = ("ai", "model");
    pub const CONTEXT_LENGTH: (&str, &str) = ("ai", "context-length");
    pub const THREADS: (&str, &str) = ("ai", "threads");
    pub const GPU: (&str, &str) = ("ai", "gpu");
    pub const IDLE_MINUTES: (&str, &str) = ("ai", "idle-minutes");
    pub const MEMORY_LIMIT: (&str, &str) = ("ai", "memory-limit-gb");
    pub const KEEP_CHATS: (&str, &str) = ("ai", "keep-chats");
    pub const TRANSLATE_TO: (&str, &str) = ("ai", "translate-to");
    pub const DEV_FOLDERS: (&str, &str) = ("plugins", "dev-folders");
    pub const DISABLED_PLUGINS: (&str, &str) = ("plugins", "disabled");
    pub const LOG_LEVEL: (&str, &str) = ("advanced", "log-level");

    /// Every key, to report the ones the file has but Spellbar does not know.
    pub const ALL: &[(&str, &str)] = &[
        LAUNCH_AT_LOGIN,
        SHOW_IN_TRAY,
        CHECK_FOR_UPDATES,
        THEME,
        THEME_ID,
        REDUCE_MOTION,
        HOTKEY,
        POP_TO_ROOT_AFTER,
        BAR_SIZE,
        COMPACT,
        SEARCH_HISTORY,
        CONTEXT_AWARENESS,
        HYPER_ENABLED,
        HYPER_KEY,
        HYPER_QUICK_PRESS,
        FALLBACK_ORDER,
        FALLBACKS_DISABLED,
        CLIPBOARD_HISTORY,
        KEEP_DAYS,
        MAX_ITEMS,
        EXCLUDE_APPS,
        IGNORE_PASSWORDS,
        RECOGNIZE_TEXT,
        ROOTS,
        INCLUDE_HIDDEN,
        CONTENTS_IN_ROOT,
        CONTENT_INDEX,
        SYSTEM_CONTENT_SEARCH,
        CONTENT_KINDS,
        CONTENT_MAX_MB,
        CONTENT_EXCLUDED,
        PAUSE_ON_BATTERY,
        BOOKMARKS_IN_ROOT,
        HISTORY_IN_ROOT,
        SHORTCUTS_IN_ROOT,
        PROJECT_ROOTS,
        EDITOR,
        TERMINAL,
        CONTACTS_ENABLED,
        CONTACT_FOLDERS,
        CALENDAR_ENABLED,
        CALENDAR_FOLDERS,
        HIDDEN_CALENDARS,
        GAP,
        MENU_ITEMS_IN_ROOT,
        NOTES_FOLDER,
        NOTES_IN_ROOT,
        FOCUS_MINUTES,
        FOCUS_PRESET,
        FOCUS_BLOCKED_APPS,
        FOCUS_DND,
        FOCUS_BAR,
        DOWNLOAD_MODEL,
        AI_MODEL,
        CONTEXT_LENGTH,
        THREADS,
        GPU,
        IDLE_MINUTES,
        MEMORY_LIMIT,
        KEEP_CHATS,
        TRANSLATE_TO,
        DEV_FOLDERS,
        DISABLED_PLUGINS,
        LOG_LEVEL,
    ];
}

/// The light or dark look of Spellbar's windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Theme {
    /// Follow the system's appearance.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl Theme {
    fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::System, Self::Light, Self::Dark]
            .into_iter()
            .find(|theme| theme.as_str() == text)
    }
}

/// How large the bar is drawn (BAR-11): its window and everything in it, text included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum BarSize {
    /// 760 by 480 logical pixels.
    #[default]
    Default,
    /// 840 pixels wide, everything about a tenth larger.
    Large,
    /// 920 pixels wide, everything about a fifth larger.
    Larger,
}

impl BarSize {
    const ALL: [Self; 3] = [Self::Default, Self::Large, Self::Larger];

    /// The value in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Large => "large",
            Self::Larger => "larger",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.as_str() == text)
    }

    /// The bar's width in logical pixels (design spec).
    pub fn width(self) -> f64 {
        match self {
            Self::Default => 760.0,
            Self::Large => 840.0,
            Self::Larger => 920.0,
        }
    }

    /// How much larger than the default everything is drawn: the webview's zoom.
    pub fn scale(self) -> f64 {
        self.width() / Self::Default.width()
    }
}

/// The key that becomes the hyper key (BAR-14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum HyperTriggerKey {
    /// Caps Lock.
    #[default]
    CapsLock,
    /// The right Control key.
    RightControl,
    /// The right Option (Alt) key.
    RightAlt,
    /// The right Command (Windows, Super) key.
    RightMeta,
}

impl HyperTriggerKey {
    const ALL: [Self; 4] = [
        Self::CapsLock,
        Self::RightControl,
        Self::RightAlt,
        Self::RightMeta,
    ];

    /// The value in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CapsLock => "caps-lock",
            Self::RightControl => "right-control",
            Self::RightAlt => "right-alt",
            Self::RightMeta => "right-meta",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.as_str() == text)
    }
}

/// What pressing the hyper key alone, briefly, does (BAR-14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum HyperQuickPress {
    /// Nothing.
    None,
    /// Escape.
    #[default]
    Escape,
}

impl HyperQuickPress {
    /// The value in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Escape => "escape",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::None, Self::Escape]
            .into_iter()
            .find(|quick| quick.as_str() == text)
    }
}

/// The hyper key (BAR-14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct HyperKeySettings {
    /// Turn the key into the hyper key.
    pub enabled: bool,
    /// The key.
    pub key: HyperTriggerKey,
    /// What a quick press alone does.
    pub quick_press: HyperQuickPress,
}

/// How much the app logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum LogLevel {
    /// Only errors.
    Error,
    /// Errors and warnings.
    Warn,
    /// What the app does, at a glance.
    #[default]
    Info,
    /// Details for finding problems.
    Debug,
    /// Everything.
    Trace,
}

impl LogLevel {
    const ALL: [Self; 5] = [
        Self::Error,
        Self::Warn,
        Self::Info,
        Self::Debug,
        Self::Trace,
    ];

    /// The value in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.as_str() == text)
    }

    /// The `log` crate's level filter.
    pub fn filter(self) -> log::LevelFilter {
        match self {
            Self::Error => log::LevelFilter::Error,
            Self::Warn => log::LevelFilter::Warn,
            Self::Info => log::LevelFilter::Info,
            Self::Debug => log::LevelFilter::Debug,
            Self::Trace => log::LevelFilter::Trace,
        }
    }
}

/// Settings of the app as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct General {
    /// Start Spellbar when the user logs in.
    pub launch_at_login: bool,
    /// Show the tray (menu bar) icon.
    pub show_in_tray: bool,
    /// Look for a new version of the app in the background, once a day.
    pub check_for_updates: bool,
}

/// How Spellbar's windows look and move (SET-9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Appearance {
    /// Light, dark or the system's.
    pub theme: Theme,
    /// The theme's ID (EXT-10): built in, installed from a marketplace or in the user's
    /// themes folder. Windows show the default theme when no theme has this ID.
    pub theme_id: String,
    /// Turn animations off even when the system does not ask for it.
    pub reduce_motion: bool,
}

/// The bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Bar {
    /// The global hotkey that toggles the bar, as canonical text (`Alt+Space`); empty for
    /// none (BAR-1).
    pub hotkey: String,
    /// Seconds the bar may stay hidden and still open where the user left it; 0 always
    /// starts over (BAR-10).
    pub pop_to_root_after: f64,
    /// How large the bar is drawn (BAR-11).
    pub size: BarSize,
    /// Show only the search field until there is something to show below it (BAR-11).
    pub compact: bool,
    /// Remember searches for ↑ on an empty search (BAR-12).
    pub search_history: bool,
    /// Learn which items are picked in which application, web site, repository or with a
    /// selection, and rank and suggest by it (BAR-15).
    pub context_awareness: bool,
}

impl Bar {
    /// The pop-to-root delay.
    pub fn pop_to_root_after(&self) -> Duration {
        Duration::try_from_secs_f64(self.pop_to_root_after).unwrap_or(DEFAULT_POP_TO_ROOT_AFTER)
    }

    /// The hotkey, `None` when the user wants none.
    pub fn hotkey(&self) -> Option<Hotkey> {
        self.hotkey.parse().ok()
    }
}

/// Which fallback commands root search offers, and in what order (BAR-7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Fallbacks {
    /// Item IDs in the order the user chose. Fallbacks not listed follow in their default
    /// order; commands that are not fallbacks of their own become one by being listed.
    pub order: Vec<String>,
    /// Item IDs of fallbacks the user turned off.
    pub disabled: Vec<String>,
}

/// Fallbacks that became defaults after users could order their own: Search Files.
pub const LATER_DEFAULT_FALLBACKS: &[&str] = &["search-files:search"];

impl Fallbacks {
    /// The default fallbacks left out for this user: those of [`LATER_DEFAULT_FALLBACKS`]
    /// that an order of the user's own does not name. Someone who chose the order before they
    /// existed keeps the list they chose and can add them like any other command; a list only
    /// turned on and off is no order of one's own.
    pub fn withheld(&self) -> impl Iterator<Item = &'static str> + '_ {
        LATER_DEFAULT_FALLBACKS
            .iter()
            .copied()
            .filter(|id| !self.order.is_empty() && !self.order.iter().any(|listed| listed == id))
    }
}

/// Clipboard history (CLIP-2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Clipboard {
    /// Record what is copied.
    pub history: bool,
    /// Days an unpinned clip is kept after it was last copied; 0 keeps it until `max_items`
    /// pushes it out.
    pub keep_days: u32,
    /// Most unpinned clips kept.
    pub max_items: u32,
    /// Applications whose copies are not recorded, by identifier or name, besides the
    /// password managers `ignore_passwords` covers.
    pub exclude_apps: Vec<String>,
    /// Skip copies marked as concealed or transient, and copies from known password
    /// managers.
    pub ignore_passwords: bool,
    /// Read the text (text recognition) and QR codes in copied images (CLIP-3).
    pub recognize_text: bool,
}

impl Clipboard {
    /// The retention period, `None` for no limit.
    pub fn retention(&self) -> Option<Duration> {
        (self.keep_days > 0).then(|| Duration::from_hours(u64::from(self.keep_days) * 24))
    }
}

/// Kinds of files the content index reads (FILE-3), as the settings file names them.
pub const CONTENT_KINDS: [&str; 5] = ["text", "code", "pdf", "office", "images"];
/// Largest file the content index reads by default, in MB.
pub const DEFAULT_CONTENT_MAX_MB: u32 = 25;
/// Largest value of `content-max-mb`.
pub const MAX_CONTENT_MAX_MB: u32 = 1024;

/// File search (FILE-1) and content search (FILE-3, FILE-6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each switch is a setting of its own in the file"
)]
pub struct Files {
    /// Folders to index, as written (`~` for the home folder); empty for the default roots.
    pub roots: Vec<String>,
    /// Index hidden files and folders.
    pub include_hidden: bool,
    /// Root search also looks inside files (FILE-6).
    pub contents_in_root: bool,
    /// Keep Spellbar's own index of what is inside files (FILE-3).
    pub content_index: bool,
    /// Also ask the system's index of file contents (FILE-6).
    pub system_content_search: bool,
    /// Kinds of files the content index reads: entries of [`CONTENT_KINDS`].
    pub content_kinds: Vec<String>,
    /// Larger files are not read, in MB.
    pub content_max_mb: u32,
    /// Folders whose files the content index does not read, as written.
    pub content_excluded: Vec<String>,
    /// The content index waits while the computer runs on battery.
    pub pause_on_battery: bool,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            include_hidden: false,
            contents_in_root: false,
            content_index: true,
            system_content_search: true,
            content_kinds: CONTENT_KINDS
                .iter()
                .map(|kind| (*kind).to_owned())
                .collect(),
            content_max_mb: DEFAULT_CONTENT_MAX_MB,
            content_excluded: Vec::new(),
            pause_on_battery: true,
        }
    }
}

/// Browser bookmarks and history (BROWSE-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Browsers {
    /// Bookmarks show up in root search.
    pub bookmarks_in_root: bool,
    /// Visited pages show up in root search.
    pub history_in_root: bool,
}

impl Default for Browsers {
    fn default() -> Self {
        Self {
            bookmarks_in_root: true,
            history_in_root: false,
        }
    }
}

/// Automations (SYS-3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AutomationsSettings {
    /// Shortcuts from the macOS Shortcuts app show up in root search.
    pub shortcuts_in_root: bool,
}

impl Default for AutomationsSettings {
    fn default() -> Self {
        Self {
            shortcuts_in_root: true,
        }
    }
}

/// Developer projects and SSH hosts (DEV-1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Developer {
    /// Folders searched for git repositories, as written; empty for the usual ones.
    pub project_roots: Vec<String>,
    /// The application projects open in, by name or ID; empty for a known editor.
    pub editor: String,
    /// The terminal projects and SSH hosts open in, by name or ID; empty for a known one.
    pub terminal: String,
}

/// Contacts (CONTACT-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Contacts {
    /// Contacts show up in root search, and Search Contacts is offered.
    pub enabled: bool,
    /// Folders of vCard files, as written; empty for the usual sync folders.
    pub folders: Vec<String>,
}

impl Default for Contacts {
    fn default() -> Self {
        Self {
            enabled: true,
            folders: Vec::new(),
        }
    }
}

/// Calendars (CAL-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CalendarSettings {
    /// My Schedule and Join Next Meeting are offered.
    pub enabled: bool,
    /// Folders of iCalendar files, as written; empty for the usual sync folders.
    pub folders: Vec<String>,
    /// IDs of calendars left out of the schedule.
    pub hidden: Vec<String>,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            folders: Vec::new(),
            hidden: Vec::new(),
        }
    }
}

/// The gap between windows when the file sets none: enough that tiled windows look finished
/// out of the box. A file that sets `gap = 0` keeps windows edge to edge.
pub const DEFAULT_GAP: u32 = 8;

/// Window management (WIN-1, WIN-3) and menu search (MENU-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WindowManagement {
    /// Pixels between windows and around the screen's edges.
    pub gap: u32,
    /// The menu items of the app in front in root search. Off by default.
    pub menu_items_in_root: bool,
}

impl Default for WindowManagement {
    fn default() -> Self {
        Self {
            gap: DEFAULT_GAP,
            menu_items_in_root: false,
        }
    }
}

/// Notes (NOTE-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct NotesSettings {
    /// The notes folder as written (`~` for the home folder); empty for the data folder's
    /// `notes`.
    pub folder: String,
    /// Notes in root search.
    pub in_root: bool,
}

impl Default for NotesSettings {
    fn default() -> Self {
        Self {
            folder: String::new(),
            in_root: true,
        }
    }
}

/// Focus sessions (FOCUS-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FocusSettings {
    /// Minutes of a session started without a length.
    pub default_minutes: u32,
    /// The preset sessions use unless another is picked; `none` for none.
    pub preset: String,
    /// What happens to a blocked app's window.
    pub blocked_apps: crate::focus::BlockedApps,
    /// Turn Do Not Disturb on during sessions, where the system lets apps.
    pub do_not_disturb: bool,
    /// Show the floating focus bar.
    pub focus_bar: bool,
}

/// Longest default focus session, in minutes.
pub const MAX_FOCUS_MINUTES: u32 = 720;

impl Default for FocusSettings {
    fn default() -> Self {
        Self {
            default_minutes: 25,
            preset: "deep-work".into(),
            blocked_apps: crate::focus::BlockedApps::Minimize,
            do_not_disturb: true,
            focus_bar: true,
        }
    }
}

/// On-device AI (AI-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Ai {
    /// Download the recommended on-device model (asked during onboarding): the model
    /// manager starts the download when no chat model is installed.
    pub download_model: bool,
    /// The model answers come from, by manifest ID; empty for the best one installed.
    pub model: String,
    /// Tokens the model reads and writes per answer.
    pub context_length: u32,
    /// CPU threads for inference; 0 lets the AI runtime choose.
    pub threads: u32,
    /// Offload to the GPU where the AI runtime has a backend for it.
    pub gpu: bool,
    /// Minutes the AI runtime may sit unused before it stops and frees its memory.
    pub idle_minutes: u32,
    /// Largest memory a model may need, in GB; 0 for 80% of the computer's.
    pub memory_limit_gb: u32,
    /// Keep chat history.
    pub keep_chats: bool,
    /// The language Translate writes, by English name; empty for the system's language.
    pub translate_to: String,
}

/// Default context window of answers, in tokens.
pub const DEFAULT_CONTEXT_LENGTH: u32 = 8192;
/// Smallest and largest context windows.
pub const CONTEXT_LENGTH_RANGE: (u32, u32) = (1024, 131_072);
/// Most inference threads.
pub const MAX_THREADS: u32 = 64;
/// Longest idle time of the AI runtime, in minutes.
pub const MAX_IDLE_MINUTES: u32 = 1440;

impl Default for Ai {
    fn default() -> Self {
        Self {
            download_model: false,
            model: String::new(),
            context_length: DEFAULT_CONTEXT_LENGTH,
            threads: 0,
            gpu: true,
            idle_minutes: 5,
            memory_limit_gb: 0,
            keep_chats: true,
            translate_to: String::new(),
        }
    }
}

/// Settings for finding problems.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Advanced {
    /// How much the app logs.
    pub log_level: LogLevel,
}

/// Plugins (EXT-2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PluginSettings {
    /// Folders of plugins in development, as written (`~` for the home folder): a folder
    /// with `spellbar.json`, or a folder whose subfolders hold plugins.
    pub dev_folders: Vec<String>,
    /// IDs of plugins the user turned off: their commands neither show nor run.
    pub disabled: Vec<String>,
}

/// Everything in the settings file, with defaults for what it leaves out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Settings {
    /// The app as a whole.
    pub general: General,
    /// Light, dark and motion.
    pub appearance: Appearance,
    /// The bar.
    pub bar: Bar,
    /// The hyper key.
    pub hyper_key: HyperKeySettings,
    /// Fallback commands.
    pub fallbacks: Fallbacks,
    /// Clipboard history.
    pub clipboard: Clipboard,
    /// File search.
    pub files: Files,
    /// Browser bookmarks and history.
    pub browsers: Browsers,
    /// Automations.
    pub automations: AutomationsSettings,
    /// Developer projects and SSH hosts.
    pub developer: Developer,
    /// Contacts.
    pub contacts: Contacts,
    /// Calendars.
    pub calendar: CalendarSettings,
    /// Window management.
    pub window_management: WindowManagement,
    /// Notes.
    pub notes: NotesSettings,
    /// Focus sessions.
    pub focus: FocusSettings,
    /// On-device AI.
    pub ai: Ai,
    /// Plugins.
    pub plugins: PluginSettings,
    /// Finding problems.
    pub advanced: Advanced,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            general: General {
                launch_at_login: false,
                show_in_tray: true,
                check_for_updates: true,
            },
            appearance: Appearance {
                theme: Theme::System,
                theme_id: DEFAULT_THEME_ID.to_owned(),
                reduce_motion: false,
            },
            bar: Bar {
                hotkey: DEFAULT_HOTKEY.to_owned(),
                pop_to_root_after: DEFAULT_POP_TO_ROOT_AFTER.as_secs_f64(),
                size: BarSize::Default,
                compact: false,
                search_history: true,
                context_awareness: true,
            },
            hyper_key: HyperKeySettings::default(),
            fallbacks: Fallbacks::default(),
            clipboard: Clipboard {
                history: true,
                keep_days: DEFAULT_KEEP_DAYS,
                max_items: DEFAULT_MAX_ITEMS,
                exclude_apps: Vec::new(),
                ignore_passwords: true,
                recognize_text: true,
            },
            files: Files::default(),
            browsers: Browsers::default(),
            automations: AutomationsSettings::default(),
            developer: Developer::default(),
            contacts: Contacts::default(),
            calendar: CalendarSettings::default(),
            window_management: WindowManagement::default(),
            notes: NotesSettings::default(),
            focus: FocusSettings::default(),
            ai: Ai::default(),
            plugins: PluginSettings::default(),
            advanced: Advanced::default(),
        }
    }
}

/// A setting the file has a problem with: it keeps its default until the user fixes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Problem {
    /// The setting, as `table.key` (`clipboard.max-items`), or the table alone when the
    /// table itself is wrong.
    pub key: String,
    /// What is wrong, for the user.
    pub message: String,
}

/// One change the settings window makes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "setting", content = "value", rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum SettingChange {
    /// Start at login.
    LaunchAtLogin(bool),
    /// Show the tray icon.
    ShowInTray(bool),
    /// Look for updates in the background.
    CheckForUpdates(bool),
    /// Light, dark or the system's.
    Theme(Theme),
    /// The theme by ID; the default one for `spellbar.default`.
    ThemeId(String),
    /// Reduce motion.
    ReduceMotion(bool),
    /// The bar's hotkey; empty for none.
    Hotkey(String),
    /// Seconds before the bar starts over.
    PopToRootAfter(f64),
    /// How large the bar is drawn.
    BarSize(BarSize),
    /// Compact mode.
    CompactBar(bool),
    /// Remember searches.
    SearchHistory(bool),
    /// Rank by context.
    ContextAwareness(bool),
    /// Turn the hyper key on.
    HyperKey(bool),
    /// The key that becomes the hyper key.
    HyperTrigger(HyperTriggerKey),
    /// What a quick press of the hyper key does.
    HyperQuickPress(HyperQuickPress),
    /// Fallbacks, in order.
    FallbackOrder(Vec<String>),
    /// Fallbacks turned off.
    DisabledFallbacks(Vec<String>),
    /// Record clipboard history.
    ClipboardHistory(bool),
    /// Days clips are kept; 0 for no limit.
    KeepDays(u32),
    /// Most clips kept.
    MaxItems(u32),
    /// Applications whose copies are not recorded.
    ExcludeApps(Vec<String>),
    /// Skip passwords and concealed copies.
    IgnorePasswords(bool),
    /// Read text and QR codes in copied images.
    RecognizeClipText(bool),
    /// Folders file search indexes; empty for the default.
    FileRoots(Vec<String>),
    /// Index hidden files.
    IncludeHiddenFiles(bool),
    /// File contents in root search.
    ContentsInRoot(bool),
    /// Spellbar's own content index.
    ContentIndex(bool),
    /// Also ask the system's content index.
    SystemContentSearch(bool),
    /// Kinds of files the content index reads.
    ContentKinds(Vec<String>),
    /// Largest file the content index reads, in MB.
    ContentMaxMb(u32),
    /// Folders the content index leaves out.
    ContentExcluded(Vec<String>),
    /// The content index waits on battery.
    PauseOnBattery(bool),
    /// Bookmarks in root search.
    BookmarksInRoot(bool),
    /// Shortcuts in root search.
    ShortcutsInRoot(bool),
    /// Visited pages in root search.
    HistoryInRoot(bool),
    /// Folders searched for projects; empty for the usual ones.
    ProjectRoots(Vec<String>),
    /// The editor projects open in; empty for a known one.
    Editor(String),
    /// The terminal; empty for a known one.
    Terminal(String),
    /// Contacts in search.
    ContactsEnabled(bool),
    /// Folders of vCard files; empty for the usual ones.
    ContactFolders(Vec<String>),
    /// The schedule and meetings.
    CalendarEnabled(bool),
    /// Folders of iCalendar files; empty for the usual ones.
    CalendarFolders(Vec<String>),
    /// Calendars left out of the schedule.
    HiddenCalendars(Vec<String>),
    /// The gap around windows.
    WindowGap(u32),
    /// The front app's menu items in root search.
    MenuItemsInRoot(bool),
    /// The notes folder; empty for the default.
    NotesFolder(String),
    /// Notes in root search.
    NotesInRoot(bool),
    /// Minutes of a focus session started without a length.
    FocusMinutes(u32),
    /// The preset focus sessions use; `none` for none.
    FocusPreset(String),
    /// What happens to blocked apps.
    FocusBlockedApps(crate::focus::BlockedApps),
    /// Do Not Disturb during focus sessions.
    FocusDoNotDisturb(bool),
    /// The floating focus bar.
    FocusBar(bool),
    /// Download the recommended on-device model.
    DownloadModel(bool),
    /// The model answers come from; empty for the best installed one.
    AiModel(String),
    /// Context window of answers, in tokens.
    ContextLength(u32),
    /// Inference threads; 0 chooses.
    AiThreads(u32),
    /// Use the GPU.
    AiGpu(bool),
    /// Minutes before the AI runtime stops when unused.
    AiIdleMinutes(u32),
    /// Largest memory a model may need, in GB; 0 for automatic.
    AiMemoryLimit(u32),
    /// Keep chat history.
    KeepChats(bool),
    /// The language Translate writes; empty for the system's language.
    TranslateTo(String),
    /// How much the app logs.
    LogLevel(LogLevel),
    /// IDs of plugins turned off.
    DisabledPlugins(Vec<String>),
}

impl SettingChange {
    /// The setting's key, as problems name it.
    pub fn key(&self) -> String {
        let (table, key) = self.location();
        format!("{table}.{key}")
    }

    fn location(&self) -> (&'static str, &'static str) {
        match self {
            Self::LaunchAtLogin(_) => keys::LAUNCH_AT_LOGIN,
            Self::ShowInTray(_) => keys::SHOW_IN_TRAY,
            Self::CheckForUpdates(_) => keys::CHECK_FOR_UPDATES,
            Self::Theme(_) => keys::THEME,
            Self::ThemeId(_) => keys::THEME_ID,
            Self::ReduceMotion(_) => keys::REDUCE_MOTION,
            Self::Hotkey(_) => keys::HOTKEY,
            Self::PopToRootAfter(_) => keys::POP_TO_ROOT_AFTER,
            Self::BarSize(_) => keys::BAR_SIZE,
            Self::CompactBar(_) => keys::COMPACT,
            Self::SearchHistory(_) => keys::SEARCH_HISTORY,
            Self::ContextAwareness(_) => keys::CONTEXT_AWARENESS,
            Self::HyperKey(_) => keys::HYPER_ENABLED,
            Self::HyperTrigger(_) => keys::HYPER_KEY,
            Self::HyperQuickPress(_) => keys::HYPER_QUICK_PRESS,
            Self::FallbackOrder(_) => keys::FALLBACK_ORDER,
            Self::DisabledFallbacks(_) => keys::FALLBACKS_DISABLED,
            Self::ClipboardHistory(_) => keys::CLIPBOARD_HISTORY,
            Self::KeepDays(_) => keys::KEEP_DAYS,
            Self::MaxItems(_) => keys::MAX_ITEMS,
            Self::ExcludeApps(_) => keys::EXCLUDE_APPS,
            Self::IgnorePasswords(_) => keys::IGNORE_PASSWORDS,
            Self::RecognizeClipText(_) => keys::RECOGNIZE_TEXT,
            Self::FileRoots(_) => keys::ROOTS,
            Self::IncludeHiddenFiles(_) => keys::INCLUDE_HIDDEN,
            Self::ContentsInRoot(_) => keys::CONTENTS_IN_ROOT,
            Self::ContentIndex(_) => keys::CONTENT_INDEX,
            Self::SystemContentSearch(_) => keys::SYSTEM_CONTENT_SEARCH,
            Self::ContentKinds(_) => keys::CONTENT_KINDS,
            Self::ContentMaxMb(_) => keys::CONTENT_MAX_MB,
            Self::ContentExcluded(_) => keys::CONTENT_EXCLUDED,
            Self::PauseOnBattery(_) => keys::PAUSE_ON_BATTERY,
            Self::BookmarksInRoot(_) => keys::BOOKMARKS_IN_ROOT,
            Self::HistoryInRoot(_) => keys::HISTORY_IN_ROOT,
            Self::ShortcutsInRoot(_) => keys::SHORTCUTS_IN_ROOT,
            Self::ProjectRoots(_) => keys::PROJECT_ROOTS,
            Self::Editor(_) => keys::EDITOR,
            Self::Terminal(_) => keys::TERMINAL,
            Self::ContactsEnabled(_) => keys::CONTACTS_ENABLED,
            Self::ContactFolders(_) => keys::CONTACT_FOLDERS,
            Self::CalendarEnabled(_) => keys::CALENDAR_ENABLED,
            Self::CalendarFolders(_) => keys::CALENDAR_FOLDERS,
            Self::HiddenCalendars(_) => keys::HIDDEN_CALENDARS,
            Self::WindowGap(_) => keys::GAP,
            Self::MenuItemsInRoot(_) => keys::MENU_ITEMS_IN_ROOT,
            Self::NotesFolder(_) => keys::NOTES_FOLDER,
            Self::NotesInRoot(_) => keys::NOTES_IN_ROOT,
            Self::FocusMinutes(_) => keys::FOCUS_MINUTES,
            Self::FocusPreset(_) => keys::FOCUS_PRESET,
            Self::FocusBlockedApps(_) => keys::FOCUS_BLOCKED_APPS,
            Self::FocusDoNotDisturb(_) => keys::FOCUS_DND,
            Self::FocusBar(_) => keys::FOCUS_BAR,
            Self::DownloadModel(_) => keys::DOWNLOAD_MODEL,
            Self::AiModel(_) => keys::AI_MODEL,
            Self::ContextLength(_) => keys::CONTEXT_LENGTH,
            Self::AiThreads(_) => keys::THREADS,
            Self::AiGpu(_) => keys::GPU,
            Self::AiIdleMinutes(_) => keys::IDLE_MINUTES,
            Self::AiMemoryLimit(_) => keys::MEMORY_LIMIT,
            Self::KeepChats(_) => keys::KEEP_CHATS,
            Self::TranslateTo(_) => keys::TRANSLATE_TO,
            Self::LogLevel(_) => keys::LOG_LEVEL,
            Self::DisabledPlugins(_) => keys::DISABLED_PLUGINS,
        }
    }

    /// The value written to the file; `None` removes the key.
    fn value(&self) -> Option<Value> {
        Some(match self {
            Self::LaunchAtLogin(on)
            | Self::ShowInTray(on)
            | Self::CheckForUpdates(on)
            | Self::ReduceMotion(on)
            | Self::ClipboardHistory(on)
            | Self::IgnorePasswords(on)
            | Self::RecognizeClipText(on)
            | Self::ContentIndex(on)
            | Self::SystemContentSearch(on)
            | Self::PauseOnBattery(on)
            | Self::IncludeHiddenFiles(on)
            | Self::ContentsInRoot(on)
            | Self::BookmarksInRoot(on)
            | Self::HistoryInRoot(on)
            | Self::ShortcutsInRoot(on)
            | Self::ContactsEnabled(on)
            | Self::CalendarEnabled(on)
            | Self::DownloadModel(on)
            | Self::AiGpu(on)
            | Self::KeepChats(on)
            | Self::CompactBar(on)
            | Self::SearchHistory(on)
            | Self::ContextAwareness(on)
            | Self::HyperKey(on)
            | Self::NotesInRoot(on)
            | Self::MenuItemsInRoot(on)
            | Self::FocusDoNotDisturb(on)
            | Self::FocusBar(on) => Value::from(*on),
            Self::FocusBlockedApps(action) => Value::from(action.as_str()),
            Self::HyperTrigger(key) => Value::from(key.as_str()),
            Self::HyperQuickPress(quick) => Value::from(quick.as_str()),
            Self::Theme(theme) => Value::from(theme.as_str()),
            Self::BarSize(size) => Value::from(size.as_str()),
            Self::LogLevel(level) => Value::from(level.as_str()),
            Self::Hotkey(hotkey) => Value::from(match hotkey.trim() {
                "" => String::new(),
                // Canonical spelling when it parses; the reader reports it otherwise.
                text => text
                    .parse::<Hotkey>()
                    .map_or_else(|_| text.to_owned(), |hotkey| hotkey.to_string()),
            }),
            Self::PopToRootAfter(seconds) => {
                if seconds.fract() == 0.0 && seconds.is_finite() && seconds.abs() < 1e15 {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "a whole number well inside i64"
                    )]
                    Value::from(*seconds as i64)
                } else {
                    Value::from(*seconds)
                }
            }
            Self::KeepDays(number)
            | Self::MaxItems(number)
            | Self::WindowGap(number)
            | Self::ContextLength(number)
            | Self::AiThreads(number)
            | Self::AiIdleMinutes(number)
            | Self::AiMemoryLimit(number)
            | Self::FocusMinutes(number)
            | Self::ContentMaxMb(number) => Value::from(i64::from(*number)),
            Self::ContentKinds(list)
            | Self::FallbackOrder(list)
            | Self::DisabledFallbacks(list)
            | Self::ExcludeApps(list)
            | Self::HiddenCalendars(list) => Value::Array(string_array(list)),
            Self::DisabledPlugins(list) => {
                if list.is_empty() {
                    return None;
                }
                Value::Array(string_array(list))
            }
            Self::Editor(name)
            | Self::Terminal(name)
            | Self::AiModel(name)
            | Self::TranslateTo(name)
            | Self::NotesFolder(name)
            | Self::FocusPreset(name) => {
                if name.trim().is_empty() {
                    return None;
                }
                Value::from(name.trim())
            }
            Self::ThemeId(id) => {
                if id == DEFAULT_THEME_ID {
                    return None;
                }
                Value::from(id.as_str())
            }
            Self::FileRoots(roots)
            | Self::ProjectRoots(roots)
            | Self::ContactFolders(roots)
            | Self::CalendarFolders(roots)
            | Self::ContentExcluded(roots) => {
                if roots.is_empty() {
                    return None;
                }
                Value::Array(string_array(roots))
            }
        })
    }
}

/// Why a change was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The value is not allowed; the message says why.
    Invalid(String),
    /// Part of the file is not shaped as expected and has to be fixed by hand first.
    Malformed(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::Malformed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for EditError {}

/// The parsed settings file.
#[derive(Debug, Clone)]
pub struct SettingsFile {
    document: DocumentMut,
    settings: Settings,
    problems: Vec<Problem>,
    /// The system whose overrides apply, one of [`SYSTEMS`].
    os: &'static str,
    /// The settings whose value comes from an override, by `table.key`.
    overrides: Vec<Override>,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self::from_document(HEADER.parse().expect("the header is valid TOML"))
    }
}

impl ConfigDocument for SettingsFile {
    /// The file holds one set of settings.
    type Entry = Settings;

    fn parse(text: &str) -> Result<Self, String> {
        text.parse::<DocumentMut>()
            .map(Self::from_document)
            .map_err(|error| error.to_string())
    }

    fn to_text(&self) -> String {
        self.document.to_string()
    }

    fn entries(&self) -> &[Settings] {
        std::slice::from_ref(&self.settings)
    }

    fn warnings(&self) -> Vec<String> {
        self.problems
            .iter()
            .map(|problem| format!("`{}`: {}", problem.key, problem.message))
            .collect()
    }
}

impl SettingsFile {
    fn from_document(document: DocumentMut) -> Self {
        Self::from_document_for(document, CURRENT_OS)
    }

    fn from_document_for(document: DocumentMut, os: &'static str) -> Self {
        let read = read(&document, os);
        Self {
            document,
            settings: read.settings,
            problems: read.problems,
            os,
            overrides: read.overrides,
        }
    }

    /// Reads `document` again after a change, keeping the system.
    fn replace(&mut self, document: DocumentMut) {
        *self = Self::from_document_for(document, self.os);
    }

    /// Parses the file as `os` (one of [`SYSTEMS`]) would read it, with that system's
    /// overrides (and this computer's).
    ///
    /// # Errors
    ///
    /// Fails when the text is not valid TOML.
    pub fn parse_for(text: &str, os: &'static str) -> Result<Self, String> {
        text.parse::<DocumentMut>()
            .map(|document| Self::from_document_for(document, os))
            .map_err(|error| error.to_string())
    }

    /// The system whose overrides apply, one of [`SYSTEMS`].
    pub fn os(&self) -> &'static str {
        self.os
    }

    /// The settings whose value here comes from an override, by key, with the layer it
    /// comes from. Keys Spellbar does not know are left out (they are problems).
    pub fn overrides(&self) -> &[Override] {
        &self.overrides
    }

    /// The settings, with defaults where the file has none or a wrong value.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The settings the file has problems with.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// Writes one setting, keeping comments and the rest of the file as they are.
    ///
    /// # Errors
    ///
    /// Fails for a value the reader would refuse (out of range, not a hotkey), and for a
    /// file whose table for the setting is not a table.
    pub fn apply(&mut self, change: &SettingChange) -> Result<(), EditError> {
        let (table, key) = change.location();
        let mut document = self.document.clone();
        // An edit goes where this computer's value comes from: a table pinned to this
        // computer, else the most specific override that has the key, else the shared table.
        let pinned = machine()
            .filter(|machine| nested(&document, &[MACHINE_TABLE, machine, table]).is_some());
        let target: Option<[&str; 2]> = match pinned {
            Some(machine) => Some([MACHINE_TABLE, machine]),
            None => overlay_paths(self.os)
                .into_iter()
                .find(|(_, path)| {
                    nested(&document, &[path[0], path[1], table])
                        .is_some_and(|section| section.contains_key(key))
                })
                .map(|(_, path)| path),
        };
        let section = match target {
            Some(path) => nested_mut(&mut document, &[path[0], path[1], table], true)?
                .ok_or_else(|| EditError::Malformed(format!("`{table}` cannot be written")))?,
            None => table_mut(&mut document, table)?,
        };
        if let Some(mut value) = change.value() {
            match section.get_mut(key) {
                // In place, so the comments above the key and after the value stay.
                Some(Item::Value(old)) => {
                    *value.decor_mut() = old.decor().clone();
                    *old = value;
                }
                _ => {
                    section.insert(key, Item::Value(value));
                }
            }
        } else {
            section.remove(key);
            // A system's override that no longer holds anything goes, with its parents
            // when they are left empty; a table pinned to this computer stays pinned.
            if section.is_empty()
                && let Some(path) = target.filter(|path| path[0] == OS_TABLE)
            {
                prune(&mut document, &[path[0], path[1], table])?;
            }
        }
        let read = read(&document, self.os);
        let full_key = change.key();
        if let Some(problem) = read.problems.iter().find(|problem| problem.key == full_key) {
            return Err(EditError::Invalid(problem.message.clone()));
        }
        self.document = document;
        self.settings = read.settings;
        self.problems = read.problems;
        self.overrides = read.overrides;
        Ok(())
    }
}

impl SettingsFile {
    /// The tables pinned to this computer.
    pub fn pinned(&self) -> Vec<String> {
        let Some(machine) = machine() else {
            return Vec::new();
        };
        nested(&self.document, &[MACHINE_TABLE, machine]).map_or_else(Vec::new, |tables| {
            tables
                .iter()
                .filter(|(_, item)| item.is_table_like())
                .map(|(name, _)| name.to_owned())
                .collect()
        })
    }

    /// Removes the override this computer's value of `key` (`bar.hotkey`) comes from, so the
    /// next one applies again: the system's after the computer's, the shared value after
    /// the system's. An override table left empty goes with it, and so do `[os.<os>]` and
    /// `[machine.<name>]` when nothing is left in them, so the file holds no empty tables. A
    /// table pinned to this computer stays pinned while it keeps a value; once its last one
    /// is removed nothing is kept for this computer, and it is unpinned.
    /// Returns whether there was an override.
    ///
    /// # Errors
    ///
    /// Fails for a key Spellbar does not know, and for override tables that are not tables.
    pub fn remove_override(&mut self, key: &str) -> Result<bool, EditError> {
        let (table, name) = keys::ALL
            .iter()
            .find(|(table, name)| format!("{table}.{name}") == key)
            .copied()
            .ok_or_else(|| EditError::Invalid(format!("`{key}` is not a setting")))?;
        let Some((_, [root, target])) = overlay_paths(self.os).into_iter().find(|(_, path)| {
            nested(&self.document, &[path[0], path[1], table])
                .is_some_and(|section| section.contains_key(name))
        }) else {
            return Ok(false);
        };
        let mut document = self.document.clone();
        if let Some(section) = nested_mut(&mut document, &[root, target, table], false)? {
            section.remove(name);
            if section.is_empty() {
                prune(&mut document, &[root, target, table])?;
            }
        }
        self.replace(document);
        Ok(true)
    }

    /// Keeps the settings of `table` for this computer (`pinned`): the values that apply
    /// here now (this system's override, else the shared value) are copied to
    /// `[machine.<this computer>.<table>]`, and edits go there from now on. Unpinning
    /// removes that table, so the system's and the shared values apply again.
    ///
    /// # Errors
    ///
    /// Fails when this computer has no name, `table` is not a table of the file, or the
    /// file's tables are not shaped as expected.
    pub fn pin(&mut self, table: &str, pinned: bool) -> Result<(), EditError> {
        let Some(machine) = machine() else {
            return Err(EditError::Invalid(
                "This computer has no name to keep settings under".into(),
            ));
        };
        if !tables().contains(&table) {
            return Err(EditError::Invalid(format!(
                "There are no settings called \"{table}\""
            )));
        }
        let mut document = self.document.clone();
        if pinned {
            // The shared values, then this system's over them: what applies here now.
            let mut current: Vec<(String, Item)> = Vec::new();
            for path in [vec![table], vec![OS_TABLE, self.os, table]] {
                let Some(section) = nested(&document, &path) else {
                    continue;
                };
                for (key, item) in section.iter().filter(|(_, item)| item.is_value()) {
                    current.retain(|(known, _)| known != key);
                    current.push((key.to_owned(), item.clone()));
                }
            }
            let section = nested_mut(&mut document, &[MACHINE_TABLE, machine, table], true)?
                .ok_or_else(|| EditError::Malformed(format!("`{table}` cannot be written")))?;
            for (key, item) in current {
                if !section.contains_key(&key) {
                    section.insert(&key, item);
                }
            }
        } else if nested(&document, &[MACHINE_TABLE, machine, table]).is_some() {
            prune(&mut document, &[MACHINE_TABLE, machine, table])?;
        }
        self.replace(document);
        Ok(())
    }
}

/// Removes the table at `path` and then each parent it leaves empty.
fn prune(document: &mut DocumentMut, path: &[&str]) -> Result<(), EditError> {
    for depth in (1..=path.len()).rev() {
        let (parents, last) = path[..depth].split_at(depth - 1);
        let emptied = nested(document, &path[..depth])
            .is_none_or(|table| table.is_empty() || depth == path.len());
        if !emptied {
            break;
        }
        if parents.is_empty() {
            document.remove(last[0]);
        } else if let Some(parent) = nested_mut(document, parents, false)? {
            parent.remove(last[0]);
        }
    }
    Ok(())
}

/// The table `name`, created at the end of the file when missing.
fn table_mut<'a>(
    document: &'a mut DocumentMut,
    name: &str,
) -> Result<&'a mut dyn TableLike, EditError> {
    if document.get(name).is_none() {
        let mut table = Table::new();
        table.set_implicit(false);
        // A file of only comments (the header) keeps them above the first table.
        let trailing = document.trailing().as_str().unwrap_or("").to_owned();
        if document.is_empty() && !trailing.trim().is_empty() {
            table
                .decor_mut()
                .set_prefix(format!("{}\n\n", trailing.trim_end()));
            document.set_trailing("");
        }
        document.insert(name, Item::Table(table));
    }
    document
        .get_mut(name)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| {
            EditError::Malformed(format!(
                "`{name}` in the settings file is not a table; fix it by hand first"
            ))
        })
}

/// Whether `text` is a theme ID: reverse-DNS like plugin IDs (`acme.midnight`).
pub fn is_theme_id(text: &str) -> bool {
    let slug = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && !part.contains("--")
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    text.len() <= 64 && text.split('.').count() >= 2 && text.split('.').all(slug)
}

/// A list of strings, one per line when there are several.
fn string_array(items: &[String]) -> Array {
    let mut array: Array = items.iter().map(String::as_str).collect();
    if items.len() > 2 {
        for value in array.iter_mut() {
            value.decor_mut().set_prefix("\n  ");
        }
        array.set_trailing("\n");
        array.set_trailing_comma(true);
    }
    array
}

/// What [`read`] found.
struct Read {
    settings: Settings,
    problems: Vec<Problem>,
    overrides: Vec<Override>,
}

/// Reads the settings from a document as `os` sees them, collecting problems instead of
/// failing.
fn read(document: &DocumentMut, os: &'static str) -> Read {
    let mut reader = Reader {
        document,
        problems: Vec::new(),
        os,
        overrides: Vec::new(),
        from_override: None,
    };
    let defaults = Settings::default();
    let settings = Settings {
        general: General {
            launch_at_login: reader
                .boolean(keys::LAUNCH_AT_LOGIN)
                .unwrap_or(defaults.general.launch_at_login),
            show_in_tray: reader
                .boolean(keys::SHOW_IN_TRAY)
                .unwrap_or(defaults.general.show_in_tray),
            check_for_updates: reader
                .boolean(keys::CHECK_FOR_UPDATES)
                .unwrap_or(defaults.general.check_for_updates),
        },
        appearance: read_appearance(&mut reader),
        bar: read_bar(&mut reader),
        hyper_key: HyperKeySettings {
            enabled: reader.boolean(keys::HYPER_ENABLED).unwrap_or_default(),
            key: reader
                .choice(
                    keys::HYPER_KEY,
                    HyperTriggerKey::parse,
                    "\"caps-lock\", \"right-control\", \"right-alt\" or \"right-meta\"",
                )
                .unwrap_or_default(),
            quick_press: reader
                .choice(
                    keys::HYPER_QUICK_PRESS,
                    HyperQuickPress::parse,
                    "\"escape\" or \"none\"",
                )
                .unwrap_or_default(),
        },
        fallbacks: Fallbacks {
            order: reader.item_ids(keys::FALLBACK_ORDER).unwrap_or_default(),
            disabled: reader
                .item_ids(keys::FALLBACKS_DISABLED)
                .unwrap_or_default(),
        },
        clipboard: read_clipboard(&mut reader),
        files: read_files(&mut reader),
        browsers: Browsers {
            bookmarks_in_root: reader
                .boolean(keys::BOOKMARKS_IN_ROOT)
                .unwrap_or(defaults.browsers.bookmarks_in_root),
            history_in_root: reader
                .boolean(keys::HISTORY_IN_ROOT)
                .unwrap_or(defaults.browsers.history_in_root),
        },
        automations: AutomationsSettings {
            shortcuts_in_root: reader.boolean(keys::SHORTCUTS_IN_ROOT).unwrap_or(true),
        },
        developer: Developer {
            project_roots: reader.roots(keys::PROJECT_ROOTS).unwrap_or_default(),
            editor: reader.text(keys::EDITOR).unwrap_or_default(),
            terminal: reader.text(keys::TERMINAL).unwrap_or_default(),
        },
        contacts: read_contacts(&mut reader),
        calendar: read_calendar(&mut reader),
        window_management: WindowManagement {
            gap: reader.whole(keys::GAP, 0, MAX_GAP).unwrap_or(DEFAULT_GAP),
            menu_items_in_root: reader.boolean(keys::MENU_ITEMS_IN_ROOT).unwrap_or_default(),
        },
        notes: read_notes(&mut reader),
        focus: read_focus(&mut reader),
        ai: read_ai(&mut reader),
        plugins: PluginSettings {
            dev_folders: reader.roots(keys::DEV_FOLDERS).unwrap_or_default(),
            disabled: reader.strings(keys::DISABLED_PLUGINS).unwrap_or_default(),
        },
        advanced: Advanced {
            log_level: reader
                .choice(
                    keys::LOG_LEVEL,
                    LogLevel::parse,
                    "\"error\", \"warn\", \"info\", \"debug\" or \"trace\"",
                )
                .unwrap_or_default(),
        },
    };
    reader.unknown_keys();
    reader.overrides.sort_by(|a, b| a.key.cmp(&b.key));
    Read {
        settings,
        problems: reader.problems,
        overrides: reader.overrides,
    }
}

fn read_notes(reader: &mut Reader<'_>) -> NotesSettings {
    let defaults = NotesSettings::default();
    NotesSettings {
        folder: reader
            .choice(
                keys::NOTES_FOLDER,
                |text| (text.trim().is_empty() || is_root_path(text)).then(|| text.to_owned()),
                "a full path to a folder, or one starting with ~",
            )
            .unwrap_or_default(),
        in_root: reader
            .boolean(keys::NOTES_IN_ROOT)
            .unwrap_or(defaults.in_root),
    }
}

fn read_focus(reader: &mut Reader<'_>) -> FocusSettings {
    let defaults = FocusSettings::default();
    FocusSettings {
        default_minutes: reader
            .whole(keys::FOCUS_MINUTES, 1, MAX_FOCUS_MINUTES)
            .unwrap_or(defaults.default_minutes),
        preset: reader.text(keys::FOCUS_PRESET).unwrap_or(defaults.preset),
        blocked_apps: reader
            .choice(
                keys::FOCUS_BLOCKED_APPS,
                crate::focus::BlockedApps::parse,
                "\"minimize\", \"quit\" or \"warn\"",
            )
            .unwrap_or(defaults.blocked_apps),
        do_not_disturb: reader
            .boolean(keys::FOCUS_DND)
            .unwrap_or(defaults.do_not_disturb),
        focus_bar: reader
            .boolean(keys::FOCUS_BAR)
            .unwrap_or(defaults.focus_bar),
    }
}

fn read_bar(reader: &mut Reader<'_>) -> Bar {
    let defaults = Settings::default().bar;
    Bar {
        hotkey: reader.hotkey().unwrap_or(defaults.hotkey),
        pop_to_root_after: reader
            .seconds(keys::POP_TO_ROOT_AFTER)
            .unwrap_or(defaults.pop_to_root_after),
        size: reader
            .choice(
                keys::BAR_SIZE,
                BarSize::parse,
                "\"default\", \"large\" or \"larger\"",
            )
            .unwrap_or(defaults.size),
        compact: reader.boolean(keys::COMPACT).unwrap_or(defaults.compact),
        search_history: reader
            .boolean(keys::SEARCH_HISTORY)
            .unwrap_or(defaults.search_history),
        context_awareness: reader
            .boolean(keys::CONTEXT_AWARENESS)
            .unwrap_or(defaults.context_awareness),
    }
}

fn read_appearance(reader: &mut Reader<'_>) -> Appearance {
    let defaults = Settings::default().appearance;
    Appearance {
        theme: reader
            .choice(
                keys::THEME,
                Theme::parse,
                "\"system\", \"light\" or \"dark\"",
            )
            .unwrap_or(defaults.theme),
        theme_id: reader
            .choice(
                keys::THEME_ID,
                |text| is_theme_id(text).then(|| text.to_owned()),
                "a theme ID such as \"spellbar.default\"",
            )
            .unwrap_or(defaults.theme_id),
        reduce_motion: reader
            .boolean(keys::REDUCE_MOTION)
            .unwrap_or(defaults.reduce_motion),
    }
}

fn read_ai(reader: &mut Reader<'_>) -> Ai {
    let defaults = Settings::default().ai;
    Ai {
        download_model: reader
            .boolean(keys::DOWNLOAD_MODEL)
            .unwrap_or(defaults.download_model),
        model: reader.text(keys::AI_MODEL).unwrap_or_default(),
        context_length: reader
            .whole(
                keys::CONTEXT_LENGTH,
                CONTEXT_LENGTH_RANGE.0,
                CONTEXT_LENGTH_RANGE.1,
            )
            .unwrap_or(defaults.context_length),
        threads: reader.whole(keys::THREADS, 0, MAX_THREADS).unwrap_or(0),
        gpu: reader.boolean(keys::GPU).unwrap_or(defaults.gpu),
        idle_minutes: reader
            .whole(keys::IDLE_MINUTES, 0, MAX_IDLE_MINUTES)
            .unwrap_or(defaults.idle_minutes),
        memory_limit_gb: reader.whole(keys::MEMORY_LIMIT, 0, 1024).unwrap_or(0),
        keep_chats: reader
            .boolean(keys::KEEP_CHATS)
            .unwrap_or(defaults.keep_chats),
        translate_to: reader.text(keys::TRANSLATE_TO).unwrap_or_default(),
    }
}

fn read_clipboard(reader: &mut Reader<'_>) -> Clipboard {
    let defaults = Settings::default().clipboard;
    Clipboard {
        history: reader
            .boolean(keys::CLIPBOARD_HISTORY)
            .unwrap_or(defaults.history),
        keep_days: reader
            .whole(keys::KEEP_DAYS, 0, MAX_KEEP_DAYS)
            .unwrap_or(defaults.keep_days),
        max_items: reader
            .whole(keys::MAX_ITEMS, 1, MAX_MAX_ITEMS)
            .unwrap_or(defaults.max_items),
        exclude_apps: reader.strings(keys::EXCLUDE_APPS).unwrap_or_default(),
        ignore_passwords: reader
            .boolean(keys::IGNORE_PASSWORDS)
            .unwrap_or(defaults.ignore_passwords),
        recognize_text: reader
            .boolean(keys::RECOGNIZE_TEXT)
            .unwrap_or(defaults.recognize_text),
    }
}

fn read_files(reader: &mut Reader<'_>) -> Files {
    let defaults = Settings::default().files;
    Files {
        roots: reader.roots(keys::ROOTS).unwrap_or_default(),
        include_hidden: reader
            .boolean(keys::INCLUDE_HIDDEN)
            .unwrap_or(defaults.include_hidden),
        contents_in_root: reader
            .boolean(keys::CONTENTS_IN_ROOT)
            .unwrap_or(defaults.contents_in_root),
        content_index: reader
            .boolean(keys::CONTENT_INDEX)
            .unwrap_or(defaults.content_index),
        system_content_search: reader
            .boolean(keys::SYSTEM_CONTENT_SEARCH)
            .unwrap_or(defaults.system_content_search),
        content_kinds: reader.content_kinds().unwrap_or(defaults.content_kinds),
        content_max_mb: reader
            .whole(keys::CONTENT_MAX_MB, 1, MAX_CONTENT_MAX_MB)
            .unwrap_or(defaults.content_max_mb),
        content_excluded: reader.roots(keys::CONTENT_EXCLUDED).unwrap_or_default(),
        pause_on_battery: reader
            .boolean(keys::PAUSE_ON_BATTERY)
            .unwrap_or(defaults.pause_on_battery),
    }
}

fn read_contacts(reader: &mut Reader<'_>) -> Contacts {
    Contacts {
        enabled: reader
            .boolean(keys::CONTACTS_ENABLED)
            .unwrap_or(Contacts::default().enabled),
        folders: reader.roots(keys::CONTACT_FOLDERS).unwrap_or_default(),
    }
}

fn read_calendar(reader: &mut Reader<'_>) -> CalendarSettings {
    CalendarSettings {
        enabled: reader
            .boolean(keys::CALENDAR_ENABLED)
            .unwrap_or(CalendarSettings::default().enabled),
        folders: reader.roots(keys::CALENDAR_FOLDERS).unwrap_or_default(),
        hidden: reader.strings(keys::HIDDEN_CALENDARS).unwrap_or_default(),
    }
}

struct Reader<'a> {
    document: &'a DocumentMut,
    problems: Vec<Problem>,
    /// The system whose overrides apply.
    os: &'static str,
    /// Settings whose value came from an override.
    overrides: Vec<Override>,
    /// The override table (`os.linux.bar`) the value [`Reader::value`] returned last came
    /// from, for [`Reader::report`].
    from_override: Option<String>,
}

impl<'a> Reader<'a> {
    /// The value at `table.key`: the most specific override that has the key
    /// (`[machine.<this computer>.<table>]`, then `[os.<os>.<table>]`), else the shared
    /// table's. Reports a table that is not one (once).
    fn value(&mut self, (table, key): (&str, &str)) -> Option<&'a Value> {
        let document: &'a DocumentMut = self.document;
        self.from_override = None;
        if let Some((layer, at, value)) = overlay_value(document, self.os, table, key) {
            let full = format!("{table}.{key}");
            if !self.overrides.iter().any(|known| known.key == full) {
                self.overrides.push(Override { key: full, layer });
            }
            self.from_override = Some(at);
            return Some(value);
        }
        let section = document.get(table)?;
        let Some(section) = section.as_table_like() else {
            if !self.problems.iter().any(|problem| problem.key == table) {
                self.problems.push(Problem {
                    key: table.to_owned(),
                    message: format!("must be a table: [{table}]"),
                });
            }
            return None;
        };
        section.get(key).and_then(Item::as_value)
    }

    fn report(&mut self, (table, key): (&str, &str), message: String) {
        let message = match &self.from_override {
            Some(at) => format!("in [{at}]: {message}"),
            None => message,
        };
        self.problems.push(Problem {
            key: format!("{table}.{key}"),
            message,
        });
    }

    fn shown(value: &Value) -> String {
        value.to_string().trim().to_owned()
    }

    fn boolean(&mut self, at: (&str, &str)) -> Option<bool> {
        let value = self.value(at)?;
        if let Some(on) = value.as_bool() {
            return Some(on);
        }
        let shown = Self::shown(value);
        self.report(at, format!("must be true or false, not {shown}"));
        None
    }

    fn choice<T>(
        &mut self,
        at: (&str, &str),
        parse: impl Fn(&str) -> Option<T>,
        expected: &str,
    ) -> Option<T> {
        let value = self.value(at)?;
        if let Some(choice) = value.as_str().and_then(&parse) {
            return Some(choice);
        }
        let shown = Self::shown(value);
        self.report(at, format!("must be {expected}, not {shown}"));
        None
    }

    fn whole(&mut self, at: (&str, &str), min: u32, max: u32) -> Option<u32> {
        let value = self.value(at)?;
        if let Some(number) = value
            .as_integer()
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| (min..=max).contains(number))
        {
            return Some(number);
        }
        let shown = Self::shown(value);
        self.report(
            at,
            format!("must be a whole number from {min} to {max}, not {shown}"),
        );
        None
    }

    fn seconds(&mut self, at: (&str, &str)) -> Option<f64> {
        let value = self.value(at)?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "only checked against a small limit"
        )]
        let seconds = value
            .as_integer()
            .map(|whole| whole as f64)
            .or_else(|| value.as_float());
        if let Some(seconds) =
            seconds.filter(|seconds| (0.0..=MAX_POP_TO_ROOT_AFTER).contains(seconds))
        {
            return Some(seconds);
        }
        let shown = Self::shown(value);
        self.report(
            at,
            format!("must be a number of seconds from 0 to {MAX_POP_TO_ROOT_AFTER}, not {shown}"),
        );
        None
    }

    fn strings(&mut self, at: (&str, &str)) -> Option<Vec<String>> {
        let value = self.value(at)?;
        let strings = value.as_array().and_then(|array| {
            array
                .iter()
                .map(|value| value.as_str().map(str::trim).map(ToOwned::to_owned))
                .collect::<Option<Vec<String>>>()
        });
        if let Some(strings) = strings {
            return Some(
                strings
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .collect(),
            );
        }
        let shown = Self::shown(value);
        self.report(at, format!("must be a list of texts, not {shown}"));
        None
    }

    fn item_ids(&mut self, at: (&str, &str)) -> Option<Vec<String>> {
        let ids = self.strings(at)?;
        if let Some(bad) = ids.iter().find(|id| {
            id.split_once(':')
                .is_none_or(|(provider, key)| provider.is_empty() || key.is_empty())
        }) {
            self.report(
                at,
                format!("“{bad}” is not an item ID (provider:key, such as web:search)"),
            );
            return None;
        }
        let mut unique = Vec::with_capacity(ids.len());
        for id in ids {
            if !unique.contains(&id) {
                unique.push(id);
            }
        }
        Some(unique)
    }

    fn text(&mut self, at: (&str, &str)) -> Option<String> {
        let value = self.value(at)?;
        if let Some(text) = value.as_str() {
            return Some(text.trim().to_owned());
        }
        let shown = Self::shown(value);
        self.report(at, format!("must be a text, not {shown}"));
        None
    }

    fn content_kinds(&mut self) -> Option<Vec<String>> {
        let kinds = self.strings(keys::CONTENT_KINDS)?;
        if let Some(bad) = kinds
            .iter()
            .find(|kind| !CONTENT_KINDS.contains(&kind.as_str()))
        {
            self.report(
                keys::CONTENT_KINDS,
                format!(
                    "“{bad}” is not a kind of file; use {}",
                    CONTENT_KINDS.join(", ")
                ),
            );
            return None;
        }
        let mut kinds = kinds;
        kinds.dedup();
        Some(kinds)
    }

    fn roots(&mut self, at: (&str, &str)) -> Option<Vec<String>> {
        let roots = self.strings(at)?;
        if let Some(bad) = roots.iter().find(|root| !is_root_path(root)) {
            self.report(
                at,
                format!("“{bad}” is not a full path; start it with / or ~ (or a drive on Windows)"),
            );
            return None;
        }
        Some(roots)
    }

    fn hotkey(&mut self) -> Option<String> {
        let value = self.value(keys::HOTKEY)?;
        let Some(text) = value.as_str() else {
            let shown = Self::shown(value);
            self.report(
                keys::HOTKEY,
                format!("must be a key combination such as \"Alt+Space\", not {shown}"),
            );
            return None;
        };
        if text.trim().is_empty() {
            return Some(String::new());
        }
        match text.parse::<Hotkey>() {
            Ok(hotkey) => Some(hotkey.to_string()),
            Err(error) => {
                self.report(keys::HOTKEY, error.to_string());
                None
            }
        }
    }

    /// Reports keys Spellbar does not know, in known tables, at the top and in the
    /// overrides of every system and computer.
    fn unknown_keys(&mut self) {
        for (name, item) in self.document.iter() {
            if name == MACHINE_TABLE || name == OS_TABLE {
                self.unknown_override_keys(name, item);
                continue;
            }
            let Some(table) = item.as_table_like() else {
                if !keys::ALL.iter().any(|(table, _)| *table == name) {
                    self.problems.push(Problem {
                        key: name.to_owned(),
                        message: "is not a setting Spellbar knows; it is kept as it is".into(),
                    });
                }
                continue;
            };
            let known_table = keys::ALL.iter().any(|(table, _)| *table == name);
            for (key, _) in table.iter() {
                if !keys::ALL.contains(&(name, key)) {
                    self.problems.push(Problem {
                        key: format!("{name}.{key}"),
                        message: if known_table {
                            "is not a setting Spellbar knows; it is kept as it is".into()
                        } else {
                            format!(
                                "is in [{name}], which Spellbar does not know; it is kept as it is"
                            )
                        },
                    });
                }
            }
        }
    }
}

impl Reader<'_> {
    /// Reports what `[machine]` and `[os]` hold besides tables of known tables
    /// (`[machine.<name>.<table>]`, `[os.<macos|windows|linux>.<table>]`), and keys in them
    /// Spellbar does not know. Every system's and computer's tables are checked, wherever
    /// the file is read.
    fn unknown_override_keys(&mut self, layer: &str, item: &Item) {
        let unknown = "is not a setting Spellbar knows; it is kept as it is";
        let Some(targets) = item.as_table_like() else {
            self.problems.push(Problem {
                key: layer.to_owned(),
                message: if layer == OS_TABLE {
                    "must hold [os.macos], [os.windows] or [os.linux] tables".into()
                } else {
                    format!("must be a table: [{layer}.<name>.<table>]")
                },
            });
            return;
        };
        for (target, item) in targets.iter() {
            let at = format!("{layer}.{target}");
            if layer == OS_TABLE && !SYSTEMS.contains(&target) {
                self.problems.push(Problem {
                    key: at,
                    message: "is not a system Spellbar knows (macos, windows or linux); it is \
                              kept as it is"
                        .into(),
                });
                continue;
            }
            let Some(tables) = item.as_table_like() else {
                self.problems.push(Problem {
                    key: at,
                    message: format!(
                        "must be a table of settings tables, such as [{layer}.{target}.bar]"
                    ),
                });
                continue;
            };
            for (name, item) in tables.iter() {
                let Some(table) = item.as_table_like() else {
                    self.problems.push(Problem {
                        key: format!("{at}.{name}"),
                        message: unknown.into(),
                    });
                    continue;
                };
                for (key, _) in table.iter() {
                    if !keys::ALL.contains(&(name, key)) {
                        self.problems.push(Problem {
                            key: format!("{at}.{name}.{key}"),
                            message: unknown.into(),
                        });
                    }
                }
            }
        }
    }
}

/// Whether `path` names a folder without depending on the current folder: absolute (Unix
/// or Windows style) or starting with `~`.
fn is_root_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path == "~"
        || path.starts_with("~/")
        || path.starts_with("~\\")
        || path.starts_with('/')
        || path.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/'))
}

/// A root as written, with `~` replaced by `home`.
pub fn expand_root(root: &str, home: Option<&std::path::Path>) -> std::path::PathBuf {
    match (root.strip_prefix('~'), home) {
        (Some(rest), Some(home)) => {
            let rest = rest.trim_start_matches(['/', '\\']);
            if rest.is_empty() {
                home.to_path_buf()
            } else {
                home.join(rest)
            }
        }
        _ => std::path::PathBuf::from(root),
    }
}
