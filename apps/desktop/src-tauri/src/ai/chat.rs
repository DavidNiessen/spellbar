//! The chat window (AI-3): conversations with the on-device model, kept in the chat history.
//!
//! The window is a normal, decorated window created on first use; only one exists. Answers
//! stream to it as [`super::ipc::ChatStream`] events while the conversation is written to
//! the [`ChatStore`](spellbar_ai::chats::ChatStore): the question before the model starts,
//! the answer when it ends (also when it was stopped part way).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use spellbar_ai::StreamEvent;
use spellbar_ai::chats::{Attachment, Chat, title_from};
use spellbar_ai::ipc::{FinishReason, Message, Outcome, Role};
use spellbar_builtins::ai::Request;
use spellbar_builtins::ai::builtin::ASSISTANT_SYSTEM;
use spellbar_platform::selection::{Fallback, selected_text};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use super::AiRuntime;
use super::ipc::{ChatStream, ChatsChanged, ShowChat};

/// Window label of the chat window.
pub const LABEL: &str = "chat";
/// Logical size of a new chat window.
const WIDTH: f64 = 860.0;
const HEIGHT: f64 = 620.0;
/// Smallest size the window can be made.
const MIN_WIDTH: f64 = 560.0;
const MIN_HEIGHT: f64 = 400.0;
/// How often a streaming answer reaches the window, at most.
const STREAM_EVERY: Duration = Duration::from_millis(50);
/// How long to wait after hiding the bar before reading the selection.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);

/// What the chat window should show next: set when it is opened, taken by the window.
#[derive(Debug, Clone, Default, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatTarget {
    /// The conversation to show; a new one when `None`.
    #[specta(type = Option<u32>)]
    pub conversation: Option<i64>,
    /// Text to offer as an attachment of the next message, such as the selection.
    pub attachment: Option<Attachment>,
}

static TARGET: Mutex<Option<ChatTarget>> = Mutex::new(None);

/// Takes what the window should show, once.
pub fn take_target() -> ChatTarget {
    TARGET
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_default()
}

/// Opens the chat window with `messages`, such as a Quick AI question and its answer, as a
/// new conversation; with none, at a new conversation with the text selected in the
/// application in front offered as an attachment. Must not run on the main thread.
pub fn open_with(app: &AppHandle, messages: &[Message]) {
    let Some(runtime) = app
        .try_state::<crate::state::AppState>()
        .and_then(|state| state.ai.clone())
    else {
        return;
    };
    let target = if messages.is_empty() {
        crate::bar::hide(app);
        std::thread::sleep(FOCUS_RETURN_DELAY);
        // Only what can be read without touching the application or the clipboard: the
        // user did not ask for the selection, it is only offered.
        let selection = selected_text(Fallback::Never)
            .ok()
            .flatten()
            .filter(|text| !text.trim().is_empty());
        ChatTarget {
            conversation: None,
            attachment: selection.map(|text| Attachment {
                title: "Selected text".into(),
                text,
            }),
        }
    } else {
        match runtime.import(messages) {
            Ok(id) => ChatTarget {
                conversation: Some(id),
                attachment: None,
            },
            Err(error) => {
                log::error!("could not start the conversation: {error}");
                crate::hud::show_failure(app, "Could Not Open the Chat");
                return;
            }
        }
    };
    open(app, target);
}

/// Shows the chat window at `target`, creating it if needed. Must not run on the main
/// thread on Windows, like [`crate::settings::open`].
pub fn open(app: &AppHandle, target: ChatTarget) {
    *TARGET.lock().unwrap_or_else(PoisonError::into_inner) = Some(target);
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        super::emit_to(app, LABEL, &ShowChat);
        return;
    }
    crate::bar::hide(app);
    if let Err(error) = create(app) {
        log::error!("could not open the chat window: {error}");
        crate::hud::show_failure(app, "Could Not Open the Chat");
    }
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("chat.html".into()))
        .title("Spellbar Chat")
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
        .resizable(true)
        .decorations(true)
        .center()
        .focused(true)
        .initialization_script(crate::bar::initialization_script(app, "chat"));
    let dark = app
        .try_state::<crate::state::AppState>()
        .is_some_and(|state| {
            state.settings().appearance.theme == spellbar_builtins::general::Theme::Dark
        });
    if dark {
        builder = builder.background_color(tauri::webview::Color(30, 30, 34, 255));
    }
    let window = builder.build()?;

    // Like the settings window: findable in the Dock and the app switcher while open.
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            crate::onboarding::hide_from_dock_unless_open(&handle, LABEL);
        }
    });
    Ok(())
}

/// A seed that differs between answers, so regenerating gives another one.
fn fresh_seed() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    nanos ^ std::process::id().rotate_left(16)
}

impl AiRuntime {
    /// Starts a conversation from `messages` (the system message is left out: chats use
    /// their own); answers its ID.
    pub fn import(&self, messages: &[Message]) -> Result<i64, String> {
        let store = self.chats();
        let first = messages
            .iter()
            .find(|message| message.role == Role::User)
            .map_or("New Chat".into(), |message| title_from(&message.content));
        let id = store
            .create(&first, "")
            .map_err(|error| error.to_string())?;
        for message in messages
            .iter()
            .filter(|message| message.role != Role::System)
        {
            store
                .append(id, message.role, &message.content, &[])
                .map_err(|error| error.to_string())?;
        }
        super::emit_all(&self.app, &ChatsChanged);
        Ok(id)
    }

