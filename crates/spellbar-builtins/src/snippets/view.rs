//! "Search Snippets": every snippet with a preview, to paste, copy, edit or delete.

use std::fmt::Write as _;
use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, ActionStyle, EmptyView, Icon, ItemDetail, ListItem,
    ListSection, ListView, Metadata, SearchBar, View,
};
use spellbar_core::{ActionContext, ActionError, Outcome, ViewController};
use spellbar_placeholders::Template;

use super::file::{Problem, Trigger};
use super::{Snippet, SnippetForm, Snippets, row_actions};

/// Prefix of row ids: `snippet-<id>`.
const ROW_PREFIX: &str = "snippet-";
const CREATE: &str = "create";
const DUPLICATE: &str = "duplicate";
/// Row id of the row that reports problems in the snippets file.
const PROBLEMS_ROW: &str = "problems";
const OPEN_FILE: &str = "open-file";

/// The "Search Snippets" screen.
#[derive(Debug)]
pub struct SnippetsView {
    snippets: Arc<Snippets>,
}

impl SnippetsView {
    /// A view over every snippet.
    pub fn new(snippets: Arc<Snippets>) -> Self {
        Self { snippets }
    }
}

impl ViewController for SnippetsView {
    fn title(&self) -> String {
        "Search Snippets".into()
    }

    fn render(&mut self, query: &str) -> View {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let store = self.snippets.store();
        let settings = store.settings();
        let problems = store.problems();
        let items: Vec<ListItem> = store
            .snippets()
            .iter()
            .filter(|snippet| {
                let haystack = format!(
                    "{}\n{}\n{}",
                    snippet.name,
                    snippet.keyword.as_deref().unwrap_or_default(),
                    snippet.text
                )
                .to_lowercase();
                words.iter().all(|word| haystack.contains(word.as_str()))
            })
            .map(|snippet| row(snippet, &problems, settings.trigger, settings.enabled))
            .collect();
        let mut sections = Vec::new();
        if !problems.is_empty() && words.is_empty() {
            let mut markdown = String::from("The snippets file has problems:\n\n");
            for problem in &problems {
                let _ = writeln!(markdown, "- {problem}");
            }
            let _ = write!(markdown, "\n`{}`", store.path().display());
            sections.push(ListSection {
                title: None,
                items: vec![
                    ListItem::new(PROBLEMS_ROW, problems_title(problems.len()))
                        .with_icon(Icon::Glyph {
                            name: "warning".into(),
                        })
                        .with_action(
                            Action::new(OPEN_FILE, "Open Snippets File").with_shortcut("Enter"),
                        )
                        .with_detail(ItemDetail {
                            markdown: Some(markdown),
                            metadata: Vec::new(),
                        }),
                ],
            });
        }
        // The Create rows have nothing to preview; problems and snippets do.
        let show_detail = !items.is_empty() || !sections.is_empty();
        if items.is_empty() {
            // Create is otherwise an action of a snippet's row, so with none to show it
            // would be out of reach.
            sections.push(ListSection {
                title: None,
                items: vec![create_row()],
            });
        } else {
            sections.push(ListSection {
                title: Some("Snippets".into()),
                items,
            });
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search snippets…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: if words.is_empty() {
                    "No Snippets Yet".into()
                } else {
                    "No Matching Snippets".into()
                },
                description: Some(format!(
                    "Press {} to create one.",
                    crate::format::mod_shortcut("N")
                )),
                icon: Icon::Glyph {
                    name: "text".into(),
                },
            }),
            show_detail,
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id == CREATE {
            return Ok(Outcome::Push(Box::new(SnippetForm::create(Arc::clone(
                &self.snippets,
            )))));
        }
        if item_id == PROBLEMS_ROW {
            spellbar_platform::shell::open_path(self.snippets.store().path())
                .map_err(|error| ActionError::Failed(error.to_string()))?;
            return Ok(spellbar_core::ActionOutcome::Close.into());
        }
        let snippet = item_id
            .strip_prefix(ROW_PREFIX)
            .and_then(|id| self.snippets.store().get(id))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        match action_id {
            DUPLICATE => Ok(Outcome::Push(Box::new(SnippetForm::duplicate(
                Arc::clone(&self.snippets),
                &snippet,
            )))),
            super::DELETE if context.confirmed => self
                .snippets
                .perform(&snippet, action_id, &[], context)
                .map(|_| Outcome::Refresh),
            _ => self.snippets.perform(&snippet, action_id, &[], context),
        }
    }
}

