//! Spellbar's built-in commands.
//!
//! Each module describes its commands with [`spellbar_core::providers::Command`] and returns
//! them in a [`CommandsProvider`]; the app registers the providers with the search engine.
//! Commands that open a screen implement [`spellbar_core::ViewController`] and render with the
//! same view protocol plugins use, so the bar draws built-ins and plugins alike. [`choose`] has
//! no command: the app opens its list for `spellbar choose`.
//!
//! | Provider ID | Section | Commands |
//! | --- | --- | --- |
//! | `ai`, `ai-commands` | Commands | Ask AI, AI Chat, the writing tools (fix grammar, improve, shorter, longer, tone, summarize, explain, translate), the user's AI commands ([`ai`]) |
//! | `shortcuts`, `automations` | Commands | The macOS Shortcuts app's shortcuts with input; Automations, Refresh Shortcuts ([`automations`]) |
//! | `browsers`, `browser-commands` | Bookmarks, Commands | Browser bookmarks (and history if wanted) in root search; Search Bookmarks, Search Browser History, Search Browser Tabs ([`browsers`]) |
//! | `contacts`, `contact-commands` | Contacts, Commands | The address book in root search, Search Contacts ([`contacts`]) |
//! | `calendar` | Commands | My Schedule, Join Next Meeting ([`calendar`]) |
//! | `colors` | Commands | Pick Color, Color History, Convert Color; typed colors answer ([`color`]) |
//! | `dictionary` | Commands | Define Word; “define word” answers in root search ([`dictionary`]) |
//! | `developer` | Commands | Search Projects, Search SSH Hosts ([`developer`]) |
//! | `clipboard` | Commands | Clipboard History, Clear Clipboard History ([`clipboard`]) |
//! | `files`, `search-files` | Files, Commands | The file index in root search, Search Files ([`files`]) |
//! | `contents`, `search-contents` | Files, Commands | File contents through the system's index: `content:`, Search File Contents ([`files::contents`]) |
//! | `focus` | Commands | Start Focus Session, End, Pause or Resume, Extend (while one runs), Focus History, Focus Presets; “focus 45m goal” answers ([`focus`]) |
//! | `notes`, `note-commands` | Notes, Commands | Notes in root search (titles, and words inside from three characters); New Note, Open Daily Note, Search Notes, Open Notes ([`notes`]) |
//! | `plugins` | Commands | Commands of the loaded plugins, plugins that cannot load, Reload Plugins ([`plugins`]) |
//! | `processes` | Commands | Processes: CPU, memory, ports, quit and force quit ([`processes`]) |
//! | `quicklinks`, `quicklink-commands` | Quicklinks, Commands | Saved links, search, create, presets, open the file ([`quicklinks`]) |
//! | `recent`, `recent-files` | Files, Commands | Recent files and folders, Recent Files ([`recent`]) |
//! | `scripts`, `script-commands` | Commands | The user's script commands; create, add a folder, open the folder, manage ([`scripts`]) |
//! | `snippets`, `snippet-commands` | Snippets, Commands | Saved snippets, search, create, import, export ([`snippets`]) |
//! | `spellbar` | Commands | Search Emoji & Symbols ([`emoji`]) |
//! | `settings` | Settings | The operating system's settings pages ([`settings`]) |
//! | `text` | Commands | Transform Text, Count Text, every transform on its own, generators ([`text`]) |
//! | `timers` | Commands | Start Timer, Start Stopwatch, Start Pomodoro, Timers; “timer 10m” answers ([`timers`]) |
//! | `system` | System | Lock, sleep, restart, shut down, log out, trash, appearance, eject ([`system`]) |
//! | `web` | Commands | Search the Web, also a fallback ([`web`]) |
//! | `window` | Commands | Window layouts, Restore, displays, Switch Windows ([`window`]) |
//! | `workflows`, `workflow-commands` | Commands | The user's workflows with keyword or hotkey triggers; Workflows, Create Workflow, Workflow Run History ([`workflows`]) |
//!
//! Besides commands, [`customize`] keeps the user's favorites, aliases, hotkeys and hidden
//! items in the commands file and applies them to the engine, and [`general`] reads the
//! general settings file.

pub mod ai;
mod arguments;
pub mod automations;
pub mod browsers;
pub mod calendar;
pub mod choose;
pub mod clipboard;
pub mod color;
pub mod contacts;
pub mod customize;
pub mod developer;
pub mod dialogs;
pub mod dictionary;
pub mod emoji;
pub mod files;
pub mod focus;
mod format;
pub mod general;
pub mod keyboard;
pub mod notes;
pub mod placeholders;
pub mod plugins;
pub mod processes;
pub mod quicklinks;
pub mod recent;
pub mod run;
pub mod scripts;
pub mod settings;
pub mod snippets;
pub mod system;
#[cfg(test)]
mod testing;
pub mod text;
pub mod timers;
pub mod web;
pub mod widgets;
pub mod window;
pub mod workflows;

pub use arguments::ArgumentsForm;
use spellbar_core::providers::CommandsProvider;
use spellbar_core::{SectionKind, brand};

/// Spellbar's own commands that are not tied to a platform service.
pub fn spellbar_commands() -> CommandsProvider {
    spellbar_commands_with([])
}

/// Spellbar's own commands with `extra` ones the app adds, such as opening its settings.
pub fn spellbar_commands_with(
    extra: impl IntoIterator<Item = spellbar_core::providers::Command>,
) -> CommandsProvider {
    let mut commands = vec![emoji::command()];
    commands.extend(extra);
    // Named after the product; links and stored IDs of an earlier name's commands are carried
    // over by the app.
    CommandsProvider::new(brand::CURRENT.slug, SectionKind::Commands, commands).with_scope(
        spellbar_core::ScopeSpec::new(
            "emoji",
            "Emoji & Symbols",
            &["e"],
            spellbar_core::ScopeTarget::Command(spellbar_core::ItemId::new(
                brand::CURRENT.slug,
                "emoji",
            )),
        )
        .with_icon(spellbar_core::Icon::Glyph {
            name: "smile".into(),
        })
        .with_placeholder("Search emoji and symbols…"),
    )
}
