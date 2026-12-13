//! The JSON item format that list scripts print and JSON-RPC scripts answer with.
//!
//! ```json
//! {
//!   "placeholder": "Search issues",
//!   "items": [
//!     {
//!       "title": "Fix the build",
//!       "subtitle": "#42 · open",
//!       "arg": "42",
//!       "url": "https://example.com/issues/42",
//!       "icon": "🐛",
//!       "keywords": ["ci"],
//!       "accessory": "today",
//!       "actions": [{ "title": "Close Issue", "type": "run", "value": "close 42" }]
//!     }
//!   ]
//! }
//! ```
//!
//! A bare array of items is accepted too. Only `title` is required.

use std::path::Path;

use serde::Deserialize;
use spellbar_core::protocol::{
    Accessory, ActionSpec, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView, SearchBar,
};

/// The most items one list keeps; more are left out.
pub const MAX_ITEMS: usize = 10_000;

/// How [`ScriptList::view`] draws the list.
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewOptions<'a> {
    /// Spellbar filters the rows as the user types; else the script does.
    pub filtering: bool,
    /// The script is still working on the rows.
    pub loading: bool,
    /// Why the script gave no rows.
    pub failure: Option<&'a str>,
    /// Rows without actions of their own hand themselves back to the script on Enter.
    pub run_first: bool,
}

/// A list printed by a script.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptList {
    /// The rows.
    pub items: Vec<ScriptItem>,
    /// The search field's placeholder.
    pub placeholder: Option<String>,
    /// What an empty list says.
    pub empty: Option<String>,
}

/// One row of a script's list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScriptItem {
    /// A stable ID; the row's position when missing.
    #[serde(alias = "uid")]
    pub id: Option<String>,
    /// The row's text.
    pub title: String,
    /// The second line.
    pub subtitle: Option<String>,
    /// The value the row stands for: copied, pasted or handed back to the script.
    pub arg: Option<String>,
    /// A web link the row opens.
    pub url: Option<String>,
    /// A file or folder the row opens.
    pub path: Option<String>,
    /// An emoji, a glyph (`glyph:name`) or an image file next to the script.
    pub icon: Option<String>,
    /// More words the row is found by.
    pub keywords: Vec<String>,
    /// Short text at the right edge.
    pub accessory: Option<String>,
    /// Markdown shown beside the list for the selected row.
    pub detail: Option<String>,
    /// What the row can do; the first is Enter. Without any, the row opens its `url` or
    /// `path`, or copies its `arg` (else its title).
    pub actions: Vec<ScriptAction>,
}

/// An action of a row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScriptAction {
    /// The label.
    pub title: String,
    /// What it does.
    #[serde(rename = "type")]
    pub kind: ActionKind,
    /// What it acts on; the row's `arg` (else `url`, `path`, title) when missing.
    pub value: Option<String>,
    /// A shortcut such as `mod+c`.
    pub shortcut: Option<String>,
}

/// What an action does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActionKind {
    /// Copy the value.
    #[default]
    Copy,
    /// Paste the value into the application in front.
    Paste,
    /// Open the value: a web link, or a file or folder.
    Open,
    /// Show the file in the file manager.
    Reveal,
    /// Hand the value back to the script (list and dmenu scripts run again; JSON-RPC
    /// scripts get an `action` request).
    Run,
}

impl ActionKind {
    fn id(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Paste => "paste",
            Self::Open => "open",
            Self::Reveal => "reveal",
            Self::Run => "run",
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Document {
    Items(Vec<serde_json::Value>),
    List {
        #[serde(default)]
        items: Vec<serde_json::Value>,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        empty: Option<String>,
    },
}

impl ScriptList {
    /// Reads what a script printed. Rows that are not items (no title) are skipped.
    ///
    /// # Errors
    ///
    /// A message for the user when the text is not a JSON item list.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("The script printed nothing; it should print a JSON item list".into());
        }
        let document: Document = serde_json::from_str(text)
            .map_err(|error| format!("The script's output is not a JSON item list: {error}"))?;
        let (values, placeholder, empty) = match document {
            Document::Items(items) => (items, None, None),
            Document::List {
                items,
                placeholder,
                empty,
            } => (items, placeholder, empty),
        };
        Ok(Self {
            items: Self::items(values),
            placeholder,
            empty,
        })
    }

