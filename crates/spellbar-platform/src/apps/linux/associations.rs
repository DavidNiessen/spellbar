//! Which applications open a MIME type: the desktop entries' `MimeType=` keys and the
//! user's and system's `mimeapps.list` files (MIME Applications Associations
//! specification 1.0.1).
//!
//! The `mimeapps.list` files are read in the specification's order of precedence, for each
//! desktop in `$XDG_CURRENT_DESKTOP` first as `<desktop>-mimeapps.list`:
//!
//! 1. `$XDG_CONFIG_HOME`, then each of `$XDG_CONFIG_DIRS`;
//! 2. `$XDG_DATA_HOME/applications`, then `applications` in each of `$XDG_DATA_DIRS`
//!    (deprecated locations that distributions still use for their defaults).
//!
//! [`resolve`] then decides, for a type and its parent types (nearest first):
//!
//! - The default: the first installed application listed under `[Default Applications]` in
//!   the most important file that lists one for the type, unless a file at least as
//!   important removed that association. A default need not declare the type itself. When no
//!   type of the chain has a default, the first associated application is the default, as
//!   file managers do.
//! - The associations: `[Added Associations]` in order of precedence, then the applications
//!   whose `MimeType=` lists the type. `[Removed Associations]` removes an application from
//!   the additions of less important files and from every desktop file's own list.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const DEFAULTS: &str = "Default Applications";
const ADDED: &str = "Added Associations";
const REMOVED: &str = "Removed Associations";

/// The three groups of one `mimeapps.list` file: desktop file IDs by MIME type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MimeAppsList {
    pub(crate) defaults: HashMap<String, Vec<String>>,
    pub(crate) added: HashMap<String, Vec<String>>,
    pub(crate) removed: HashMap<String, Vec<String>>,
}

impl MimeAppsList {
    /// Parses a `mimeapps.list` file. `normalize` maps each type to its canonical name.
    /// Lines outside the three groups and malformed lines are ignored; a repeated type
    /// within a group adds to its list.
    pub(crate) fn parse(text: &str, normalize: impl Fn(&str) -> String) -> Self {
        let mut list = Self::default();
        let mut group: Option<&mut HashMap<String, Vec<String>>> = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                group = match name {
                    DEFAULTS => Some(&mut list.defaults),
                    ADDED => Some(&mut list.added),
                    REMOVED => Some(&mut list.removed),
                    _ => None,
                };
                continue;
            }
            let (Some(group), Some((key, value))) = (group.as_deref_mut(), line.split_once('='))
            else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() || key.contains('[') {
                continue;
            }
            let ids = group.entry(normalize(key)).or_default();
            for id in value.split(';').map(str::trim).filter(|id| !id.is_empty()) {
                if !ids.iter().any(|known| known == id) {
                    ids.push(id.to_owned());
                }
            }
        }
        list
    }

    fn get<'a>(map: &'a HashMap<String, Vec<String>>, mime_type: &str) -> &'a [String] {
        map.get(mime_type).map_or(&[], Vec::as_slice)
    }
}

/// The `mimeapps.list` files to read, most important first. `get` reads environment
/// variables; `desktops` are the entries of `$XDG_CURRENT_DESKTOP`.
pub(crate) fn mimeapps_paths(
    get: impl Fn(&str) -> Option<String>,
    desktops: &[String],
    data_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    let home = get("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
    let absolute = |value: String| Some(PathBuf::from(value)).filter(|p| p.is_absolute());
    let config_home = get("XDG_CONFIG_HOME")
        .and_then(absolute)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    let config_dirs: Vec<PathBuf> = get("XDG_CONFIG_DIRS")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "/etc/xdg".into())
        .split(':')
        .filter_map(|dir| absolute(dir.to_owned()))
        .collect();
    let desktops: Vec<String> = desktops.iter().map(|d| d.to_lowercase()).collect();

    let mut paths = Vec::new();
    let mut add_dir = |dir: PathBuf| {
        for desktop in &desktops {
            paths.push(dir.join(format!("{desktop}-mimeapps.list")));
        }
        paths.push(dir.join("mimeapps.list"));
    };
    config_home
        .into_iter()
        .chain(config_dirs)
        .for_each(&mut add_dir);
    data_dirs
        .iter()
        .map(|dir| dir.join("applications"))
        .for_each(&mut add_dir);
    let mut seen = HashSet::new();
    paths.retain(|path| seen.insert(path.clone()));
    paths
}

