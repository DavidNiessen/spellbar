//! Commands the UI can invoke. Every command is typed end to end through `tauri-specta`.

use serde::Deserialize;
use spellbar_core::{
    ActionContext, ActionOutcome, ActionSpec, FormValues, ItemId, ScopeInfo, SearchResponse,
    UserAction, View, ViewId,
};
use tauri::{AppHandle, State};

use crate::error::CommandError;
use crate::ipc::BarShown;
use crate::state::AppState;
use crate::{bar, hud, links};

/// Most results shown per section while typing.
const RESULTS_PER_SECTION: usize = 8;
/// Most results shown per section in a scope (BAR-17), where one source fills the list.
const RESULTS_PER_SCOPED_SECTION: usize = 40;

/// The action the app adds to root items that a link can run; see [`with_link_actions`].
const COPY_DEEP_LINK: &str = "copy-deep-link";

/// Searches every provider, or only the scope with ID `scope` (BAR-17). A query that starts
/// with a scope keyword searches that scope and says so in the response. Runs on a worker
/// thread so typing never blocks the main thread.
#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    query: String,
    scope: Option<String>,
) -> Result<SearchResponse, CommandError> {
    let response = if let Some(scope) = scope {
        state
            .engine
            .search_in(&scope, &query, RESULTS_PER_SCOPED_SECTION)
    } else {
        let limit = if state.engine.parse_scope(&query).is_some() {
            RESULTS_PER_SCOPED_SECTION
        } else {
            RESULTS_PER_SECTION
        };
        state.engine.search(&query, limit)
    };
    Ok(with_link_actions(response))
}

/// The scopes root search can be narrowed to (BAR-17), in the order Tab goes through them.
#[tauri::command]
pub async fn scopes(state: State<'_, AppState>) -> Result<Vec<ScopeInfo>, CommandError> {
    Ok(state.engine.scopes())
}

/// Opens a scope that searches a command's view (BAR-17), such as clipboard history, with
/// `query` as the view's search text.
#[tauri::command]
pub async fn open_scope(
    app: AppHandle,
    state: State<'_, AppState>,
    scope: String,
    query: String,
) -> Result<ActionOutcome, CommandError> {
    let mut outcome = state.engine.open_scope(&scope)?;
    if let ActionOutcome::Push { view } = &mut outcome
        && !query.is_empty()
    {
        view.view = state.engine.views().search(view.id, &query)?;
    }
    carry_out(&app, &state, &outcome)?;
    Ok(outcome)
}

/// The scope Tab enters after `text`: the one with this keyword, else the first whose name
/// starts with it.
#[tauri::command]
pub async fn complete_scope(
    state: State<'_, AppState>,
    text: String,
) -> Result<Option<ScopeInfo>, CommandError> {
    Ok(state.engine.complete_scope(&text))
}

/// What the bar shows before the user types: favorites, then recently used items.
#[tauri::command]
pub async fn empty_state(state: State<'_, AppState>) -> Result<SearchResponse, CommandError> {
    Ok(with_link_actions(state.engine.empty_state()))
}

/// Adds "Copy Deep Link" to the actions of every result a link can run, so users find the
/// links (SET-6).
pub(crate) fn with_link_actions(mut response: SearchResponse) -> SearchResponse {
    for section in &mut response.sections {
        for result in &mut section.items {
            let item = &mut result.item;
            if links::offers_link(item, section.kind)
                && !item
                    .actions
                    .iter()
                    .any(|action| action.id == COPY_DEEP_LINK)
            {
                item.actions.push(
                    ActionSpec::new(COPY_DEEP_LINK, "Copy Deep Link").with_shortcut("mod+shift+."),
                );
            }
        }
    }
    response
}

/// An action to run on a root search result.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RunAction {
    /// The search text the result was found with.
    pub query: String,
    /// The result.
    pub item_id: String,
    /// One of the result's actions.
    pub action_id: String,
    /// Values of the result's inline arguments, in order; for a fallback, the query.
    pub arguments: Vec<String>,
    /// The user agreed to the confirmation the action asked for.
    pub confirmed: bool,
}

