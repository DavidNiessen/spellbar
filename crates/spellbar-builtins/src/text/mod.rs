//! Text tools and generators (TEXT-1).
//!
//! **Transform Text** opens a list of every [`Transform`] applied to one input, with the
//! result previewed beside it; ↵ pastes the result (replacing the selection it came from) and
//! ⌘↵ copies it. The input is the text typed into the command's argument, else the text
//! selected in the application in front, else the clipboard's text. Every transform is also a
//! command of its own (“Upper Case”, “Format JSON”), for an alias or a hotkey: it reads the
//! selection and pastes the result over it, or transforms the clipboard and copies the
//! result when nothing is selected.
//!
//! **Count Text** shows characters, words, lines and reading time; the generators make
//! UUIDs (versions 4 and 7), ULIDs, passwords, placeholder text and random numbers.
//!
//! Unix timestamps typed in root search are answered by the calculator (BAR-4), so the Unix
//! time transform only works on text taken from elsewhere.
//!
//! The transforms ([`transforms`]), generators ([`generate`]) and counting ([`stats`]) are
//! pure; what needs the app (reading the selection, pasting, showing the bar) goes through a
//! [`TextHost`].

pub mod generate;
mod password;
pub mod stats;
#[cfg(test)]
mod tests;
pub mod transforms;
mod view;

use std::sync::Arc;
use std::time::Duration;

use spellbar_core::protocol::{
    ActionSpec as Action, ArgumentKind, ArgumentSpec, DetailView, DropdownOption, Icon, Metadata,
};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, SectionKind, ToastStyle, ViewController,
};

use generate::{LoremUnit, OsRandom};
pub use password::PasswordForm;
pub use transforms::{Group, Transform};
pub use view::TransformView;

/// Provider ID of the text commands: `text:transform`, `text:upper`…
pub const PROVIDER: &str = "text";

/// How long to wait after hiding the bar before reading the selection, so the application
/// that was in front has the focus again.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);

/// What text tools need from the app.
pub trait TextHost: Send + Sync {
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
}

/// Where the text being worked on came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Selected in the application in front; pasting replaces it.
    Selection,
    /// The clipboard.
    Clipboard,
    /// Typed into the command's argument.
    Typed,
}

impl Source {
    /// `"the selection"`, for sentences.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Selection => "the selection",
            Self::Clipboard => "the clipboard",
            Self::Typed => "the typed text",
        }
    }
}

/// Text to work on, with where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// The text.
    pub text: String,
    /// Where it came from.
    pub source: Source,
}

/// Everything the text commands share.
pub struct TextTools {
    host: Arc<dyn TextHost>,
}

impl std::fmt::Debug for TextTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextTools").finish_non_exhaustive()
    }
}

impl TextTools {
    /// Text tools that reach the app through `host`.
    pub fn new(host: Arc<dyn TextHost>) -> Arc<Self> {
        Arc::new(Self { host })
    }

    /// The selection, else the clipboard's text, read with the bar hidden. Empty text counts
    /// as none.
    fn read_input(&self) -> Option<Input> {
        let present = |text: Option<String>| text.filter(|text| !text.is_empty());
        present(self.host.selection())
            .map(|text| Input {
                text,
                source: Source::Selection,
            })
            .or_else(|| {
                present(self.host.clipboard_text()).map(|text| Input {
                    text,
                    source: Source::Clipboard,
                })
            })
    }

