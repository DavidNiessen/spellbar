//! Carries out requests from links and the command line in the running app: shows the bar,
//! searches, runs items and opens choices. What a request may do is decided in
//! [`crate::links`]; this module only acts on it.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use spellbar_builtins::choose::{ChoiceHandle, ChoiceReceiver, ChooseOptions, ChooseView};
use spellbar_core::{
    ActionContext, ActionOutcome, Icon, Item, ItemId, ScoreBreakdown, ScoredItem, SearchEngine,
    SearchResponse, Section, SectionKind, ToastStyle,
};
use tauri::{AppHandle, Manager};

use crate::cli::Invocation;
use crate::control::{Development, Handler};
use crate::ipc::{PendingConfirmation, PresentedItem, PresentedSearch, PresentedView};
use crate::links::{self, ArgumentValue, Origin, Plan, Request};
use crate::state::AppState;
use crate::{bar, hud};

/// How long after the app started a request waits for an item that is not there yet:
/// applications and script commands load in the background, and a link may have started the
/// app.
const STARTUP_GRACE: Duration = Duration::from_secs(10);

/// When the app started, for [`STARTUP_GRACE`].
static STARTED: OnceLock<Instant> = OnceLock::new();

/// Choices waiting for the user, cancelled when the bar hides.
static CHOICES: Mutex<Vec<ChoiceHandle>> = Mutex::new(Vec::new());

/// Notes the start of the app.
pub fn started() {
    STARTED.get_or_init(Instant::now);
}

/// Carries out what the command line of this process or of a second launch asks for, on a
/// thread of its own: running an item can wait for the app to finish loading.
pub fn handle_invocation(app: &AppHandle, invocation: Invocation) {
    match invocation {
        Invocation::Launch => bar::show(app),
        Invocation::Request { request, origin } => handle_in_background(app, request, origin),
        Invocation::Choose(_) => {
            // Only the control socket has a way to answer.
            log::warn!("a choice can only be made through the control socket");
            bar::show(app);
        }
    }
}

/// Carries out a request on a thread of its own.
pub fn handle_in_background(app: &AppHandle, request: Request, origin: Origin) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("request".into())
        .spawn(move || {
            let _ = handle(&app, request, origin);
        });
    if let Err(error) = spawned {
        log::error!("cannot carry out a request: {error}");
    }
}

/// Carries out a request. Failures are shown in the HUD and returned for the command line.
pub fn handle(app: &AppHandle, request: Request, origin: Origin) -> Result<(), String> {
    log::info!("{origin:?} request: {request:?}");
    let result = match request {
        Request::Show => {
            bar::show(app);
            Ok(())
        }
        Request::Hide => {
            bar::hide(app);
            Ok(())
        }
        Request::Toggle => {
            bar::toggle(app);
            Ok(())
        }
        Request::Search { query } => {
            bar::present_search(app, PresentedSearch { query, item: None });
            Ok(())
        }
        Request::Run { item, arguments } => run_item(app, &item, &arguments, origin),
        Request::Settings { page } => {
            crate::settings::open(app, page.as_deref());
            Ok(())
        }
        Request::Onboarding => {
            crate::onboarding::open(app);
            Ok(())
        }
        Request::Invalid { reason } => Err(reason),
        Request::Extension {
            publisher,
            plugin,
            command,
            arguments,
        } => {
            let item = ItemId::new(
                links::PLUGINS_PROVIDER,
                &format!("{publisher}.{plugin}/{command}"),
            );
            run_item(app, &item, &arguments, origin)
        }
        Request::PluginSettings { plugin } => open_plugin_settings(app, &plugin),
        Request::Store {
            marketplace,
            plugin,
        } => {
            crate::store::open(app, marketplace, plugin);
            Ok(())
        }
    };
    if let Err(message) = &result {
        log::warn!("request failed: {message}");
        hud::show_failure(app, message);
    }
    result
}

