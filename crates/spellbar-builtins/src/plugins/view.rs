//! Views from plugins: the element tree the `@spellbar/api` renderer serialises, checked and
//! turned into the view protocol's List, Grid, Detail and Form, the same views built-in
//! commands show.
//!
//! A node is `{ "type": "list-item", "props": { … }, "children": [ … ] }`. Function props
//! arrive as handler numbers. Element props of components (`actions`, `detail`, `metadata`,
//! `searchBarAccessory`) arrive as `slot` children named after the prop:
//!
//! ```json
//! { "type": "list", "props": { "filtering": true }, "children": [
//!   { "type": "list-section", "props": { "title": "Greetings" }, "children": [
//!     { "type": "list-item", "props": { "id": "en", "title": "Hello", "icon": "👋" }, "children": [
//!       { "type": "slot", "props": { "name": "actions" }, "children": [
//!         { "type": "action-panel", "props": {}, "children": [
//!           { "type": "action", "props": { "kind": "custom", "title": "Say It", "onAction": 4 }, "children": [] }
//!         ] }
//!       ] }
//!     ] }
//!   ] }
//! ] }
//! ```
//!
//! Unknown element types, wrong value types, too much content and anything that could reach
//! outside the plugin (icons outside its folder, links other than web and mail) are errors
//! that name the place, such as `list > list-section[0] > list-item[2].title`. Props the app
//! does not know are ignored, so a newer SDK can add some.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Component, Path};

use serde_json::{Map, Value};
use spellbar_core::protocol::{
    Checkbox, DateKind, DatePicker, DetailView, Dropdown, DropdownSection, EmptyView, FilePicker,
    FormField, FormView, GridContent, GridItem, GridSection, GridView, ItemDetail, ListItem,
    ListSection, ListView, Metadata, Pagination, SearchBar, SearchDropdown, TagPicker, TextArea,
    TextField,
};
use spellbar_core::{Accessory, ActionSpec, DropdownOption, Icon, View};

/// The most rows (or tiles) of one view.
pub const MAX_ROWS: usize = 2000;
/// The most actions of one row or view.
const MAX_ACTIONS: usize = 30;
/// The most sections of one view.
const MAX_SECTIONS: usize = 100;
/// The most fields of a form, entries of a metadata panel or menu items.
const MAX_ENTRIES: usize = 200;
/// The longest single-line text.
pub(super) const MAX_TEXT: usize = 1000;
/// The longest Markdown.
pub(super) const MAX_MARKDOWN: usize = 100_000;
/// The deepest tree.
const MAX_DEPTH: usize = 32;

/// What an action of a row or view does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowAction {
    /// Runs the plugin's handler with this number.
    Handler(u64),
    /// Copies text; needs no capability because the user picked it.
    Copy(String),
    /// Pastes text into the app the user worked in.
    Paste(String),
    /// Opens a web or mail link in the default browser.
    OpenUrl(String),
    /// Opens a link, file or folder; files need the `fs.read` capability.
    Open(String),
    /// Shows a file or folder in the file manager; needs the `fs.read` capability.
    Reveal(String),
}

/// Handlers of a view that are not actions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Callbacks {
    /// `onSearchTextChange` of a list or grid.
    pub search_text: Option<u64>,
    /// `onSelectionChange` of a list or grid.
    pub selection: Option<u64>,
    /// `onChange` of the search bar dropdown.
    pub dropdown: Option<u64>,
    /// `onLoadMore` of a list or grid that loads in pages.
    pub load_more: Option<u64>,
}

/// A checked plugin view: the protocol view, its title and what each action does.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginView {
    /// The view as the bar shows it.
    pub view: View,
    /// `navigationTitle`, if the plugin gave one.
    pub title: Option<String>,
    /// The actions, by `(row ID, action ID)`; the row ID is empty for a detail or form view.
    pub actions: HashMap<(String, String), RowAction>,
    /// Handlers that are not actions.
    pub callbacks: Callbacks,
}

/// A problem in a plugin's view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewError {
    /// Where, such as `list > list-item[2].title`.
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

/// One element of the tree, with its place for messages.
pub(super) struct Node<'a> {
    pub(super) kind: &'a str,
    pub(super) props: &'a Map<String, Value>,
    children: &'a [Value],
    pub(super) path: String,
    depth: usize,
}

