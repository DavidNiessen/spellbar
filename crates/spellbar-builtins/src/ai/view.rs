//! The answer view: a model's answer streaming into a Detail view of the bar, with Copy,
//! Paste, Replace, Continue in Chat, Regenerate and Stop (AI-2, AI-4).

use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use spellbar_ai::ipc::{FinishReason, Message, Outcome as AiOutcome, Role, Usage};
use spellbar_ai::{Sink, StreamEvent};
use spellbar_core::protocol::{ActionSpec as Action, DetailView, Metadata, View};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};

use super::{AiCommandHost, Assistant, Request, diff};
use crate::text::Source;

/// How often a streaming answer is shown again, at most.
const REFRESH: Duration = Duration::from_millis(60);

const COPY: &str = "copy";
const PASTE: &str = "paste";
const REPLACE: &str = "replace";
const CHAT: &str = "chat";
const REGENERATE: &str = "regenerate";
const STOP: &str = "stop";
const SETTINGS: &str = "settings";

/// What the answer is for, which decides its actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerKind {
    /// A question from root search.
    Question,
    /// A rewrite of `input`: shown with the changes, and it can replace the selection.
    Rewrite {
        /// The text that was rewritten.
        input: String,
        /// Where it came from.
        source: Source,
    },
    /// An answer about `source`'s text, such as a summary.
    About {
        /// Where the text came from.
        source: Source,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
    Streaming,
    Done(FinishReason, Usage),
    Failed(String),
}

struct Shared {
    text: String,
    status: Status,
    call: Option<u64>,
    /// Which run of the view the events belong to; a regenerated answer ignores the last
    /// one's.
    run: u64,
    notifier: Option<ViewNotifier>,
    notified: Option<Instant>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A streaming answer in the bar.
pub struct AnswerView {
    title: String,
    kind: AnswerKind,
    messages: Vec<Message>,
    assistant: Arc<dyn Assistant>,
    host: Arc<dyn AiCommandHost>,
    shared: Arc<Mutex<Shared>>,
    seed: u32,
}

impl std::fmt::Debug for AnswerView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnswerView")
            .field("title", &self.title)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl AnswerView {
    /// A view that asks `assistant` to continue `messages` once it opens.
    pub fn new(
        title: impl Into<String>,
        kind: AnswerKind,
        messages: Vec<Message>,
        assistant: Arc<dyn Assistant>,
        host: Arc<dyn AiCommandHost>,
    ) -> Self {
        Self {
            title: title.into(),
            kind,
            messages,
            assistant,
            host,
            shared: Arc::new(Mutex::new(Shared {
                text: String::new(),
                status: Status::Streaming,
                call: None,
                run: 0,
                notifier: None,
                notified: None,
            })),
            seed: 0x5eed,
        }
    }

    /// The answer so far.
    pub fn text(&self) -> String {
        lock(&self.shared).text.clone()
    }

    /// Whether the answer is still coming.
    pub fn is_streaming(&self) -> bool {
        lock(&self.shared).status == Status::Streaming
    }

    fn start(&self) {
        let run = {
            let mut shared = lock(&self.shared);
            shared.run += 1;
            shared.text.clear();
            shared.status = Status::Streaming;
            shared.call = None;
            shared.run
        };
        let sink_shared = Arc::clone(&self.shared);
        let sink: Sink = Box::new(move |event| {
            let mut shared = lock(&sink_shared);
            if shared.run != run {
                return;
            }
            let force = match event {
                StreamEvent::Token(text) => {
                    shared.text.push_str(&text);
                    false
                }
                StreamEvent::Done(AiOutcome::Finished { reason, usage, .. }) => {
                    shared.status = Status::Done(reason, usage);
                    shared.call = None;
                    true
                }
                StreamEvent::Done(AiOutcome::Failed { error }) => {
                    shared.status = Status::Failed(error);
                    shared.call = None;
                    true
                }
            };
            let due = shared.notified.is_none_or(|last| last.elapsed() >= REFRESH);
            if force || due {
                shared.notified = Some(Instant::now());
                if let Some(notifier) = &shared.notifier {
                    notifier.notify();
                }
            }
        });
        let feature = match self.kind {
            AnswerKind::Question => "quick-ai",
            _ => "commands",
        };
        let request = Request {
            feature: Some(feature.into()),
            ..Request::new(self.messages.clone(), self.seed)
        };
        match self.assistant.generate(request, sink) {
            Ok(call) => {
                let mut shared = lock(&self.shared);
                // The answer may have ended already (a quick failure).
                if shared.run == run && shared.status == Status::Streaming {
                    shared.call = Some(call);
                }
            }
            Err(error) => {
                let mut shared = lock(&self.shared);
                shared.status = Status::Failed(error);
                if let Some(notifier) = &shared.notifier {
                    notifier.notify();
                }
            }
        }
    }

    fn stop(&self) {
        let call = lock(&self.shared).call.take();
        if let Some(call) = call {
            self.assistant.cancel(call);
        }
    }

    fn source(&self) -> Option<Source> {
        match &self.kind {
            AnswerKind::Question => None,
            AnswerKind::Rewrite { source, .. } | AnswerKind::About { source } => Some(*source),
        }
    }

    fn actions(&self, status: &Status, has_text: bool) -> Vec<Action> {
        let mut actions = Vec::new();
        if let Status::Failed(_) = status
            && !has_text
        {
            actions.push(Action::new(SETTINGS, "Open AI Settings").with_shortcut("mod+,"));
            actions.push(Action::new(REGENERATE, "Try Again").with_shortcut("mod+r"));
            return actions;
        }
        let selection = self.source() == Some(Source::Selection);
        let copy = Action::new(COPY, "Copy Answer").with_shortcut("mod+Enter");
        let chat = Action::new(CHAT, "Continue in Chat").with_shortcut("mod+j");
        match &self.kind {
            AnswerKind::Question => {
                // ↵ runs the first action: a follow-up turns the answer into a chat.
                actions.push(chat);
                actions.push(copy);
                actions.push(Action::new(PASTE, "Paste Answer").with_shortcut("mod+shift+v"));
            }
            AnswerKind::Rewrite { .. } => {
                if selection {
                    actions.push(Action::new(REPLACE, "Replace Selection"));
                } else {
                    actions.push(Action::new(PASTE, "Paste Answer"));
                }
                actions.push(copy);
                if selection {
                    actions.push(Action::new(PASTE, "Paste Answer").with_shortcut("mod+shift+v"));
                }
                actions.push(chat);
            }
            AnswerKind::About { .. } => {
                actions.push(Action::new(COPY, "Copy Answer"));
                actions.push(Action::new(PASTE, "Paste Answer").with_shortcut("mod+Enter"));
                if selection {
                    actions.push(
                        Action::new(REPLACE, "Replace Selection").with_shortcut("mod+shift+v"),
                    );
                }
                actions.push(chat);
            }
        }
        actions.push(Action::new(REGENERATE, "Regenerate").with_shortcut("mod+r"));
        if *status == Status::Streaming {
            actions.push(Action::new(STOP, "Stop").with_shortcut("mod+."));
        }
        actions
    }

    fn markdown(&self, text: &str, status: &Status) -> String {
        let mut markdown = String::new();
        if text.is_empty() {
            match status {
                Status::Streaming => markdown.push_str("_Thinking…_"),
                Status::Failed(error) => {
                    let _ = write!(markdown, "**The model could not answer.** {error}");
                }
                Status::Done(..) => markdown.push_str("_The model gave no answer._"),
            }
            return markdown;
        }
        markdown.push_str(text);
        if let Status::Failed(error) = status {
            let _ = write!(markdown, "\n\n---\n\n**The answer stopped:** {error}");
        }
        if let (AnswerKind::Rewrite { input, .. }, Status::Done(..)) = (&self.kind, status)
            && let Some(changes) = diff::markdown(input, text)
        {
            let _ = write!(markdown, "\n\n---\n\n**Changes**\n\n{changes}");
        }
        markdown
    }

    fn metadata(&self, status: &Status) -> Vec<Metadata> {
        let mut metadata = Vec::new();
        if let Some(model) = self.assistant.model_name() {
            metadata.push(label("Model", model));
        }
        if let Some(source) = self.source() {
            let from = match source {
                Source::Selection => "Selected text",
                Source::Clipboard => "Clipboard",
                Source::Typed => "Typed text",
            };
            metadata.push(label("Text", from));
        }
        if let Status::Done(reason, usage) = status {
            if usage.tokens_per_second > 0.0 {
                metadata.push(label(
                    "Speed",
                    format!("{:.1} tokens/s", usage.tokens_per_second),
                ));
            }
            match reason {
                FinishReason::Length => {
                    metadata.push(label("Note", "Cut short at the length limit"));
                }
                FinishReason::Cancelled => metadata.push(label("Note", "Stopped")),
                FinishReason::Stop | FinishReason::ToolCalls => {}
            }
        }
        metadata
    }

    fn transcript(&self, answer: &str) -> Vec<Message> {
        let mut messages = self.messages.clone();
        messages.push(Message::new(Role::Assistant, answer));
        messages
    }
}

fn label(title: &str, text: impl Into<String>) -> Metadata {
    Metadata::Label {
        title: title.to_owned(),
        text: text.into(),
    }
}

impl ViewController for AnswerView {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        lock(&self.shared).notifier = Some(notifier);
        self.start();
    }

