//! On-device AI in the bar (AI-2, AI-4): Quick AI, the built-in writing tools and the user's
//! own AI commands.
//!
//! - **Quick AI**: Tab on a root query (or the Ask AI command) opens an [`AnswerView`] that
//!   streams the model's answer as Markdown; ↵ continues in the chat window, ⌘↵ copies.
//! - **Built-in commands** ([`builtin`]) read the text selected in the application in front
//!   (else the clipboard), and show the answer with Replace Selection, Paste and Copy; a
//!   rewrite shows its changes word by word ([`diff`]).
//! - **The user's commands** live in `ai-commands.toml` ([`file`]): a prompt with the shared
//!   placeholders, and what happens with the answer (shown, replacing the selection, or
//!   copied).
//!
//! The model itself is behind an [`Assistant`], which the app implements with the AI
//! sidecar; what else needs the app (reading the selection, pasting, the chat window) goes
//! through an [`AiCommandHost`].

pub mod builtin;
pub mod diff;
pub mod eval;
pub mod file;
pub mod mcp;
pub mod presets;
pub mod tools;
pub mod translate;
mod view;

use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use spellbar_ai::ipc::{FinishReason, Message, Outcome as AiOutcome};
use spellbar_ai::{Sink, StreamEvent};
use spellbar_config::{ConfigStore, SaveError};
use spellbar_core::protocol::{ActionSpec as Action, ArgumentKind, ArgumentSpec, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, DropdownOption, Item, ItemKind, Outcome, Provider,
    SectionKind, ViewController,
};
use spellbar_placeholders::Template;

use crate::arguments::{ArgumentsForm, answers, inline_arguments, needs_form};
use crate::placeholders::PlaceholderSources;
use crate::text::Source;
use builtin::{Builtin, Kind};
pub use file::{AiCommand, AiCommandFields, AiCommandFile, EditError, Output, Problem};
pub use presets::{PRESETS_PROVIDER, PresetsProvider};
pub use view::{AnswerKind, AnswerView};

/// Provider ID of the built-in AI commands: `ai:ask`, `ai:fix-grammar`…
pub const PROVIDER: &str = "ai";

/// Provider ID of the user's AI commands: `ai-commands:<id>`.
pub const USER_PROVIDER: &str = "ai-commands";

/// The user's AI commands, in step with `ai-commands.toml`.
pub type AiCommandStore = ConfigStore<AiCommandFile>;

/// Why a change to the commands file could not be saved.
pub type StoreError = SaveError<EditError>;

/// How long to wait after hiding the bar before reading the selection.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);

pub use spellbar_ai::agent::{Backend, Request};

/// The model, as the bar's AI features use it: a [`Backend`] that knows its name.
pub trait Assistant: Backend {
    /// The name of the model that answers for `feature` (`quick-ai`, `commands`,
    /// `translate`), or for preset `preset`, for the user.
    fn model_name(&self, feature: &str, preset: Option<&str>) -> Option<String>;
}

/// What AI commands need from the app.
pub trait AiCommandHost: Send + Sync {
    /// Hides the bar, returning the focus to the application that was in front.
    fn hide_bar(&self);
    /// The text selected in the application in front. Blocks; call with the bar hidden.
    fn selection(&self) -> Option<String>;
    /// The clipboard's text.
    fn clipboard_text(&self) -> Option<String>;
    /// Shows the bar with `view` open.
    fn present(&self, view: Box<dyn ViewController>);
    /// Pastes `text` into the application in front; call with the bar hidden.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn paste(&self, text: &str) -> Result<(), String>;
    /// Puts `text` on the clipboard.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn copy(&self, text: &str) -> Result<(), String>;
    /// Shows a confirmation in the HUD.
    fn show_hud(&self, message: &str);
    /// Shows a failure in the HUD.
    fn show_failure(&self, message: &str);
    /// Opens the chat window with a new conversation of `messages` (the system message
    /// first), ready for a follow-up; answered by preset `preset` (by ID) when given, which
    /// the conversation keeps.
    fn open_chat(&self, messages: Vec<Message>, preset: Option<String>);
    /// Opens the translator window with `text` into `target` (by English name); with no
    /// text, with the text selected in the application in front.
    fn open_translator(&self, text: Option<String>, target: Option<String>);
    /// Opens the AI page of the settings.
    fn open_settings(&self);
}

