//! Snippets (SNIP-1, SNIP-2): saved texts with placeholders, inserted from search or by
//! typing their keyword in any application.
//!
//! The snippets live in a TOML file the user may also edit by hand ([`file`]); a
//! [`SnippetStore`] keeps them in memory and follows the file. Each snippet is an item in
//! root search, and the commands "Search Snippets", "Create Snippet", "Import Snippets" and
//! "Export Snippets" manage them. [`Expander`] watches typing and replaces keywords.
//!
//! Inserting a snippet renders its placeholders ([`glinto_placeholders`]) and hands the text
//! to the app's [`SnippetHost`], which pastes it without leaving it on the clipboard.
//! Snippets with arguments ask for them first: inline in the search bar when there are up to
//! three, in a form otherwise.

mod expander;
pub mod file;
mod form;
mod store;
#[cfg(test)]
mod testing;
mod view;

use std::fmt::Write as _;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use glinto_core::protocol::{
    Accessory, ActionSpec as Action, ArgumentKind, ArgumentSpec as InlineArgument, Icon,
};
use glinto_core::providers::{Command, CommandsProvider};
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, DropdownOption, Item, ItemKind,
    Outcome, Provider, SectionKind, ToastStyle,
};
use glinto_placeholders::jiff::ZonedDateTime;
use glinto_placeholders::{ArgumentId, ArgumentSpec, Arguments, Context, Rendered, Template};

use crate::clipboard::ClipboardService;

pub use expander::{Expander, KeywordMatcher, Match};
pub use file::{ExpansionSettings, Problem, Snippet, SnippetFields, Trigger};
pub use form::{ArgumentsForm, SnippetForm};
pub use store::{ImportReport, SnippetStore, StoreError};
pub use view::SnippetsView;

/// Provider ID; snippet items are `snippets:<snippet id>`.
const PROVIDER: &str = "snippets";

const PASTE: &str = "paste";
const COPY: &str = "copy";
const EDIT: &str = "edit";
const DELETE: &str = "delete";

/// How long to wait after hiding the bar before reading the selection or pasting, so the
/// previously focused application is in front again.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);

/// What snippets need from the app.
pub trait SnippetHost: Send + Sync {
    /// Hides the bar, returning focus to the application that was in front.
    fn hide_bar(&self);
    /// Shows a short message in the HUD.
    fn show_hud(&self, message: &str);
    /// Puts `text` on the clipboard.
    fn copy(&self, text: &str) -> Result<(), String>;
    /// Inserts `text` into the frontmost application without leaving it on the clipboard,
    /// then puts the caret `caret` bytes into it (at the end when `None`). Blocks.
    fn insert(&self, text: &str, caret: Option<usize>) -> Result<(), String>;
    /// The text selected in the frontmost application. Blocks; call with the bar hidden.
    fn selection(&self) -> Option<String>;
    /// Removes the `count` characters before the caret, for a keyword that expands.
    fn delete_backwards(&self, count: usize) -> Result<(), String>;
    /// Shows the bar with `view` open, for a keyword whose snippet needs arguments.
    fn show_view(&self, view: Box<dyn glinto_core::ViewController>);
    /// Whether one of the app's own windows has the keyboard focus. Keywords typed there
    /// do not expand: the user is writing a snippet, a keyword or a search.
    fn has_focus(&self) -> bool;
}

/// Everything snippet commands share.
pub struct Snippets {
    store: Arc<SnippetStore>,
    host: Arc<dyn SnippetHost>,
    clipboard: Option<Arc<ClipboardService>>,
    calculator: glinto_calc::Calculator,
    items: RwLock<(usize, Arc<[Item]>)>,
}

impl std::fmt::Debug for Snippets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snippets")
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