static EMPTY: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);

impl<'a> Node<'a> {
    pub(super) fn root(value: &'a Value) -> Result<Self> {
        Self::new(value, "", 0)
    }

    fn new(value: &'a Value, parent: &str, depth: usize) -> Result<Self> {
        if depth > MAX_DEPTH {
            return error(parent, format!("is nested deeper than {MAX_DEPTH} levels"));
        }
        let Some(object) = value.as_object() else {
            return error(parent, "must be an element");
        };
        let Some(kind) = object.get("type").and_then(Value::as_str) else {
            return error(parent, "must be an element with a type");
        };
        let props = match object.get("props") {
            None | Some(Value::Null) => &*EMPTY,
            Some(Value::Object(props)) => props,
            Some(_) => return error(parent, "props must be an object"),
        };
        let children = match object.get("children") {
            None | Some(Value::Null) => &[][..],
            Some(Value::Array(children)) => children.as_slice(),
            Some(_) => return error(parent, "children must be an array"),
        };
        Ok(Self {
            kind,
            props,
            children,
            path: if parent.is_empty() {
                kind.to_owned()
            } else {
                parent.to_owned()
            },
            depth,
        })
    }

    /// The children, each with its place, `slot`s left out.
    pub(super) fn children(&self) -> Result<Vec<Node<'a>>> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut out = Vec::new();
        for child in self.children {
            let kind = child
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("element");
            let index = counts.entry(kind).or_default();
            let path = format!("{} > {kind}[{index}]", self.path);
            *index += 1;
            let node = Self::new(child, &path, self.depth + 1)?;
            if node.kind != "slot" && node.kind != "#text" {
                out.push(node);
            }
        }
        Ok(out)
    }

    /// The children of the slot named `name`.
    pub(super) fn slot(&self, name: &str) -> Result<Vec<Node<'a>>> {
        for child in self.children {
            let node = Self::new(child, &format!("{} > {name}", self.path), self.depth + 1)?;
            if node.kind == "slot" && node.props.get("name").and_then(Value::as_str) == Some(name) {
                return node.children();
            }
        }
        Ok(Vec::new())
    }

    pub(super) fn at(&self, key: &str) -> String {
        format!("{}.{key}", self.path)
    }

    pub(super) fn get(&self, key: &str) -> Option<&'a Value> {
        self.props.get(key).filter(|value| !value.is_null())
    }

    pub(super) fn text(&self, key: &str, max: usize) -> Result<Option<String>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::String(text)) if text.chars().count() <= max => Ok(Some(text.clone())),
            Some(Value::String(_)) => {
                error(&self.at(key), format!("is longer than {max} characters"))
            }
            Some(Value::Number(number)) => Ok(Some(number.to_string())),
            Some(_) => error(&self.at(key), "must be a string"),
        }
    }

    pub(super) fn required_text(&self, key: &str, max: usize) -> Result<String> {
        match self.text(key, max)? {
            Some(text) if !text.trim().is_empty() => Ok(text),
            _ => error(&self.at(key), "must be a non-empty string"),
        }
    }

    pub(super) fn flag(&self, key: &str) -> Result<bool> {
        match self.get(key) {
            None => Ok(false),
            Some(Value::Bool(flag)) => Ok(*flag),
            Some(_) => error(&self.at(key), "must be true or false"),
        }
    }

    pub(super) fn handler(&self, key: &str) -> Result<Option<u64>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Number(number)) if number.as_u64().is_some() => Ok(number.as_u64()),
            Some(_) => error(&self.at(key), "must be a function"),
        }
    }

    pub(super) fn strings(&self, key: &str, max: usize) -> Result<Vec<String>> {
        match self.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .enumerate()
                .map(|(index, item)| match item.as_str() {
                    Some(text) if text.chars().count() <= max => Ok(text.to_owned()),
                    _ => error(
                        &format!("{}[{index}]", self.at(key)),
                        "must be a short string",
                    ),
                })
                .collect(),
            Some(_) => error(&self.at(key), "must be an array"),
        }
    }

    pub(super) fn expect(&self, kinds: &[&str]) -> Result<()> {
        if kinds.contains(&self.kind) {
            Ok(())
        } else {
            error(
                &self.path,
                format!("is not allowed here; expected {}", kinds.join(", ")),
            )
        }
    }
}

