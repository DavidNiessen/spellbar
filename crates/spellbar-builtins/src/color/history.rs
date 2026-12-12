//! The colors the user picked, newest first, saved as JSON in the app's data folder.

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use spellbar_config::UserFile;

use super::model::Color;

/// Most colors kept; picking more forgets the oldest.
pub const MAX_COLORS: usize = 200;

/// A picked color.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// `#rrggbb` or `#rrggbbaa`.
    pub hex: String,
    /// When it was picked, in milliseconds since the Unix epoch.
    pub picked_at_ms: i64,
}

impl Entry {
    /// The color.
    pub fn color(&self) -> Option<Color> {
        Color::parse_notation(&self.hex)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    colors: Vec<Entry>,
}

/// The history, in memory and in its file.
#[derive(Debug)]
pub struct History {
    file: Option<UserFile>,
    entries: Mutex<Vec<Entry>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl History {
    /// The history saved in `file`; none kept on disk when `None`.
    pub fn open(file: Option<UserFile>) -> Self {
        let entries = file
            .as_ref()
            .and_then(|file| {
                file.read()
                    .inspect_err(|error| log::warn!("could not read the color history: {error}"))
                    .ok()
                    .flatten()
            })
            .and_then(|text| {
                serde_json::from_str::<Saved>(&text)
                    .inspect_err(|error| log::warn!("the color history is damaged: {error}"))
                    .ok()
            })
            .map(|saved| {
                saved
                    .colors
                    .into_iter()
                    .filter(|entry| entry.color().is_some())
                    .take(MAX_COLORS)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            file,
            entries: Mutex::new(entries),
        }
    }

    /// Every color, newest first.
    pub fn entries(&self) -> Vec<Entry> {
        lock(&self.entries).clone()
    }

    /// Adds `color` at the front, moving it there if it is already kept.
    pub fn add(&self, color: Color, now_ms: i64) {
        let hex = color.hex();
        {
            let mut entries = lock(&self.entries);
            entries.retain(|entry| entry.hex != hex);
            entries.insert(
                0,
                Entry {
                    hex,
                    picked_at_ms: now_ms,
                },
            );
            entries.truncate(MAX_COLORS);
        }
        self.save();
    }

    /// Forgets the color written as `hex`; `false` when it was not kept.
    pub fn remove(&self, hex: &str) -> bool {
        let removed = {
            let mut entries = lock(&self.entries);
            let before = entries.len();
            entries.retain(|entry| entry.hex != hex);
            entries.len() != before
        };
        if removed {
            self.save();
        }
        removed
    }

    /// Forgets every color.
    pub fn clear(&self) {
        lock(&self.entries).clear();
        self.save();
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let saved = Saved {
            colors: self.entries(),
        };
        let written = serde_json::to_string_pretty(&saved)
            .map_err(|error| error.to_string())
            .and_then(|text| file.write(&text).map_err(|error| error.to_string()));
        if let Err(error) = written {
            log::warn!("could not save the color history: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_colors_newest_first_once_and_on_disk() {
        let dir = std::env::temp_dir().join(format!("spellbar-colors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = || Some(UserFile::new(dir.join("colors.json")));
        let history = History::open(file());
        history.add(Color::rgb(255, 0, 0), 1);
        history.add(Color::rgb(0, 255, 0), 2);
        history.add(Color::rgb(255, 0, 0), 3);
        let hexes = |history: &History| -> Vec<String> {
            history.entries().into_iter().map(|e| e.hex).collect()
        };
        assert_eq!(hexes(&history), ["#ff0000", "#00ff00"]);
        let reopened = History::open(file());
        assert_eq!(hexes(&reopened), ["#ff0000", "#00ff00"]);
        assert!(reopened.remove("#00ff00"));
        assert!(!reopened.remove("#00ff00"));
        reopened.clear();
        assert!(History::open(file()).entries().is_empty());
        for i in 0..=MAX_COLORS {
            let byte = u8::try_from(i % 256).unwrap_or(0);
            history.add(Color::rgb(byte, u8::try_from(i / 256).unwrap_or(0), 0), 0);
        }
        assert_eq!(history.entries().len(), MAX_COLORS);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