impl Snippets {
    /// Snippet commands over `store`. `clipboard` serves `{clipboard offset=N}`.
    pub fn new(
        store: Arc<SnippetStore>,
        host: Arc<dyn SnippetHost>,
        clipboard: Option<Arc<ClipboardService>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            host,
            clipboard,
            calculator: glinto_calc::Calculator::default(),
            items: RwLock::new((0, Arc::from([]))),
        })
    }

    /// The store.
    pub fn store(&self) -> &Arc<SnippetStore> {
        &self.store
    }

    pub(crate) fn host(&self) -> &Arc<dyn SnippetHost> {
        &self.host
    }

    /// The snippet's template with the snippets it includes put in, so its arguments and
    /// needs cover theirs too.
    pub(crate) fn template(&self, snippet: &Snippet) -> Result<Template, String> {
        Template::parse(&snippet.text)
            .resolve_snippets(|name| self.store.find(name).map(|s| s.text))
            .map_err(|error| error.to_string())
    }

    /// Renders `template` with `arguments`. Reads the selection and clipboard only when the
    /// template uses them; call with the bar hidden when it uses the selection.
    pub(crate) fn render(
        &self,
        template: &Template,
        arguments: &Arguments,
    ) -> Result<Rendered, String> {
        template
            .render(&RenderContext { snippets: self }, arguments)
            .map_err(|error| error.to_string())
    }

    /// Inserts a snippet into the frontmost application: hides the bar, waits for focus to
    /// return, renders and pastes on a worker thread, and reports failures in the HUD.
    /// Fails right away, with the bar still open, when the snippet cannot be rendered.
    pub(crate) fn insert(
        self: &Arc<Self>,
        template: Template,
        arguments: Arguments,
    ) -> Result<(), ActionError> {
        // Render now when possible, so mistakes show in the bar rather than after it hid.
        let rendered = if template.needs().selection {
            None
        } else {
            Some(
                self.render(&template, &arguments)
                    .map_err(ActionError::Failed)?,
            )
        };
        self.host.hide_bar();
        let snippets = Arc::clone(self);
        spawn("snippet-insert", move || {
            std::thread::sleep(FOCUS_RETURN_DELAY);
            let rendered = match rendered {
                Some(rendered) => rendered,
                None => match snippets.render(&template, &arguments) {
                    Ok(rendered) => rendered,
                    Err(error) => return snippets.host.show_hud(&error),
                },
            };
            if let Err(error) = snippets.host.insert(&rendered.text, caret_byte(&rendered)) {
                log::warn!("could not insert a snippet: {error}");
                snippets.host.show_hud("Could Not Insert Snippet");
            }
        });
        Ok(())
    }

    /// Renders a snippet and puts the text on the clipboard.
    pub(crate) fn copy(
        self: &Arc<Self>,
        template: Template,
        arguments: Arguments,
    ) -> Result<ActionOutcome, ActionError> {
        if !template.needs().selection {
            let rendered = self
                .render(&template, &arguments)
                .map_err(ActionError::Failed)?;
            self.host
                .copy(&rendered.text)
                .map_err(ActionError::Failed)?;
            return Ok(ActionOutcome::Hud {
                message: "Copied to Clipboard".into(),
            });
        }
        self.host.hide_bar();
        let snippets = Arc::clone(self);
        spawn("snippet-copy", move || {
            std::thread::sleep(FOCUS_RETURN_DELAY);
            let copied = snippets
                .render(&template, &arguments)
                .and_then(|rendered| snippets.host.copy(&rendered.text));
            match copied {
                Ok(()) => snippets.host.show_hud("Copied to Clipboard"),
                Err(error) => snippets.host.show_hud(&error),
            }
        });
        Ok(ActionOutcome::Close)
    }

    /// Runs `action` on a snippet: paste, copy, edit or delete. `values` are the answers to
    /// its arguments, in the order of [`Template::arguments`].
    pub(crate) fn perform(
        self: &Arc<Self>,
        snippet: &Snippet,
        action: &str,
        values: &[String],
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action {
            PASTE | COPY => {
                let template = self.template(snippet).map_err(ActionError::Failed)?;
                let specs = template.arguments();
                if specs.len() > InlineArgument::MAX_PER_COMMAND && values.is_empty() {
                    let mode = if action == PASTE {
                        form::Delivery::Paste
                    } else {
                        form::Delivery::Copy
                    };
                    return Ok(Outcome::Push(Box::new(ArgumentsForm::new(
                        Arc::clone(self),
                        snippet.clone(),
                        mode,
                    ))));
                }
                let arguments = answers(&specs, values);
                if action == PASTE {
                    self.insert(template, arguments)?;
                    Ok(ActionOutcome::Close.into())
                } else {
                    Ok(self.copy(template, arguments)?.into())
                }
            }
            EDIT => Ok(Outcome::Push(Box::new(SnippetForm::edit(
                Arc::clone(self),
                snippet,
            )))),
            DELETE => {
                if !context.confirmed {
                    return Ok(ActionOutcome::Confirm {
                        confirmation: Confirmation {
                            title: format!("Delete “{}”?", snippet.name),
                            message: Some("The snippet is removed from the snippets file.".into()),
                            confirm_title: "Delete Snippet".into(),
                            destructive: true,
                        },
                    }
                    .into());
                }
                self.store
                    .remove(&snippet.id)
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Toast {
                    style: ToastStyle::Success,
                    message: format!("Deleted “{}”", snippet.name),
                }
                .into())
            }
            other => Err(ActionError::Unsupported {
                item: snippet.id.clone(),
                action: other.to_owned(),
            }),
        }
    }

    /// The root search items, rebuilt when the snippets change.
    fn items(&self) -> Arc<[Item]> {
        let snippets = self.store.snippets();
        let key = Arc::as_ptr(&snippets).cast::<()>() as usize;
        {
            let cached = self.items.read().unwrap_or_else(PoisonError::into_inner);
            if cached.0 == key {
                return Arc::clone(&cached.1);
            }
        }
        let items: Arc<[Item]> = snippets.iter().map(|snippet| self.item(snippet)).collect();
        *self.items.write().unwrap_or_else(PoisonError::into_inner) = (key, Arc::clone(&items));
        items
    }

    fn item(&self, snippet: &Snippet) -> Item {
        let mut item = Item::new(format!("{PROVIDER}:{}", snippet.id), snippet.name.clone());
        item.kind = ItemKind::Snippet;
        item.icon = Icon::Glyph {
            name: "text".into(),
        };
        item.subtitle = Some(content::preview_line(&snippet.text));
        if let Some(keyword) = &snippet.keyword {
            item.keywords.push(keyword.clone());
            item.accessories.push(Accessory::Tag {
                text: keyword.clone(),
            });
        }
        item.actions = row_actions();
        if let Ok(template) = self.template(snippet) {
            let specs = template.arguments();
            if specs.len() <= InlineArgument::MAX_PER_COMMAND {
                item.arguments = specs.iter().map(inline_argument).collect();
            }
        }
        item.payload = Some(Arc::from(snippet.id.as_str()));
        item
    }
}