/// Checks a plugin's view tree. Image icons are resolved inside `root`, the plugin folder.
pub fn parse_view(value: &Value, root: &Path) -> Result<PluginView> {
    let node = Node::root(value)?;
    let mut parser = Parser {
        root,
        rows: 0,
        ids: HashSet::new(),
        actions: HashMap::new(),
        next_row: 0,
    };
    let title = node.text("navigationTitle", MAX_TEXT)?;
    let (view, callbacks) = match node.kind {
        "list" => parser.list(&node)?,
        "grid" => parser.grid(&node)?,
        "detail" => (parser.detail(&node)?, Callbacks::default()),
        "form" => (parser.form(&node)?, Callbacks::default()),
        other => {
            return error(
                other,
                "a view command must render a List, Grid, Detail or Form",
            );
        }
    };
    Ok(PluginView {
        view,
        title,
        actions: parser.actions,
        callbacks,
    })
}

struct Parser<'a> {
    root: &'a Path,
    rows: usize,
    ids: HashSet<String>,
    actions: HashMap<(String, String), RowAction>,
    next_row: usize,
}

impl Parser<'_> {
    fn search_bar(node: &Node<'_>) -> Result<(SearchBar, Option<u64>)> {
        let mut dropdown = None;
        let mut on_change = None;
        if let Some(accessory) = node.slot("searchBarAccessory")?.first() {
            accessory.expect(&["search-dropdown"])?;
            let options = dropdown_options(accessory)?
                .into_iter()
                .flat_map(|section| section.options)
                .collect::<Vec<_>>();
            let value = accessory
                .text("value", MAX_TEXT)?
                .or(accessory.text("defaultValue", MAX_TEXT)?)
                .filter(|value| options.iter().any(|option| &option.value == value))
                .or_else(|| options.first().map(|option| option.value.clone()))
                .unwrap_or_default();
            on_change = accessory.handler("onChange")?;
            dropdown = Some(SearchDropdown {
                tooltip: accessory.required_text("tooltip", MAX_TEXT)?,
                options,
                value,
            });
        }
        Ok((
            SearchBar {
                placeholder: node.text("searchBarPlaceholder", MAX_TEXT)?,
                filtering: match node.get("filtering") {
                    None => node.get("onSearchTextChange").is_none(),
                    Some(_) => node.flag("filtering")?,
                },
                dropdown,
            },
            on_change,
        ))
    }

    fn list(&mut self, node: &Node<'_>) -> Result<(View, Callbacks)> {
        let (search, dropdown) = Self::search_bar(node)?;
        let mut sections: Vec<ListSection> = Vec::new();
        let mut empty = None;
        for child in node.children()? {
            match child.kind {
                "list-section" => {
                    let mut section = ListSection {
                        title: child.text("title", MAX_TEXT)?,
                        items: Vec::new(),
                    };
                    for row in child.children()? {
                        row.expect(&["list-item"])?;
                        section.items.push(self.list_item(&row)?);
                    }
                    sections.push(section);
                }
                "list-item" => {
                    let item = self.list_item(&child)?;
                    match sections.last_mut() {
                        Some(section) if section.title.is_none() => section.items.push(item),
                        _ => sections.push(ListSection {
                            title: None,
                            items: vec![item],
                        }),
                    }
                }
                "empty-view" => empty = Some(self.empty_view(&child)?),
                _ => child.expect(&["list-section", "list-item", "empty-view"])?,
            }
            if sections.len() > MAX_SECTIONS {
                return error(
                    &child.path,
                    format!("a view has at most {MAX_SECTIONS} sections"),
                );
            }
        }
        let selected = node.text("selectedItemId", MAX_TEXT)?;
        let (pagination, load_more) = pagination(node)?;
        Ok((
            ListView {
                search,
                sections,
                empty,
                show_detail: node.flag("isShowingDetail")?,
                loading: node.flag("isLoading")?,
                selected,
                pagination,
            }
            .into(),
            Callbacks {
                search_text: node.handler("onSearchTextChange")?,
                selection: node.handler("onSelectionChange")?,
                dropdown,
                load_more,
            },
        ))
    }

    fn row_id(&mut self, node: &Node<'_>) -> Result<String> {
        self.rows += 1;
        if self.rows > MAX_ROWS {
            return error(&node.path, format!("a view has at most {MAX_ROWS} rows"));
        }
        let id = if let Some(id) = node.text("id", 200)? {
            id
        } else {
            self.next_row += 1;
            format!("row-{}", self.next_row)
        };
        if !self.ids.insert(id.clone()) {
            return error(
                &node.at("id"),
                format!("another row already has the ID {id:?}"),
            );
        }
        Ok(id)
    }

    fn list_item(&mut self, node: &Node<'_>) -> Result<ListItem> {
        let id = self.row_id(node)?;
        let mut item = ListItem::new(id.clone(), node.required_text("title", MAX_TEXT)?);
        item.subtitle = node.text("subtitle", MAX_TEXT)?;
        item.icon = self.icon(node.get("icon"), &node.at("icon"))?;
        item.keywords = node.strings("keywords", 100)?;
        if let Some(Value::Array(accessories)) = node.get("accessories") {
            for (index, accessory) in accessories.iter().enumerate() {
                let at = format!("{}[{index}]", node.at("accessories"));
                let text = |key: &str| {
                    accessory
                        .get(key)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                item.accessories.push(match (text("text"), text("tag")) {
                    (Some(text), None) if text.chars().count() <= 200 => Accessory::Text { text },
                    (None, Some(text)) if text.chars().count() <= 200 => Accessory::Tag { text },
                    _ => return error(&at, "must have either text or tag"),
                });
            }
        }
        if let Some(detail) = node.slot("detail")?.first() {
            detail.expect(&["list-item-detail"])?;
            item.detail = Some(ItemDetail {
                markdown: detail.text("markdown", MAX_MARKDOWN)?,
                metadata: metadata(detail)?,
            });
        }
        item.actions = self.actions(node, &id)?;
        Ok(item)
    }

    fn empty_view(&self, node: &Node<'_>) -> Result<EmptyView> {
        Ok(EmptyView {
            title: node
                .text("title", MAX_TEXT)?
                .unwrap_or_else(|| "No results".to_owned()),
            description: node.text("description", MAX_TEXT)?,
            icon: self.icon(node.get("icon"), &node.at("icon"))?,
        })
    }

    fn grid(&mut self, node: &Node<'_>) -> Result<(View, Callbacks)> {
        let (search, dropdown) = Self::search_bar(node)?;
        let columns = match node.get("columns") {
            None => 5,
            Some(Value::Number(number)) => match number.as_u64() {
                Some(columns @ 2..=12) => u8::try_from(columns).unwrap_or(5),
                _ => return error(&node.at("columns"), "must be a whole number from 2 to 12"),
            },
            Some(_) => return error(&node.at("columns"), "must be a number"),
        };
        let mut sections: Vec<GridSection> = Vec::new();
        let mut empty = None;
        for child in node.children()? {
            match child.kind {
                "grid-section" => {
                    let mut section = GridSection {
                        title: child.text("title", MAX_TEXT)?,
                        items: Vec::new(),
                    };
                    for tile in child.children()? {
                        tile.expect(&["grid-item"])?;
                        section.items.push(self.grid_item(&tile)?);
                    }
                    sections.push(section);
                }
                "grid-item" => {
                    let item = self.grid_item(&child)?;
                    match sections.last_mut() {
                        Some(section) if section.title.is_none() => section.items.push(item),
                        _ => sections.push(GridSection {
                            title: None,
                            items: vec![item],
                        }),
                    }
                }
                "empty-view" => empty = Some(self.empty_view(&child)?),
                _ => child.expect(&["grid-section", "grid-item", "empty-view"])?,
            }
        }
        let (pagination, load_more) = pagination(node)?;
        Ok((
            GridView {
                search,
                columns,
                sections,
                empty,
                loading: node.flag("isLoading")?,
                selected: node.text("selectedItemId", MAX_TEXT)?,
                pagination,
            }
            .into(),
            Callbacks {
                search_text: node.handler("onSearchTextChange")?,
                selection: node.handler("onSelectionChange")?,
                dropdown,
                load_more,
            },
        ))
    }

    fn grid_item(&mut self, node: &Node<'_>) -> Result<GridItem> {
        let id = self.row_id(node)?;
        let content = match node.get("content") {
            Some(Value::String(text)) if text.chars().count() <= 16 => {
                if is_image_path(text) {
                    GridContent::Icon {
                        icon: self.image(text, &node.at("content"))?,
                    }
                } else {
                    GridContent::Text { text: text.clone() }
                }
            }
            Some(Value::Object(object)) if object.contains_key("color") => {
                match self.icon(Some(&Value::Object(object.clone())), &node.at("content"))? {
                    Icon::Color { color } => GridContent::Color { color },
                    _ => return error(&node.at("content"), "must be a color"),
                }
            }
            Some(Value::Object(object)) if object.contains_key("icon") => GridContent::Icon {
                icon: self.icon(object.get("icon"), &node.at("content.icon"))?,
            },
            _ => {
                return error(
                    &node.at("content"),
                    "must be an emoji or short text, { icon } or { color }",
                );
            }
        };
        Ok(GridItem {
            content,
            title: node.required_text("title", MAX_TEXT)?,
            subtitle: node.text("subtitle", MAX_TEXT)?,
            keywords: node.strings("keywords", 100)?,
            actions: self.actions(node, &id)?,
            id,
        })
    }

    fn detail(&mut self, node: &Node<'_>) -> Result<View> {
        Ok(DetailView {
            markdown: node.text("markdown", MAX_MARKDOWN)?.unwrap_or_default(),
            metadata: metadata(node)?,
            actions: self.actions(node, "")?,
            loading: node.flag("isLoading")?,
        }
        .into())
    }

    fn form(&mut self, node: &Node<'_>) -> Result<View> {
        let mut fields = Vec::new();
        let mut ids = HashSet::new();
        for child in node.children()? {
            if fields.len() >= MAX_ENTRIES {
                return error(
                    &child.path,
                    format!("a form has at most {MAX_ENTRIES} fields"),
                );
            }
            let field = form_field(&child)?;
            if let Some(id) = field.id()
                && !ids.insert(id.to_owned())
            {
                return error(
                    &child.at("id"),
                    format!("another field already has the ID {id:?}"),
                );
            }
            fields.push(field);
        }
        Ok(FormView {
            description: node.text("description", MAX_TEXT)?,
            fields,
            actions: self.actions(node, "")?,
            loading: node.flag("isLoading")?,
        }
        .into())
    }

    /// The actions in the `actions` slot of `node`, recorded for row `row`.
    fn actions(&mut self, node: &Node<'_>, row: &str) -> Result<Vec<ActionSpec>> {
        slot_actions(node, row, &mut self.actions)
    }

    fn icon(&self, value: Option<&Value>, path: &str) -> Result<Icon> {
        parse_icon(self.root, value, path)
    }

    fn image(&self, relative: &str, path: &str) -> Result<Icon> {
        image(self.root, relative, path)
    }
}