    /// Reads the items of a JSON value: an array, or an object with `items`.
    pub fn from_value(value: serde_json::Value) -> Self {
        match value {
            serde_json::Value::Array(items) => Self {
                items: Self::items(items),
                ..Self::default()
            },
            serde_json::Value::Object(mut object) => {
                let text = |object: &mut serde_json::Map<String, serde_json::Value>, key: &str| {
                    object
                        .remove(key)
                        .and_then(|value| value.as_str().map(ToOwned::to_owned))
                };
                let placeholder = text(&mut object, "placeholder");
                let empty = text(&mut object, "empty");
                let items = match object.remove("items") {
                    Some(serde_json::Value::Array(items)) => Self::items(items),
                    _ => Vec::new(),
                };
                Self {
                    items,
                    placeholder,
                    empty,
                }
            }
            _ => Self::default(),
        }
    }

    fn items(values: Vec<serde_json::Value>) -> Vec<ScriptItem> {
        values
            .into_iter()
            .filter_map(|value| match value {
                // A plain string is a row with that title, as dmenu lines are.
                serde_json::Value::String(title) => Some(ScriptItem {
                    title,
                    ..ScriptItem::default()
                }),
                value => serde_json::from_value::<ScriptItem>(value).ok(),
            })
            .filter(|item| !item.title.trim().is_empty())
            .take(MAX_ITEMS)
            .collect()
    }

    /// The list view of these items. `folder` resolves image icons; `filtering`: Spellbar
    /// filters as the user types (else the script does); `run_first`: see
    /// [`ScriptItem::actions`].
    pub fn view(&self, folder: &Path, options: ViewOptions<'_>) -> ListView {
        let ViewOptions {
            filtering,
            loading,
            failure,
            run_first,
        } = options;
        let items: Vec<ListItem> = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| item.row(index, folder, run_first))
            .collect();
        let show_detail = self.items.iter().any(|item| item.detail.is_some());
        let empty = match failure {
            Some(message) => EmptyView {
                title: "The Script Failed".into(),
                description: Some(message.to_owned()),
                icon: Icon::Glyph {
                    name: "warning".into(),
                },
            },
            None => EmptyView {
                title: self.empty.clone().unwrap_or_else(|| "No Results".into()),
                description: None,
                icon: Icon::Glyph {
                    name: "list".into(),
                },
            },
        };
        ListView {
            search: SearchBar {
                placeholder: self.placeholder.clone(),
                filtering,
                dropdown: None,
            },
            sections: vec![ListSection { title: None, items }],
            empty: Some(empty),
            show_detail,
            loading,
            ..ListView::default()
        }
    }

    /// The item a row ID names.
    pub fn get(&self, row_id: &str) -> Option<&ScriptItem> {
        self.items
            .iter()
            .enumerate()
            .find(|(index, item)| item.row_id(*index) == row_id)
            .map(|(_, item)| item)
    }
}