    fn render(&mut self, _query: &str) -> View {
        let (text, status) = {
            let shared = lock(&self.shared);
            (shared.text.clone(), shared.status.clone())
        };
        View::Detail(Box::new(DetailView {
            markdown: self.markdown(&text, &status),
            metadata: self.metadata(&status),
            actions: self.actions(&status, !text.is_empty()),
            loading: status == Status::Streaming,
        }))
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let text = self.text();
        let answer = || -> Result<String, ActionError> {
            let text = text.trim();
            if text.is_empty() {
                Err(ActionError::Failed("There is no answer yet".into()))
            } else {
                Ok(text.to_owned())
            }
        };
        match action_id {
            COPY => Ok(ActionOutcome::CopyText { text: answer()? }.into()),
            PASTE | REPLACE => Ok(ActionOutcome::PasteText { text: answer()? }.into()),
            CHAT => {
                self.stop();
                let transcript = if text.trim().is_empty() {
                    self.messages.clone()
                } else {
                    self.transcript(text.trim())
                };
                self.host.open_chat(transcript);
                Ok(ActionOutcome::Close.into())
            }
            REGENERATE => {
                self.stop();
                self.seed = self.seed.wrapping_mul(747_796_405).wrapping_add(1);
                self.start();
                Ok(Outcome::Refresh)
            }
            STOP => {
                self.stop();
                Ok(Outcome::Refresh)
            }
            SETTINGS => {
                self.host.open_settings();
                Ok(ActionOutcome::Close.into())
            }
            other => Err(ActionError::Unsupported {
                item: String::new(),
                action: other.to_owned(),
            }),
        }
    }
}

impl Drop for AnswerView {
    fn drop(&mut self) {
        // Leaving the view stops the answer.
        self.stop();
    }
}
