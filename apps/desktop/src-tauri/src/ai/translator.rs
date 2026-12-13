//! The translator window (AI-9): the text on the left, its translation streaming in on the
//! right, with the source language detected (or picked) and the target language remembered
//! as `[ai] translate-to`.
//!
//! Like the chat window it is a normal, decorated window created on first use; only one
//! exists. It opens with the text selected in the application in front, or with the text a
//! translation in the bar hands over. Translations stream to it as [`TranslatorStream`]
//! events, each tagged with the run the window started, so a late event of an older run is
//! ignored.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use spellbar_ai::ipc::{Constraint, Outcome};
use spellbar_ai::{Sink, StreamEvent};
use spellbar_builtins::ai::Request;
use spellbar_builtins::ai::translate::{self, Language};
use spellbar_builtins::general::SettingChange;
use spellbar_platform::selection::{Fallback, selected_text};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use super::AiRuntime;
use super::ipc::{blocking, failed, runtime};
use crate::error::CommandError;
use crate::state::AppState;

/// Window label of the translator window.
pub const LABEL: &str = "translator";
/// Logical size of a new window.
const WIDTH: f64 = 820.0;
const HEIGHT: f64 = 500.0;
/// Smallest size the window can be made.
const MIN_WIDTH: f64 = 560.0;
const MIN_HEIGHT: f64 = 340.0;
/// How often a streaming translation reaches the window, at most.
const STREAM_EVERY: Duration = Duration::from_millis(50);
/// How long to wait after hiding the bar before reading the selection.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);
/// The longest text translated at once, in characters.
const MAX_TEXT: usize = 20_000;

/// What the window should show next: set when it is opened, taken by the window.
#[derive(Debug, Clone, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranslatorTarget {
    /// Text to translate; the window keeps what it has when `None`.
    pub text: Option<String>,
    /// Where the text came from: `selection`, `bar`, or `None`.
    pub from: Option<String>,
    /// The language to translate into, by English name, for this time only.
    pub target: Option<String>,
}

static TARGET: Mutex<Option<TranslatorTarget>> = Mutex::new(None);

/// The window should show what [`translator_take_target`] answers.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct ShowTranslator;

/// More of a translation, or its end.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct TranslatorStream {
    /// The run the window started.
    pub run: u32,
    /// The translation so far.
    pub text: String,
    /// The language the model read, once it said.
    pub detected: Option<String>,
    /// The translation ended.
    pub done: bool,
    /// Why it failed.
    pub error: Option<String>,
}

/// A language the window offers.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranslatorLanguage {
    /// Its English name, which the settings keep.
    pub name: String,
    /// Its own name for itself.
    pub native: String,
    /// Its ISO 639-1 code.
    pub code: String,
}

impl From<&Language> for TranslatorLanguage {
    fn from(language: &Language) -> Self {
        Self {
            name: language.name.to_owned(),
            native: language.native.to_owned(),
            code: language.code.to_owned(),
        }
    }
}

/// Everything the window needs besides the text.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranslatorState {
    /// The languages, by English name.
    pub languages: Vec<TranslatorLanguage>,
    /// The language translations go into: `[ai] translate-to`, else the system's.
    pub target: String,
    /// Who translates, for the user: the model, and the provider when it is not on the
    /// device.
    pub model: Option<String>,
    /// The external provider that translates, when it is one.
    pub provider: Option<super::ipc::ChatProvider>,
}

