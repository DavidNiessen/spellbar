//! Script commands in the desktop app: their folders, the HUD for compact and silent
//! scripts, and telling the bar when inline scripts change root search.

use std::path::Path;
use std::sync::Arc;

use glinto_builtins::scripts::{LibraryWatch, ScriptHost, ScriptLibrary, Scripts, ScriptsProvider};
use glinto_config::UserFile;
use glinto_core::SearchEngine;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::dialogs::DesktopDialogs;
use crate::ipc::ResultsChanged;
use crate::{bar, hud};

/// The folder list in the app's config folder.
const CONFIG_FILE: &str = "scripts.toml";
/// The scripts folder in the app's config folder.
const SCRIPTS_FOLDER: &str = "scripts";

/// Script commands as the app runs them. Dropping it stops following the folders.
pub struct ScriptsRuntime {
    /// The scripts and their folders.
    pub scripts: Arc<Scripts>,
    _watch: Option<LibraryWatch>,
}

impl std::fmt::Debug for ScriptsRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptsRuntime").finish_non_exhaustive()
    }
}

/// Reads the script folders, registers the script providers and follows the folders.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
) -> Result<ScriptsRuntime, Box<dyn std::error::Error>> {
    // Scripts get the login shell's PATH; ask for it before the first one runs.
    glinto_platform::script::prepare_environment();
    let dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&dir)?;
    let library = ScriptLibrary::open(
        UserFile::new(dir.join(CONFIG_FILE)),
        dir.join(SCRIPTS_FOLDER),
    );
    let watch = library
        .watch()
        .inspect_err(|error| log::warn!("not watching the script folders: {error}"))
        .ok();
    let scripts = Scripts::new(library, Arc::new(DesktopHost { app: app.clone() }));
    engine.register(Arc::new(ScriptsProvider::new(&scripts)));
    engine.register(Arc::new(glinto_builtins::scripts::commands(
        &scripts,
        Arc::new(DesktopDialogs::new(app)),
    )));
    Ok(ScriptsRuntime {
        scripts,
        _watch: watch,
    })
}

/// Carries out what scripts ask of the app.
struct DesktopHost {
    app: AppHandle,
}

impl ScriptHost for DesktopHost {
    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn results_changed(&self) {
        // Only a bar that shows root search needs to know; it searches again.
        if bar::is_visible(&self.app)
            && let Err(error) = ResultsChanged.emit_to(&self.app, bar::LABEL)
        {
            log::warn!("could not notify the bar: {error}");
        }
    }

    fn edit_file(&self, path: &Path) -> Result<(), String> {
        glinto_platform::shell::edit_file(path).map_err(|error| error.to_string())
    }
}
