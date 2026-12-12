//! Views from plugins: the plain JSON a command returns, checked and turned into the view
//! protocol's List, and the controller that keeps it on the bar.
//!
//! Until the `@glinto/api` components exist, a view command returns an object like this:
//!
//! ```js
//! {
//!   type: "list",
//!   searchBarPlaceholder: "Search greetings",
//!   showDetail: false,
//!   emptyView: { title: "Nothing here", description: "…", icon: "👋" },
//!   items: [                     // or sections: [{ title: "Greetings", items: [...] }]
//!     {
//!       id: "en",                // optional, unique in the view
//!       title: "Hello",
//!       subtitle: "English",
//!       icon: "👋",              // an emoji, an image in the plugin ("assets/x.png"),
//!                                // or { glyph: "globe" } / { color: "#ff0000" }
//!       keywords: ["hi"],
//!       accessories: [{ text: "en" }, { tag: "Common" }],
//!       detail: { markdown: "# Hello" },
//!       actions: [
//!         { title: "Say It", shortcut: "mod+s", onAction: () => showHud("Hello") },
//!         { type: "copy", title: "Copy", content: "Hello" },
//!         { type: "open", title: "Open Wiki", url: "https://example.com/hello" },
//!       ],
//!     },
//!   ],
//! }
//! ```
//!
//! Anything else is an error that names its place, such as `items[2].actions[0].title`, so a
//! plugin can never put markup or unknown content into the bar.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Component, Path};

use glinto_core::protocol::{
    EmptyView, ItemDetail, ListItem, ListSection, ListView, Metadata, SearchBar,
};
use glinto_core::{Accessory, ActionSpec, Icon};
use serde_json::{Map, Value};

/// The most rows of one view.
pub const MAX_ROWS: usize = 2000;
/// The most actions of one row.
const MAX_ACTIONS: usize = 20;
/// The most sections of one view.
const MAX_SECTIONS: usize = 100;
/// The longest single-line text.
const MAX_TEXT: usize = 1000;
/// The longest Markdown.
const MAX_MARKDOWN: usize = 100_000;

/// What an action of a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowAction {
    /// Runs the plugin's handler with this number.
    Handler(u64),
    /// Copies text; needs no capability because the user picked it.
    Copy(String),
    /// Opens a web or mail link in the default browser.
    Open(String),
}

/// A checked plugin list: the protocol view and what each action does, by row and action ID.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginList {
    /// The list as the bar shows it.
    pub view: ListView,
    /// The actions, by `(row ID, action ID)`.
    pub actions: HashMap<(String, String), RowAction>,
}

/// A problem in a plugin's view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewError {
    /// Where, such as `items[2].title`.
    pub path: String,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

type Result<T> = std::result::Result<T, ViewError>;

fn error<T>(path: &str, message: impl Into<String>) -> Result<T> {
    Err(ViewError {
        path: path.to_owned(),
        message: message.into(),
    })
}

/// One JSON object being read, with its path for messages.
struct Fields<'a> {
    map: &'a Map<String, Value>,
    path: String,
    known: &'static [&'static str],
}

impl<'a> Fields<'a> {
    fn new(value: &'a Value, path: String, known: &'static [&'static str]) -> Result<Self> {
        let Some(map) = value.as_object() else {
            return error(&path, "must be an object");
        };
        if let Some(unknown) = map.keys().find(|key| !known.contains(&key.as_str())) {
            return error(
                &self_path(&path, unknown),
                format!("unknown property; expected one of {}", known.join(", ")),
            );
        }
        Ok(Self { map, path, known })
    }

    fn at(&self, key: &str) -> String {
        debug_assert!(self.known.contains(&key));
        self_path(&self.path, key)
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.map.get(key).filter(|value| !value.is_null())
    }

    fn text(&self, key: &str, max: usize) -> Result<Option<String>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::String(text)) if text.chars().count() <= max => Ok(Some(text.clone())),
            Some(Value::String(_)) => {
                error(&self.at(key), format!("is longer than {max} characters"))
            }
            Some(_) => error(&self.at(key), "must be a string"),
        }
    }

    fn required_text(&self, key: &str, max: usize) -> Result<String> {
        match self.text(key, max)? {
            Some(text) if !text.trim().is_empty() => Ok(text),
            _ => error(&self.at(key), "must be a non-empty string"),
        }
    }

    fn flag(&self, key: &str) -> Result<bool> {
        match self.get(key) {
            None => Ok(false),
            Some(Value::Bool(flag)) => Ok(*flag),
            Some(_) => error(&self.at(key), "must be true or false"),
        }
    }

    fn list(&self, key: &str) -> Result<&'a [Value]> {
        match self.get(key) {
            None => Ok(&[]),
            Some(Value::Array(items)) => Ok(items),
            Some(_) => error(&self.at(key), "must be an array"),
        }
    }
}