/// The translation the window is waiting for.
#[derive(Debug, Default)]
pub(super) struct Running {
    run: u32,
    call: Option<u64>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes what the window should show, once.
fn take_target() -> TranslatorTarget {
    lock(&TARGET).take().unwrap_or_default()
}

/// Opens the translator with `text` (into `target` this time), or with the text selected in
/// the application in front when `text` is `None`. Must not run on the main thread.
pub fn open_with(app: &AppHandle, text: Option<String>, target: Option<String>) {
    let target = match text {
        Some(text) => TranslatorTarget {
            text: Some(text),
            from: Some("bar".into()),
            target,
        },
        None => {
            crate::bar::hide(app);
            std::thread::sleep(FOCUS_RETURN_DELAY);
            // The user asked to translate, as with Translate Selection: copying the selection
            // is allowed when the system offers no other way to read it.
            let selection = selected_text(Fallback::CopyShortcut)
                .inspect_err(|error| log::debug!("no selection for the translator: {error}"))
                .ok()
                .flatten()
                .filter(|text| !text.trim().is_empty());
            TranslatorTarget {
                from: selection.as_ref().map(|_| "selection".into()),
                text: selection,
                target,
            }
        }
    };
    open(app, target);
}

/// Shows the window at `target`, creating it if needed.
fn open(app: &AppHandle, target: TranslatorTarget) {
    *lock(&TARGET) = Some(target);
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        super::emit_to(app, LABEL, &ShowTranslator);
        return;
    }
    crate::bar::hide(app);
    if let Err(error) = create(app) {
        log::error!("could not open the translator: {error}");
        crate::hud::show_failure(app, "Could Not Open the Translator");
    }
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let mut builder =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("translator.html".into()))
            .title("Spellbar Translator")
            .inner_size(WIDTH, HEIGHT)
            .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
            .resizable(true)
            .decorations(true)
            .center()
            .focused(true)
            .initialization_script(crate::bar::initialization_script(app, "translator"));
    let dark = app.try_state::<AppState>().is_some_and(|state| {
        state.settings().appearance.theme == spellbar_builtins::general::Theme::Dark
    });
    if dark {
        builder = builder.background_color(tauri::webview::Color(30, 30, 34, 255));
    }
    let window = builder.build()?;

    // Like the chat window: findable in the Dock and the app switcher while open.
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            if let Some(runtime) = handle
                .try_state::<AppState>()
                .and_then(|state| state.ai.clone())
            {
                runtime.stop_translation();
            }
            crate::onboarding::hide_from_dock_unless_open(&handle, LABEL);
        }
    });
    Ok(())
}

impl AiRuntime {
    /// What the window shows besides the text.
    pub fn translator_state(&self) -> TranslatorState {
        let provider = self.providers.for_feature(Some("translate"));
        TranslatorState {
            languages: translate::LANGUAGES.iter().map(Into::into).collect(),
            target: self.ai.translate_target().name.to_owned(),
            model: self.model_name("translate", None),
            provider: provider.map(|provider| super::ipc::ChatProvider {
                leaves_device: provider.leaves_device(),
                name: provider.name,
            }),
        }
    }

    /// Translates `text` into `target`, from `source` or a language the model detects; the
    /// translation streams to the window under `run`, and the one before stops.
    pub fn translate_in_window(
        self: &Arc<Self>,
        run: u32,
        text: &str,
        source: Option<&str>,
        target: &str,
    ) -> Result<(), String> {
        let target = translate::find(target)
            .ok_or_else(|| format!("Spellbar does not know the language “{target}”"))?;
        let source = match source.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => Some(
                translate::find(name)
                    .ok_or_else(|| format!("Spellbar does not know the language “{name}”"))?,
            ),
            None => None,
        };
        if text.chars().count() > MAX_TEXT {
            return Err(format!(
                "The text is too long to translate at once ({MAX_TEXT} characters at most)"
            ));
        }
        self.stop_translation();
        *lock(&self.translation) = Running { run, call: None };
        if text.trim().is_empty() {
            self.send_translation(&TranslatorStream {
                run,
                text: String::new(),
                detected: None,
                done: true,
                error: None,
            });
            return Ok(());
        }
        let request = Request {
            feature: Some("translate".into()),
            constraint: Some(Constraint::Json {
                schema: translate::schema(),
            }),
            ..Request::new(translate::window_messages(text, source, target), 0x5eed)
        };
        let weak = Arc::downgrade(self);
        let mut answer = String::new();
        let mut last_sent: Option<Instant> = None;
        let sink: Sink = Box::new(move |event| {
            let Some(runtime) = weak.upgrade() else {
                return;
            };
            let (done, error) = match event {
                StreamEvent::Token(token) => {
                    answer.push_str(&token);
                    if last_sent.is_some_and(|last| last.elapsed() < STREAM_EVERY) {
                        return;
                    }
                    last_sent = Some(Instant::now());
                    (false, None)
                }
                StreamEvent::Done(Outcome::Finished { .. }) => (true, None),
                StreamEvent::Done(Outcome::Failed { error }) => (true, Some(error)),
            };
            let partial = translate::partial(&answer);
            {
                let mut running = lock(&runtime.translation);
                if running.run != run {
                    return;
                }
                if done {
                    running.call = None;
                }
            }
            runtime.send_translation(&TranslatorStream {
                run,
                text: partial.translation,
                detected: partial.detected,
                done,
                error,
            });
        });
        let call = self.generate(request, sink)?;
        let mut running = lock(&self.translation);
        if running.run == run {
            running.call = Some(call);
        }
        Ok(())
    }

    /// Stops the translation the window waits for, if one runs.
    pub fn stop_translation(&self) {
        let call = lock(&self.translation).call.take();
        if let Some(call) = call {
            self.cancel(call);
        }
    }

    fn send_translation(&self, stream: &TranslatorStream) {
        super::emit_to(&self.app, LABEL, stream);
    }
}