/// The actions in the `actions` slot of `node`, recorded in `actions` for row `row`.
pub(super) fn slot_actions(
    node: &Node<'_>,
    row: &str,
    actions: &mut HashMap<(String, String), RowAction>,
) -> Result<Vec<ActionSpec>> {
    let mut found = Vec::new();
    for panel in node.slot("actions")? {
        panel.expect(&["action-panel"])?;
        for child in panel.children()? {
            match child.kind {
                "action" => found.push(child),
                "action-panel-section" => {
                    for action in child.children()? {
                        action.expect(&["action"])?;
                        found.push(action);
                    }
                }
                _ => child.expect(&["action", "action-panel-section"])?,
            }
        }
    }
    if found.len() > MAX_ACTIONS {
        return error(&node.path, format!("has more than {MAX_ACTIONS} actions"));
    }
    let mut specs = Vec::with_capacity(found.len());
    let mut targets = Vec::with_capacity(found.len());
    for (index, action) in found.iter().enumerate() {
        let (spec, target) = action_of(action, index)?;
        specs.push(spec);
        targets.push(target);
    }
    // Preset actions get the shortcut the built-in ones use, unless the plugin gave them one
    // or uses it for another action.
    let mut used: Vec<String> = specs
        .iter()
        .filter_map(|spec| spec.shortcut.clone())
        .collect();
    for (spec, target) in specs.iter_mut().zip(&targets) {
        if let Some(keys) = preset_shortcut(target)
            && spec.shortcut.is_none()
            && !used.iter().any(|used| used == keys)
        {
            spec.shortcut = Some(keys.to_owned());
            used.push(keys.to_owned());
        }
    }
    for (spec, target) in specs.iter().zip(targets) {
        actions.insert((row.to_owned(), spec.id.clone()), target);
    }
    Ok(specs)
}

