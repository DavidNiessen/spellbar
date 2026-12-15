//! Widgets in the desktop app (EXT-5): the widgets file in the config folder, the sources that
//! render them, and the commands the bar's widget row uses.
//!
//! The widgets service renders on a thread of its own and says when placements have new
//! content; every window that shows widgets hears it as [`WidgetsChanged`] and asks for the
//! contents it shows.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use spellbar_builtins::widgets::{
    BuiltinSources, BuiltinWidgets, PluginWidgets, WIDGETS_FILE, WidgetOutcome, WidgetSource,
    Widgets, WidgetsEvent, WidgetsStore,
};
use spellbar_config::UserFile;
use spellbar_core::protocol::widget::{WidgetContent, WidgetInfo, WidgetPlacement};
use spellbar_core::providers::Command;
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Icon, ItemId, Outcome, SearchEngine,
};
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event as _;

use crate::commands::carry_out;
use crate::error::CommandError;
use crate::state::AppState;

/// Placements changed: the layout (which widgets, where, at which size) or the contents of
/// some of them. Windows that show widgets fetch what they need again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct WidgetsChanged {
    /// The placements, sizes or the dock changed.
    pub layout: bool,
    /// Placements with new content.
    pub instances: Vec<String>,
}

/// The bar enters customize mode for its widget row.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct CustomizeWidgets;

/// One placement's content.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct WidgetCard {
    /// The placement.
    pub instance: String,
    /// What it shows; `null` while it renders for the first time.
    pub content: Option<WidgetContent>,
}

/// Everything a surface needs to draw: the widgets that can be placed and the bar's row.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct WidgetRow {
    /// Widgets that can be placed.
    pub catalog: Vec<WidgetInfo>,
    /// The row's placements, in order.
    pub row: Vec<WidgetPlacement>,
    /// Why the widgets file could not be read, if it could not.
    pub error: Option<String>,
}

/// What the app needs to place and render widgets.
pub struct Sources<'a> {
    /// Timers, for the Timers widget.
    pub timers: Option<Arc<spellbar_builtins::timers::Timers>>,
    /// Clipboard history, for Recent Clips.
    pub clipboard: Option<Arc<spellbar_builtins::clipboard::ClipboardService>>,
    /// Calendars, for Up Next.
    pub calendars: Arc<spellbar_builtins::calendar::Calendars>,
    /// Plugins, for theirs.
    pub plugins: Option<&'a spellbar_builtins::plugins::Plugins>,
}

/// Opens the widgets file, starts rendering and tells every window when something changed.
/// `None` when the config folder cannot be found.
pub fn start(app: &AppHandle, sources: Sources<'_>) -> Option<Widgets> {
    let config_dir = crate::paths::config_dir()
        .inspect_err(|error| log::error!("widgets are unavailable: {error}"))
        .ok()?;
    let store = Arc::new(WidgetsStore::open(UserFile::new(
        config_dir.join(WIDGETS_FILE),
    )));
    if let Some(error) = store.error() {
        log::warn!("{WIDGETS_FILE}: {error}");
    }
    let builtin = BuiltinWidgets::new(BuiltinSources {
        timers: sources.timers,
        clipboard: sources.clipboard,
        calendars: Some(sources.calendars),
        processes: Some(Arc::new(
            spellbar_builtins::processes::SystemProcesses::default(),
        )),
    });
    let mut list: Vec<Arc<dyn WidgetSource>> = vec![Arc::new(builtin)];
    if let Some(plugins) = sources.plugins {
        list.push(Arc::new(PluginWidgets(plugins.clone())));
    }
    let widgets = Widgets::new(store, list);
    if let Err(error) = widgets.watch_file() {
        log::warn!("not watching {WIDGETS_FILE}: {error}");
    }
    if let Some(plugins) = sources.plugins {
        widgets.follow_plugins(plugins);
    }
    let handle = app.clone();
    widgets.on_change(move |event| {
        let changed = match event {
            WidgetsEvent::Layout => {
                crate::desktop_widgets::sync_later(&handle);
                WidgetsChanged {
                    layout: true,
                    instances: Vec::new(),
                }
            }
            WidgetsEvent::Contents(instances) => WidgetsChanged {
                layout: false,
                instances: instances.clone(),
            },
        };
        if let Err(error) = changed.emit(&handle) {
            log::warn!("could not tell the windows about widgets: {error}");
        }
    });
    Some(widgets)
}

/// The "Customize Widgets" command: the bar shows its widget row in customize mode.
pub fn customize_command(app: &AppHandle) -> Command {
    let app = app.clone();
    Command::new(
        "customize-widgets",
        "Customize Widgets",
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            if let Err(error) = CustomizeWidgets.emit_to(&app, crate::bar::LABEL) {
                log::warn!("could not open customize mode: {error}");
            }
            Ok(ActionOutcome::KeepOpen.into())
        },
    )
    .with_subtitle("Spellbar")
    .with_icon(Icon::Glyph {
        name: "layout-grid".into(),
    })
    .with_keywords(&["widgets", "widget row", "dashboard", "customize"])
}