    /// Hides the bar, reads the input after the focus returned and hands it to `then` on
    /// another thread; reports a failure when there is none.
    fn with_input(
        self: &Arc<Self>,
        name: &'static str,
        then: impl FnOnce(&Self, Input) + Send + 'static,
    ) -> Result<Outcome, ActionError> {
        self.host.hide_bar();
        let tools = Arc::clone(self);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                std::thread::sleep(FOCUS_RETURN_DELAY);
                match tools.read_input() {
                    Some(input) => then(&tools, input),
                    None => tools
                        .host
                        .show_failure("No text is selected or on the clipboard"),
                }
            })
            .map_err(|error| ActionError::Failed(format!("Could not read the text: {error}")))?;
        Ok(ActionOutcome::Close.into())
    }

    /// Transform Text: the typed text right away, otherwise the selection or clipboard in a
    /// bar shown again.
    fn transform_text(self: &Arc<Self>, context: &ActionContext) -> Result<Outcome, ActionError> {
        if let Some(text) = typed(context) {
            return Ok(Outcome::Push(Box::new(TransformView::new(Input {
                text,
                source: Source::Typed,
            }))));
        }
        self.with_input("text-transform", |tools, input| {
            tools.host.present(Box::new(TransformView::new(input)));
        })
    }

    /// One transform as a command: the selection is replaced, or the clipboard's text is
    /// transformed and copied.
    fn run_transform(self: &Arc<Self>, transform: Transform) -> Result<Outcome, ActionError> {
        self.with_input("text-transform", move |tools, input| {
            let result = match transform.apply(&input.text) {
                Ok(result) => result,
                Err(error) => return tools.host.show_failure(&error),
            };
            let done = match input.source {
                Source::Selection => tools.host.paste(&result),
                Source::Clipboard | Source::Typed => tools.host.copy(&result).map(|()| {
                    tools
                        .host
                        .show_hud(&format!("Copied {} Text", transform.title()));
                }),
            };
            if let Err(error) = done {
                tools.host.show_failure(&error);
            }
        })
    }

    /// Count Text: the typed text right away, otherwise the selection or clipboard.
    fn count_text(self: &Arc<Self>, context: &ActionContext) -> Result<Outcome, ActionError> {
        if let Some(text) = typed(context) {
            return Ok(Outcome::Push(Box::new(CountView::new(Input {
                text,
                source: Source::Typed,
            }))));
        }
        self.with_input("text-count", |tools, input| {
            tools.host.present(Box::new(CountView::new(input)));
        })
    }

    /// Validate JSON: a toast saying whether the selection or clipboard is JSON.
    fn validate_json(self: &Arc<Self>) -> Result<Outcome, ActionError> {
        self.with_input(
            "text-json",
            |tools, input| match transforms::validate_json(&input.text) {
                Ok(()) => tools.host.show_hud("Valid JSON"),
                Err(error) => tools.host.show_failure(&error),
            },
        )
    }
}

/// The text typed into a command's first argument, when there is any.
fn typed(context: &ActionContext) -> Option<String> {
    context
        .arguments
        .first()
        .filter(|text| !text.is_empty())
        .cloned()
}