/// Runs an item's primary action, or shows it in the bar when it needs input or a link must
/// ask first.
fn run_item(
    app: &AppHandle,
    id: &ItemId,
    values: &[ArgumentValue],
    origin: Origin,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let engine = &state.engine;
    let item = find(engine, id).ok_or_else(|| not_found(id))?;
    let action = item
        .primary_action()
        .cloned()
        .ok_or_else(|| format!("“{}” has nothing to run", item.title))?;
    let remembered = engine.remembered_arguments(id);
    match links::plan(&item, values, origin, &remembered).map_err(|error| error.to_string())? {
        Plan::Present {
            arguments,
            missing,
            confirm,
        } => {
            let confirmation = confirm.then(|| PendingConfirmation {
                confirmation: links::confirmation(&item),
                from_action: false,
            });
            present_item(app, engine, &item, arguments, missing, confirmation);
            Ok(())
        }
        Plan::Run { arguments } => {
            let context = ActionContext {
                query: String::new(),
                arguments,
                confirmed: false,
                form: None,
            };
            let outcome = engine
                .perform(id, &action.id, &context)
                .map_err(|error| error.to_string())?;
            carry_out(app, &state, &item, context.arguments, outcome)
        }
    }
}

/// Opens a loaded plugin's settings, waiting while the app is still loading its plugins.
fn open_plugin_settings(app: &AppHandle, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let plugins = state
        .plugins
        .as_ref()
        .ok_or("Plugins are not available in this copy of Spellbar")?;
    let started = *STARTED.get_or_init(Instant::now);
    while !plugins
        .extensions()
        .iter()
        .any(|extension| extension.id.to_string() == id)
    {
        if started.elapsed() > STARTUP_GRACE {
            return Err(format!("No plugin “{id}” is installed"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    crate::settings::open_at(app, Some("extensions"), Some(&format!("plugin-{id}")));
    Ok(())
}

/// What a request for an item that is not there says: a link to a plugin's command names the
/// command as the link does.
fn not_found(id: &ItemId) -> String {
    if id.provider() == links::PLUGINS_PROVIDER {
        format!("No plugin command “{}” is installed", id.key())
    } else {
        format!("Nothing found for “{id}”")
    }
}

/// The item, waiting while the app is still loading its items.
fn find(engine: &SearchEngine, id: &ItemId) -> Option<Item> {
    let started = *STARTED.get_or_init(Instant::now);
    loop {
        if let Some(item) = engine.item(id) {
            return Some(item);
        }
        if started.elapsed() > STARTUP_GRACE {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Shows `item` alone at root search with its arguments, focus and question: for a link or
/// the command line that runs an item needing input or confirmation, and for an item hotkey
/// whose command does.
pub fn present_item(
    app: &AppHandle,
    engine: &SearchEngine,
    item: &Item,
    arguments: Vec<String>,
    missing: Option<usize>,
    confirmation: Option<PendingConfirmation>,
) {
    let results =
        crate::commands::with_link_actions(engine.single(&item.id).unwrap_or_else(|| alone(item)));
    bar::present_search(
        app,
        PresentedSearch {
            query: String::new(),
            item: Some(PresentedItem {
                results,
                arguments,
                focus: missing.and_then(|index| u32::try_from(index).ok()),
                confirmation,
            }),
        },
    );
}

/// A response with `item` alone, for items outside provider snapshots (fallbacks).
fn alone(item: &Item) -> SearchResponse {
    let kind = SectionKind::Commands;
    SearchResponse {
        sections: vec![Section {
            kind,
            title: kind.title().to_owned(),
            items: vec![ScoredItem {
                item: item.clone(),
                score: 0.0,
                explanation: ScoreBreakdown::default(),
                match_ranges: Vec::new(),
            }],
        }],
        scope: None,
    }
}

/// Does what an action run from outside the bar asks for. The bar may be hidden, so views
/// and questions open it, and toasts become HUD messages.
fn carry_out(
    app: &AppHandle,
    state: &AppState,
    item: &Item,
    arguments: Vec<String>,
    outcome: ActionOutcome,
) -> Result<(), String> {
    match outcome {
        ActionOutcome::Confirm { confirmation } => {
            let pending = PendingConfirmation {
                confirmation,
                from_action: true,
            };
            present_item(app, &state.engine, item, arguments, None, Some(pending));
        }
        ActionOutcome::Push { view } => bar::present(
            app,
            PresentedView {
                view,
                icon: item.icon.clone(),
            },
        ),
        ActionOutcome::Toast { style, message } => match style {
            ToastStyle::Success => hud::show(app, &message),
            ToastStyle::Failure => return Err(message),
        },
        ActionOutcome::Invalid { errors } => {
            return Err(errors
                .message
                .or_else(|| errors.fields.first().map(|field| field.message.clone()))
                .unwrap_or_else(|| "Invalid input".into()));
        }
        ActionOutcome::KeepOpen | ActionOutcome::Pop | ActionOutcome::Update { .. } => {}
        other => {
            crate::commands::carry_out(app, state, &other).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// Cancels every choice that is still open, when the bar hides.
pub fn cancel_choices() {
    let choices = std::mem::take(&mut *CHOICES.lock().unwrap_or_else(PoisonError::into_inner));
    for choice in choices {
        choice.cancel();
    }
}

/// Answers the control socket with the running app.
#[derive(Debug)]
pub struct AppHandler {
    app: AppHandle,
}

impl AppHandler {
    /// A handler acting on `app`.
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl Handler for AppHandler {
    fn request(&self, request: Request, origin: Origin) -> Result<(), String> {
        handle(&self.app, request, origin)
    }

    fn choose(
        &self,
        choices: Vec<String>,
        options: ChooseOptions,
    ) -> Result<ChoiceReceiver, String> {
        let state = self.app.state::<AppState>();
        let (view, receiver) = ChooseView::new(choices, options);
        let view = state.engine.views().open(Box::new(view));
        bar::present(
            &self.app,
            PresentedView {
                view,
                icon: Icon::Glyph {
                    name: "list-checks".into(),
                },
            },
        );
        // From now on, hiding the bar cancels the choice.
        let mut choices = CHOICES.lock().unwrap_or_else(PoisonError::into_inner);
        choices.retain(|choice| !choice.is_answered());
        choices.push(receiver.handle());
        Ok(receiver)
    }

    fn develop(&self, folder: std::path::PathBuf) -> Result<Box<dyn Development>, String> {
        let state = self.app.state::<AppState>();
        let plugins = state
            .plugins
            .as_ref()
            .ok_or("plugins are not available in this app; see its log")?;
        let session = plugins.develop(&folder)?;
        log::info!("developing the plugin in {}", session.folder().display());
        Ok(Box::new(DevelopmentSession(session)))
    }
}

/// A plugin folder `spellbar dev` loaded.
struct DevelopmentSession(spellbar_builtins::plugins::DevSession);

impl Development for DevelopmentSession {
    fn status(&self) -> spellbar_builtins::plugins::DevStatus {
        self.0.status()
    }

    fn reload(&self) -> spellbar_builtins::plugins::DevStatus {
        self.0.reload()
    }

    fn next_log(&self, timeout: Duration) -> Option<spellbar_builtins::plugins::PluginLog> {
        if timeout.is_zero() {
            self.0.logs().try_recv().ok()
        } else {
            self.0.logs().recv_timeout(timeout).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_items_are_named_as_the_link_names_them() {
        assert_eq!(
            not_found(&ItemId::new(links::PLUGINS_PROVIDER, "acme.weather/today")),
            "No plugin command “acme.weather/today” is installed"
        );
        assert_eq!(
            not_found(&ItemId::new("apps", "firefox.desktop")),
            "Nothing found for “apps:firefox.desktop”"
        );
    }
}