/// Everything the bar's AI features share.
pub struct Ai {
    assistant: Arc<dyn Assistant>,
    host: Arc<dyn AiCommandHost>,
    store: Arc<AiCommandStore>,
    sources: PlaceholderSources,
    items: RwLock<(usize, Arc<[Item]>)>,
    /// The language Translate writes; empty for the system's.
    translate_to: RwLock<String>,
    /// The presets, as bar commands offer them.
    presets: RwLock<Arc<[spellbar_ai::presets::Preset]>>,
}

impl std::fmt::Debug for Ai {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ai")
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

impl Ai {
    /// AI features over `assistant`, with the user's commands in `store`.
    pub fn new(
        assistant: Arc<dyn Assistant>,
        host: Arc<dyn AiCommandHost>,
        store: Arc<AiCommandStore>,
        sources: PlaceholderSources,
    ) -> Arc<Self> {
        Arc::new(Self {
            assistant,
            host,
            store,
            sources,
            items: RwLock::new((0, Arc::from([]))),
            translate_to: RwLock::new(String::new()),
            presets: RwLock::new(Arc::from([])),
        })
    }

    /// Sets the presets the bar offers as commands.
    pub fn set_presets(&self, presets: Vec<spellbar_ai::presets::Preset>) {
        *self.presets.write().unwrap_or_else(PoisonError::into_inner) = Arc::from(presets);
    }

