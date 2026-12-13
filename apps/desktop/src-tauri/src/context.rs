//! Context awareness (BAR-15): what the user was doing when the bar opened, read for the
//! search engine each time the bar opens from hidden.
//!
//! - The application in front and whether text is selected in it are read before the bar
//!   takes the focus, since both belong to the application in front. The selection is read
//!   without touching the application or the clipboard ([`Fallback::Never`]), and only
//!   whether there is one is kept. It may take at most [`SELECTION_BUDGET`] to keep the bar
//!   quick; a later answer still counts.
//! - The web site and the git repository in front are told from the title of the window in
//!   front, on a background thread: matched against the browser history and the projects
//!   Spellbar reads anyway (see [`Browsers::front_page_host`] and
//!   [`Developer::project_in_window`]).
//!
//! Nothing is read while context awareness is off, and nothing of it leaves the computer.
//!
//! [`Browsers::front_page_host`]: spellbar_builtins::browsers::Browsers::front_page_host
//! [`Developer::project_in_window`]: spellbar_builtins::developer::Developer::project_in_window

use std::sync::mpsc;
use std::time::Duration;

use spellbar_core::{ContextApp, ContextRepository, SearchContext};
use spellbar_platform::clipboard::frontmost_app;
use spellbar_platform::selection::{Fallback, selected_text};
use spellbar_platform::window::{self, WindowId};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// How long opening the bar waits for the application in front to tell whether text is
/// selected.
const SELECTION_BUDGET: Duration = Duration::from_millis(40);

/// Reads the context while the application in front still has the focus, hands what is
/// known at once to the engine, and the rest when the background thread has it, refreshing
/// the bar's results then. Call it just before the bar shows.
pub fn capture(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if !state.engine.context_awareness() {
        return;
    }
    // No window in front, or one of Spellbar's own: there is no context to read.
    let front = match window::front_window() {
        Ok(Some(front)) => Some(front),
        Ok(None) => {
            state.engine.set_context(SearchContext::default());
            return;
        }
        Err(_) => None,
    };
    let mut context = SearchContext {
        app: frontmost_app().map(|source| ContextApp {
            id: source.id,
            name: source.name,
        }),
        ..SearchContext::default()
    };

    let (sender, selection) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("bar-selection".into())
        .spawn(move || {
            let selected = selected_text(Fallback::Never)
                .ok()
                .flatten()
                .is_some_and(|text| !text.trim().is_empty());
            // The receiver is gone when the context thread no longer waits.
            let _ = sender.send(selected);
        });
    let selection = spawned.ok().map(|_| selection);
    let answered = selection
        .as_ref()
        .and_then(|selection| selection.recv_timeout(SELECTION_BUDGET).ok());
    context.selection = answered.unwrap_or(false);
    state.engine.set_context(context.clone());

    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("bar-context".into())
        .spawn(move || {
            let mut fuller = context.clone();
            if answered.is_none()
                && let Some(selection) = selection
            {
                fuller.selection = selection.recv().unwrap_or(false);
            }
            if let Some(front) = front {
                complete(&app, &mut fuller, front);
            }
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            // The bar may have opened again meanwhile, in front of something else.
            if fuller != context && state.engine.context() == context {
                state.engine.set_context(fuller);
                crate::bar::results_changed(&app);
            }
        });
    if let Err(error) = spawned {
        log::debug!("could not read the context: {error}");
    }
}

/// Adds the web site or repository that the window in front shows.
fn complete(app: &AppHandle, context: &mut SearchContext, front: WindowId) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Some(title) = window::windows().ok().and_then(|windows| {
        windows
            .into_iter()
            .find(|info| info.id == front)
            .map(|info| info.title)
    }) else {
        return;
    };
    let in_browser = context
        .app
        .as_ref()
        .is_some_and(|front| spellbar_builtins::browsers::is_browser(&front.id, &front.name));
    if in_browser {
        context.host = state.browsers.front_page_host(&title);
    } else if let Some(project) = state.developer.project_in_window(&title) {
        context.repository = Some(ContextRepository {
            path: project.path.to_string_lossy().into_owned(),
            name: project.name,
        });
    }
}
