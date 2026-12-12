//! Menus of `tray` commands: the `<Tray>` tree a command renders, checked and turned into a
//! plain menu the app shows from an icon of its own in the menu bar or notification area.

use serde_json::Value;
use spellbar_plugin::PluginId;

use super::view::{Node, ViewError};

/// The most entries of a menu, submenus included.
const MAX_ENTRIES: usize = 200;
const MAX_TEXT: usize = 200;

/// An entry of a tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEntry {
    /// An item; `handler` runs when it is picked.
    Item {
        /// Its text.
        title: String,
        /// Greyed out when `false`.
        enabled: bool,
        /// The handler to run, if any.
        handler: Option<u64>,
    },
    /// A section heading, shown as a disabled item.
    Heading(String),
    /// A line between groups.
    Separator,
    /// A submenu.
    Submenu {
        /// Its text.
        title: String,
        /// Its entries.
        entries: Vec<TrayEntry>,
    },
}

/// The menu of one tray command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenu {
    /// The plugin.
    pub plugin: PluginId,
    /// The command's name, unique with the plugin.
    pub command: String,
    /// The view the menu was rendered in; actions run in it.
    pub view: u64,
    /// Text next to the icon, where the platform shows text.
    pub title: Option<String>,
    /// The icon's tooltip.
    pub tooltip: String,
    /// The plugin's icon, if it has one.
    pub icon: Option<std::path::PathBuf>,
    /// The entries.
    pub entries: Vec<TrayEntry>,
}

/// A checked `<Tray>`: its title, tooltip and entries.
pub type ParsedTray = (Option<String>, Option<String>, Vec<TrayEntry>);

/// Checks a tray command's tree: `<Tray>` with items, sections, submenus and separators.
pub fn parse_tray(value: &Value) -> Result<ParsedTray, ViewError> {
    let node = Node::root(value)?;
    if node.kind != "tray" {
        return Err(ViewError {
            path: node.path,
            message: "a tray command must render a <Tray>".into(),
        });
    }
    let mut count = 0;
    let entries = entries(&node, &mut count)?;
    Ok((
        node.text("title", MAX_TEXT)?,
        node.text("tooltip", MAX_TEXT)?,
        entries,
    ))
}

fn entries(node: &Node<'_>, count: &mut usize) -> Result<Vec<TrayEntry>, ViewError> {
    let mut out = Vec::new();
    for child in node.children()? {
        *count += 1;
        if *count > MAX_ENTRIES {
            return Err(ViewError {
                path: child.path,
                message: format!("a tray menu has at most {MAX_ENTRIES} entries"),
            });
        }
        match child.kind {
            "tray-item" => out.push(TrayEntry::Item {
                title: child.required_text("title", MAX_TEXT)?,
                enabled: !child.flag("disabled")?,
                handler: child.handler("onAction")?,
            }),
            "tray-separator" => out.push(TrayEntry::Separator),
            "tray-section" => {
                if !out.is_empty() && out.last() != Some(&TrayEntry::Separator) {
                    out.push(TrayEntry::Separator);
                }
                if let Some(title) = child.text("title", MAX_TEXT)? {
                    out.push(TrayEntry::Heading(title));
                }
                out.extend(entries(&child, count)?);
            }
            "tray-submenu" => out.push(TrayEntry::Submenu {
                title: child.required_text("title", MAX_TEXT)?,
                entries: entries(&child, count)?,
            }),
            _ => {
                return Err(ViewError {
                    path: child.path,
                    message: "is not allowed in a tray menu".into(),
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn menus() {
        let tree = json!({ "type": "tray", "props": { "title": "3 open", "tooltip": "Issues" }, "children": [
            { "type": "tray-section", "props": { "title": "Open" }, "children": [
                { "type": "tray-item", "props": { "title": "#1 Bug", "onAction": 5 }, "children": [] }
            ] },
            { "type": "tray-submenu", "props": { "title": "More" }, "children": [
                { "type": "tray-item", "props": { "title": "Later", "disabled": true }, "children": [] }
            ] },
            { "type": "tray-separator", "props": {}, "children": [] }
        ] });
        let (title, tooltip, entries) = parse_tray(&tree).expect("valid");
        assert_eq!(title.as_deref(), Some("3 open"));
        assert_eq!(tooltip.as_deref(), Some("Issues"));
        assert_eq!(
            entries,
            [
                TrayEntry::Heading("Open".into()),
                TrayEntry::Item {
                    title: "#1 Bug".into(),
                    enabled: true,
                    handler: Some(5)
                },
                TrayEntry::Submenu {
                    title: "More".into(),
                    entries: vec![TrayEntry::Item {
                        title: "Later".into(),
                        enabled: false,
                        handler: None
                    }]
                },
                TrayEntry::Separator,
            ]
        );
        let wrong = json!({ "type": "list", "props": {}, "children": [] });
        assert!(parse_tray(&wrong).is_err());
    }
}
