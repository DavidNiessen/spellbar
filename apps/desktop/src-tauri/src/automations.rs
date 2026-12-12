//! Automations in the desktop app (SYS-3): shortcuts from the macOS Shortcuts app as
//! commands, and the Automations page that lists them next to script commands.

use std::sync::Arc;

use spellbar_builtins::automations::{self, Automations, ShortcutsApp, ShortcutsProvider};
use spellbar_builtins::scripts::ScriptsProvider;
use spellbar_core::SearchEngine;
use spellbar_platform::shortcuts::{self, Shortcut};
use tauri::AppHandle;

use crate::output::Output;
use crate::scripts::ScriptsRuntime;

/// Registers the shortcuts and the Automations commands, and reads the shortcuts in the
/// background.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
    scripts: Option<&ScriptsRuntime>,
    shortcuts_in_root: bool,
) -> Arc<Automations> {
    let shortcuts_app: Option<Arc<dyn ShortcutsApp>> =
        shortcuts::available().then(|| Arc::new(SystemShortcuts) as _);
    let automations = Automations::new(shortcuts_app, crate::text::host(app, output));
    automations.set_in_root(shortcuts_in_root);
    if let Some(runtime) = scripts {
        automations.set_scripts(Arc::new(ScriptsProvider::new(&runtime.scripts)));
    }
    if automations.has_shortcuts_app() {
        engine.register(Arc::new(ShortcutsProvider::new(&automations)));
        let reading = Arc::clone(&automations);
        let spawned = std::thread::Builder::new()
            .name("shortcuts".into())
            .spawn(move || reading.refresh());
        if let Err(error) = spawned {
            log::warn!("could not read the shortcuts: {error}");
        }
    }
    engine.register(Arc::new(automations::commands(&automations)));
    automations
}

/// The Shortcuts app, through its command-line tool.
struct SystemShortcuts;

impl ShortcutsApp for SystemShortcuts {
    fn list(&self) -> Result<Vec<Shortcut>, String> {
        shortcuts::list().map_err(|error| error.to_string())
    }

    fn run(&self, reference: &str, input: Option<&str>) -> Result<String, String> {
        shortcuts::run(reference, input).map_err(|error| error.to_string())
    }

    fn open(&self, reference: &str) -> Result<(), String> {
        shortcuts::open(reference).map_err(|error| error.to_string())
    }
}