    /// Whether conversation `id` is being answered.
    pub fn is_answering(&self, id: i64) -> bool {
        super::lock(&self.chat_calls).contains_key(&id)
    }

    /// Sends a message in conversation `id`, or in a new one, and starts the answer;
    /// answers the conversation with the message.
    pub fn send(
        self: &Arc<Self>,
        id: Option<i64>,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<Chat, String> {
        if text.trim().is_empty() && attachments.is_empty() {
            return Err("Type a message".into());
        }
        let store = self.chats();
        let id = if let Some(id) = id {
            if self.is_answering(id) {
                return Err("Wait for the answer, or stop it, first".into());
            }
            id
        } else {
            let title = if text.trim().is_empty() {
                attachments
                    .first()
                    .map_or("New Chat".into(), |attachment| title_from(&attachment.text))
            } else {
                title_from(text)
            };
            store
                .create(&title, "")
                .map_err(|error| error.to_string())?
        };
        store
            .append(id, Role::User, text.trim(), attachments)
            .map_err(|error| error.to_string())?;
        super::emit_all(&self.app, &ChatsChanged);
        let chat = store.get(id).map_err(|error| error.to_string())?;
        self.answer(&chat);
        Ok(chat)
    }

    /// Answers the last question of conversation `id` again, replacing the last answer.
    pub fn regenerate(self: &Arc<Self>, id: i64) -> Result<Chat, String> {
        if self.is_answering(id) {
            return Err("Wait for the answer, or stop it, first".into());
        }
        let store = self.chats();
        let chat = store.get(id).map_err(|error| error.to_string())?;
        if let Some(last) = chat.messages.last()
            && last.role == Role::Assistant
        {
            store
                .truncate(id, last.id)
                .map_err(|error| error.to_string())?;
        }
        let chat = store.get(id).map_err(|error| error.to_string())?;
        if chat
            .messages
            .last()
            .is_none_or(|last| last.role != Role::User)
        {
            return Err("There is no question to answer".into());
        }
        self.answer(&chat);
        Ok(chat)
    }

    /// Stops the answer in conversation `id`; what was written so far is kept.
    pub fn stop_answer(&self, id: i64) {
        // Never cancel with the lock held: the answer's end takes it on the sidecar's thread.
        let call = super::lock(&self.chat_calls).get(&id).copied().flatten();
        if let Some(call) = call {
            self.cancel(call);
        }
    }

    /// Starts answering `chat`, whose last message is the question. The answer streams to
    /// the window and is saved when it ends.
    fn answer(self: &Arc<Self>, chat: &Chat) {
        let id = chat.id;
        super::lock(&self.chat_calls).insert(id, None);
        let request = Request {
            messages: chat.transcript(ASSISTANT_SYSTEM),
            seed: fresh_seed(),
        };
        let weak = Arc::downgrade(self);
        let mut text = String::new();
        let mut last_sent = Instant::now();
        let sink = Box::new(move |event: StreamEvent| match event {
            StreamEvent::Token(token) => {
                text.push_str(&token);
                if last_sent.elapsed() >= STREAM_EVERY
                    && let Some(runtime) = weak.upgrade()
                {
                    last_sent = Instant::now();
                    runtime.stream(id, &text, false, None);
                }
            }
            StreamEvent::Done(outcome) => {
                if let Some(runtime) = weak.upgrade() {
                    runtime.finish(id, &text, outcome);
                }
            }
        });
        match self.generate(request, sink) {
            Ok(call) => {
                if let Some(slot) = super::lock(&self.chat_calls).get_mut(&id) {
                    *slot = Some(call);
                }
                self.stream(id, "", false, None);
            }
            Err(error) => {
                super::lock(&self.chat_calls).remove(&id);
                self.stream(id, "", true, Some(error));
            }
        }
    }

    /// The end of an answer: saves it and tells the window. Runs on the sidecar's thread
    /// with its lock held, so it must not call into the sidecar.
    fn finish(&self, id: i64, text: &str, outcome: Outcome) {
        super::lock(&self.chat_calls).remove(&id);
        let error = match outcome {
            Outcome::Finished { reason, .. }
                if text.trim().is_empty() && reason != FinishReason::Cancelled =>
            {
                Some("The model gave no answer. Try Regenerate.".to_owned())
            }
            Outcome::Finished { .. } => None,
            Outcome::Failed { error } => Some(error),
        };
        if !text.trim().is_empty()
            && let Err(save) = self.chats().append(id, Role::Assistant, text.trim(), &[])
        {
            log::error!("could not save the answer: {save}");
        }
        self.stream(id, text, true, error);
        super::emit_all(&self.app, &ChatsChanged);
    }

    fn stream(&self, id: i64, text: &str, done: bool, error: Option<String>) {
        super::emit_to(
            &self.app,
            LABEL,
            &ChatStream {
                conversation: id,
                text: text.to_owned(),
                done,
                error,
            },
        );
    }
}
