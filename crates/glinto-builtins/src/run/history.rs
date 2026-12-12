//! The commands the user ran from the run dialog, newest first, in a text file of the data
//! folder: one command per line.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// Most commands remembered.
pub const MAX_HISTORY: usize = 200;

/// The run history, read once and written after every change.
#[derive(Debug)]
pub struct History {
    path: Option<PathBuf>,
    commands: Mutex<Vec<String>>,
}

impl History {
    /// The history kept in `path`; `None` keeps it in memory only.
    pub fn open(path: Option<PathBuf>) -> Self {
        let commands = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self {
            path,
            commands: Mutex::new(commands),
        }
    }

    /// The commands, newest first.
    pub fn commands(&self) -> Vec<String> {
        self.lock().clone()
    }

    /// Moves `command` to the top, adding it if it is new.
    pub fn add(&self, command: &str) {
        let command = one_line(command);
        if command.is_empty() {
            return;
        }
        let mut commands = self.lock();
        commands.retain(|known| *known != command);
        commands.insert(0, command);
        commands.truncate(MAX_HISTORY);
        self.save(&commands);
    }

    /// Forgets `command`.
    pub fn remove(&self, command: &str) {
        let mut commands = self.lock();
        let before = commands.len();
        commands.retain(|known| known != command);
        if commands.len() != before {
            self.save(&commands);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.commands.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, commands: &[String]) {
        let Some(path) = &self.path else {
            return;
        };
        let mut text = commands.join("\n");
        text.push('\n');
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, text));
        if let Err(error) = written {
            // The command ran; only remembering it failed.
            log::warn!("cannot save the run history to {}: {error}", path.display());
        }
    }
}

fn one_line(command: &str) -> String {
    command
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse(text: &str) -> Vec<String> {
    let mut commands: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if !commands.iter().any(|known| known == line) {
            commands.push(line.to_owned());
        }
    }
    commands.truncate(MAX_HISTORY);
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_commands_newest_first_without_duplicates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("run-history.txt");
        let history = History::open(Some(path.clone()));
        history.add("ls");
        history.add("htop");
        history.add("  ls  ");
        history.add("");
        history.add("echo a\necho b");
        assert_eq!(history.commands(), ["echo a echo b", "ls", "htop"]);
        history.remove("ls");
        let again = History::open(Some(path));
        assert_eq!(again.commands(), ["echo a echo b", "htop"]);
        for n in 0..MAX_HISTORY + 5 {
            again.add(&n.to_string());
        }
        assert_eq!(again.commands().len(), MAX_HISTORY);
        assert_eq!(parse("a\n\na\nb\n"), ["a", "b"]);
    }
}
