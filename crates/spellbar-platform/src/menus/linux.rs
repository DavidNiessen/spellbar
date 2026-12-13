//! Linux: global menus over D-Bus (`com.canonical.dbusmenu`).
//!
//! An application that exports its menu bar names the D-Bus service and object of the menu
//! in two ways: on the window, in the `_KDE_NET_WM_APPMENU_SERVICE_NAME` and
//! `_KDE_NET_WM_APPMENU_OBJECT_PATH` properties (Qt and KDE applications), or by registering
//! the window with the `com.canonical.AppMenu.Registrar` service that global menu applets run.
//! The menu itself is a tree read with `GetLayout`; applications fill submenus when they are
//! about to show, so every submenu gets `AboutToShow` first.

use std::collections::HashMap;
use std::time::Duration;

use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

use super::{MAX_DEPTH, MAX_ITEMS, MenuItem, MenuShortcut, key_name, strip_mnemonic};
use crate::clipboard::is_wayland;
use crate::window::WindowId;
use crate::{Error, Result};

const DBUSMENU: &str = "com.canonical.dbusmenu";
const REGISTRAR: &str = "com.canonical.AppMenu.Registrar";
const REGISTRAR_PATH: &str = "/com/canonical/AppMenu/Registrar";
/// How long an application gets to answer one call.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// How many submenus get `AboutToShow` before they are read.
const MAX_ABOUT_TO_SHOW: usize = 200;

/// Where a window's menu is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MenuAddress {
    service: String,
    path: String,
}

/// A node of a dbusmenu layout.
#[allow(
    clippy::struct_excessive_bools,
    reason = "the flags of a dbusmenu item, as the protocol names them"
)]
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Node {
    id: i32,
    label: String,
    enabled: bool,
    visible: bool,
    separator: bool,
    submenu: bool,
    checked: bool,
    shortcut: Option<MenuShortcut>,
    children: Vec<Node>,
}

pub(super) fn menu_items(window: WindowId) -> Result<Vec<MenuItem>> {
    let (connection, address) = connect(window)?;
    let Some(address) = address else {
        return Ok(Vec::new());
    };
    read_menu(&connection, Some(&address.service), &address.path)
        .map_err(|error| Error::os("dbusmenu", error))
}

pub(super) fn press(window: WindowId, id: &str) -> Result<()> {
    let id: i32 = id.parse().map_err(|_| Error::WindowNotFound)?;
    let (connection, address) = connect(window)?;
    let address = address.ok_or(Error::WindowNotFound)?;
    click(&connection, Some(&address.service), &address.path, id)
        .map_err(|error| Error::os("dbusmenu", error))
}

fn connect(window: WindowId) -> Result<(Connection, Option<MenuAddress>)> {
    if is_wayland() {
        return Err(Error::unsupported(
            "Wayland does not let applications read the menus of others",
        ));
    }
    let window = u32::try_from(window.raw()).map_err(|_| Error::WindowNotFound)?;
    // An application that does not answer is given up on rather than holding the bar.
    let connection = zbus::blocking::connection::Builder::session()
        .and_then(|builder| builder.method_timeout(CALL_TIMEOUT).build())
        .map_err(|error| Error::os("D-Bus", error))?;
    let address = window_properties(window).or_else(|| registered(&connection, window));
    log::debug!("menu of window {window:#x}: {address:?}");
    Ok((connection, address))
}

/// The menu a Qt or KDE application names on its window.
fn window_properties(window: u32) -> Option<MenuAddress> {
    let (conn, _) = x11rb::connect(None).ok()?;
    let text = |name: &str| -> Option<String> {
        let atom = conn
            .intern_atom(true, name.as_bytes())
            .ok()?
            .reply()
            .ok()?
            .atom;
        if atom == 0 {
            return None;
        }
        let reply = conn
            .get_property(false, window, atom, AtomEnum::ANY, 0, 1024)
            .ok()?
            .reply()
            .ok()?;
        let value = String::from_utf8(reply.value).ok()?;
        let value = value.trim_end_matches('\0').trim().to_owned();
        (!value.is_empty()).then_some(value)
    };
    Some(MenuAddress {
        service: text("_KDE_NET_WM_APPMENU_SERVICE_NAME")?,
        path: text("_KDE_NET_WM_APPMENU_OBJECT_PATH")?,
    })
}