mod content {
    /// Longest subtitle, in characters.
    const PREVIEW_CHARS: usize = 120;

    /// The text on one line, whitespace and line breaks collapsed, shortened, for a subtitle.
    pub(super) fn preview_line(text: &str) -> String {
        let mut preview = String::new();
        for word in text.split_whitespace() {
            if !preview.is_empty() {
                preview.push(' ');
            }
            preview.push_str(word);
            if preview.chars().count() > PREVIEW_CHARS {
                let mut short: String = preview.chars().take(PREVIEW_CHARS - 1).collect();
                short.push('…');
                return short;
            }
        }
        preview
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn previews_fit_on_one_line() {
            assert_eq!(
                preview_line("Best regards,\n  David\n"),
                "Best regards, David"
            );
            let long = "word ".repeat(100);
            let preview = preview_line(&long);
            assert_eq!(preview.chars().count(), PREVIEW_CHARS);
            assert!(preview.ends_with('…'));
        }
    }
}

/// The actions of a snippet, in search and in "Search Snippets".
fn row_actions() -> Vec<Action> {
    vec![
        Action::new(PASTE, "Paste Snippet").with_shortcut("Enter"),
        Action::new(COPY, "Copy Snippet").with_shortcut("mod+Enter"),
        Action::new(EDIT, "Edit Snippet").with_shortcut("mod+e"),
        Action::new(DELETE, "Delete Snippet")
            .with_shortcut("ctrl+x")
            .destructive(),
    ]
}

/// How a template argument is asked for in the search bar.
fn inline_argument(spec: &ArgumentSpec) -> InlineArgument {
    let placeholder = argument_title(&spec.id);
    let mut argument = InlineArgument::text(placeholder.clone(), placeholder);
    if !spec.options.is_empty() {
        argument = argument.with_kind(ArgumentKind::Dropdown {
            options: spec
                .options
                .iter()
                .map(|option| DropdownOption::new(option.clone(), option.clone()))
                .collect(),
        });
    }
    if spec.default.is_some() {
        argument = argument.optional();
    }
    argument
}