/// Runs an action of a result, learns from the choice, and carries out what the action asks
/// for (closing the bar, copying, pasting). Pushed views are opened and returned.
#[tauri::command]
pub async fn run_action(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RunAction,
) -> Result<ActionOutcome, CommandError> {
    let item_id = ItemId::from(request.item_id);
    if request.action_id == COPY_DEEP_LINK {
        let outcome = copy_deep_link(&state, &item_id, &request.arguments)?;
        carry_out(&app, &state, &outcome)?;
        return Ok(outcome);
    }
    let context = ActionContext {
        query: request.query,
        arguments: request.arguments,
        confirmed: request.confirmed,
        form: None,
    };
    let outcome = state
        .engine
        .perform(&item_id, &request.action_id, &context)?;

    // A question or rejected input is not a choice yet; learn once the action went through.
    // Changing an item's favorite, alias or hotkey is not using it.
    if !matches!(
        outcome,
        ActionOutcome::Confirm { .. } | ActionOutcome::Invalid { .. }
    ) && UserAction::from_id(&request.action_id).is_none()
        && let Err(error) = state.engine.record_selection(&context.query, &item_id)
    {
        // Learning is best effort; the action itself succeeded.
        log::warn!("could not record the selection of {item_id}: {error}");
    }
    carry_out(&app, &state, &outcome)?;
    Ok(outcome)
}

/// Copies the link that runs an item, with the argument values the user typed.
fn copy_deep_link(
    state: &AppState,
    item_id: &ItemId,
    arguments: &[String],
) -> Result<ActionOutcome, CommandError> {
    let item = state
        .engine
        .item(item_id)
        .ok_or_else(|| CommandError::NotFound(format!("no item with ID {item_id}")))?;
    let link = links::link_with_values(&item, arguments)
        .ok_or_else(|| CommandError::Unsupported(format!("“{}” has no deep link", item.title)))?;
    Ok(ActionOutcome::CopyText { text: link })
}

/// Most searches ↑ goes back through (BAR-12).
const HISTORY_LIMIT: usize = 100;

/// The searches the user ran from root search, newest first, for ↑ on an empty search
/// (BAR-12); empty while search history is off.
#[tauri::command]
pub async fn search_history(state: State<'_, AppState>) -> Result<Vec<String>, CommandError> {
    Ok(state.engine.search_history(HISTORY_LIMIT))
}

/// The values an item's inline arguments last ran with, to prefill its fields.
#[tauri::command]
pub async fn remembered_arguments(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<Vec<String>, CommandError> {
    Ok(state.engine.remembered_arguments(&ItemId::from(item_id)))
}

/// An action to run on a row of an open view, or on a detail or form view itself.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ViewAction {
    /// The view.
    pub view_id: ViewId,
    /// The view's search text.
    pub query: String,
    /// The row; for a detail or form view, the empty string.
    pub item_id: String,
    /// One of the row's actions.
    pub action_id: String,
    /// The user agreed to the confirmation the action asked for.
    pub confirmed: bool,
    /// For a form view: the values of its fields, by field ID. `None` for other views.
    pub form: Option<FormValues>,
}

/// Runs an action of a row of an open view, or of a form with its values, and carries out
/// what it asks for. Rejected form values come back as [`ActionOutcome::Invalid`].
#[tauri::command]
pub async fn view_action(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ViewAction,
) -> Result<ActionOutcome, CommandError> {
    let context = ActionContext {
        query: request.query,
        arguments: Vec::new(),
        confirmed: request.confirmed,
        form: request.form,
    };
    let outcome = state.engine.views().perform(
        request.view_id,
        &request.item_id,
        &request.action_id,
        &context,
    )?;
    carry_out(&app, &state, &outcome)?;
    Ok(outcome)
}

/// Renders an open view for its search text.
#[tauri::command]
pub async fn view_search(
    state: State<'_, AppState>,
    view_id: ViewId,
    query: String,
) -> Result<View, CommandError> {
    Ok(state.engine.views().search(view_id, &query)?)
}