/// The menu a window registered with the global menu registrar, when one runs.
fn registered(connection: &Connection, window: u32) -> Option<MenuAddress> {
    let reply = connection
        .call_method(
            Some(REGISTRAR),
            REGISTRAR_PATH,
            Some(REGISTRAR),
            "GetMenuForWindow",
            &(window,),
        )
        .inspect_err(|error| log::debug!("no global menu registrar: {error}"))
        .ok()?;
    let (service, path): (String, zbus::zvariant::OwnedObjectPath) =
        reply.body().deserialize().ok()?;
    let path = path.as_str().to_owned();
    (!service.is_empty() && path != "/").then_some(MenuAddress { service, path })
}

type RawLayout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

/// Reads the whole menu.
pub(super) fn read_menu(
    connection: &Connection,
    destination: Option<&str>,
    path: &str,
) -> zbus::Result<Vec<MenuItem>> {
    let layout = |parent: i32| -> zbus::Result<Node> {
        let reply = connection.call_method(
            destination,
            path,
            Some(DBUSMENU),
            "GetLayout",
            &(parent, -1_i32, Vec::<String>::new()),
        )?;
        let (_revision, raw): (u32, RawLayout) = reply.body().deserialize()?;
        Ok(node_from_raw(raw))
    };
    let about_to_show = |id: i32| {
        // Applications that fill their menus up front do not implement it.
        if let Err(error) =
            connection.call_method(destination, path, Some(DBUSMENU), "AboutToShow", &(id,))
        {
            log::trace!("AboutToShow {id}: {error}");
        }
    };
    let mut root = layout(0)?;
    // Let the application fill its menus, then read again; submenus that are still empty
    // are filled and read one by one.
    let mut asked = 0;
    for menu in &root.children {
        if menu.submenu && asked < MAX_ABOUT_TO_SHOW {
            about_to_show(menu.id);
            asked += 1;
        }
    }
    if asked > 0 {
        root = layout(0)?;
    }
    let mut empty = Vec::new();
    empty_submenus(&root, &mut empty);
    for id in empty
        .into_iter()
        .take(MAX_ABOUT_TO_SHOW.saturating_sub(asked))
    {
        about_to_show(id);
        if let Ok(filled) = layout(id) {
            graft(&mut root, filled);
        }
    }
    let mut items = Vec::new();
    flatten(&root.children, &mut Vec::new(), 0, &mut items);
    Ok(items)
}

/// Clicks item `id`.
pub(super) fn click(
    connection: &Connection,
    destination: Option<&str>,
    path: &str,
    id: i32,
) -> zbus::Result<()> {
    let timestamp = u32::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
    .unwrap_or(0);
    connection.call_method(
        destination,
        path,
        Some(DBUSMENU),
        "Event",
        &(id, "clicked", Value::from(""), timestamp),
    )?;
    Ok(())
}

fn node_from_raw((id, properties, children): RawLayout) -> Node {
    let mut node = node_from_properties(id, &properties);
    node.children = children
        .iter()
        .filter_map(|child| node_from_value(child))
        .collect();
    node
}

