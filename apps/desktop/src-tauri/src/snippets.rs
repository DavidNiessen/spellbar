//! Snippets in the desktop app: their file, inserting into other applications, file dialogs
//! and text expansion.

use std::path::PathBuf;
use std::sync::Arc;

use glinto_builtins::clipboard::ClipboardService;
use glinto_builtins::snippets::{Expander, FileDialogs, SnippetHost, SnippetStore, Snippets};
use glinto_config::{FileWatch, UserFile};
use glinto_core::{Icon, SearchEngine, ViewController};
use glinto_platform::insert::{InsertOptions, insert_text};
use glinto_platform::keyboard::Injector;
use glinto_platform::selection::{Fallback, selected_text};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

use crate::ipc::PresentedView;
use crate::output::Output;
use crate::state::AppState;
use crate::{bar, hud};

/// Name of the snippets file in the app's config folder.
const SNIPPETS_FILE: &str = "snippets.toml";

/// What keeps snippets running: the file watcher and the expander. Dropping it stops both.
pub struct SnippetsRuntime {
    _file_watch: Option<FileWatch>,
    _expander: Option<Expander>,
}

/// Opens the snippets file, registers the snippet providers and starts text expansion.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
    clipboard: Option<Arc<ClipboardService>>,
) -> Result<SnippetsRuntime, Box<dyn std::error::Error>> {
    let path = snippets_path(app)?;
    let store = SnippetStore::open(UserFile::new(path));
    let file_watch = store
        .watch()
        .inspect_err(|error| log::warn!("not watching the snippets file: {error}"))
        .ok();
    let host = Arc::new(DesktopHost {
        app: app.clone(),
        output,
    });
    let snippets = Snippets::new(store, host, clipboard);
    engine.register(Arc::new(glinto_builtins::snippets::SnippetsProvider::new(
        &snippets,
    )));
    engine.register(Arc::new(glinto_builtins::snippets::commands(
        &snippets,
        Arc::new(DesktopDialogs { app: app.clone() }),
    )));
    let expander = match Expander::start(Arc::clone(&snippets)) {
        Ok(expander) => Some(expander),
        Err(error) => {
            log::warn!("snippet keywords will not expand: {error}");
            None
        }
    };
    Ok(SnippetsRuntime {
        _file_watch: file_watch,
        _expander: expander,
    })
}

fn snippets_path(app: &AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(SNIPPETS_FILE))
}

/// Carries out what snippets ask of the app.
struct DesktopHost {
    app: AppHandle,
    output: Arc<Output>,
}

impl SnippetHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.output.copy_text(text)
    }

    fn insert(&self, text: &str, caret: Option<usize>) -> Result<(), String> {
        let options = InsertOptions {
            caret,
            ..InsertOptions::default()
        };
        insert_text(text, &options).map_err(|error| error.to_string())
    }

    fn selection(&self) -> Option<String> {
        selected_text(Fallback::CopyShortcut)
            .inspect_err(|error| log::warn!("could not read the selected text: {error}"))
            .ok()
            .flatten()
    }

    fn delete_backwards(&self, count: usize) -> Result<(), String> {
        Injector::new()
            .and_then(|injector| injector.send_backspaces(count))
            .map_err(|error| error.to_string())
    }

    fn show_view(&self, view: Box<dyn ViewController>) {
        let state = self.app.state::<AppState>();
        let view = state.engine.views().open(view);
        bar::present(
            &self.app,
            PresentedView {
                view,
                icon: Icon::Glyph {
                    name: "text".into(),
                },
            },
        );
    }

    fn has_focus(&self) -> bool {
        self.app
            .webview_windows()
            .values()
            .any(|window| window.is_focused().unwrap_or(false))
    }
}

/// Native open and save dialogs, attached to the bar. The bar stays open while one shows.
struct DesktopDialogs {
    app: AppHandle,
}

impl DesktopDialogs {
    /// A file dialog attached to the bar that starts in the user's documents folder.
    fn dialog(&self, title: &str) -> FileDialogBuilder<tauri::Wry> {
        let mut dialog = self.app.dialog().file().set_title(title);
        if let Some(window) = self.app.get_webview_window(bar::LABEL) {
            dialog = dialog.set_parent(&window);
        }
        let paths = self.app.path();
        if let Ok(folder) = paths.document_dir().or_else(|_| paths.home_dir()) {
            dialog = dialog.set_directory(folder);
        }
        dialog
    }
}

impl FileDialogs for DesktopDialogs {
    fn pick_file(&self, title: &str, extensions: &[&str]) -> Option<PathBuf> {
        let _open = bar::hold_open(&self.app);
        self.dialog(title)
            .add_filter("Snippets", extensions)
            .blocking_pick_file()
            .and_then(|path| path.into_path().ok())
    }

    fn save_file(&self, title: &str, default_name: &str) -> Option<PathBuf> {
        let _open = bar::hold_open(&self.app);
        self.dialog(title)
            .set_file_name(default_name)
            .blocking_save_file()
            .and_then(|path| path.into_path().ok())
    }
}
