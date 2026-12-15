//! "Search Quicklinks" lists every quicklink to open, copy, edit or delete; "Browse Quicklink
//! Presets" lists ready-made ones to add.

use std::fmt::Write as _;
use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, ActionStyle, EmptyView, Icon, ItemDetail, ListItem,
    ListSection, ListView, Metadata, SearchBar, View,
};
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, ViewController};
use spellbar_placeholders::Template;

use super::presets::{Group, PRESETS, Preset};
use super::{
    DELETE, OPEN, Problem, Quicklink, QuicklinkFields, QuicklinkForm, Quicklinks, row_actions,
};

/// Prefix of row ids: `quicklink-<id>`.
const ROW_PREFIX: &str = "quicklink-";
const CREATE: &str = "create";
const BROWSE_PRESETS: &str = "browse-presets";
const DUPLICATE: &str = "duplicate";
/// Row id of the row that reports problems in the quicklinks file.
const PROBLEMS_ROW: &str = "problems";
const OPEN_FILE: &str = "open-file";

/// The "Search Quicklinks" screen.
#[derive(Debug)]
pub struct QuicklinksView {
    quicklinks: Arc<Quicklinks>,
}

impl QuicklinksView {
    /// A view over every quicklink.
    pub fn new(quicklinks: Arc<Quicklinks>) -> Self {
        Self { quicklinks }
    }
}

impl ViewController for QuicklinksView {
    fn title(&self) -> String {
        "Search Quicklinks".into()
    }