/// What the window should show, once: after it opened and after [`ShowTranslator`].
#[tauri::command]
pub async fn translator_take_target() -> Result<TranslatorTarget, CommandError> {
    Ok(take_target())
}

/// The languages, the target language and who translates.
#[tauri::command]
pub async fn translator_state(state: State<'_, AppState>) -> Result<TranslatorState, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || Ok(runtime.translator_state())).await
}

/// Translates `text` into `target` (from `source`, else detected); [`TranslatorStream`]
/// events with `run` follow, and the translation before stops.
#[tauri::command]
pub async fn translator_translate(
    state: State<'_, AppState>,
    run: u32,
    text: String,
    source: Option<String>,
    target: String,
) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime
            .translate_in_window(run, &text, source.as_deref(), &target)
            .map_err(CommandError::Failed)
    })
    .await
}

/// Stops the translation.
#[tauri::command]
pub async fn translator_stop(state: State<'_, AppState>) -> Result<(), CommandError> {
    runtime(&state)?.stop_translation();
    Ok(())
}

/// Remembers `language` as the one translations go into (`[ai] translate-to`).
#[tauri::command]
pub async fn translator_set_target(app: AppHandle, language: String) -> Result<(), CommandError> {
    let name = translate::find(&language)
        .ok_or_else(|| {
            CommandError::InvalidArgument(format!("Spellbar does not know “{language}”"))
        })?
        .name
        .to_owned();
    blocking(move || {
        crate::settings::change(&app, &SettingChange::TranslateTo(name)).map_err(failed)
    })
    .await
}

/// Copies the translation.
#[tauri::command]
pub async fn translator_copy(state: State<'_, AppState>, text: String) -> Result<(), CommandError> {
    let output = Arc::clone(&state.output);
    blocking(move || output.copy_text(&text).map_err(failed)).await
}

/// Hides the window and pastes the translation into the application in front.
#[tauri::command]
pub async fn translator_paste(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<(), CommandError> {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
    // The app keeps the focus after hiding its window; hiding the app returns it.
    #[cfg(target_os = "macos")]
    let _ = app.hide();
    let output = Arc::clone(&state.output);
    blocking(move || output.paste_text(&text).map_err(failed)).await
}

/// The clipboard's text, to translate.
#[tauri::command]
pub async fn translator_clipboard(
    state: State<'_, AppState>,
) -> Result<Option<String>, CommandError> {
    let output = Arc::clone(&state.output);
    blocking(move || {
        output
            .read_text()
            .map(|text| text.filter(|text| !text.trim().is_empty()))
            .map_err(failed)
    })
    .await
}