/// The text commands.
pub fn commands(tools: &Arc<TextTools>) -> CommandsProvider {
    let mut commands = vec![
        {
            let tools = Arc::clone(tools);
            Command::new(
                "transform",
                "Transform Text",
                move |_: &str, context: &ActionContext| tools.transform_text(context),
            )
            .with_subtitle("Change case, sort lines, encode, format JSON, hash…")
            .with_icon(glyph("type"))
            .with_keywords(&["text tools", "case", "convert", "encode", "decode", "hash"])
            .with_argument(ArgumentSpec::text("text", "Text").optional())
            .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
        },
        {
            let tools = Arc::clone(tools);
            Command::new(
                "count",
                "Count Text",
                move |_: &str, context: &ActionContext| tools.count_text(context),
            )
            .with_subtitle("Characters, words, lines and reading time")
            .with_icon(glyph("text-lines"))
            .with_keywords(&["word count", "character count", "statistics", "length"])
            .with_argument(ArgumentSpec::text("text", "Text").optional())
            .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
        },
        {
            let tools = Arc::clone(tools);
            Command::new(
                "validate-json",
                "Validate JSON",
                move |_: &str, _: &ActionContext| tools.validate_json(),
            )
            .with_subtitle("Text Tools")
            .with_icon(glyph("file-code"))
            .with_keywords(&["json", "lint", "check"])
        },
        generator_command(
            "uuid",
            "Generate UUID",
            "UUID v4 or v7, or a ULID",
            &["guid", "identifier", "ulid", "random id"],
            &[
                ("v4", "UUID v4"),
                ("v7", "UUID v7 (time-ordered)"),
                ("ulid", "ULID"),
            ],
            "fingerprint",
        ),
        Command::new(
            "password",
            "Generate Password",
            |_: &str, _: &ActionContext| Ok(Outcome::Push(Box::new(PasswordForm::default()))),
        )
        .with_subtitle("Random password with the characters you choose")
        .with_icon(glyph("key"))
        .with_keywords(&["random", "passphrase", "secret"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new("lorem", "Generate Lorem Ipsum", lorem_command)
            .with_subtitle("Placeholder text")
            .with_icon(glyph("text"))
            .with_keywords(&["placeholder", "dummy text", "filler"])
            .with_argument(ArgumentSpec::text("count", "3").optional())
            .with_argument(ArgumentSpec::text("unit", "Unit").optional().with_kind(
                ArgumentKind::Dropdown {
                    options: vec![
                        DropdownOption::new("paragraphs", "Paragraphs"),
                        DropdownOption::new("sentences", "Sentences"),
                        DropdownOption::new("words", "Words"),
                    ],
                },
            ))
            .with_action(Action::new("copy", "Copy Text").with_shortcut("Enter"))
            .with_action(Action::new("paste", "Paste Text").with_shortcut("mod+Enter")),
        Command::new("random-number", "Random Number", random_number_command)
            .with_subtitle("A whole number in a range")
            .with_icon(glyph("hash"))
            .with_keywords(&["dice", "roll", "pick a number"])
            .with_argument(ArgumentSpec::text("range", "1-100").optional())
            .with_action(Action::new("copy", "Copy Number").with_shortcut("Enter"))
            .with_action(Action::new("paste", "Paste Number").with_shortcut("mod+Enter")),
    ];
    commands.extend(Transform::ALL.into_iter().map(|transform| {
        let tools = Arc::clone(tools);
        Command::new(
            transform.id(),
            transform.title(),
            move |_: &str, _: &ActionContext| tools.run_transform(transform),
        )
        .with_subtitle("Transform Text")
        .with_icon(glyph(group_glyph(transform.group())))
        .with_keywords(transform.keywords())
    }));
    CommandsProvider::new(PROVIDER, SectionKind::Commands, commands)
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

/// The glyph of a group of transforms.
pub(crate) fn group_glyph(group: Group) -> &'static str {
    match group {
        Group::Case => "type",
        Group::Lines => "text-lines",
        Group::Encoding => "binary",
        Group::Hash => "hash",
        Group::Time => "clock",
    }
}

/// A command whose actions copy or paste one of several generated values; `kinds` are the
/// action suffixes and their titles.
fn generator_command(
    name: &'static str,
    title: &str,
    subtitle: &str,
    keywords: &[&str],
    kinds: &'static [(&'static str, &'static str)],
    icon: &str,
) -> Command {
    let mut command = Command::new(name, title, move |action: &str, _: &ActionContext| {
        let (verb, kind) = action
            .split_once('-')
            .ok_or_else(|| ActionError::Failed(format!("unknown action {action}")))?;
        let now = u64::try_from(crate::format::now_ms()).unwrap_or(0);
        let text = match kind {
            "v4" => generate::uuid_v4(&mut OsRandom),
            "v7" => generate::uuid_v7(now, &mut OsRandom),
            "ulid" => generate::ulid(now, &mut OsRandom),
            other => return Err(ActionError::Failed(format!("unknown kind {other}"))),
        };
        deliver(verb, text)
    })
    .with_subtitle(subtitle)
    .with_icon(glyph(icon))
    .with_keywords(keywords);
    for (i, (kind, label)) in kinds.iter().enumerate() {
        let mut copy = Action::new(format!("copy-{kind}"), format!("Copy {label}"));
        let mut paste = Action::new(format!("paste-{kind}"), format!("Paste {label}"));
        if i == 0 {
            copy = copy.with_shortcut("Enter");
            paste = paste.with_shortcut("mod+Enter");
        }
        command = command.with_action(copy).with_action(paste);
    }
    command
}

/// Copies or pastes `text`, by the action's verb.
fn deliver(verb: &str, text: String) -> Result<Outcome, ActionError> {
    match verb {
        "copy" => Ok(ActionOutcome::CopyText { text }.into()),
        "paste" => Ok(ActionOutcome::PasteText { text }.into()),
        other => Err(ActionError::Failed(format!("unknown action {other}"))),
    }
}

fn lorem_command(action: &str, context: &ActionContext) -> Result<Outcome, ActionError> {
    let count = match context.arguments.first().map(|c| c.trim()) {
        None | Some("") => 3,
        Some(count) => match count.parse::<usize>() {
            Ok(count @ 1..=100) => count,
            _ => return Ok(toast("Enter a count from 1 to 100")),
        },
    };
    let unit = match context.arguments.get(1).map(String::as_str) {
        Some("words") => LoremUnit::Words,
        Some("sentences") => LoremUnit::Sentences,
        _ => LoremUnit::Paragraphs,
    };
    deliver(action, generate::lorem(count, unit, &mut OsRandom))
}

fn random_number_command(action: &str, context: &ActionContext) -> Result<Outcome, ActionError> {
    let range = context.arguments.first().map_or("", String::as_str);
    let Some((min, max)) = generate::parse_range(range) else {
        return Ok(toast("Enter a range such as 1-100"));
    };
    deliver(
        action,
        generate::number(min, max, &mut OsRandom).to_string(),
    )
}

fn toast(message: &str) -> Outcome {
    ActionOutcome::Toast {
        style: ToastStyle::Failure,
        message: message.into(),
    }
    .into()
}

/// Count Text: a detail view with the numbers.
#[derive(Debug)]
pub struct CountView {
    input: Input,
}

impl CountView {
    /// Counts `input`.
    pub fn new(input: Input) -> Self {
        Self { input }
    }
}

/// The statistics of `text` as metadata entries.
pub(crate) fn stats_metadata(text: &str) -> Vec<Metadata> {
    let stats = stats::count(text);
    let label = |title: &str, value: String| Metadata::Label {
        title: title.into(),
        text: value,
    };
    vec![
        label("Characters", stats.characters.to_string()),
        label("Without Spaces", stats.characters_no_spaces.to_string()),
        label("Words", stats.words.to_string()),
        label("Sentences", stats.sentences.to_string()),
        label("Lines", stats.lines.to_string()),
        label("Paragraphs", stats.paragraphs.to_string()),
        label("Bytes (UTF-8)", stats.bytes.to_string()),
        Metadata::Separator,
        label("Reading Time", stats::duration(stats.reading_seconds)),
        label("Speaking Time", stats::duration(stats.speaking_seconds)),
    ]
}

impl ViewController for CountView {
    fn title(&self) -> String {
        "Count Text".into()
    }

    fn render(&mut self, _query: &str) -> spellbar_core::protocol::View {
        let stats = stats::count(&self.input.text);
        let markdown = format!(
            "# {}\n\n{} · {} · {} to read\n\nCounted in {}.\n\n{}",
            crate::format::count(stats.words, "word"),
            crate::format::count(stats.characters, "character"),
            crate::format::count(stats.lines, "line"),
            stats::duration(stats.reading_seconds),
            self.input.source.describe(),
            view::code_block(&view::preview(&self.input.text)),
        );
        DetailView {
            markdown,
            metadata: stats_metadata(&self.input.text),
            actions: vec![
                Action::new("copy-words", "Copy Word Count").with_shortcut("Enter"),
                Action::new("copy-characters", "Copy Character Count").with_shortcut("mod+Enter"),
            ],
            loading: false,
        }
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let stats = stats::count(&self.input.text);
        let text = match action_id {
            "copy-words" => stats.words.to_string(),
            "copy-characters" => stats.characters.to_string(),
            other => return Err(ActionError::Failed(format!("unknown action {other}"))),
        };
        Ok(ActionOutcome::CopyText { text }.into())
    }
}
