//! The chat window (AI-3): conversations with the on-device model, kept in the chat history.
//!
//! The window is a normal, decorated window created on first use; only one exists. Answers
//! stream to it as [`super::ipc::ChatStream`] events while the conversation is written to
//! the [`ChatStore`](spellbar_ai::chats::ChatStore): the question before the model starts,
//! the answer when it ends (also when it was stopped part way).

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use spellbar_ai::agent::{Agent, AgentEvent, Backend, CancelToken};
use spellbar_ai::chats::{Attachment, Chat, ToolRun, ToolStatus, title_from};
use spellbar_ai::ipc::{FinishReason, Message, Role, ToolCall};
use spellbar_builtins::ai::Request;
use spellbar_builtins::ai::builtin::ASSISTANT_SYSTEM;
use spellbar_builtins::ai::tools::{Approver, Choice, ToolCard};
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
/// new conversation answered by `preset` (by ID) when given; with none, at a new
/// conversation with the text selected in the application in front offered as an
/// attachment. Must not run on the main thread.
pub fn open_with(app: &AppHandle, messages: &[Message], preset: Option<&str>) {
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
        match runtime.import(messages, preset) {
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
    /// their own, or the preset's) answered by `preset` when it exists; answers its ID.
    pub fn import(&self, messages: &[Message], preset: Option<&str>) -> Result<i64, String> {
        let store = self.chats();
        let first = messages
            .iter()
            .find(|message| message.role == Role::User)
            .map_or("New Chat".into(), |message| title_from(&message.content));
        let id = store
            .create(&first, "")
            .map_err(|error| error.to_string())?;
        // The preset brings its instructions, model or provider, temperature and tools.
        if let Some(preset) = preset.filter(|preset| self.presets.get(preset).is_some()) {
            store
                .set_preset(id, Some(preset))
                .map_err(|error| error.to_string())?;
        }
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
        preset: Option<&str>,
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
            let id = store
                .create(&title, "")
                .map_err(|error| error.to_string())?;
            if let Some(preset) = preset.filter(|preset| self.presets.get(preset).is_some()) {
                store
                    .set_preset(id, Some(preset))
                    .map_err(|error| error.to_string())?;
            }
            id
        };
        store
            .append(id, Role::User, text.trim(), attachments)
            .map_err(|error| error.to_string())?;
        super::emit_all(&self.app, &ChatsChanged);
        let chat = store.get(id).map_err(|error| error.to_string())?;
        self.answer(&chat);
        Ok(chat)
    }

    /// Answers the last question of conversation `id` again, replacing the last answer and
    /// the tool calls it made.
    pub fn regenerate(self: &Arc<Self>, id: i64) -> Result<Chat, String> {
        if self.is_answering(id) {
            return Err("Wait for the answer, or stop it, first".into());
        }
        let store = self.chats();
        let chat = store.get(id).map_err(|error| error.to_string())?;
        let question = chat
            .messages
            .iter()
            .rposition(|message| message.role == Role::User);
        if let Some(first) = question.and_then(|at| chat.messages.get(at + 1)) {
            store
                .truncate(id, first.id)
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
        let cancel = super::lock(&self.chat_calls).get(&id).cloned();
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
    }

    /// Starts answering `chat`, whose last message is the question, on a thread of its own:
    /// the model may call tools (each asking on a card in the window when its policy says
    /// so) before it answers. The text streams to the window; every finished message is
    /// saved as it comes.
    fn answer(self: &Arc<Self>, chat: &Chat) {
        let id = chat.id;
        let cancel = CancelToken::default();
        super::lock(&self.chat_calls).insert(id, cancel.clone());
        // A preset brings its instructions (unless the chat has its own) and its tools.
        let preset = chat.preset.as_deref().and_then(|id| self.presets.get(id));
        let system = preset
            .as_ref()
            .map(|preset| preset.instructions.as_str())
            .filter(|instructions| !instructions.trim().is_empty())
            .unwrap_or(ASSISTANT_SYSTEM);
        let request = Request {
            feature: Some("chat".into()),
            preset: preset.as_ref().map(|preset| preset.id.clone()),
            ..Request::new(chat.transcript(system), fresh_seed())
        };
        let allowed = preset.and_then(|preset| preset.tools);
        // The window hears that the answer started before anything of the answer: an answer
        // that fails at once ends before this function returns.
        self.stream(&ChatStream::text(id, String::new()));
        let runtime = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("chat-answer".into())
            .spawn(move || runtime.run_answer(id, request, allowed.as_deref(), &cancel));
        if let Err(error) = spawned {
            super::lock(&self.chat_calls).remove(&id);
            self.stream(&ChatStream::ended(id, Some(error.to_string())));
        }
    }

    /// The answer's thread: the tool loop, saving each message as it ends.
    fn run_answer(
        self: &Arc<Self>,
        id: i64,
        mut request: Request,
        allowed: Option<&[String]>,
        cancel: &CancelToken,
    ) {
        let approver = WindowApprover {
            runtime: Arc::clone(self),
            conversation: id,
        };
        let tools = self.tools.offered(allowed);
        let toolbox = self.tools.toolbox(id, tools, &approver);
        request.tools = toolbox.specs();
        let backend = RuntimeBackend(Arc::downgrade(self));
        let mut last_sent = Instant::now();
        let mut answered = false;
        let mut calls: HashMap<String, (ToolCall, ToolStatus)> = HashMap::new();
        let outcome =
            Agent::default().run(
                &backend,
                request,
                &toolbox,
                cancel,
                &mut |event| match event {
                    AgentEvent::Step(_) => self.stream(&ChatStream::text(id, String::new())),
                    AgentEvent::Text(text) => {
                        if last_sent.elapsed() >= STREAM_EVERY {
                            last_sent = Instant::now();
                            self.stream(&ChatStream::text(id, text));
                        }
                    }
                    AgentEvent::Call(call) => {
                        calls.insert(call.id.clone(), (call, ToolStatus::Denied));
                    }
                    AgentEvent::Decided { id: call, allowed } => {
                        if let Some((call, status)) = calls.get_mut(&call) {
                            *status = if allowed {
                                ToolStatus::Done
                            } else {
                                ToolStatus::Denied
                            };
                            if allowed {
                                let running =
                                    toolbox.tool(&call.name).map(|tool| tool.title.clone());
                                self.stream(&ChatStream::running(id, running));
                            }
                        }
                    }
                    AgentEvent::Result { id: call, result } => {
                        if let Some((_, status)) = calls.get_mut(&call)
                            && *status != ToolStatus::Denied
                        {
                            *status = if result.is_ok() {
                                ToolStatus::Done
                            } else {
                                ToolStatus::Failed
                            };
                        }
                    }
                    AgentEvent::Message(message) => {
                        answered |= message.role == Role::Assistant && !message.content.is_empty();
                        self.save(id, &message, &calls, &toolbox);
                    }
                },
            );
        super::lock(&self.chat_calls).remove(&id);
        let error = match outcome.error {
            Some(error) => Some(error),
            None if !answered && outcome.reason != Some(FinishReason::Cancelled) => {
                Some("The model gave no answer. Try Regenerate.".to_owned())
            }
            None => None,
        };
        self.stream(&ChatStream::ended(id, error));
        super::emit_all(&self.app, &ChatsChanged);
    }

    /// Saves a finished message of an answer and tells the window to show it.
    fn save(
        &self,
        id: i64,
        message: &Message,
        calls: &HashMap<String, (ToolCall, ToolStatus)>,
        toolbox: &spellbar_builtins::ai::tools::HubToolbox<'_>,
    ) {
        let store = self.chats();
        let saved = match message.role {
            Role::Tool => {
                let call_id = message.tool_call_id.clone().unwrap_or_default();
                let Some((call, status)) = calls.get(&call_id) else {
                    return;
                };
                let tool = toolbox.tool(&call.name);
                let run = ToolRun {
                    call_id,
                    name: call.name.clone(),
                    title: tool.map_or_else(|| call.name.clone(), |tool| tool.title.clone()),
                    source: tool.map_or_else(String::new, |tool| tool.source.label()),
                    arguments: call.arguments.clone(),
                    status: *status,
                };
                store.append_result(id, &run, &message.content)
            }
            _ if !message.tool_calls.is_empty() => {
                store.append_calls(id, &message.content, &message.tool_calls)
            }
            role => store.append(id, role, &message.content, &[]),
        };
        if let Err(error) = saved {
            log::error!("could not save the answer: {error}");
        }
        self.stream(&ChatStream {
            saved: true,
            ..ChatStream::text(id, String::new())
        });
    }

    /// The tool card conversation `id` waits on.
    pub fn waiting_card(&self, id: i64) -> Option<ToolCard> {
        super::lock(&self.cards).get(&id).cloned()
    }

    /// Answers the tool card of `call` in conversation `id`.
    pub fn decide_tool(&self, id: i64, call: &str, choice: Choice) -> Result<(), String> {
        let sender = super::lock(&self.approvals)
            .remove(&(id, call.to_owned()))
            .ok_or("This call is no longer waiting")?;
        sender
            .send(choice)
            .map_err(|_| "This call is no longer waiting".to_owned())
    }

    fn stream(&self, stream: &ChatStream) {
        super::emit_to(&self.app, LABEL, stream);
    }
}

/// Asks about tool calls on a card in the chat window.
struct WindowApprover {
    runtime: Arc<AiRuntime>,
    conversation: i64,
}

impl Approver for WindowApprover {
    fn ask(&self, card: &ToolCard, cancel: &CancelToken) -> Choice {
        let (send, receive) = mpsc::channel();
        let key = (self.conversation, card.call_id.clone());
        super::lock(&self.runtime.approvals).insert(key.clone(), send);
        super::lock(&self.runtime.cards).insert(self.conversation, card.clone());
        self.runtime.stream(&ChatStream {
            card: Some(card.clone()),
            ..ChatStream::text(self.conversation, String::new())
        });
        let choice = loop {
            if cancel.is_cancelled() {
                break Choice::Deny;
            }
            match receive.recv_timeout(Duration::from_millis(100)) {
                Ok(choice) => break choice,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break Choice::Deny,
            }
        };
        super::lock(&self.runtime.approvals).remove(&key);
        super::lock(&self.runtime.cards).remove(&self.conversation);
        choice
    }
}

/// The runtime as the tool loop's model.
pub(super) struct RuntimeBackend(pub(super) std::sync::Weak<AiRuntime>);

impl Backend for RuntimeBackend {
    fn generate(&self, request: Request, sink: spellbar_ai::Sink) -> Result<u64, String> {
        self.0
            .upgrade()
            .ok_or_else(|| "Spellbar is quitting".to_owned())?
            .generate(request, sink)
    }

    fn cancel(&self, call: u64) {
        if let Some(runtime) = self.0.upgrade() {
            runtime.cancel(call);
        }
    }
}