/// The "Unlock Desktop Widgets" command: locked desktop widgets let the pointer through, so
/// they are unlocked from the bar.
pub fn unlock_command(app: &AppHandle) -> Command {
    let app = app.clone();
    Command::new(
        "unlock-desktop-widgets",
        "Unlock Desktop Widgets",
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            let widgets = app
                .try_state::<AppState>()
                .and_then(|state| state.widgets.clone())
                .ok_or_else(|| ActionError::Failed("Widgets are unavailable".into()))?;
            widgets
                .edit(|file| {
                    for widget in &mut file.desktop {
                        widget.locked = false;
                    }
                    Ok(())
                })
                .map_err(ActionError::Failed)?;
            Ok(ActionOutcome::Hud {
                message: "Desktop Widgets Unlocked".into(),
            }
            .into())
        },
    )
    .with_subtitle("Spellbar")
    .with_icon(Icon::Glyph {
        name: "lock".into(),
    })
    .with_keywords(&["widgets", "desktop", "unlock", "move"])
}

/// Tells the widgets whether the bar, and with it the widget row, is showing.
pub fn bar_visible(app: &AppHandle, visible: bool) {
    if let Some(widgets) = app
        .try_state::<AppState>()
        .and_then(|state| state.widgets.clone())
    {
        widgets.set_row_visible(visible);
    }
}

fn service(state: &AppState) -> Result<&Widgets, CommandError> {
    state
        .widgets
        .as_ref()
        .ok_or_else(|| CommandError::Unsupported("Widgets are unavailable".into()))
}

/// The widgets that can be placed and the bar's widget row.
#[tauri::command]
pub async fn widget_row(state: State<'_, AppState>) -> Result<WidgetRow, CommandError> {
    let widgets = service(&state)?;
    Ok(WidgetRow {
        catalog: widgets.catalog(),
        row: widgets.row(),
        error: widgets.error(),
    })
}

/// What placements show now. One that has not rendered yet comes without content and
/// renders on its own; [`WidgetsChanged`] says when.
#[tauri::command]
pub async fn widget_contents(
    state: State<'_, AppState>,
    instances: Vec<String>,
) -> Result<Vec<WidgetCard>, CommandError> {
    Ok(service(&state)?
        .contents(&instances)
        .into_iter()
        .map(|content| WidgetCard {
            instance: content.instance,
            content: content.content,
        })
        .collect())
}

/// Replaces the bar's widget row, as customize mode leaves it.
#[tauri::command]
pub async fn set_widget_row(
    state: State<'_, AppState>,
    row: Vec<WidgetPlacement>,
) -> Result<(), CommandError> {
    service(&state)?
        .set_row(&row)
        .map_err(CommandError::InvalidArgument)
}

/// Renders a placement again with fresh data.
#[tauri::command]
pub async fn refresh_widget(
    state: State<'_, AppState>,
    instance: String,
) -> Result<(), CommandError> {
    service(&state)?.refresh(&instance);
    Ok(())
}

/// Runs action `action` of row `row` (`""` for the card itself) of a placement, and carries
/// out what it asks for, like an action in the bar. A view it opens from a desktop widget or
/// the dock shows in the bar.
#[tauri::command]
pub async fn widget_action(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    instance: String,
    row: String,
    action: String,
) -> Result<ActionOutcome, CommandError> {
    let outcome = service(&state)?
        .action(&instance, &row, &action)
        .map_err(CommandError::NotFound)?;
    let outcome = resolve(&app, &state.engine, outcome)?;
    // A view a desktop widget or the dock opens shows in the bar.
    if window.label() != crate::bar::LABEL
        && let ActionOutcome::Push { view } = outcome
    {
        crate::bar::present(
            &app,
            crate::ipc::PresentedView {
                view,
                icon: Icon::None,
            },
        );
        return Ok(ActionOutcome::KeepOpen);
    }
    carry_out(&app, &state, &outcome)?;
    Ok(outcome)
}

/// What a widget's action leads to, as an action of the bar would.
fn resolve(
    app: &AppHandle,
    engine: &SearchEngine,
    outcome: WidgetOutcome,
) -> Result<ActionOutcome, CommandError> {
    Ok(match outcome {
        WidgetOutcome::Outcome(outcome) => engine.views().resolve(outcome),
        WidgetOutcome::RunItem(item_id) => run_item(engine, &item_id)?,
        WidgetOutcome::OpenSettings(page) => {
            let app = app.clone();
            std::thread::spawn(move || crate::settings::open(&app, Some(&page)));
            ActionOutcome::Close
        }
        WidgetOutcome::Changed => ActionOutcome::KeepOpen,
    })
}

/// Runs the primary action of a root search item, such as opening the Timers command.
fn run_item(engine: &SearchEngine, item_id: &ItemId) -> Result<ActionOutcome, CommandError> {
    let item = engine
        .item(item_id)
        .ok_or_else(|| CommandError::NotFound(format!("{item_id} is not available")))?;
    let action = item
        .primary_action()
        .ok_or_else(|| CommandError::Unsupported(format!("“{}” cannot run", item.title)))?;
    Ok(engine.perform(item_id, &action.id, &ActionContext::default())?)
}
