//! The run dialog in the desktop app (RUN-1): commands run in the user's shell, or in the
//! terminal the developer settings choose.

use std::path::Path;
use std::sync::Arc;

use spellbar_builtins::run::{RunHost, RunService, commands};
use spellbar_core::SearchEngine;
use spellbar_platform::shell;

use crate::developer::DeveloperRuntime;

/// The file in the data folder that keeps the commands that ran.
const HISTORY_FILE: &str = "run-history.txt";

/// Registers "Run Command" and its `>` scope.
pub fn start(engine: &SearchEngine, developer: Arc<DeveloperRuntime>, data_dir: &Path) {
    let host = Arc::new(DesktopRunHost {
        developer,
        home: std::env::home_dir(),
    });
    let service = RunService::new(host, Some(data_dir.join(HISTORY_FILE)));
    engine.register(Arc::new(commands(&service)));
}

/// Runs and opens with the platform, in the developer settings' terminal.
struct DesktopRunHost {
    developer: Arc<DeveloperRuntime>,
    home: Option<std::path::PathBuf>,
}

impl RunHost for DesktopRunHost {
    fn run(&self, command: &str) -> Result<(), String> {
        shell::run_command(command, self.home.as_deref()).map_err(|error| error.to_string())
    }

    fn run_in_terminal(&self, command: &str) -> Result<(), String> {
        let argv = shell::shell_argv(&shell::user_shell(), command, true);
        self.developer.run_in_terminal(&argv)
    }

    fn open_path(&self, path: &Path) -> Result<(), String> {
        shell::open_path(path).map_err(|error| error.to_string())
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        shell::open_url(url).map_err(|error| error.to_string())
    }
}