/// A child of a layout: a variant holding `(ia{sv}av)`.
fn node_from_value(value: &Value<'_>) -> Option<Node> {
    let Value::Structure(structure) = unwrap(value) else {
        return None;
    };
    let [Value::I32(id), Value::Dict(dict), Value::Array(children)] = structure.fields() else {
        return None;
    };
    let properties: HashMap<String, OwnedValue> = dict
        .iter()
        .filter_map(|(key, value)| {
            let Value::Str(key) = key else { return None };
            Some((
                key.to_string(),
                OwnedValue::try_from(value.try_clone().ok()?).ok()?,
            ))
        })
        .collect();
    let mut node = node_from_properties(*id, &properties);
    node.children = children.iter().filter_map(node_from_value).collect();
    Some(node)
}

/// The value inside any number of variants.
fn unwrap<'v>(value: &'v Value<'v>) -> &'v Value<'v> {
    match value {
        Value::Value(inner) => unwrap(inner),
        other => other,
    }
}

fn node_from_properties(id: i32, properties: &HashMap<String, OwnedValue>) -> Node {
    let get = |key: &str| properties.get(key).map(|value| unwrap(value));
    let text = |key: &str| match get(key) {
        Some(Value::Str(text)) => Some(text.to_string()),
        _ => None,
    };
    let flag = |key: &str, default: bool| match get(key) {
        Some(Value::Bool(on)) => *on,
        _ => default,
    };
    let checked = matches!(text("toggle-type").as_deref(), Some("checkmark" | "radio"))
        && matches!(get("toggle-state"), Some(Value::I32(1)));
    Node {
        id,
        label: strip_mnemonic(&text("label").unwrap_or_default(), '_'),
        enabled: flag("enabled", true),
        visible: flag("visible", true),
        separator: text("type").as_deref() == Some("separator"),
        submenu: text("children-display").as_deref() == Some("submenu"),
        checked,
        shortcut: get("shortcut").and_then(shortcut),
        children: Vec::new(),
    }
}

/// The first shortcut of the `shortcut` property, `aas`: `[["Control", "Shift", "s"]]`.
fn shortcut(value: &Value<'_>) -> Option<MenuShortcut> {
    let Value::Array(chords) = unwrap(value) else {
        return None;
    };
    let Value::Array(keys) = unwrap(chords.iter().next()?) else {
        return None;
    };
    let keys: Vec<String> = keys
        .iter()
        .filter_map(|key| match unwrap(key) {
            Value::Str(key) => Some(key.to_string()),
            _ => None,
        })
        .collect();
    let (key, modifiers) = keys.split_last()?;
    let mut shortcut = MenuShortcut {
        key: key_name(key),
        ..MenuShortcut::default()
    };
    for modifier in modifiers {
        match modifier.as_str() {
            "Control" => shortcut.ctrl = true,
            "Alt" => shortcut.alt = true,
            "Shift" => shortcut.shift = true,
            "Super" => shortcut.command = true,
            _ => {}
        }
    }
    Some(shortcut)
}

fn empty_submenus(node: &Node, out: &mut Vec<i32>) {
    for child in &node.children {
        if child.submenu && child.children.is_empty() && child.visible {
            out.push(child.id);
        }
        empty_submenus(child, out);
    }
}

/// Puts `filled` in the place of the node with its ID.
fn graft(node: &mut Node, filled: Node) -> Option<Node> {
    let mut filled = Some(filled);
    for child in &mut node.children {
        let candidate = filled.take()?;
        if child.id == candidate.id {
            child.children = candidate.children;
            return None;
        }
        filled = graft(child, candidate);
    }
    filled
}