/// The shortcut built-in actions of this kind use: Show in File Manager is ⌘⇧F everywhere.
fn preset_shortcut(target: &RowAction) -> Option<&'static str> {
    match target {
        RowAction::Reveal(_) => Some("mod+shift+f"),
        _ => None,
    }
}

/// An icon: an emoji, an image inside the plugin folder, `{ glyph }` or `{ color }`.
pub(super) fn parse_icon(root: &Path, value: Option<&Value>, path: &str) -> Result<Icon> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(Icon::None);
    };
    if let Some(text) = value.as_str() {
        if is_image_path(text) {
            return image(root, text, path);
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
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    if let Some(name) = text("glyph").filter(|name| name.len() <= 64) {
        Ok(Icon::Glyph {
            name: name.to_owned(),
        })
    } else if let Some(color) = text("color") {
        let hex = color.strip_prefix('#').unwrap_or_default();
        if matches!(hex.len(), 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(Icon::Color {
                color: color.to_owned(),
            })
        } else {
            error(&format!("{path}.color"), "must be #rrggbb or #rrggbbaa")
        }
    } else if let Some(source) = text("source") {
        image(root, source, &format!("{path}.source"))
    } else {
        error(
            path,
            "must be an emoji, an image path, { glyph } or { color }",
        )
    }
}

/// An image inside the plugin folder; never a URL or a path outside it.
pub(super) fn image(root: &Path, relative: &str, path: &str) -> Result<Icon> {
    let relative_path = Path::new(relative);
    let inside = relative_path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    let full = root.join(relative_path);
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

/// Lowercase `.png` or `.svg`, like icons in the manifest.
#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "plugin icons use lowercase extensions only, as in the manifest"
)]
fn is_image_path(text: &str) -> bool {
    text.ends_with(".png") || text.ends_with(".svg")
}