/// Chooses a value in an open view's search bar dropdown and renders the view again.
#[tauri::command]
pub async fn view_dropdown(
    state: State<'_, AppState>,
    view_id: ViewId,
    value: String,
) -> Result<View, CommandError> {
    Ok(state.engine.views().set_dropdown(view_id, &value)?)
}

/// Tells an open view which row is selected (`null` when none), so a plugin's
/// `onSelectionChange` runs. The bar throttles these; repeats of the same row are dropped.
#[tauri::command]
pub async fn view_select(
    state: State<'_, AppState>,
    view_id: ViewId,
    item_id: Option<String>,
) -> Result<(), CommandError> {
    Ok(state.engine.views().select(view_id, item_id.as_deref())?)
}

/// Loads the next page of a paginated list or grid (`pagination.hasMore`) and renders the
/// view again.
#[tauri::command]
pub async fn view_load_more(
    state: State<'_, AppState>,
    view_id: ViewId,
) -> Result<View, CommandError> {
    Ok(state.engine.views().load_more(view_id)?)
}

/// Asks for files or folders with the system's dialog, for a form's file picker. Empty
/// when the user cancelled.
#[tauri::command]
pub async fn pick_files(
    app: AppHandle,
    window: tauri::WebviewWindow,
    title: String,
    multiple: bool,
    directories: bool,
) -> Result<Vec<String>, CommandError> {
    use tauri::Manager as _;
    use tauri_plugin_dialog::DialogExt as _;
    let mut dialog = app.dialog().file().set_title(title).set_parent(&window);
    if let Ok(home) = app.path().home_dir() {
        dialog = dialog.set_directory(home);
    }
    // The bar hides when it loses focus; the dialog takes the focus while it is open.
    let held = bar::hold_open(&app);
    let picked = match (directories, multiple) {
        (true, true) => dialog.blocking_pick_folders().unwrap_or_default(),
        (true, false) => dialog.blocking_pick_folder().into_iter().collect(),
        (false, true) => dialog.blocking_pick_files().unwrap_or_default(),
        (false, false) => dialog.blocking_pick_file().into_iter().collect(),
    };
    drop(held);
    Ok(picked
        .into_iter()
        .filter_map(|path| path.into_path().ok())
        .map(|path| path.display().to_string())
        .collect())
}

/// Closes a view the user navigated away from. Unknown IDs are ignored.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the state by value"
)]
pub fn close_view(state: State<'_, AppState>, view_id: ViewId) {
    state.engine.views().close(view_id);
}

/// Closes every view, when the bar returns to root search.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the state by value"
)]
pub fn close_all_views(state: State<'_, AppState>) {
    state.engine.views().close_all();
}

/// Does what an outcome asks of the app: hide the bar, copy or paste. Outcomes that change
/// what the bar shows (views, toasts, questions) are left to the UI.
pub(crate) fn carry_out(
    app: &AppHandle,
    state: &AppState,
    outcome: &ActionOutcome,
) -> Result<(), CommandError> {
    match outcome {
        ActionOutcome::Close => bar::hide(app),
        ActionOutcome::Hud { message } => {
            bar::hide(app);
            hud::show(app, message);
        }
        ActionOutcome::CopyText { text } => {
            state.output.copy_text(text).map_err(CommandError::Failed)?;
            bar::hide(app);
            hud::show(app, "Copied to Clipboard");
        }
        ActionOutcome::PasteText { text } => {
            bar::hide(app);
            state
                .output
                .paste_text(text)
                .map_err(CommandError::Failed)?;
        }
        _ => {}
    }
    Ok(())
}