fn self_path(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// Checks a plugin's list view. Image icons are resolved inside `root`, the plugin folder.
pub fn parse_list(value: &Value, root: &Path) -> Result<PluginList> {
    let fields = Fields::new(
        value,
        String::new(),
        &[
            "type",
            "searchBarPlaceholder",
            "isLoading",
            "showDetail",
            "emptyView",
            "items",
            "sections",
        ],
    )?;
    match fields.get("type") {
        Some(Value::String(kind)) if kind == "list" => {}
        Some(Value::String(kind)) => {
            return error(
                "type",
                format!("{kind:?} views are not supported yet; use \"list\""),
            );
        }
        _ => return error("type", "must be \"list\""),
    }
    if fields.get("items").is_some() && fields.get("sections").is_some() {
        return error("sections", "use either items or sections, not both");
    }
    let mut parser = Parser {
        root,
        rows: 0,
        ids: HashSet::new(),
        actions: HashMap::new(),
    };
    let sections = if fields.get("sections").is_some() {
        let raw = fields.list("sections")?;
        if raw.len() > MAX_SECTIONS {
            return error("sections", format!("has more than {MAX_SECTIONS} sections"));
        }
        raw.iter()
            .enumerate()
            .map(|(index, section)| {
                let path = format!("sections[{index}]");
                let section = Fields::new(section, path, &["title", "items"])?;
                Ok(ListSection {
                    title: section.text("title", MAX_TEXT)?,
                    items: parser.rows(&section, &format!("s{index}"))?,
                })
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        vec![ListSection {
            title: None,
            items: parser.rows(&fields, "")?,
        }]
    };
    let empty = match fields.get("emptyView") {
        None => None,
        Some(value) => {
            let empty = Fields::new(value, "emptyView".into(), &["title", "description", "icon"])?;
            Some(EmptyView {
                title: empty.required_text("title", MAX_TEXT)?,
                description: empty.text("description", MAX_TEXT)?,
                icon: parser.icon(empty.get("icon"), &empty.at("icon"))?,
            })
        }
    };
    Ok(PluginList {
        view: ListView {
            search: SearchBar {
                placeholder: fields.text("searchBarPlaceholder", MAX_TEXT)?,
                filtering: true,
                dropdown: None,
            },
            sections,
            empty,
            show_detail: fields.flag("showDetail")?,
            loading: fields.flag("isLoading")?,
            selected: None,
        },
        actions: parser.actions,
    })
}

struct Parser<'a> {
    root: &'a Path,
    rows: usize,
    ids: HashSet<String>,
    actions: HashMap<(String, String), RowAction>,
}

impl Parser<'_> {
    fn rows(&mut self, parent: &Fields<'_>, prefix: &str) -> Result<Vec<ListItem>> {
        let raw = parent.list("items")?;
        let base = parent.at("items");
        raw.iter()
            .enumerate()
            .map(|(index, row)| self.row(row, &format!("{base}[{index}]"), prefix, index))
            .collect()
    }

    fn row(&mut self, value: &Value, path: &str, prefix: &str, index: usize) -> Result<ListItem> {
        self.rows += 1;
        if self.rows > MAX_ROWS {
            return error(path, format!("a view has at most {MAX_ROWS} rows"));
        }
        let row = Fields::new(
            value,
            path.to_owned(),
            &[
                "id",
                "title",
                "subtitle",
                "icon",
                "keywords",
                "accessories",
                "detail",
                "actions",
            ],
        )?;
        let id = match row.text("id", 200)? {
            Some(id) => id,
            None if prefix.is_empty() => index.to_string(),
            None => format!("{prefix}-{index}"),
        };
        if !self.ids.insert(id.clone()) {
            return error(
                &row.at("id"),
                format!("another row already has the ID {id:?}"),
            );
        }
        let mut item = ListItem::new(id.clone(), row.required_text("title", MAX_TEXT)?);
        item.subtitle = row.text("subtitle", MAX_TEXT)?;
        item.icon = self.icon(row.get("icon"), &row.at("icon"))?;
        for (index, keyword) in row.list("keywords")?.iter().enumerate() {
            match keyword.as_str() {
                Some(keyword) if keyword.len() <= 100 => item.keywords.push(keyword.to_owned()),
                _ => {
                    return error(
                        &format!("{}[{index}]", row.at("keywords")),
                        "must be a short string",
                    );
                }
            }
        }
        for (index, accessory) in row.list("accessories")?.iter().enumerate() {
            let at = format!("{}[{index}]", row.at("accessories"));
            let accessory = Fields::new(accessory, at.clone(), &["text", "tag"])?;
            item.accessories.push(
                match (accessory.text("text", 200)?, accessory.text("tag", 200)?) {
                    (Some(text), None) => Accessory::Text { text },
                    (None, Some(text)) => Accessory::Tag { text },
                    _ => return error(&at, "must have either text or tag"),
                },
            );
        }
        if let Some(detail) = row.get("detail") {
            let detail = Fields::new(detail, row.at("detail"), &["markdown", "metadata"])?;
            let mut metadata = Vec::new();
            for (index, entry) in detail.list("metadata")?.iter().enumerate() {
                let entry = Fields::new(
                    entry,
                    format!("{}[{index}]", detail.at("metadata")),
                    &["title", "text"],
                )?;
                metadata.push(Metadata::Label {
                    title: entry.required_text("title", MAX_TEXT)?,
                    text: entry.text("text", MAX_TEXT)?.unwrap_or_default(),
                });
            }
            item.detail = Some(ItemDetail {
                markdown: detail.text("markdown", MAX_MARKDOWN)?,
                metadata,
            });
        }
        let actions = row.list("actions")?;
        if actions.len() > MAX_ACTIONS {
            return error(
                &row.at("actions"),
                format!("a row has at most {MAX_ACTIONS} actions"),
            );
        }
        for (index, action) in actions.iter().enumerate() {
            let at = format!("{}[{index}]", row.at("actions"));
            let (spec, target) = action_of(action, &at, index)?;
            self.actions.insert((id.clone(), spec.id.clone()), target);
            item.actions.push(spec);
        }
        Ok(item)
    }

    fn icon(&self, value: Option<&Value>, path: &str) -> Result<Icon> {
        let Some(value) = value else {
            return Ok(Icon::None);
        };
        if let Some(text) = value.as_str() {
            if is_image_path(text) {
                return self.image(text, path);
            }
            if text.chars().count() <= 8 && !text.trim().is_empty() {
                return Ok(Icon::Emoji {
                    emoji: text.to_owned(),
                });
            }
            return error(
                path,
                "must be an emoji or an image in the plugin, such as \"assets/icon.png\"",
            );
        }
        let icon = Fields::new(
            value,
            path.to_owned(),
            &["emoji", "glyph", "color", "source"],
        )?;
        if let Some(emoji) = icon.text("emoji", 16)? {
            Ok(Icon::Emoji { emoji })
        } else if let Some(name) = icon.text("glyph", 64)? {
            Ok(Icon::Glyph { name })
        } else if let Some(color) = icon.text("color", 16)? {
            let hex = color.strip_prefix('#').unwrap_or_default();
            if matches!(hex.len(), 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Ok(Icon::Color { color })
            } else {
                error(&icon.at("color"), "must be #rrggbb or #rrggbbaa")
            }
        } else if let Some(source) = icon.text("source", 500)? {
            self.image(&source, &icon.at("source"))
        } else {
            error(path, "must have emoji, glyph, color or source")
        }
    }

    /// An image inside the plugin folder; never a URL or a path outside it.
    fn image(&self, relative: &str, path: &str) -> Result<Icon> {
        let relative_path = Path::new(relative);
        let inside = relative_path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        let full = self.root.join(relative_path);
        if !inside || relative.contains(':') {
            return error(
                path,
                format!("{relative:?} must be a path inside the plugin folder"),
            );
        }
        if !full.is_file() {
            return error(path, format!("{relative} does not exist in the plugin"));
        }
        Ok(Icon::Image {
            path: full.to_string_lossy().into_owned(),
        })
    }
}

/// Lowercase `.png` or `.svg`, like icons in the manifest.
#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "plugin icons use lowercase extensions only, as in the manifest"
)]
fn is_image_path(text: &str) -> bool {
    text.ends_with(".png") || text.ends_with(".svg")
}