/// Web and mail links only.
pub(super) fn is_web_link(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

/// The metadata panel in the `metadata` slot of `node`.
fn metadata(node: &Node<'_>) -> Result<Vec<Metadata>> {
    let mut out = Vec::new();
    for panel in node.slot("metadata")? {
        panel.expect(&["metadata"])?;
        for entry in panel.children()? {
            if out.len() >= MAX_ENTRIES {
                return error(
                    &entry.path,
                    format!("a panel has at most {MAX_ENTRIES} entries"),
                );
            }
            out.push(match entry.kind {
                "metadata-label" => Metadata::Label {
                    title: entry.required_text("title", MAX_TEXT)?,
                    text: entry.text("text", MAX_TEXT)?.unwrap_or_default(),
                },
                "metadata-link" => {
                    let url = entry.required_text("url", 4000)?;
                    if !is_web_link(&url) {
                        return error(&entry.at("url"), "must be an http, https or mailto link");
                    }
                    Metadata::Link {
                        title: entry.required_text("title", MAX_TEXT)?,
                        text: entry.required_text("text", MAX_TEXT)?,
                        url,
                    }
                }
                "metadata-tag-list" => {
                    let mut tags = Vec::new();
                    for tag in entry.children()? {
                        tag.expect(&["metadata-tag"])?;
                        tags.push(tag.required_text("text", 200)?);
                    }
                    Metadata::Tags {
                        title: entry.required_text("title", MAX_TEXT)?,
                        tags,
                    }
                }
                "metadata-separator" => Metadata::Separator,
                _ => {
                    entry.expect(&[
                        "metadata-label",
                        "metadata-link",
                        "metadata-tag-list",
                        "metadata-separator",
                    ])?;
                    continue;
                }
            });
        }
    }
    Ok(out)
}

/// `hasMore` and `onLoadMore` of a list or grid: pagination only with a handler.
fn pagination(node: &Node<'_>) -> Result<(Option<Pagination>, Option<u64>)> {
    let handler = node.handler("onLoadMore")?;
    let has_more = node.flag("hasMore")?;
    Ok((handler.map(|_| Pagination { has_more }), handler))
}

/// The options of a dropdown, in sections; options outside a section form an untitled one.
fn dropdown_options(node: &Node<'_>) -> Result<Vec<DropdownSection>> {
    let mut sections: Vec<DropdownSection> = Vec::new();
    let mut count = 0;
    let mut option = |entry: &Node<'_>| -> Result<DropdownOption> {
        count += 1;
        if count > MAX_ROWS {
            return error(
                &entry.path,
                format!("a dropdown has at most {MAX_ROWS} options"),
            );
        }
        Ok(DropdownOption::new(
            entry.required_text("value", MAX_TEXT)?,
            entry.required_text("title", MAX_TEXT)?,
        ))
    };
    for child in node.children()? {
        match child.kind {
            "dropdown-item" => {
                let item = option(&child)?;
                match sections.last_mut() {
                    Some(section) if section.title.is_none() => section.options.push(item),
                    _ => sections.push(DropdownSection {
                        title: None,
                        options: vec![item],
                    }),
                }
            }
            "dropdown-section" => {
                let mut section = DropdownSection {
                    title: child.text("title", MAX_TEXT)?,
                    options: Vec::new(),
                };
                for entry in child.children()? {
                    entry.expect(&["dropdown-item"])?;
                    section.options.push(option(&entry)?);
                }
                sections.push(section);
            }
            _ => child.expect(&["dropdown-item", "dropdown-section"])?,
        }
    }
    Ok(sections)
}