/// Opens a link from a view (Markdown or metadata) with the application registered for its
/// scheme, and hides the bar. Only web and mail links are allowed: view content may come
/// from plugins, and a link must not be able to start arbitrary applications.
#[tauri::command]
pub async fn open_url(app: AppHandle, url: String) -> Result<(), CommandError> {
    let url = spellbar_platform::shell::validate_url(&url)
        .map_err(|error| CommandError::Failed(error.to_string()))?;
    let scheme = url.split_once(':').map_or("", |(scheme, _)| scheme);
    if !LINK_SCHEMES.iter().any(|s| s.eq_ignore_ascii_case(scheme)) {
        return Err(CommandError::Unsupported(format!(
            "links to {scheme}: cannot be opened from here"
        )));
    }
    spellbar_platform::shell::open_url(url)
        .map_err(|error| CommandError::Failed(error.to_string()))?;
    bar::hide(&app);
    Ok(())
}

/// Schemes a link in a view may use.
const LINK_SCHEMES: &[&str] = &["http", "https", "mailto", "tel"];

/// An emoji to test the emoji font with, see [`emoji_probes`].
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct EmojiProbe {
    /// The emoji version, such as `"15.1"`.
    pub version: String,
    /// An emoji that version introduced.
    pub glyph: String,
}

/// One emoji per emoji version, oldest first. The bar draws them to find the newest version
/// its font supports and reports it with [`set_emoji_support`].
#[tauri::command]
pub fn emoji_probes() -> Vec<EmojiProbe> {
    spellbar_builtins::emoji::version_probes()
        .into_iter()
        .map(|(version, glyph)| EmojiProbe {
            version: version.to_string(),
            glyph: glyph.to_owned(),
        })
        .collect()
}

/// Records the newest emoji version the bar's font draws (`None`: unknown, show all), so the
/// emoji picker leaves out emoji that would show as empty boxes.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri passes arguments by value"
)]
pub fn set_emoji_support(version: Option<String>) -> Result<(), CommandError> {
    let version = version
        .map(|text| {
            spellbar_emoji::EmojiVersion::parse(&text)
                .ok_or_else(|| CommandError::Failed(format!("invalid emoji version {text:?}")))
        })
        .transpose()?;
    spellbar_builtins::emoji::set_supported_version(version);
    Ok(())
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

/// In compact mode, shows the whole bar or only its search field (BAR-11); `animate` moves the
/// window's edge with a spring, for platforms whose window material the page cannot animate.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the handle by value"
)]
pub fn set_bar_expanded(app: AppHandle, expanded: bool, animate: bool) {
    bar::set_expanded(&app, expanded, animate);
}

/// How the bar is showing: `None` while it is hidden. The UI asks once it listens for
/// [`crate::ipc::BarShown`], because the bar can be shown (by `spellbar toggle`, a link, an
/// early hotkey press or a typed snippet keyword) before its page has loaded, and that event
/// would be lost.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the handle by value"
)]
pub fn bar_state(app: AppHandle) -> Option<BarShown> {
    bar::shown_state(&app)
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

/// The screen capture the color picker window shows, `None` when no pick is waiting. The
/// page asks once it listens for [`crate::color_picker::PickerStarted`], which may have been
/// sent before it loaded.
#[tauri::command]
pub fn picker_state() -> Option<crate::color_picker::PickerFrame> {
    crate::color_picker::frame()
}

/// The user picked the pixel `point` of capture `generation`, or cancelled (`None`).
#[tauri::command]
pub fn picker_done(generation: u32, point: Option<crate::color_picker::PickerPoint>) {
    crate::color_picker::done(generation, point);
}

/// Every alert the alert window shows, newest first. The window asks once it listens for
/// [`crate::alert::AlertsChanged`], which may have been sent before it loaded.
#[tauri::command]
pub fn alert_state() -> Vec<crate::alert::Alert> {
    crate::alert::list()
}

/// The user dismissed alert `id`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the handle by value"
)]
pub fn alert_dismiss(app: AppHandle, id: u32) {
    crate::alert::dismiss(&app, id);
}

/// The user pressed the action button of alert `id`, such as restarting the timer.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the handle by value"
)]
pub fn alert_perform(app: AppHandle, id: u32) {
    crate::alert::perform(&app, id);
}