/// The items of a tree in menu order, each with its path.
pub(super) fn flatten(
    nodes: &[Node],
    path: &mut Vec<String>,
    depth: usize,
    out: &mut Vec<MenuItem>,
) {
    for node in nodes {
        if out.len() >= MAX_ITEMS {
            return;
        }
        if !node.visible || node.separator || node.label.is_empty() {
            continue;
        }
        path.push(node.label.clone());
        if node.submenu || !node.children.is_empty() {
            if depth < MAX_DEPTH {
                flatten(&node.children, path, depth + 1, out);
            }
        } else if depth > 0 {
            // Items directly in the menu bar are menus, even when empty.
            out.push(MenuItem {
                path: path.clone(),
                enabled: node.enabled,
                checked: node.checked,
                shortcut: node.shortcut.clone(),
                id: node.id.to_string(),
            });
        }
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Mutex};

    use zbus::zvariant::{OwnedValue, Value};

    use super::*;

    /// A menu bar whose Edit menu is filled only when it is about to show, as Qt does.
    #[derive(Clone, Default)]
    struct FakeMenu {
        shown: Arc<Mutex<Vec<i32>>>,
        clicked: Arc<Mutex<Vec<(i32, String)>>>,
    }

    fn properties(entries: &[(&str, Value<'static>)]) -> HashMap<String, OwnedValue> {
        entries
            .iter()
            .map(|(key, value)| {
                (
                    (*key).to_owned(),
                    OwnedValue::try_from(value.try_clone().expect("clone")).expect("owned"),
                )
            })
            .collect()
    }

    fn child(id: i32, entries: &[(&str, Value<'static>)], children: Vec<OwnedValue>) -> OwnedValue {
        let value = Value::from((id, properties(entries), children));
        OwnedValue::try_from(value).expect("owned")
    }

    fn submenu(label: &'static str) -> Vec<(&'static str, Value<'static>)> {
        vec![
            ("label", label.into()),
            ("children-display", "submenu".into()),
        ]
    }

    impl FakeMenu {
        fn tree(&self) -> RawLayout {
            let shortcut = Value::from(vec![vec![
                "Control".to_owned(),
                "Shift".to_owned(),
                "e".to_owned(),
            ]]);
            let export = child(
                3,
                &submenu("_Export"),
                vec![
                    child(
                        4,
                        &[("label", "PDF".into()), ("shortcut", shortcut)],
                        Vec::new(),
                    ),
                    child(
                        5,
                        &[("label", "Hidden".into()), ("visible", false.into())],
                        Vec::new(),
                    ),
                ],
            );
            let file = child(
                1,
                &submenu("_File"),
                vec![
                    child(2, &[("label", "_Open…".into())], Vec::new()),
                    child(6, &[("type", "separator".into())], Vec::new()),
                    export,
                    child(
                        7,
                        &[("label", "Print".into()), ("enabled", false.into())],
                        Vec::new(),
                    ),
                ],
            );
            let filled = self.shown.lock().expect("shown").contains(&10);
            let edit_items = if filled {
                vec![child(
                    11,
                    &[
                        ("label", "Word Wrap".into()),
                        ("toggle-type", "checkmark".into()),
                        ("toggle-state", 1_i32.into()),
                    ],
                    Vec::new(),
                )]
            } else {
                Vec::new()
            };
            let edit = child(10, &submenu("_Edit"), edit_items);
            (0, properties(&[]), vec![file, edit])
        }
    }

    #[allow(
        clippy::needless_pass_by_value,
        reason = "D-Bus methods take their arguments by value"
    )]
    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl FakeMenu {
        fn get_layout(&self, parent: i32, depth: i32, names: Vec<String>) -> (u32, RawLayout) {
            // The whole tree, with every property, is what Spellbar asks for.
            assert_eq!((depth, names.len()), (-1, 0));
            let (id, properties, children) = self.tree();
            if parent == 0 {
                return (1, (id, properties, children));
            }
            // A submenu: the child with that ID, as a layout of its own.
            let found = children
                .iter()
                .filter_map(node_value_parts)
                .find(|(child_id, ..)| *child_id == parent)
                .expect("a known submenu");
            (1, found)
        }

        fn about_to_show(&self, id: i32) -> bool {
            self.shown.lock().expect("shown").push(id);
            true
        }

        fn event(&self, id: i32, event: String, data: OwnedValue, timestamp: u32) {
            assert!(timestamp > 0, "the event carries the time");
            assert_eq!(&*data, &Value::from(""));
            self.clicked.lock().expect("clicked").push((id, event));
        }
    }

    fn node_value_parts(value: &OwnedValue) -> Option<RawLayout> {
        let Value::Structure(structure) = &**value else {
            return None;
        };
        let [Value::I32(id), Value::Dict(dict), Value::Array(children)] = structure.fields() else {
            return None;
        };
        let properties = dict
            .iter()
            .filter_map(|(key, value)| {
                let Value::Str(key) = key else { return None };
                Some((
                    key.to_string(),
                    OwnedValue::try_from(value.try_clone().ok()?).ok()?,
                ))
            })
            .collect();
        let children = children
            .iter()
            .filter_map(|child| OwnedValue::try_from(child.try_clone().ok()?).ok())
            .collect();
        Some((*id, properties, children))
    }

    #[expect(
        deprecated,
        reason = "the blocking builder takes a standard socket; the test needs no async runtime"
    )]
    fn serve(menu: FakeMenu) -> Connection {
        let (server, client) = UnixStream::pair().expect("socket pair");
        let guid = zbus::Guid::generate();
        let server = std::thread::spawn(move || {
            zbus::blocking::connection::Builder::unix_stream(server)
                .server(guid)
                .expect("guid")
                .p2p()
                .serve_at("/MenuBar", menu)
                .expect("served")
                .build()
                .expect("server")
        });
        let client = zbus::blocking::connection::Builder::unix_stream(client)
            .p2p()
            .build()
            .expect("client");
        // Keep the server connection alive with the client's.
        std::mem::forget(server.join().expect("server thread"));
        client
    }

    #[test]
    fn menus_are_read_with_paths_shortcuts_and_states() {
        let menu = FakeMenu::default();
        let connection = serve(menu.clone());
        let items = read_menu(&connection, None, "/MenuBar").expect("read");
        let paths: Vec<String> = items.iter().map(|item| item.path.join(" › ")).collect();
        assert_eq!(
            paths,
            [
                "File › Open…",
                "File › Export › PDF",
                "File › Print",
                "Edit › Word Wrap"
            ]
        );
        assert!(
            menu.shown.lock().expect("shown").contains(&10),
            "Edit was about to show"
        );
        let pdf = &items[1];
        assert_eq!(pdf.id, "4");
        let shortcut = pdf.shortcut.as_ref().expect("a shortcut");
        assert!(shortcut.ctrl && shortcut.shift && !shortcut.alt);
        assert_eq!(shortcut.key, "E");
        assert!(!items[2].enabled, "Print is disabled");
        assert!(items[3].checked, "Word Wrap is checked");
        assert!(!items[0].checked);
    }

    #[test]
    fn items_are_clicked() {
        let menu = FakeMenu::default();
        let connection = serve(menu.clone());
        click(&connection, None, "/MenuBar", 4).expect("clicked");
        assert_eq!(
            menu.clicked.lock().expect("clicked").as_slice(),
            [(4, "clicked".to_owned())]
        );
    }

    #[test]
    fn empty_submenus_are_grafted_in_place() {
        let mut root = Node {
            children: vec![Node {
                id: 1,
                submenu: true,
                children: vec![Node {
                    id: 2,
                    submenu: true,
                    ..Node::default()
                }],
                ..Node::default()
            }],
            ..Node::default()
        };
        root.children[0].visible = true;
        root.children[0].children[0].visible = true;
        let mut empty = Vec::new();
        empty_submenus(&root, &mut empty);
        assert_eq!(empty, [2]);
        let filled = Node {
            id: 2,
            children: vec![Node {
                id: 3,
                label: "Deep".into(),
                visible: true,
                ..Node::default()
            }],
            ..Node::default()
        };
        assert!(graft(&mut root, filled).is_none());
        assert_eq!(root.children[0].children[0].children[0].id, 3);
    }
}
