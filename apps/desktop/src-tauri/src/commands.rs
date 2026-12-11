//! Commands the UI can invoke. Every command is typed end to end through `tauri-specta`.

use glinto_core::{ActionContext, ActionOutcome, ItemId, SearchResponse};
use tauri::{AppHandle, State};

use crate::error::CommandError;
use crate::state::AppState;
use crate::{bar, hud};

/// Most results shown per section while typing.
const RESULTS_PER_SECTION: usize = 8;

/// Searches every provider. Runs on a worker thread so typing never blocks the main thread.
#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    query: String,
) -> Result<SearchResponse, CommandError> {
    Ok(state.engine.search(&query, RESULTS_PER_SECTION))
}

/// What the bar shows before the user types: favorites, then recently used items.
#[tauri::command]
pub async fn empty_state(state: State<'_, AppState>) -> Result<SearchResponse, CommandError> {
    Ok(state.engine.empty_state())
}

/// Runs an action of a result, learns from the choice, and carries out what the action asks
/// for (closing the bar, copying, pasting).
#[tauri::command]
pub async fn run_action(
    app: AppHandle,
    state: State<'_, AppState>,
    query: String,
    item_id: String,
    action_id: String,
) -> Result<ActionOutcome, CommandError> {
    let item_id = ItemId::from(item_id);
    let outcome = state
        .engine
        .perform(&item_id, &action_id, &ActionContext::with_query(&query))?;

    if let Err(error) = state.engine.record_selection(&query, &item_id) {
        // Learning is best effort; the action itself succeeded.
        log::warn!("could not record the selection of {item_id}: {error}");
    }

    match &outcome {
        ActionOutcome::Close => bar::hide(&app),
        ActionOutcome::CopyText { text } => {
            state.output.copy_text(text).map_err(CommandError::Failed)?;
            bar::hide(&app);
            hud::show(&app, "Copied to Clipboard");
        }
        ActionOutcome::PasteText { text } => {
            bar::hide(&app);
            state
                .output
                .paste_text(text)
                .map_err(CommandError::Failed)?;
        }
        _ => {}
    }
    Ok(outcome)
}

/// Forgets everything learned about an item's ranking.
#[tauri::command]
pub async fn reset_ranking(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<(), CommandError> {
    state
        .engine
        .reset_item(&ItemId::from(item_id))
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Hides the bar. The UI calls this after its hide animation.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the handle by value"
)]
pub fn hide_bar(app: AppHandle) {
    bar::hide(&app);
}

/// Whether the bar is showing. The UI asks once it listens for [`crate::ipc::BarShown`],
/// because the bar can be shown (by `--toggle` or an early hotkey press) before its page has
/// loaded, and that event would be lost.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the handle by value"
)]
pub fn bar_visible(app: AppHandle) -> bool {
    bar::is_visible(&app)
}

/// The HUD finished its fade-out and can be hidden.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the handle by value"
)]
pub fn hud_done(app: AppHandle) {
    hud::hide(&app);
}
