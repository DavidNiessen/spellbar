//! Plugins in the desktop app (EXT-2, EXT-3): the plugin host sidecar, the capability broker
//! and the plugins of the development folders in `settings.toml`.

use std::path::PathBuf;
use std::sync::Arc;

use glinto_broker::Broker;
use glinto_builtins::general::{PluginSettings, expand_root};
use glinto_builtins::plugins::{PluginUi, Plugins};
use glinto_core::SearchEngine;
use glinto_plugin::HostConfig;
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::ipc::ResultsChanged;
use crate::output::Output;
use crate::{bar, hud};

/// Overrides where the plugin host executable is, for development and tests.
const HOST_ENV: &str = "GLINTO_PLUGIN_HOST";

/// The plugin host's executable: next to the app's own, where the bundler puts sidecars and
/// where Cargo builds both.
fn host_program() -> PathBuf {
    if let Some(path) = std::env::var_os(HOST_ENV) {
        return PathBuf::from(path);
    }
    let name = format!("glinto-plugin-host{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Opens the broker, starts plugins (the host itself starts on the first command) and
/// registers their provider.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
    settings: &PluginSettings,
) -> Result<Plugins, Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    let home = app.path().home_dir().unwrap_or_default();
    let broker = Arc::new(Broker::open(&data_dir, home)?);
    let program = host_program();
    log::info!("plugin host: {}", program.display());
    let plugins = Plugins::new(
        HostConfig::new(program),
        broker,
        Arc::new(DesktopUi {
            app: app.clone(),
            output,
        }),
    );
    engine.register(Arc::new(plugins.provider()));
    apply(&plugins, settings);
    Ok(plugins)
}

/// Loads the plugins of the development folders, after a change of the settings too.
pub fn apply(plugins: &Plugins, settings: &PluginSettings) {
    let home = std::env::home_dir();
    let folders: Vec<PathBuf> = settings
        .dev_folders
        .iter()
        .map(|folder| expand_root(folder, home.as_deref()))
        .collect();
    let plugins = plugins.clone();
    // Reading manifests touches the disk; keep it off the thread applying settings.
    std::thread::spawn(move || plugins.load(&folders));
}

/// Carries out plugins' UI requests in the app.
struct DesktopUi {
    app: AppHandle,
    output: Arc<Output>,
}

impl PluginUi for DesktopUi {
    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn copy_text(&self, text: &str) -> Result<(), String> {
        self.output.copy_text(text)
    }

    fn read_text(&self) -> Result<Option<String>, String> {
        self.output.read_text()
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        glinto_platform::shell::open_url(url).map_err(|error| error.to_string())
    }

    fn plugins_changed(&self) {
        if bar::is_visible(&self.app)
            && let Err(error) = ResultsChanged.emit_to(&self.app, bar::LABEL)
        {
            log::warn!("could not notify the bar: {error}");
        }
    }
}