    /// The presets the bar offers.
    pub fn presets(&self) -> Arc<[spellbar_ai::presets::Preset]> {
        Arc::clone(&self.presets.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Quick AI with `preset`: its instructions, model or provider and temperature.
    pub fn ask_preset(&self, question: &str, preset: &spellbar_ai::presets::Preset) -> AnswerView {
        let system = if preset.instructions.trim().is_empty() {
            builtin::ASSISTANT_SYSTEM
        } else {
            preset.instructions.as_str()
        };
        AnswerView::new(
            question_title(question),
            AnswerKind::Question,
            vec![
                Message::new(spellbar_ai::ipc::Role::System, system),
                Message::new(spellbar_ai::ipc::Role::User, question.trim()),
            ],
            Arc::clone(&self.assistant),
            Arc::clone(&self.host),
        )
        .with_preset(preset.id.clone())
    }

    /// The user's commands.
    pub fn store(&self) -> &Arc<AiCommandStore> {
        &self.store
    }

    /// What is wrong with the commands file.
    pub fn problems(&self) -> Vec<Problem> {
        match self.store.error() {
            Some(error) => vec![Problem {
                entry: None,
                name: None,
                message: error,
            }],
            None => self.store.read(|file| file.problems().to_vec()),
        }
    }

    /// Sets the language Translate writes (`[ai] translate-to`); empty for the system's.
    pub fn set_translate_to(&self, language: &str) {
        language.clone_into(
            &mut self
                .translate_to
                .write()
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// The language Translate writes unless the user names one.
    pub fn translate_target(&self) -> &'static translate::Language {
        translate::preferred(
            &self
                .translate_to
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// The view that translates `text` into `target` (else the preferred language).
    ///
    /// # Errors
    ///
    /// When `target` names no language the translator knows.
    pub fn translate(
        &self,
        text: &str,
        target: Option<&str>,
        source: Source,
    ) -> Result<AnswerView, ActionError> {
        let target = match target.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => translate::find(name).ok_or_else(|| {
                ActionError::Failed(format!("Spellbar does not know the language “{name}”"))
            })?,
            None => self.translate_target(),
        };
        Ok(AnswerView::new(
            format!("Translate to {}", target.name),
            AnswerKind::Translation {
                text: text.to_owned(),
                source,
                target: target.name.to_owned(),
            },
            translate::messages(text, target, translate::alternate(target)),
            Arc::clone(&self.assistant),
            Arc::clone(&self.host),
        ))
    }

    /// Quick AI: the view that answers `question`.
    pub fn ask(&self, question: &str) -> AnswerView {
        AnswerView::new(
            question_title(question),
            AnswerKind::Question,
            builtin::question(question),
            Arc::clone(&self.assistant),
            Arc::clone(&self.host),
        )
    }

    /// The selection, else the clipboard's text, read with the bar hidden.
    fn read_input(&self) -> Option<(String, Source)> {
        let present = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        present(self.host.selection())
            .map(|text| (text, Source::Selection))
            .or_else(|| present(self.host.clipboard_text()).map(|text| (text, Source::Clipboard)))
    }

    /// Hides the bar and runs `then` on another thread once the focus returned.
    fn after_hiding(
        self: &Arc<Self>,
        name: &'static str,
        then: impl FnOnce(&Arc<Self>) + Send + 'static,
    ) -> Result<Outcome, ActionError> {
        self.host.hide_bar();
        let ai = Arc::clone(self);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                std::thread::sleep(FOCUS_RETURN_DELAY);
                then(&ai);
            })
            .map_err(|error| ActionError::Failed(format!("Could not start: {error}")))?;
        Ok(ActionOutcome::Close.into())
    }

    /// A built-in command: on the typed text right away, else on the selection or clipboard
    /// in a bar shown again.
    fn run_builtin(
        self: &Arc<Self>,
        builtin: &'static Builtin,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let argument = context.arguments.first().cloned();
        if builtin.id == "translate" {
            return self.after_hiding("ai-translate", move |ai| match ai.read_input() {
                Some((text, source)) => match ai.translate(&text, argument.as_deref(), source) {
                    Ok(view) => ai.host.present(Box::new(view)),
                    Err(error) => ai.host.show_failure(&error.to_string()),
                },
                None => ai
                    .host
                    .show_failure("Select some text first (or copy it), then translate it"),
            });
        }
        let view = move |ai: &Self, text: String, source: Source| {
            let kind = match builtin.kind {
                Kind::Rewrite => AnswerKind::Rewrite {
                    input: text.clone(),
                    source,
                },
                Kind::About => AnswerKind::About { source },
            };
            AnswerView::new(
                builtin.title,
                kind,
                builtin.messages(&text, argument.as_deref()),
                Arc::clone(&ai.assistant),
                Arc::clone(&ai.host),
            )
        };
        self.after_hiding("ai-command", move |ai| match ai.read_input() {
            Some((text, source)) => ai.host.present(Box::new(view(ai, text, source))),
            None => ai
                .host
                .show_failure("Select some text first (or copy it), then run the command"),
        })
    }

    /// A user's command with its argument values.
    fn run_user(
        self: &Arc<Self>,
        command: &AiCommand,
        values: &[String],
    ) -> Result<Outcome, ActionError> {
        let template = Template::parse(&command.prompt);
        let specs = template.arguments();
        if needs_form(&specs, values) {
            let ai = Arc::clone(self);
            let target = command.clone();
            return Ok(Outcome::Push(Box::new(ArgumentsForm::new(
                command.name.clone(),
                "Run Command",
                specs,
                move |arguments| ai.run_rendered(&target, arguments),
            ))));
        }
        self.run_rendered(command, answers(&specs, values))
    }

    fn run_rendered(
        self: &Arc<Self>,
        command: &AiCommand,
        arguments: spellbar_placeholders::Arguments,
    ) -> Result<Outcome, ActionError> {
        let needs_selection = Template::parse(&command.prompt).needs().selection;
        if !needs_selection && command.output == Output::View {
            let prompt = self.render(command, &arguments, None)?;
            return Ok(Outcome::Push(Box::new(
                self.user_view(command, prompt, None),
            )));
        }
        let command = command.clone();
        self.after_hiding("ai-command", move |ai| {
            let selection = if needs_selection {
                let Some(text) = ai.host.selection().filter(|text| !text.trim().is_empty()) else {
                    ai.host
                        .show_failure("Select some text first, then run the command");
                    return;
                };
                Some(text)
            } else {
                None
            };
            let prompt = match ai.render(&command, &arguments, selection.clone()) {
                Ok(prompt) => prompt,
                Err(error) => return ai.host.show_failure(&error.to_string()),
            };
            match command.output {
                Output::View => ai
                    .host
                    .present(Box::new(ai.user_view(&command, prompt, selection))),
                Output::Replace | Output::Copy => ai.run_in_background(&command, prompt),
            }
        })
    }

    fn render(
        &self,
        command: &AiCommand,
        arguments: &spellbar_placeholders::Arguments,
        selection: Option<String>,
    ) -> Result<String, ActionError> {
        let read = move || selection.clone();
        Template::parse(&command.prompt)
            .render(&self.sources.context(&read), arguments)
            .map(|rendered| rendered.text)
            .map_err(|error| ActionError::Failed(error.to_string()))
    }

    fn user_messages(command: &AiCommand, prompt: String) -> Vec<Message> {
        let system = if command.system.trim().is_empty() {
            builtin::ASSISTANT_SYSTEM
        } else {
            command.system.as_str()
        };
        vec![
            Message::new(spellbar_ai::ipc::Role::System, system),
            Message::new(spellbar_ai::ipc::Role::User, prompt),
        ]
    }

    fn user_view(
        &self,
        command: &AiCommand,
        prompt: String,
        selection: Option<String>,
    ) -> AnswerView {
        let kind = match selection {
            Some(input) => AnswerKind::Rewrite {
                input,
                source: Source::Selection,
            },
            None => AnswerKind::Question,
        };
        AnswerView::new(
            command.name.clone(),
            kind,
            Self::user_messages(command, prompt),
            Arc::clone(&self.assistant),
            Arc::clone(&self.host),
        )
    }

    /// Answers without a view, then pastes or copies the answer.
    fn run_in_background(self: &Arc<Self>, command: &AiCommand, prompt: String) {
        let ai = Arc::clone(self);
        let output = command.output;
        let name = command.name.clone();
        let text = Arc::new(Mutex::new(String::new()));
        let sink_text = Arc::clone(&text);
        let sink: Sink = Box::new(move |event| match event {
            StreamEvent::Token(token) => sink_text
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_str(&token),
            StreamEvent::Done(AiOutcome::Failed { error }) => ai.host.show_failure(&error),
            StreamEvent::Done(AiOutcome::Finished { reason, .. }) => {
                let answer = sink_text
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .trim()
                    .to_owned();
                if reason == FinishReason::Cancelled || answer.is_empty() {
                    return ai.host.show_failure("The model gave no answer");
                }
                // The sidecar's reader thread calls this: paste from a thread of its own.
                let ai = Arc::clone(&ai);
                let name = name.clone();
                let _ = std::thread::Builder::new()
                    .name("ai-command-output".into())
                    .spawn(move || {
                        let done = match output {
                            Output::Replace => ai.host.paste(&answer),
                            Output::Copy | Output::View => ai
                                .host
                                .copy(&answer)
                                .map(|()| ai.host.show_hud(&format!("Copied “{name}”"))),
                        };
                        if let Err(error) = done {
                            ai.host.show_failure(&error);
                        }
                    });
            }
        });
        let request = Request {
            feature: Some("commands".into()),
            ..Request::new(Self::user_messages(command, prompt), 0x5eed)
        };
        if let Err(error) = self.assistant.generate(request, sink) {
            self.host.show_failure(&error);
        } else {
            self.host.show_hud(&format!("{}…", command.name));
        }
    }

    fn items(&self) -> Arc<[Item]> {
        let commands = self.store.entries();
        let key = Arc::as_ptr(&commands).cast::<()>() as usize;
        {
            let cached = self.items.read().unwrap_or_else(PoisonError::into_inner);
            if cached.0 == key {
                return Arc::clone(&cached.1);
            }
        }
        let items: Arc<[Item]> = commands.iter().map(user_item).collect();
        *self.items.write().unwrap_or_else(PoisonError::into_inner) = (key, Arc::clone(&items));
        items
    }
}

/// The view's title for a question: its start.
fn question_title(question: &str) -> String {
    let question = question.trim();
    if question.chars().count() <= 48 {
        return question.to_owned();
    }
    let cut: String = question.chars().take(47).collect();
    format!("{}…", cut.trim_end())
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

fn user_item(command: &AiCommand) -> Item {
    let mut item = Item::new(
        format!("{USER_PROVIDER}:{}", command.id),
        command.name.clone(),
    );
    item.kind = ItemKind::Command;
    item.icon = command.icon.as_ref().map_or_else(
        || glyph("sparkles"),
        |emoji| Icon::Emoji {
            emoji: emoji.clone(),
        },
    );
    item.subtitle = Some("AI Command".into());
    item.keywords.push("ai".into());
    item.actions = vec![Action::new("run", "Run AI Command").with_shortcut("Enter")];
    item.arguments = inline_arguments(&Template::parse(&command.prompt).arguments());
    item.payload = Some(Arc::from(command.id.as_str()));
    item
}

/// The user's AI commands as root search items.
#[derive(Debug)]
pub struct AiCommandsProvider(Arc<Ai>);

impl AiCommandsProvider {
    /// Items for `ai`'s commands.
    pub fn new(ai: &Arc<Ai>) -> Self {
        Self(Arc::clone(ai))
    }
}

impl Provider for AiCommandsProvider {
    fn id(&self) -> &str {
        USER_PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }

    fn perform(
        &self,
        item: &Item,
        _action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let id = item.payload.as_deref().unwrap_or_default();
        let command = self
            .0
            .store
            .entries()
            .iter()
            .find(|command| command.id == id)
            .cloned()
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        self.0.run_user(&command, &context.arguments)
    }
}

/// Provider ID of inline translations.
pub const TRANSLATE_PROVIDER: &str = "ai-translate";

/// `translate <text> to <language>` in root search: an answer that translates on ↵.
#[derive(Debug)]
pub struct TranslateProvider(Arc<Ai>);

impl TranslateProvider {
    /// Inline translations with `ai`'s model.
    pub fn new(ai: &Arc<Ai>) -> Self {
        Self(Arc::clone(ai))
    }
}

impl Provider for TranslateProvider {
    fn id(&self) -> &str {
        TRANSLATE_PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::from([])
    }

    fn answer(&self, query: &str) -> Option<Item> {
        let (text, language) = translate::parse_inline(query)?;
        let mut item = Item::new(
            format!("{TRANSLATE_PROVIDER}:answer"),
            format!("Translate to {}", language.name),
        );
        item.kind = ItemKind::Answer;
        item.subtitle = Some(question_title(&text));
        item.icon = glyph("languages");
        item.actions = vec![Action::new("translate", "Translate").with_shortcut("Enter")];
        item.payload = Some(Arc::from(format!("{}\n{text}", language.name).as_str()));
        Some(item)
    }

    fn perform(
        &self,
        item: &Item,
        _action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let payload = item.payload.as_deref().unwrap_or_default();
        let (language, text) = payload
            .split_once('\n')
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let view = self.0.translate(text, Some(language), Source::Typed)?;
        Ok(Outcome::Push(Box::new(view)))
    }
}

/// The built-in AI commands: Ask AI, AI Chat, Translate, Translator, the writing tools and
/// Manage AI Commands.
#[expect(clippy::too_many_lines, reason = "a list: one entry per command")]
pub fn commands(ai: &Arc<Ai>) -> CommandsProvider {
    let ask = Arc::clone(ai);
    let chat = Arc::clone(ai);
    let manage = Arc::clone(ai);
    let translator = Arc::clone(ai);
    let window = Arc::clone(ai);
    let mut commands = vec![
        Command::new("ask", "Ask AI", move |_: &str, context: &ActionContext| {
            let question = context
                .arguments
                .first()
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
                .ok_or_else(|| ActionError::Failed("Type a question".into()))?;
            Ok(Outcome::Push(Box::new(ask.ask(&question))))
        })
        .with_subtitle("On-device model · or press Tab on any search")
        .with_icon(glyph("sparkles"))
        .with_keywords(&["ai", "question", "assistant", "llm", "quick ai"])
        .with_argument(ArgumentSpec::text("question", "Question"))
        .with_action(Action::new("open", "Ask").with_shortcut("Enter")),
        Command::new("chat", "AI Chat", move |_: &str, _: &ActionContext| {
            chat.host.open_chat(Vec::new(), None);
            Ok(ActionOutcome::Close.into())
        })
        .with_subtitle("Conversations with the on-device model")
        .with_icon(glyph("chat"))
        .with_keywords(&["ai", "chat", "assistant", "conversation", "llm"])
        .with_action(Action::new("open", "Open Chat").with_shortcut("Enter")),
        Command::new(
            "translator",
            "Translate",
            move |_: &str, context: &ActionContext| {
                let text = context
                    .arguments
                    .first()
                    .map(|text| text.trim().to_owned())
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| ActionError::Failed("Type the text to translate".into()))?;
                let view = translator.translate(
                    &text,
                    context.arguments.get(1).map(String::as_str),
                    Source::Typed,
                )?;
                Ok(Outcome::Push(Box::new(view)))
            },
        )
        .with_subtitle("On-device model · or type “translate … to German”")
        .with_icon(glyph("languages"))
        .with_keywords(&["translate", "translation", "language", "translator"])
        .with_argument(ArgumentSpec::text("text", "Text"))
        .with_argument(ArgumentSpec::text("language", "Language").optional())
        .with_action(Action::new("open", "Translate").with_shortcut("Enter")),
        Command::new(
            "translator-window",
            "Translator",
            move |_: &str, _: &ActionContext| {
                window.host.open_translator(None, None);
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Two panes, with the selected text")
        .with_icon(glyph("languages"))
        .with_keywords(&["translate", "translator", "language", "window", "two panes"])
        .with_action(Action::new("open", "Open Translator").with_shortcut("Enter")),
        Command::new(
            "manage",
            "Manage AI Commands",
            move |_: &str, _: &ActionContext| {
                manage.host.open_settings();
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Models, your own AI commands and limits")
        .with_icon(glyph("settings"))
        .with_keywords(&["ai", "models", "download", "settings", "prompts"]),
    ];
    for builtin in builtin::BUILTINS {
        let ai = Arc::clone(ai);
        let mut command = Command::new(
            builtin.id,
            builtin.title,
            move |_: &str, context: &ActionContext| ai.run_builtin(builtin, context),
        )
        .with_subtitle(builtin.subtitle)
        .with_icon(glyph(builtin.icon))
        .with_keywords(builtin.keywords)
        .with_action(Action::new("open", "Run on Selection").with_shortcut("Enter"));
        if let Some((name, choices, default)) = builtin.argument {
            let mut argument = ArgumentSpec::text(name.to_lowercase(), default).optional();
            if !choices.is_empty() {
                argument = argument.with_kind(ArgumentKind::Dropdown {
                    options: choices
                        .iter()
                        .map(|choice| DropdownOption::new(*choice, *choice))
                        .collect(),
                });
            }
            command = command.with_argument(argument);
        }
        commands.push(command);
    }
    CommandsProvider::new(PROVIDER, SectionKind::Commands, commands)
}

#[cfg(test)]
mod tests;