fn action_of(value: &Value, path: &str, index: usize) -> Result<(ActionSpec, RowAction)> {
    let action = Fields::new(
        value,
        path.to_owned(),
        &[
            "type", "title", "shortcut", "style", "onAction", "content", "url",
        ],
    )?;
    let kind = action.text("type", 20)?;
    if let Some(other) = kind
        .as_deref()
        .filter(|kind| !matches!(*kind, "copy" | "open"))
    {
        return error(
            &action.at("type"),
            format!("{other:?} is not an action type; use \"copy\" or \"open\", or give onAction"),
        );
    }
    let default_title = match kind.as_deref() {
        Some("copy") => "Copy to Clipboard",
        Some("open") => "Open in Browser",
        _ => "",
    };
    let title = match action.text("title", 200)? {
        Some(title) if !title.trim().is_empty() => title,
        _ if !default_title.is_empty() => default_title.to_owned(),
        _ => return error(&action.at("title"), "must be a non-empty string"),
    };
    let mut spec = ActionSpec::new(index.to_string(), title);
    if let Some(shortcut) = action.text("shortcut", 40)? {
        let valid = !shortcut.is_empty()
            && shortcut.split('+').all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".,;'/[]-=`\\".contains(c))
            });
        if !valid {
            return error(
                &action.at("shortcut"),
                "must be a shortcut such as \"mod+shift+c\"",
            );
        }
        spec = spec.with_shortcut(shortcut);
    }
    match action.text("style", 20)?.as_deref() {
        None | Some("regular") => {}
        Some("destructive") => spec = spec.destructive(),
        Some(_) => {
            return error(
                &action.at("style"),
                "must be \"regular\" or \"destructive\"",
            );
        }
    }
    let target = match kind.as_deref() {
        Some("copy") => RowAction::Copy(action.text("content", MAX_MARKDOWN)?.ok_or_else(
            || ViewError {
                path: action.at("content"),
                message: "must be the text to copy".into(),
            },
        )?),
        Some("open") => {
            let url = action.required_text("url", 4000)?;
            let lower = url.to_ascii_lowercase();
            if !(lower.starts_with("https://")
                || lower.starts_with("http://")
                || lower.starts_with("mailto:"))
            {
                return error(&action.at("url"), "must be an http, https or mailto link");
            }
            RowAction::Open(url)
        }
        // Other types were refused above.
        _ => match action.get("onAction") {
            Some(Value::Number(number)) if number.as_u64().is_some() => {
                RowAction::Handler(number.as_u64().unwrap_or_default())
            }
            _ => return error(&action.at("onAction"), "must be a function"),
        },
    };
    Ok((spec, target))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(value: &Value) -> Result<PluginList> {
        parse_list(value, Path::new("/nonexistent/plugin"))
    }

    #[test]
    fn a_full_list() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("assets")).expect("mkdir");
        std::fs::write(dir.path().join("assets/flag.png"), b"png").expect("write");
        let list = parse_list(
            &json!({
                "type": "list",
                "searchBarPlaceholder": "Search greetings",
                "sections": [
                    {
                        "title": "Greetings",
                        "items": [
                            {
                                "id": "en",
                                "title": "Hello",
                                "subtitle": "English",
                                "icon": "👋",
                                "keywords": ["hi"],
                                "accessories": [{ "text": "en" }, { "tag": "Common" }],
                                "detail": { "markdown": "# Hello", "metadata": [{ "title": "Language", "text": "English" }] },
                                "actions": [
                                    { "title": "Say It", "shortcut": "mod+s", "onAction": 4 },
                                    { "type": "copy", "content": "Hello" },
                                    { "type": "open", "title": "Wiki", "url": "https://example.com", "style": "destructive" }
                                ]
                            },
                            { "title": "Bonjour", "icon": "assets/flag.png" },
                        ]
                    },
                    { "items": [{ "title": "Hola", "icon": { "glyph": "globe" } }] }
                ]
            }),
            dir.path(),
        )
        .expect("valid");
        let view = &list.view;
        assert_eq!(view.search.placeholder.as_deref(), Some("Search greetings"));
        assert!(view.search.filtering);
        assert_eq!(view.sections.len(), 2);
        let hello = &view.sections[0].items[0];
        assert_eq!(hello.id, "en");
        assert_eq!(
            hello.icon,
            Icon::Emoji {
                emoji: "👋".into()
            }
        );
        assert_eq!(hello.actions.len(), 3);
        assert_eq!(hello.actions[0].shortcut.as_deref(), Some("mod+s"));
        assert_eq!(hello.actions[1].title, "Copy to Clipboard");
        assert_eq!(view.sections[0].items[1].id, "s0-1");
        assert!(
            matches!(&view.sections[0].items[1].icon, Icon::Image { path } if path.ends_with("flag.png"))
        );
        assert_eq!(view.sections[1].items[0].id, "s1-0");
        assert_eq!(
            list.actions.get(&("en".into(), "0".into())),
            Some(&RowAction::Handler(4))
        );
        assert_eq!(
            list.actions.get(&("en".into(), "1".into())),
            Some(&RowAction::Copy("Hello".into()))
        );
        assert_eq!(
            list.actions.get(&("en".into(), "2".into())),
            Some(&RowAction::Open("https://example.com".into()))
        );
    }

    #[test]
    fn problems_name_their_place() {
        let cases = [
            (json!([]), "must be an object"),
            (
                json!({ "type": "grid" }),
                "type: \"grid\" views are not supported yet; use \"list\"",
            ),
            (
                json!({ "type": "list", "html": "<b>" }),
                "html: unknown property; expected one of type, searchBarPlaceholder, isLoading, showDetail, emptyView, items, sections",
            ),
            (
                json!({ "type": "list", "items": [{ "title": 3 }] }),
                "items[0].title: must be a string",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "" }] }),
                "items[0].title: must be a non-empty string",
            ),
            (
                json!({ "type": "list", "items": [{ "id": "a", "title": "x" }, { "id": "a", "title": "y" }] }),
                "items[1].id: another row already has the ID \"a\"",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "x", "icon": "../../etc/x.png" }] }),
                "items[0].icon: \"../../etc/x.png\" must be a path inside the plugin folder",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "x", "icon": "missing.png" }] }),
                "items[0].icon: missing.png does not exist in the plugin",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "x", "icon": { "url": "https://x" } }] }),
                "items[0].icon.url: unknown property; expected one of emoji, glyph, color, source",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "x", "actions": [{ "title": "Go" }] }] }),
                "items[0].actions[0].onAction: must be a function",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "x", "actions": [{ "type": "open", "url": "file:///etc/passwd" }] }] }),
                "items[0].actions[0].url: must be an http, https or mailto link",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "x", "actions": [{ "type": "run" }] }] }),
                "items[0].actions[0].type: \"run\" is not an action type; use \"copy\" or \"open\", or give onAction",
            ),
            (
                json!({ "type": "list", "items": [{ "title": "x", "actions": [{ "title": "Go", "onAction": 1, "shortcut": "ctrl+<script>" }] }] }),
                "items[0].actions[0].shortcut: must be a shortcut such as \"mod+shift+c\"",
            ),
            (
                json!({ "type": "list", "items": [], "sections": [] }),
                "sections: use either items or sections, not both",
            ),
            (
                json!({ "type": "list", "sections": [{ "items": [{ "title": "x", "accessories": [{}] }] }] }),
                "sections[0].items[0].accessories[0]: must have either text or tag",
            ),
        ];
        for (value, expected) in cases {
            let error = parse(&value).expect_err(expected);
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn too_many_rows() {
        let items: Vec<Value> = (0..=MAX_ROWS)
            .map(|index| json!({ "title": index.to_string() }))
            .collect();
        let error = parse(&json!({ "type": "list", "items": items })).expect_err("too many");
        assert_eq!(
            error.to_string(),
            format!("items[{MAX_ROWS}]: a view has at most {MAX_ROWS} rows")
        );
    }
}