/// What an argument is called where the user answers it.
pub(crate) fn argument_title(id: &ArgumentId) -> String {
    match id {
        ArgumentId::Named(name) => name.clone(),
        ArgumentId::Positional(number) => format!("Argument {number}"),
    }
}

/// The answers by position, as [`Arguments`]. Empty answers fall back to defaults.
pub(crate) fn answers(specs: &[ArgumentSpec], values: &[String]) -> Arguments {
    let mut arguments = Arguments::new();
    for (spec, value) in specs.iter().zip(values) {
        if !value.is_empty() {
            arguments.set(spec.id.clone(), value.clone());
        }
    }
    arguments
}

/// The caret position as a byte offset into the rendered text.
fn caret_byte(rendered: &Rendered) -> Option<usize> {
    let chars = rendered.cursor?;
    Some(
        rendered
            .text
            .char_indices()
            .nth(chars)
            .map_or(rendered.text.len(), |(byte, _)| byte),
    )
}

fn spawn(name: &str, job: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(job) {
        log::warn!("could not start {name}: {error}");
    }
}

/// What placeholders read while rendering.
struct RenderContext<'a> {
    snippets: &'a Snippets,
}

impl Context for RenderContext<'_> {
    fn now(&self) -> ZonedDateTime {
        jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system())
    }

    fn clipboard(&self, offset: usize) -> Option<String> {
        if let Some(history) = &self.snippets.clipboard
            && history.is_watching()
        {
            return history.recent_text(offset);
        }
        if offset > 0 {
            return None;
        }
        glinto_platform::clipboard::Clipboard::new()
            .ok()?
            .read_text()
    }

    fn selection(&self) -> Option<String> {
        self.snippets.host.selection()
    }

    fn snippet(&self, name: &str) -> Option<String> {
        self.snippets.store.find(name).map(|snippet| snippet.text)
    }

    fn calculate(&self, expression: &str) -> Option<String> {
        self.snippets
            .calculator
            .evaluate(expression)
            .map(|answer| answer.raw)
    }

    fn random_u64(&self) -> u64 {
        let mut bytes = [0; 8];
        if getrandom_fill(&mut bytes).is_err() {
            // The OS random source failing is next to impossible; fall back to the clock.
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            #[allow(clippy::cast_possible_truncation, reason = "only the low bits matter")]
            return nanos as u64;
        }
        u64::from_le_bytes(bytes)
    }
}

fn getrandom_fill(bytes: &mut [u8]) -> Result<(), ()> {
    getrandom::fill(bytes).map_err(|_| ())
}

/// Snippets as root search items.
#[derive(Debug)]
pub struct SnippetsProvider(Arc<Snippets>);

impl SnippetsProvider {
    /// Items for `snippets`.
    pub fn new(snippets: &Arc<Snippets>) -> Self {
        Self(Arc::clone(snippets))
    }
}

impl Provider for SnippetsProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Snippets
    }

    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let id = item.payload.as_deref().unwrap_or_default();
        let snippet = self
            .0
            .store
            .get(id)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        self.0
            .perform(&snippet, action_id, &context.arguments, context)
    }
}