impl ScriptItem {
    /// The ID of its row.
    fn row_id(&self, index: usize) -> String {
        self.id
            .clone()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| format!("#{index}"))
    }

    /// The value its actions act on by default.
    pub fn value(&self) -> String {
        self.arg
            .clone()
            .or_else(|| self.url.clone())
            .or_else(|| self.path.clone())
            .unwrap_or_else(|| self.title.clone())
    }

    /// Its actions: those it declares, else the default ones. Action IDs are their position
    /// with their kind, such as `0:open`. `run_first`: without actions of its own, Enter
    /// hands the row back to the script (JSON-RPC scripts).
    pub fn actions(&self, run_first: bool) -> Vec<ScriptAction> {
        if !self.actions.is_empty() {
            return self.actions.clone();
        }
        let mut actions = Vec::new();
        if run_first {
            actions.push(ScriptAction {
                title: "Choose".into(),
                kind: ActionKind::Run,
                value: None,
                shortcut: None,
            });
        }
        if let Some(url) = &self.url {
            actions.push(ScriptAction {
                title: "Open Link".into(),
                kind: ActionKind::Open,
                value: Some(url.clone()),
                shortcut: None,
            });
        } else if let Some(path) = &self.path {
            actions.push(ScriptAction {
                title: "Open".into(),
                kind: ActionKind::Open,
                value: Some(path.clone()),
                shortcut: None,
            });
            actions.push(ScriptAction {
                title: crate::files::reveal_title().into(),
                kind: ActionKind::Reveal,
                value: Some(path.clone()),
                shortcut: Some("mod+shift+f".into()),
            });
        }
        actions.push(ScriptAction {
            title: "Copy".into(),
            kind: ActionKind::Copy,
            value: None,
            shortcut: (!actions.is_empty()).then(|| "mod+c".into()),
        });
        actions.push(ScriptAction {
            title: "Paste".into(),
            kind: ActionKind::Paste,
            value: None,
            shortcut: Some("mod+shift+Enter".into()),
        });
        actions
    }

    /// The action an action ID names.
    pub fn action(&self, action_id: &str, run_first: bool) -> Option<ScriptAction> {
        let (index, _) = action_id.split_once(':')?;
        self.actions(run_first).into_iter().nth(index.parse().ok()?)
    }

    fn row(&self, index: usize, folder: &Path, run_first: bool) -> ListItem {
        let mut row =
            ListItem::new(self.row_id(index), self.title.clone()).with_icon(self.icon(folder));
        row.subtitle.clone_from(&self.subtitle);
        row.keywords.clone_from(&self.keywords);
        if let Some(text) = &self.accessory {
            row = row.with_accessory(Accessory::Text { text: text.clone() });
        }
        if let Some(markdown) = &self.detail {
            row.detail = Some(ItemDetail {
                markdown: Some(markdown.clone()),
                metadata: Vec::new(),
            });
        }
        for (position, action) in self.actions(run_first).into_iter().enumerate() {
            let title = if action.title.trim().is_empty() {
                default_title(action.kind).to_owned()
            } else {
                action.title.clone()
            };
            let mut spec = ActionSpec::new(format!("{position}:{}", action.kind.id()), title);
            if position == 0 {
                spec = spec.with_shortcut("Enter");
            } else if let Some(shortcut) = &action.shortcut {
                spec = spec.with_shortcut(shortcut.clone());
            }
            row = row.with_action(spec);
        }
        row
    }

    fn icon(&self, folder: &Path) -> Icon {
        let Some(text) = self
            .icon
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        else {
            return if let Some(url) = &self.url {
                Icon::Url { url: url.clone() }
            } else if let Some(path) = &self.path {
                Icon::File {
                    path: super::super::library::resolve(path, folder)
                        .to_string_lossy()
                        .into_owned(),
                }
            } else {
                Icon::Glyph {
                    name: "text-lines".into(),
                }
            };
        };
        let mut problems = Vec::new();
        match super::super::header::icon_spec(text, &mut problems) {
            Some(super::super::IconSpec::Emoji(emoji)) => Icon::Emoji { emoji },
            Some(super::super::IconSpec::Glyph(name)) => Icon::Glyph { name },
            Some(super::super::IconSpec::Image(path)) => Icon::Image {
                path: super::super::library::resolve(&path, folder)
                    .to_string_lossy()
                    .into_owned(),
            },
            None => Icon::Glyph {
                name: "text-lines".into(),
            },
        }
    }
}

fn default_title(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::Copy => "Copy",
        ActionKind::Paste => "Paste",
        ActionKind::Open => "Open",
        ActionKind::Reveal => "Show in File Manager",
        ActionKind::Run => "Run",
    }
}