fn form_field(node: &Node<'_>) -> Result<FormField> {
    let text_field = |node: &Node<'_>| -> Result<TextField> {
        let mut field = TextField::new(
            node.required_text("id", 200)?,
            node.text("title", MAX_TEXT)?.unwrap_or_default(),
        );
        field.placeholder = node.text("placeholder", MAX_TEXT)?;
        field.info = node.text("info", MAX_TEXT)?;
        field.default_value = node.text("defaultValue", MAX_MARKDOWN)?.unwrap_or_default();
        field.required = node.flag("required")?;
        Ok(field)
    };
    Ok(match node.kind {
        "text-field" => FormField::TextField(text_field(node)?),
        "password-field" => FormField::PasswordField(text_field(node)?),
        "text-area" => {
            let field = text_field(node)?;
            let mut area = TextArea::new(field.id, field.title).with_value(field.default_value);
            area.placeholder = field.placeholder;
            area.info = field.info;
            area.required = field.required;
            area.monospace = node.flag("monospace")?;
            area.into()
        }
        "checkbox" => {
            let mut checkbox = Checkbox::new(
                node.required_text("id", 200)?,
                node.text("title", MAX_TEXT)?.unwrap_or_default(),
                node.required_text("label", MAX_TEXT)?,
            )
            .checked(node.flag("defaultValue")?);
            checkbox.info = node.text("info", MAX_TEXT)?;
            checkbox.into()
        }
        "dropdown" => {
            let mut dropdown = Dropdown::new(
                node.required_text("id", 200)?,
                node.text("title", MAX_TEXT)?.unwrap_or_default(),
                Vec::new(),
            )
            .with_sections(dropdown_options(node)?);
            if let Some(placeholder) = node.text("placeholder", MAX_TEXT)? {
                dropdown = dropdown.with_placeholder(placeholder);
            }
            if let Some(value) = node.text("defaultValue", MAX_TEXT)? {
                dropdown = dropdown.with_value(value);
            }
            if let Some(info) = node.text("info", MAX_TEXT)? {
                dropdown = dropdown.with_info(info);
            }
            dropdown.required = node.flag("required")?;
            dropdown.into()
        }
        "date-picker" | "tag-picker" | "file-picker" => picker_field(node)?,
        "description" => FormField::Description {
            title: node.text("title", MAX_TEXT)?,
            text: node.required_text("text", MAX_MARKDOWN)?,
        },
        "separator" => FormField::Separator,
        _ => {
            node.expect(&[
                "text-field",
                "password-field",
                "text-area",
                "checkbox",
                "dropdown",
                "date-picker",
                "tag-picker",
                "file-picker",
                "description",
                "separator",
            ])?;
            unreachable!("expect fails for other kinds")
        }
    })
}

