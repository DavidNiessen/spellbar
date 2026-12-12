//! Text tools in the desktop app (TEXT-1): reading the selection and the clipboard, and
//! showing the bar again with the result list.

use std::sync::Arc;

use spellbar_builtins::text::{TextHost, TextTools};
use spellbar_core::{Icon, SearchEngine, ViewController};
use spellbar_platform::clipboard::Clipboard;
use spellbar_platform::selection::{Fallback, selected_text};
use tauri::{AppHandle, Manager};

use crate::ipc::PresentedView;
use crate::output::Output;
use crate::state::AppState;
use crate::{bar, hud};

/// Registers the text commands.
pub fn start(app: &AppHandle, engine: &SearchEngine, output: Arc<Output>) {
    let tools = TextTools::new(host(app, output));
    engine.register(Arc::new(spellbar_builtins::text::commands(&tools)));
}

/// What commands that read and give text use of the app; automations share it.
pub fn host(app: &AppHandle, output: Arc<Output>) -> Arc<dyn TextHost> {
    Arc::new(DesktopHost {
        app: app.clone(),
        output,
    })
}

/// Carries out what text commands ask of the app.
struct DesktopHost {
    app: AppHandle,
    output: Arc<Output>,
}

impl TextHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn selection(&self) -> Option<String> {
        selected_text(Fallback::CopyShortcut)
            .inspect_err(|error| log::warn!("could not read the selected text: {error}"))
            .ok()
            .flatten()
    }

    fn clipboard_text(&self) -> Option<String> {
        Clipboard::new()
            .inspect_err(|error| log::warn!("could not open the clipboard: {error}"))
            .ok()?
            .read_text()
    }

    fn present(&self, view: Box<dyn ViewController>) {
        let state = self.app.state::<AppState>();
        let view = state.engine.views().open(view);
        bar::present(
            &self.app,
            PresentedView {
                view,
                icon: Icon::Glyph {
                    name: "type".into(),
                },
            },
        );
    }

    fn paste(&self, text: &str) -> Result<(), String> {
        self.output.paste_text(text)
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.output.copy_text(text)
    }

    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }
}