/// The row shown when there is no snippet to list: ↵ creates one.
fn create_row() -> ListItem {
    ListItem::new(CREATE, "Create Snippet")
        .with_subtitle("Text to paste, or to expand from a keyword as you type")
        .with_icon(Icon::Glyph {
            name: "plus".into(),
        })
        .with_action(Action::new(CREATE, "Create Snippet").with_shortcut("mod+n"))
}

fn problems_title(count: usize) -> String {
    match count {
        1 => "1 Problem in the File".into(),
        n => format!("{n} Problems in the File"),
    }
}

fn row(
    snippet: &Snippet,
    problems: &[Problem],
    default_trigger: Trigger,
    expansion_enabled: bool,
) -> ListItem {
    let mut item = ListItem::new(format!("{ROW_PREFIX}{}", snippet.id), snippet.name.clone())
        .with_icon(Icon::Glyph {
            name: "text".into(),
        })
        .with_detail(detail(
            snippet,
            problems,
            default_trigger,
            expansion_enabled,
        ));
    if let Some(keyword) = &snippet.keyword {
        item = item.with_accessory(Accessory::Tag {
            text: keyword.clone(),
        });
    }
    // Destructive actions go last, after duplicating and creating.
    let (destructive, safe): (Vec<_>, Vec<_>) = row_actions()
        .into_iter()
        .partition(|action| action.style == ActionStyle::Destructive);
    for action in safe {
        item = item.with_action(action);
    }
    item = item
        .with_action(Action::new(DUPLICATE, "Duplicate Snippet").with_shortcut("mod+d"))
        .with_action(Action::new(CREATE, "Create Snippet").with_shortcut("mod+n"));
    for action in destructive {
        item = item.with_action(action);
    }
    item
}

fn detail(
    snippet: &Snippet,
    problems: &[Problem],
    default_trigger: Trigger,
    expansion_enabled: bool,
) -> ItemDetail {
    let label = |title: &str, text: String| Metadata::Label {
        title: title.into(),
        text,
    };
    let mut metadata = vec![label(
        "Keyword",
        snippet.keyword.clone().unwrap_or_else(|| "None".into()),
    )];
    if snippet.keyword.is_some() {
        let expands = if !expansion_enabled {
            "Off for all snippets".to_owned()
        } else if !snippet.expand {
            "Off".to_owned()
        } else {
            match snippet.trigger.unwrap_or(default_trigger) {
                Trigger::Immediately => "When typed".to_owned(),
                Trigger::AfterDelimiter => "After a space or punctuation".to_owned(),
            }
        };
        metadata.push(label("Expands", expands));
    }
    let template = Template::parse(&snippet.text);
    let placeholders = placeholder_names(&template);
    if !placeholders.is_empty() {
        metadata.push(Metadata::Tags {
            title: "Placeholders".into(),
            tags: placeholders,
        });
    }
    let errors: Vec<String> = problems
        .iter()
        .filter(|problem| problem.snippet_id.as_deref() == Some(snippet.id.as_str()))
        .map(|problem| problem.message.clone())
        .chain(
            template
                .diagnostics()
                .iter()
                .map(|diagnostic| diagnostic.message.clone()),
        )
        .collect();
    if !errors.is_empty() {
        metadata.push(label("Problems", errors.join("; ")));
    }
    ItemDetail {
        markdown: Some(code_block(&snippet.text)),
        metadata,
    }
}

/// The kinds of placeholders a template uses, for the detail pane.
fn placeholder_names(template: &Template) -> Vec<String> {
    let needs = template.needs();
    let mut names = Vec::new();
    if needs.clipboard.is_some() {
        names.push("Clipboard");
    }
    if needs.selection {
        names.push("Selection");
    }
    if needs.clock {
        names.push("Date & Time");
    }
    if needs.arguments {
        names.push("Arguments");
    }
    if needs.cursor {
        names.push("Cursor");
    }
    if needs.snippets {
        names.push("Snippets");
    }
    if needs.calculator {
        names.push("Calculator");
    }
    if needs.random {
        names.push("Random");
    }
    names.into_iter().map(ToOwned::to_owned).collect()
}

/// `text` as a fenced code block that the text cannot close.
fn code_block(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{text}\n{fence}")
}
