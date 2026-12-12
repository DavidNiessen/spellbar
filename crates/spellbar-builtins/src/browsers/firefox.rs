//! Firefox: `profiles.ini` and `places.sqlite`.

use std::collections::HashMap;
use std::path::Path;

use super::locations::{Browser, Profile};
use super::{Bookmark, Visit, sqlite};

/// The profiles `profiles.ini` in `root` lists.
pub(crate) fn profiles(root: &Path) -> Vec<Profile> {
    let Ok(text) = std::fs::read_to_string(root.join("profiles.ini")) else {
        return Vec::new();
    };
    parse_profiles_ini(&text)
        .into_iter()
        .map(|(name, path, relative)| Profile {
            browser: Browser::Firefox,
            name,
            dir: if relative {
                root.join(path)
            } else {
                std::path::PathBuf::from(path)
            },
        })
        .filter(|profile| profile.dir.join("places.sqlite").is_file())
        .collect()
}

/// `[ProfileN]` sections: name, path and whether the path is relative.
pub(crate) fn parse_profiles_ini(text: &str) -> Vec<(String, String, bool)> {
    let mut profiles = Vec::new();
    let mut current: Option<HashMap<String, String>> = None;
    let mut finish = |section: Option<HashMap<String, String>>| {
        if let Some(section) = section
            && let Some(path) = section.get("path")
        {
            profiles.push((
                section.get("name").cloned().unwrap_or_else(|| path.clone()),
                path.replace('\\', "/"),
                section.get("isrelative").is_none_or(|value| value == "1"),
            ));
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            finish(current.take());
            if header.starts_with("Profile") {
                current = Some(HashMap::new());
            }
        } else if let Some(section) = current.as_mut()
            && let Some((key, value)) = line.split_once('=')
        {
            section.insert(key.trim().to_lowercase(), value.trim().to_owned());
        }
    }
    finish(current);
    profiles
}

/// The names of Firefox's own folders, by their fixed GUIDs.
fn root_name(guid: &str) -> Option<&'static str> {
    match guid {
        "root________" => Some(""),
        "menu________" => Some("Bookmarks Menu"),
        "toolbar_____" => Some("Bookmarks Toolbar"),
        "unfiled_____" => Some("Other Bookmarks"),
        "mobile______" => Some("Mobile Bookmarks"),
        _ => None,
    }
}

/// The bookmarks of a profile, with the folders they are in.
pub(crate) fn bookmarks(profile: &Path) -> Result<Vec<Bookmark>, String> {
    struct Row {
        id: i64,
        kind: i64,
        parent: i64,
        title: String,
        guid: String,
        url: Option<String>,
        added: i64,
    }
    let rows = sqlite::query_copy(
        &profile.join("places.sqlite"),
        "SELECT b.id, b.type, b.parent, b.title, b.guid, p.url, b.dateAdded
         FROM moz_bookmarks b LEFT JOIN moz_places p ON p.id = b.fk
         WHERE b.type IN (1, 2) AND ?1 > 0
         ORDER BY b.parent, b.position",
        1,
        |row| {
            Ok(Row {
                id: row.get(0)?,
                kind: row.get(1)?,
                parent: row.get(2)?,
                title: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                guid: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                url: row.get(5)?,
                added: row.get::<_, Option<i64>>(6)?.unwrap_or(0),
            })
        },
    )?;
    let folders: HashMap<i64, (i64, String)> = rows
        .iter()
        .filter(|row| row.kind == 2)
        .map(|row| {
            let name = root_name(&row.guid).map_or_else(|| row.title.clone(), ToOwned::to_owned);
            (row.id, (row.parent, name))
        })
        .collect();
    let path = |mut id: i64| {
        let mut names = Vec::new();
        for _ in 0..64 {
            let Some((parent, name)) = folders.get(&id) else {
                break;
            };
            if !name.is_empty() {
                names.push(name.as_str());
            }
            if *parent == id {
                break;
            }
            id = *parent;
        }
        names.reverse();
        names.join(" › ")
    };
    Ok(rows
        .iter()
        .filter(|row| row.kind == 1)
        .filter_map(|row| {
            let url = row.url.clone()?;
            // `place:` URLs are saved searches of Firefox's own, not pages.
            (!url.starts_with("place:")).then(|| Bookmark {
                title: row.title.clone(),
                url,
                folder: path(row.parent),
                added_ms: row.added / 1000,
            })
        })
        .collect())
}

/// The last `limit` pages visited in a profile, newest first.
pub(crate) fn history(profile: &Path, limit: u32) -> Result<Vec<Visit>, String> {
    sqlite::query_copy(
        &profile.join("places.sqlite"),
        "SELECT url, title, visit_count, last_visit_date FROM moz_places
         WHERE hidden = 0 AND last_visit_date IS NOT NULL
         ORDER BY last_visit_date DESC LIMIT ?1",
        limit,
        |row| {
            Ok(Visit {
                url: row.get(0)?,
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                visits: row.get::<_, Option<u32>>(2)?.unwrap_or(0),
                last_visit_ms: row.get::<_, i64>(3)? / 1000,
            })
        },
    )
}
