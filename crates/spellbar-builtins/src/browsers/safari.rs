//! Safari: `Bookmarks.plist` and `History.db`. macOS protects both: Spellbar reads them with
//! Full Disk Access, and lists nothing from Safari without it.

use std::path::Path;

use plist::Value;

use super::{Bookmark, Visit, sqlite};

/// Seconds between the Unix epoch and 2001-01-01, Safari's epoch.
const EPOCH_OFFSET_S: f64 = 978_307_200.0;

/// The bookmarks of a `Bookmarks.plist`, the reading list included.
pub(crate) fn bookmarks(file: &Path) -> Result<Vec<Bookmark>, String> {
    let root = Value::from_file(file).map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    walk(&root, "", &mut found);
    Ok(found)
}

fn walk(node: &Value, folder: &str, found: &mut Vec<Bookmark>) {
    let Some(node) = node.as_dictionary() else {
        return;
    };
    let text = |key: &str| node.get(key).and_then(Value::as_string).unwrap_or("");
    match text("WebBookmarkType") {
        "WebBookmarkTypeLeaf" => {
            let url = text("URLString");
            if url.is_empty() {
                return;
            }
            let title = node
                .get("URIDictionary")
                .and_then(Value::as_dictionary)
                .and_then(|uri| uri.get("title"))
                .and_then(Value::as_string)
                .unwrap_or(url);
            found.push(Bookmark {
                title: title.to_owned(),
                url: url.to_owned(),
                folder: folder.to_owned(),
                added_ms: 0,
            });
        }
        "WebBookmarkTypeList" => {
            let name = match text("Title") {
                "com.apple.ReadingList" => "Reading List",
                "BookmarksBar" => "Favorites",
                "BookmarksMenu" => "Bookmarks Menu",
                other => other,
            };
            let path = match (folder.is_empty(), name.is_empty()) {
                (_, true) => folder.to_owned(),
                (true, false) => name.to_owned(),
                (false, false) => format!("{folder} › {name}"),
            };
            for child in node
                .get("Children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                walk(child, &path, found);
            }
        }
        _ => {}
    }
}

/// The last `limit` pages visited, newest first.
pub(crate) fn history(folder: &Path, limit: u32) -> Result<Vec<Visit>, String> {
    sqlite::query_copy(
        &folder.join("History.db"),
        "SELECT i.url, v.title, i.visit_count, MAX(v.visit_time) AS last
         FROM history_items i JOIN history_visits v ON v.history_item = i.id
         GROUP BY i.id ORDER BY last DESC LIMIT ?1",
        limit,
        |row| {
            let seconds: f64 = row.get(3)?;
            Ok(Visit {
                url: row.get(0)?,
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                visits: row.get::<_, Option<u32>>(2)?.unwrap_or(0),
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a time in milliseconds fits an i64"
                )]
                last_visit_ms: ((seconds + EPOCH_OFFSET_S) * 1000.0) as i64,
            })
        },
    )
}