/// An application that can be associated with types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declared<'a> {
    /// The desktop file ID.
    pub(crate) id: &'a str,
    /// The canonical types of its `MimeType=` key.
    pub(crate) mime_types: &'a [String],
}

/// The default application and the other associated ones, as desktop file IDs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub(crate) default: Option<String>,
    pub(crate) others: Vec<String>,
}

/// Resolves the applications for `chain`: a type followed by its parent types, nearest
/// first. `lists` are the `mimeapps.list` files, most important first; `apps` are the
/// installed applications in order of preference. IDs that are not installed are skipped.
pub(crate) fn resolve(chain: &[String], lists: &[MimeAppsList], apps: &[Declared<'_>]) -> Resolved {
    let installed: HashSet<&str> = apps.iter().map(|app| app.id).collect();
    let mut associated: Vec<String> = Vec::new();
    let mut default: Option<String> = None;
    for mime_type in chain {
        if default.is_none() {
            default = default_for(mime_type, lists, &installed);
        }
        for id in associations(mime_type, lists, apps, &installed) {
            if !associated.contains(&id) {
                associated.push(id);
            }
        }
    }
    let default = default.or_else(|| associated.first().cloned());
    associated.retain(|id| Some(id) != default.as_ref());
    Resolved {
        default,
        others: associated,
    }
}

/// The first installed default for `mime_type` that no file at least as important removed.
fn default_for(
    mime_type: &str,
    lists: &[MimeAppsList],
    installed: &HashSet<&str>,
) -> Option<String> {
    let mut removed: HashSet<&str> = HashSet::new();
    for list in lists {
        removed.extend(
            MimeAppsList::get(&list.removed, mime_type)
                .iter()
                .map(String::as_str),
        );
        if let Some(id) = MimeAppsList::get(&list.defaults, mime_type)
            .iter()
            .find(|id| installed.contains(id.as_str()) && !removed.contains(id.as_str()))
        {
            return Some(id.clone());
        }
    }
    None
}

/// The applications associated with exactly `mime_type`, most preferred first.
fn associations(
    mime_type: &str,
    lists: &[MimeAppsList],
    apps: &[Declared<'_>],
    installed: &HashSet<&str>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut removed: HashSet<&str> = HashSet::new();
    for list in lists {
        for id in MimeAppsList::get(&list.added, mime_type) {
            if installed.contains(id.as_str())
                && !removed.contains(id.as_str())
                && !out.contains(id)
            {
                out.push(id.clone());
            }
        }
        removed.extend(
            MimeAppsList::get(&list.removed, mime_type)
                .iter()
                .map(String::as_str),
        );
    }
    for app in apps {
        if app.mime_types.iter().any(|t| t == mime_type)
            && !removed.contains(app.id)
            && !out.iter().any(|id| id == app.id)
        {
            out.push(app.id.to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower(mime_type: &str) -> String {
        mime_type.to_ascii_lowercase()
    }

    fn chain(types: &[&str]) -> Vec<String> {
        types.iter().map(|t| (*t).to_owned()).collect()
    }

    fn types(types: &[&str]) -> Vec<String> {
        chain(types)
    }

    #[test]
    fn parses_the_three_groups() {
        let list = MimeAppsList::parse(
            "\
# comment
[Default Applications]
text/plain=editor.desktop;other.desktop;
Text/Markdown = notes.desktop
[Added Associations]
text/plain=added.desktop;;editor.desktop
text/plain=more.desktop
[Removed Associations]
image/png=viewer.desktop
[Something Else]
text/plain=ignored.desktop
broken line
text/plain[de]=localized.desktop
",
            lower,
        );
        assert_eq!(
            list.defaults["text/plain"],
            ["editor.desktop", "other.desktop"]
        );
        assert_eq!(list.defaults["text/markdown"], ["notes.desktop"]);
        assert_eq!(
            list.added["text/plain"],
            ["added.desktop", "editor.desktop", "more.desktop"]
        );
        assert_eq!(list.removed["image/png"], ["viewer.desktop"]);
        assert_eq!(list.defaults.len(), 2);
    }

    #[test]
    fn mimeapps_files_in_order_of_precedence() {
        let vars = |key: &str| match key {
            "HOME" => Some("/home/u".to_owned()),
            "XDG_CONFIG_DIRS" => Some("/etc/xdg/xdg-ubuntu:/etc/xdg:relative".to_owned()),
            _ => None,
        };
        let paths = mimeapps_paths(
            vars,
            &["ubuntu".into(), "GNOME".into()],
            &[
                PathBuf::from("/home/u/.local/share"),
                PathBuf::from("/usr/share"),
            ],
        );
        let paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        assert_eq!(
            paths,
            [
                "/home/u/.config/ubuntu-mimeapps.list",
                "/home/u/.config/gnome-mimeapps.list",
                "/home/u/.config/mimeapps.list",
                "/etc/xdg/xdg-ubuntu/ubuntu-mimeapps.list",
                "/etc/xdg/xdg-ubuntu/gnome-mimeapps.list",
                "/etc/xdg/xdg-ubuntu/mimeapps.list",
                "/etc/xdg/ubuntu-mimeapps.list",
                "/etc/xdg/gnome-mimeapps.list",
                "/etc/xdg/mimeapps.list",
                "/home/u/.local/share/applications/ubuntu-mimeapps.list",
                "/home/u/.local/share/applications/gnome-mimeapps.list",
                "/home/u/.local/share/applications/mimeapps.list",
                "/usr/share/applications/ubuntu-mimeapps.list",
                "/usr/share/applications/gnome-mimeapps.list",
                "/usr/share/applications/mimeapps.list",
            ]
        );
    }

    #[test]
    fn config_home_from_the_environment() {
        let vars = |key: &str| match key {
            "HOME" => Some("/home/u".to_owned()),
            "XDG_CONFIG_HOME" => Some("/cfg".to_owned()),
            "XDG_CONFIG_DIRS" => Some("/etc/other".to_owned()),
            _ => None,
        };
        let paths = mimeapps_paths(vars, &[], &[]);
        assert_eq!(
            paths,
            [
                PathBuf::from("/cfg/mimeapps.list"),
                PathBuf::from("/etc/other/mimeapps.list")
            ]
        );
    }

    #[test]
    fn declared_types_and_defaults() {
        let editor = types(&["text/plain"]);
        let code = types(&["text/x-csrc", "text/plain"]);
        let viewer = types(&["image/png"]);
        let apps = [
            Declared {
                id: "code.desktop",
                mime_types: &code,
            },
            Declared {
                id: "editor.desktop",
                mime_types: &editor,
            },
            Declared {
                id: "viewer.desktop",
                mime_types: &viewer,
            },
        ];
        let user = MimeAppsList::parse(
            "[Default Applications]\ntext/plain=gone.desktop;editor.desktop\n",
            lower,
        );
        // C sources: no default of their own, so text/plain's applies; the C editor is a
        // suggestion before the plain text ones.
        let resolved = resolve(&chain(&["text/x-csrc", "text/plain"]), &[user], &apps);
        assert_eq!(resolved.default.as_deref(), Some("editor.desktop"));
        assert_eq!(resolved.others, ["code.desktop"]);

        // Without mimeapps.list the first associated application is the default.
        let resolved = resolve(&chain(&["text/x-csrc", "text/plain"]), &[], &apps);
        assert_eq!(resolved.default.as_deref(), Some("code.desktop"));
        assert_eq!(resolved.others, ["editor.desktop"]);

        // Nothing handles the type.
        assert_eq!(
            resolve(&chain(&["audio/ogg"]), &[], &apps),
            Resolved::default()
        );
    }

    #[test]
    fn a_default_need_not_declare_the_type() {
        let viewer = types(&["image/png"]);
        let apps = [Declared {
            id: "viewer.desktop",
            mime_types: &viewer,
        }];
        let list =
            MimeAppsList::parse("[Default Applications]\ntext/plain=viewer.desktop\n", lower);
        let resolved = resolve(&chain(&["text/plain"]), &[list], &apps);
        assert_eq!(resolved.default.as_deref(), Some("viewer.desktop"));
        assert!(resolved.others.is_empty());
    }

    #[test]
    fn more_important_files_win() {
        let editor = types(&["text/plain"]);
        let apps = [
            Declared {
                id: "a.desktop",
                mime_types: &editor,
            },
            Declared {
                id: "b.desktop",
                mime_types: &editor,
            },
            Declared {
                id: "c.desktop",
                mime_types: &[],
            },
        ];
        let user = MimeAppsList::parse(
            "[Default Applications]\ntext/plain=b.desktop\n[Added Associations]\ntext/plain=c.desktop\n",
            lower,
        );
        let system = MimeAppsList::parse("[Default Applications]\ntext/plain=a.desktop\n", lower);
        let resolved = resolve(&chain(&["text/plain"]), &[user, system], &apps);
        assert_eq!(resolved.default.as_deref(), Some("b.desktop"));
        // Added associations come before the desktop files' own.
        assert_eq!(resolved.others, ["c.desktop", "a.desktop"]);
    }

    #[test]
    fn removed_associations() {
        let editor = types(&["text/plain"]);
        let apps = [
            Declared {
                id: "a.desktop",
                mime_types: &editor,
            },
            Declared {
                id: "b.desktop",
                mime_types: &editor,
            },
            Declared {
                id: "c.desktop",
                mime_types: &[],
            },
        ];
        // The user removes a.desktop, which the system makes the default, and c.desktop,
        // which the system adds; the user's own addition of c.desktop above the removal
        // still counts.
        let user = MimeAppsList::parse(
            "[Removed Associations]\ntext/plain=a.desktop;c.desktop\n",
            lower,
        );
        let system = MimeAppsList::parse(
            "[Default Applications]\ntext/plain=a.desktop\n[Added Associations]\ntext/plain=c.desktop\n",
            lower,
        );
        let resolved = resolve(
            &chain(&["text/plain"]),
            &[user.clone(), system.clone()],
            &apps,
        );
        assert_eq!(resolved.default.as_deref(), Some("b.desktop"));
        assert!(resolved.others.is_empty());

        let again = MimeAppsList::parse("[Added Associations]\ntext/plain=c.desktop\n", lower);
        let resolved = resolve(&chain(&["text/plain"]), &[again, user, system], &apps);
        assert_eq!(resolved.default.as_deref(), Some("c.desktop"));
        assert_eq!(resolved.others, ["b.desktop"]);
    }

    #[test]
    fn removal_in_a_less_important_file_keeps_a_default() {
        let editor = types(&["text/plain"]);
        let apps = [Declared {
            id: "a.desktop",
            mime_types: &editor,
        }];
        let user = MimeAppsList::parse("[Default Applications]\ntext/plain=a.desktop\n", lower);
        let system = MimeAppsList::parse("[Removed Associations]\ntext/plain=a.desktop\n", lower);
        let resolved = resolve(&chain(&["text/plain"]), &[user, system], &apps);
        assert_eq!(resolved.default.as_deref(), Some("a.desktop"));
    }

    #[test]
    fn uninstalled_applications_are_skipped() {
        let editor = types(&["text/plain"]);
        let apps = [Declared {
            id: "a.desktop",
            mime_types: &editor,
        }];
        let list = MimeAppsList::parse(
            "[Default Applications]\ntext/plain=missing.desktop\n[Added Associations]\ntext/plain=missing.desktop;a.desktop\n",
            lower,
        );
        let resolved = resolve(&chain(&["text/plain"]), &[list], &apps);
        assert_eq!(resolved.default.as_deref(), Some("a.desktop"));
        assert!(resolved.others.is_empty());
    }

    #[test]
    fn parent_defaults_follow_the_types_own() {
        let both = types(&["text/markdown", "text/plain"]);
        let apps = [
            Declared {
                id: "notes.desktop",
                mime_types: &both,
            },
            Declared {
                id: "editor.desktop",
                mime_types: &both,
            },
        ];
        let list = MimeAppsList::parse(
            "[Default Applications]\ntext/plain=editor.desktop\ntext/markdown=notes.desktop\n",
            lower,
        );
        let resolved = resolve(&chain(&["text/markdown", "text/plain"]), &[list], &apps);
        assert_eq!(resolved.default.as_deref(), Some("notes.desktop"));
        assert_eq!(resolved.others, ["editor.desktop"]);
    }
}
