//! Chromium-based browsers: `Local State`, `Bookmarks` and `History`.

use std::path::Path;

use serde_json::Value;

use super::locations::{Browser, Profile};
use super::{Bookmark, Visit, sqlite};

/// Microseconds between 1601-01-01, Chromium's epoch, and the Unix epoch.
const EPOCH_OFFSET_US: i64 = 11_644_473_600_000_000;

/// The profiles in a "User Data" folder: those `Local State` names, else `Default` and
/// `Profile N` folders.
pub(crate) fn profiles(browser: Browser, root: &Path) -> Vec<Profile> {
    let named: Vec<(String, String)> = std::fs::read_to_string(root.join("Local State"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|state| {
            let cache = state.get("profile")?.get("info_cache")?.as_object()?;
            Some(
                cache
                    .iter()
                    .map(|(dir, info)| {
                        let name = info
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or(dir)
                            .to_owned();
                        (dir.clone(), name)
                    })
                    .collect(),
            )
        })
        .unwrap_or_else(|| {
            std::fs::read_dir(root)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    (name == "Default" || name.starts_with("Profile "))
                        .then(|| (name.clone(), name))
                })
                .collect()
        });
    let mut profiles: Vec<Profile> = named
        .into_iter()
        .map(|(dir, name)| Profile {
            browser,
            name,
            dir: root.join(dir),
        })
        .filter(|profile| profile.dir.is_dir())
        .collect();
    profiles.sort_by(|a, b| a.dir.cmp(&b.dir));
    profiles
}

/// The bookmarks of a `Bookmarks` file, with the folders they are in.
pub(crate) fn bookmarks(text: &str) -> Vec<Bookmark> {
    let Ok(file) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let Some(roots) = file.get("roots").and_then(Value::as_object) else {
        return found;
    };
    for key in ["bookmark_bar", "other", "synced"] {
        if let Some(root) = roots.get(key) {
            let folder = root.get("name").and_then(Value::as_str).unwrap_or("");
            walk(root, folder, &mut found);
        }
    }
    found
}

fn walk(node: &Value, folder: &str, found: &mut Vec<Bookmark>) {
    let Some(children) = node.get("children").and_then(Value::as_array) else {
        return;
    };
    for child in children {
        let name = child.get("name").and_then(Value::as_str).unwrap_or("");
        match child.get("type").and_then(Value::as_str) {
            Some("url") => {
                let Some(url) = child.get("url").and_then(Value::as_str) else {
                    continue;
                };
                found.push(Bookmark {
                    title: name.to_owned(),
                    url: url.to_owned(),
                    folder: folder.to_owned(),
                    added_ms: child
                        .get("date_added")
                        .and_then(Value::as_str)
                        .and_then(|text| text.parse::<i64>().ok())
                        .map_or(0, chromium_time_to_ms),
                });
            }
            Some("folder") => {
                let path = if folder.is_empty() {
                    name.to_owned()
                } else {
                    format!("{folder} › {name}")
                };
                walk(child, &path, found);
            }
            _ => {}
        }
    }
}

/// Milliseconds since the Unix epoch for a Chromium time; 0 for none.
pub(crate) fn chromium_time_to_ms(microseconds: i64) -> i64 {
    if microseconds <= 0 {
        return 0;
    }
    (microseconds - EPOCH_OFFSET_US) / 1000
}

/// The last `limit` pages visited in a profile, newest first.
pub(crate) fn history(profile: &Path, limit: u32) -> Result<Vec<Visit>, String> {
    sqlite::query_copy(
        &profile.join("History"),
        "SELECT url, title, visit_count, last_visit_time FROM urls
         WHERE hidden = 0 AND last_visit_time > 0
         ORDER BY last_visit_time DESC LIMIT ?1",
        limit,
        |row| {
            Ok(Visit {
                url: row.get(0)?,
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                visits: row.get::<_, Option<u32>>(2)?.unwrap_or(0),
                last_visit_ms: chromium_time_to_ms(row.get(3)?),
            })
        },
    )
}