    fn render(&mut self, query: &str) -> View {
        let words = words(query);
        let problems = self.quicklinks.problems();
        let items: Vec<ListItem> = self
            .quicklinks
            .store()
            .entries()
            .iter()
            .filter(|quicklink| matches(&words, &[&quicklink.name, &quicklink.link]))
            .map(|quicklink| self.row(quicklink, &problems))
            .collect();
        let mut sections = Vec::new();
        if !problems.is_empty() && words.is_empty() {
            sections.push(problems_section(&problems, self.quicklinks.store().path()));
        }
        // The Create rows have nothing to preview; problems and quicklinks do.
        let show_detail = !items.is_empty() || !sections.is_empty();
        if items.is_empty() {
            // Create is otherwise an action of a quicklink's row, so with none to show it
            // would be out of reach.
            sections.push(ListSection {
                title: None,
                items: vec![
                    ListItem::new(CREATE, "Create Quicklink")
                        .with_subtitle("A link, file or app link, with {argument} for words")
                        .with_icon(Icon::Glyph {
                            name: "plus".into(),
                        })
                        .with_action(
                            Action::new(CREATE, "Create Quicklink").with_shortcut("mod+n"),
                        ),
                    ListItem::new(BROWSE_PRESETS, "Browse Quicklink Presets")
                        .with_subtitle("Search engines and sites, ready to add")
                        .with_icon(Icon::Glyph {
                            name: "link".into(),
                        })
                        .with_action(Action::new(BROWSE_PRESETS, "Browse Presets")),
                ],
            });
        } else {
            sections.push(ListSection {
                title: Some("Quicklinks".into()),
                items,
            });
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search quicklinks…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: if words.is_empty() {
                    "No Quicklinks Yet".into()
                } else {
                    "No Matching Quicklinks".into()
                },
                description: Some(format!(
                    "Press {} to create one, or browse the quicklink presets.",
                    crate::format::mod_shortcut("N")
                )),
                icon: Icon::Glyph {
                    name: "link".into(),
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
            return Ok(Outcome::Push(Box::new(QuicklinkForm::create(
                Arc::clone(&self.quicklinks),
                QuicklinkFields::default(),
            ))));
        }
        if action_id == BROWSE_PRESETS {
            return Ok(Outcome::Push(Box::new(PresetsView::new(Arc::clone(
                &self.quicklinks,
            )))));
        }
        if item_id == PROBLEMS_ROW {
            spellbar_platform::shell::open_path(self.quicklinks.store().path())
                .map_err(|error| ActionError::Failed(error.to_string()))?;
            return Ok(ActionOutcome::Close.into());
        }
        let quicklink = item_id
            .strip_prefix(ROW_PREFIX)
            .and_then(|id| self.quicklinks.get(id))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        match action_id {
            DUPLICATE => Ok(Outcome::Push(Box::new(QuicklinkForm::duplicate(
                Arc::clone(&self.quicklinks),
                &quicklink,
            )))),
            // Rows have no inline arguments: ask for them in a form.
            OPEN if !Template::parse(&quicklink.link).arguments().is_empty() => Ok(Outcome::Push(
                Box::new(self.quicklinks.arguments_form(&quicklink)),
            )),
            DELETE if context.confirmed => self
                .quicklinks
                .perform(&quicklink, action_id, &[], context)
                .map(|_| Outcome::Refresh),
            _ => self.quicklinks.perform(&quicklink, action_id, &[], context),
        }
    }
}

impl QuicklinksView {
    fn row(&self, quicklink: &Quicklink, problems: &[Problem]) -> ListItem {
        let app = self.quicklinks.app_name(quicklink);
        let mut item = ListItem::new(
            format!("{ROW_PREFIX}{}", quicklink.id),
            quicklink.name.clone(),
        )
        .with_icon(self.quicklinks.icon(quicklink))
        .with_detail(detail(quicklink, app.as_deref(), problems));
        if let Some(app) = &app {
            item = item.with_accessory(Accessory::Tag { text: app.clone() });
        }
        // Destructive actions go last, after duplicating and creating.
        let (destructive, safe): (Vec<_>, Vec<_>) = row_actions(app.as_deref())
            .into_iter()
            .partition(|action| action.style == ActionStyle::Destructive);
        for action in safe {
            item = item.with_action(action);
        }
        item = item
            .with_action(Action::new(DUPLICATE, "Duplicate Quicklink").with_shortcut("mod+d"))
            .with_action(Action::new(CREATE, "Create Quicklink").with_shortcut("mod+n"));
        for action in destructive {
            item = item.with_action(action);
        }
        item
    }
}

fn detail(quicklink: &Quicklink, app: Option<&str>, problems: &[Problem]) -> ItemDetail {
    let label = |title: &str, text: String| Metadata::Label {
        title: title.into(),
        text,
    };
    let mut metadata = vec![label(
        "Opens With",
        app.map_or_else(|| "Default application".to_owned(), ToOwned::to_owned),
    )];
    let template = Template::parse(&quicklink.link);
    let arguments: Vec<String> = template
        .arguments()
        .iter()
        .map(|spec| crate::arguments::argument_title(&spec.id))
        .collect();
    if !arguments.is_empty() {
        metadata.push(Metadata::Tags {
            title: "Asks For".into(),
            tags: arguments,
        });
    }
    let errors: Vec<String> = problems
        .iter()
        .filter(|problem| problem.name.as_deref() == Some(quicklink.name.as_str()))
        .map(|problem| problem.message.clone())
        .collect();
    if !errors.is_empty() {
        metadata.push(label("Problems", errors.join("; ")));
    }
    ItemDetail {
        markdown: Some(code_block(&quicklink.link)),
        metadata,
    }
}

fn problems_section(problems: &[Problem], path: &std::path::Path) -> ListSection {
    let mut markdown = String::from("The quicklinks file has problems:\n\n");
    for problem in problems {
        let _ = writeln!(markdown, "- {problem}");
    }
    let _ = write!(markdown, "\n`{}`", path.display());
    let title = match problems.len() {
        1 => "1 Problem in the File".to_owned(),
        n => format!("{n} Problems in the File"),
    };
    ListSection {
        title: None,
        items: vec![
            ListItem::new(PROBLEMS_ROW, title)
                .with_icon(Icon::Glyph {
                    name: "warning".into(),
                })
                .with_action(Action::new(OPEN_FILE, "Open Quicklinks File").with_shortcut("Enter"))
                .with_detail(ItemDetail {
                    markdown: Some(markdown),
                    metadata: Vec::new(),
                }),
        ],
    }
}

/// Row id prefix of presets: `preset-<id>`.
const PRESET_PREFIX: &str = "preset-";
const ADD: &str = "add";
const CUSTOMIZE: &str = "customize";

/// The "Browse Quicklink Presets" screen.
#[derive(Debug)]
pub struct PresetsView {
    quicklinks: Arc<Quicklinks>,
}

impl PresetsView {
    /// A view over every preset.
    pub fn new(quicklinks: Arc<Quicklinks>) -> Self {
        Self { quicklinks }
    }
}

impl ViewController for PresetsView {
    fn title(&self) -> String {
        "Browse Quicklink Presets".into()
    }

