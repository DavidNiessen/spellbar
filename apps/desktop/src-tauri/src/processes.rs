//! Processes in the desktop app (APP-5): the installed application a process runs, for its
//! name and icon, and showing executables in the file manager.

use std::path::Path;
use std::sync::Arc;

use spellbar_builtins::processes::{
    ProcessApp, ProcessHost, SystemProcesses, commands, is_app_process,
};
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{Icon, SearchEngine};
use spellbar_platform::processes::ProcessInfo;

/// Registers the Processes command.
pub fn start(engine: &SearchEngine, apps: Arc<ApplicationsProvider>) {
    engine.register(Arc::new(commands(
        Arc::new(SystemProcesses::default()),
        Arc::new(DesktopHost { apps }),
    )));
}

/// Carries out what the process list asks of the app.
struct DesktopHost {
    apps: Arc<ApplicationsProvider>,
}

impl ProcessHost for DesktopHost {
    fn app_for(&self, process: &ProcessInfo) -> Option<ProcessApp> {
        let entry = self
            .apps
            .find_entry(|entry| is_app_process(entry, process))?;
        Some(ProcessApp {
            id: entry.id.as_str().to_owned(),
            name: entry.name,
            icon: Icon::App {
                app_id: entry.id.as_str().to_owned(),
            },
        })
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::shell::reveal(path).map_err(|error| error.to_string())
    }
}