/// The snippet commands: Search, Create, Import and Export.
pub fn commands(snippets: &Arc<Snippets>, files: Arc<dyn FileDialogs>) -> CommandsProvider {
    let search = Arc::clone(snippets);
    let create = Arc::clone(snippets);
    let import = Arc::clone(snippets);
    let import_files = Arc::clone(&files);
    let export = Arc::clone(snippets);
    let open = Arc::clone(snippets);
    let commands = vec![
        Command::new(
            "search",
            "Search Snippets",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(SnippetsView::new(Arc::clone(
                    &search,
                )))))
            },
        )
        .with_subtitle("Find, paste and edit your snippets")
        .with_icon(Icon::Glyph {
            name: "text".into(),
        })
        .with_keywords(&["snippets", "text", "templates", "expand", "abbreviations"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new(
            "create",
            "Create Snippet",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(SnippetForm::create(Arc::clone(
                    &create,
                )))))
            },
        )
        .with_subtitle("Save a text to paste or expand by keyword")
        .with_icon(Icon::Glyph {
            name: "plus".into(),
        })
        .with_keywords(&["snippet", "new", "add", "text", "template"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new(
            "import",
            "Import Snippets",
            move |_: &str, _: &ActionContext| import_snippets(&import, import_files.as_ref()),
        )
        .with_subtitle("Add snippets from a TOML or JSON file")
        .with_icon(Icon::Glyph {
            name: "file-import".into(),
        })
        .with_keywords(&["snippets", "import", "load"]),
        Command::new(
            "export",
            "Export Snippets",
            move |_: &str, _: &ActionContext| export_snippets(&export, files.as_ref()),
        )
        .with_subtitle("Save all snippets to a JSON file")
        .with_icon(Icon::Glyph {
            name: "file-export".into(),
        })
        .with_keywords(&["snippets", "export", "save", "backup"]),
        Command::new(
            "open-file",
            "Open Snippets File",
            move |_: &str, _: &ActionContext| {
                glinto_platform::shell::open_path(open.store.path())
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Edit snippets and expansion settings by hand")
        .with_icon(Icon::Glyph {
            name: "file-code".into(),
        })
        .with_keywords(&["snippets", "toml", "config", "expansion", "settings"]),
    ];
    CommandsProvider::new("snippet-commands", SectionKind::Commands, commands)
}

/// Native file dialogs, which the app provides.
pub trait FileDialogs: Send + Sync {
    /// Asks for a file to open; `None` when the user cancels.
    fn pick_file(&self, title: &str, extensions: &[&str]) -> Option<std::path::PathBuf>;
    /// Asks where to save a file; `None` when the user cancels.
    fn save_file(&self, title: &str, default_name: &str) -> Option<std::path::PathBuf>;
}

fn import_snippets(snippets: &Snippets, files: &dyn FileDialogs) -> Result<Outcome, ActionError> {
    let Some(path) = files.pick_file("Import Snippets", &["json", "toml"]) else {
        return Ok(ActionOutcome::KeepOpen.into());
    };
    let text = std::fs::read_to_string(&path)
        .map_err(|error| ActionError::Failed(format!("Could not read the file: {error}")))?;
    let entries = exchange::parse(&text).map_err(ActionError::Failed)?;
    let report = snippets
        .store
        .import(&entries)
        .map_err(|error| ActionError::Failed(error.to_string()))?;
    // Duplicates only mean the snippets are already there; nothing usable is a failure.
    let style = if report.added > 0 || report.duplicates > 0 {
        ToastStyle::Success
    } else {
        ToastStyle::Failure
    };
    Ok(ActionOutcome::Toast {
        style,
        message: import_message(&report),
    }
    .into())
}

/// A toast-sized summary of an import, such as "Added 2 · 1 duplicate · 1 invalid".
fn import_message(report: &ImportReport) -> String {
    if report.added == 0 && report.duplicates == 0 && report.invalid == 0 {
        return "The file has no snippets".into();
    }
    let mut message = match report.added {
        0 => "No new snippets".to_owned(),
        1 => "Added 1 snippet".to_owned(),
        n => format!("Added {n} snippets"),
    };
    for (count, one, many) in [
        (report.duplicates, "duplicate", "duplicates"),
        (report.keywords_dropped, "keyword in use", "keywords in use"),
        (report.invalid, "invalid", "invalid"),
    ] {
        if count > 0 {
            let _ = write!(
                message,
                " · {count} {}",
                if count == 1 { one } else { many }
            );
        }
    }
    message
}

fn export_snippets(snippets: &Snippets, files: &dyn FileDialogs) -> Result<Outcome, ActionError> {
    let Some(path) = files.save_file("Export Snippets", "snippets.json") else {
        return Ok(ActionOutcome::KeepOpen.into());
    };
    let all = snippets.store.snippets();
    std::fs::write(&path, exchange::to_json(&all))
        .map_err(|error| ActionError::Failed(format!("Could not write the file: {error}")))?;
    Ok(ActionOutcome::Toast {
        style: ToastStyle::Success,
        message: match all.len() {
            1 => "Exported 1 snippet".into(),
            n => format!("Exported {n} snippets"),
        },
    }
    .into())
}

/// The exchange formats: a JSON list of `{ "name", "text", "keyword" }` objects, the common
/// format of snippet tools, and Glinto's own snippets file.
mod exchange {
    use serde::{Deserialize, Serialize};

    use super::{Snippet, SnippetFields, file::SnippetFile};

    #[derive(Serialize, Deserialize)]
    struct Entry {
        name: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keyword: Option<String>,
    }

    pub(super) fn parse(text: &str) -> Result<Vec<SnippetFields>, String> {
        let trimmed = text.trim_start();
        if trimmed.starts_with('[') && trimmed[1..].trim_start().starts_with('{')
            || trimmed.starts_with('{')
        {
            let entries: Vec<Entry> = serde_json::from_str(text)
                .map_err(|error| format!("This is not a snippets JSON file: {error}"))?;
            return Ok(entries
                .into_iter()
                .map(|entry| SnippetFields {
                    name: entry.name,
                    keyword: entry.keyword.unwrap_or_default(),
                    text: entry.text,
                })
                .collect());
        }
        let file = SnippetFile::parse(text)
            .map_err(|error| format!("This is neither a snippets JSON nor TOML file: {error}"))?;
        Ok(file
            .snippets()
            .iter()
            .map(|snippet| SnippetFields {
                name: snippet.name.clone(),
                keyword: snippet.keyword.clone().unwrap_or_default(),
                text: snippet.text.clone(),
            })
            .collect())
    }

    pub(super) fn to_json(snippets: &[Snippet]) -> String {
        let entries: Vec<Entry> = snippets
            .iter()
            .map(|snippet| Entry {
                name: snippet.name.clone(),
                text: snippet.text.clone(),
                keyword: snippet.keyword.clone(),
            })
            .collect();
        serde_json::to_string_pretty(&entries).expect("plain strings serialize")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn json_round_trips_and_toml_is_read() {
            let json =
                r#"[{"name": "Sig", "text": "Best", "keyword": ";s"}, {"name": "B", "text": "b"}]"#;
            let entries = parse(json).expect("json");
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0].keyword, ";s");
            assert_eq!(entries[1].keyword, "");

            let toml = "[[snippets]]\nname = \"T\"\ntext = \"t\"\nkeyword = \";t\"\n";
            let entries = parse(toml).expect("toml");
            assert_eq!(entries[0].name, "T");
            assert!(parse("not a file").is_err());
            assert!(parse("[{\"nope\": 1}]").is_err());

            let snippet = Snippet {
                id: "a".into(),
                name: "A".into(),
                keyword: None,
                text: "x\ny".into(),
                expand: true,
                trigger: None,
            };
            let back = parse(&to_json(&[snippet])).expect("own output");
            assert_eq!(back[0].text, "x\ny");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_summaries_fit_a_toast() {
        let report = ImportReport {
            added: 2,
            duplicates: 1,
            keywords_dropped: 1,
            invalid: 1,
        };
        assert_eq!(
            import_message(&report),
            "Added 2 snippets · 1 duplicate · 1 keyword in use · 1 invalid"
        );
        let nothing_new = ImportReport {
            duplicates: 3,
            ..ImportReport::default()
        };
        assert_eq!(
            import_message(&nothing_new),
            "No new snippets · 3 duplicates"
        );
        assert_eq!(
            import_message(&ImportReport::default()),
            "The file has no snippets"
        );
    }

    #[test]
    fn caret_offsets_are_bytes() {
        let rendered = Rendered {
            text: "héllo wörld".into(),
            cursor: Some(6),
        };
        assert_eq!(caret_byte(&rendered), Some(7));
        let end = Rendered {
            text: "ab".into(),
            cursor: Some(2),
        };
        assert_eq!(caret_byte(&end), Some(2));
        assert_eq!(
            caret_byte(&Rendered {
                text: "a".into(),
                cursor: None
            }),
            None
        );
    }

    #[test]
    fn inline_arguments_follow_the_template() {
        let template = Template::parse(
            "{argument name=\"To\"} {argument name=\"Tone\" options=\"warm,dry\" default=\"warm\"} {argument}",
        );
        let specs = template.arguments();
        let inline: Vec<_> = specs.iter().map(inline_argument).collect();
        assert_eq!(inline[0].name, "To");
        assert!(inline[0].required);
        assert!(!inline[1].required);
        assert!(matches!(inline[1].kind, ArgumentKind::Dropdown { .. }));
        assert_eq!(inline[2].name, "Argument 1");
        let arguments = answers(&specs, &["Ann".into(), String::new(), "x".into()]);
        assert_eq!(arguments.get(&ArgumentId::from("To")), Some("Ann"));
        assert_eq!(arguments.get(&ArgumentId::from("Tone")), None);
        assert_eq!(arguments.get(&ArgumentId::Positional(1)), Some("x"));
    }
}