    fn render(&mut self, query: &str) -> View {
        let words = words(query);
        let saved = self.quicklinks.store().entries();
        let sections: Vec<ListSection> = Group::ALL
            .iter()
            .filter_map(|&group| {
                let items: Vec<ListItem> = PRESETS
                    .iter()
                    .filter(|preset| preset.group == group)
                    .filter(|preset| matches(&words, &[preset.name, preset.link]))
                    .map(|preset| {
                        let added = saved.iter().any(|q| q.link == preset.link);
                        preset_row(preset, added)
                    })
                    .collect();
                (!items.is_empty()).then(|| ListSection {
                    title: Some(group.title().into()),
                    items,
                })
            })
            .collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search presets…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Matching Presets".into(),
                description: Some(format!(
                    "Press {} to create your own quicklink.",
                    crate::format::mod_shortcut("N")
                )),
                icon: Icon::Glyph {
                    name: "search".into(),
                },
            }),
            show_detail: false,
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
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id == CREATE {
            return Ok(Outcome::Push(Box::new(QuicklinkForm::create(
                Arc::clone(&self.quicklinks),
                QuicklinkFields::default(),
            ))));
        }
        let preset = item_id
            .strip_prefix(PRESET_PREFIX)
            .and_then(|id| PRESETS.iter().find(|preset| preset.id == id))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let fields = QuicklinkFields {
            name: preset.name.into(),
            link: preset.link.into(),
            ..QuicklinkFields::default()
        };
        match action_id {
            ADD => {
                let added = self
                    .quicklinks
                    .store()
                    .edit(|file| file.add(&fields))
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Hud {
                    message: format!("Added “{}”", added.name),
                }
                .into())
            }
            CUSTOMIZE => Ok(Outcome::Push(Box::new(QuicklinkForm::create(
                Arc::clone(&self.quicklinks),
                fields,
            )))),
            other => Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: other.to_owned(),
            }),
        }
    }
}

fn preset_row(preset: &Preset, added: bool) -> ListItem {
    let mut item = ListItem::new(format!("{PRESET_PREFIX}{}", preset.id), preset.name)
        .with_subtitle(Template::parse(preset.link).summary())
        .with_icon(Icon::Glyph {
            name: "globe".into(),
        })
        .with_action(Action::new(ADD, "Add Quicklink").with_shortcut("Enter"))
        .with_action(Action::new(CUSTOMIZE, "Customize and Add").with_shortcut("mod+Enter"))
        .with_action(Action::new(CREATE, "Create Quicklink").with_shortcut("mod+n"));
    if added {
        item = item.with_accessory(Accessory::Tag {
            text: "Added".into(),
        });
    }
    item
}

fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// Whether every word is in one of `fields`, ignoring case.
fn matches(words: &[String], fields: &[&str]) -> bool {
    let haystack = fields.join("\n").to_lowercase();
    words.iter().all(|word| haystack.contains(word.as_str()))
}

/// `text` as a fenced code block that the text cannot close.
fn code_block(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{text}\n{fence}")
}