/// A date, tag or file picker.
fn picker_field(node: &Node<'_>) -> Result<FormField> {
    Ok(match node.kind {
        "date-picker" => {
            let kind = match node.text("type", 20)?.as_deref() {
                None | Some("date") => DateKind::Date,
                Some("dateTime") => DateKind::DateTime,
                Some(_) => return error(&node.at("type"), "must be \"date\" or \"dateTime\""),
            };
            let mut picker = DatePicker::new(
                node.required_text("id", 200)?,
                node.text("title", MAX_TEXT)?.unwrap_or_default(),
                kind,
            )
            .with_value(node.text("defaultValue", 40)?.unwrap_or_default());
            picker.info = node.text("info", MAX_TEXT)?;
            picker.required = node.flag("required")?;
            picker.into()
        }
        "tag-picker" => {
            let options = dropdown_options(node)?
                .into_iter()
                .flat_map(|section| section.options)
                .collect();
            let mut picker = TagPicker::new(
                node.required_text("id", 200)?,
                node.text("title", MAX_TEXT)?.unwrap_or_default(),
                options,
            )
            .with_value(node.strings("defaultValue", MAX_TEXT)?);
            picker.placeholder = node.text("placeholder", MAX_TEXT)?;
            picker.info = node.text("info", MAX_TEXT)?;
            picker.required = node.flag("required")?;
            picker.into()
        }
        _ => {
            let mut picker = FilePicker::new(
                node.required_text("id", 200)?,
                node.text("title", MAX_TEXT)?.unwrap_or_default(),
            )
            .with_value(node.strings("defaultValue", 4000)?);
            picker.info = node.text("info", MAX_TEXT)?;
            picker.required = node.flag("required")?;
            picker.multiple = node.flag("allowMultipleSelection")?;
            picker.directories = node.flag("canChooseDirectories")?;
            picker.into()
        }
    })
}

/// A checked shortcut such as `mod+shift+c`.
pub(super) fn shortcut(text: &str) -> bool {
    !text.is_empty()
        && text.split('+').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".,;'/[]-=`\\".contains(c))
        })
}

fn action_of(action: &Node<'_>, index: usize) -> Result<(ActionSpec, RowAction)> {
    let kind = action
        .text("kind", 20)?
        .unwrap_or_else(|| "custom".to_owned());
    let title = action.required_text("title", 200)?;
    let target = match kind.as_str() {
        "custom" | "submit" => match action.handler("onAction")? {
            Some(handler) => RowAction::Handler(handler),
            None => return error(&action.at("onAction"), "must be a function"),
        },
        "copy" => RowAction::Copy(action.text("content", MAX_MARKDOWN)?.unwrap_or_default()),
        "paste" => RowAction::Paste(action.text("content", MAX_MARKDOWN)?.unwrap_or_default()),
        "openUrl" => {
            let url = action.required_text("url", 4000)?;
            if !is_web_link(&url) {
                return error(&action.at("url"), "must be an http, https or mailto link");
            }
            RowAction::OpenUrl(url)
        }
        "open" => RowAction::Open(action.required_text("target", 4000)?),
        "reveal" => RowAction::Reveal(action.required_text("path", 4000)?),
        other => {
            return error(
                &action.at("kind"),
                format!("{other:?} is not an action of this Spellbar version"),
            );
        }
    };
    let id = match target {
        RowAction::Handler(handler) => format!("h{handler}"),
        _ => format!("a{index}"),
    };
    let mut spec = ActionSpec::new(id, title);
    if let Some(keys) = action.text("shortcut", 40)? {
        if !shortcut(&keys) {
            return error(
                &action.at("shortcut"),
                "must be a shortcut such as \"mod+shift+c\"",
            );
        }
        spec = spec.with_shortcut(keys);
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
    Ok((spec, target))
}

#[cfg(test)]
mod tests;
