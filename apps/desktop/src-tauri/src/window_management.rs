//! Window management in the desktop app: the window commands and the switcher, wired to the
//! bar, the HUD and the installed applications.

use std::sync::Arc;

use spellbar_builtins::window::{
    AppLook, SystemWindows, WindowHost, WindowManager, is_installed_app,
};
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{Icon, SearchEngine};
use spellbar_platform::window::WindowApp;
use tauri::AppHandle;

use crate::{bar, hud};

/// Registers the window commands. The returned manager must hear about every opening of the
/// bar through [`WindowManager::note_front_window`].
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    apps: Arc<ApplicationsProvider>,
) -> Arc<WindowManager> {
    let host = Arc::new(DesktopHost {
        app: app.clone(),
        apps,
    });
    // Preferences keep their defaults until the settings window can change them.
    let manager = WindowManager::new(Arc::new(SystemWindows), host);
    engine.register(Arc::new(spellbar_builtins::window::commands(&manager)));
    manager
}

/// Carries out what window commands ask of the app.
struct DesktopHost {
    app: AppHandle,
    apps: Arc<ApplicationsProvider>,
}

impl WindowHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn present_app(&self, app: &WindowApp) -> AppLook {
        if let Some(entry) = self
            .apps
            .entry_by_app_id(&app.id)
            .or_else(|| self.apps.find_entry(|entry| is_installed_app(entry, app)))
        {
            return AppLook {
                name: entry.name,
                icon: Icon::App {
                    app_id: entry.id.as_str().to_owned(),
                },
            };
        }
        // The shell draws the icon of an application bundle or executable; on Linux an
        // executable only has the generic icon of its file type.
        let icon = match &app.path {
            Some(path) if !cfg!(target_os = "linux") => Icon::File {
                path: path.to_string_lossy().into_owned(),
            },
            _ => Icon::Glyph { name: "app".into() },
        };
        AppLook {
            name: app.name.clone(),
            icon,
        }
    }
}
