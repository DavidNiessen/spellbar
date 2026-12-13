//! The git repository in front (BAR-15), told from the title of the window in front:
//! editors and terminals name their windows after the folder they work in
//! ("main.rs — spellbar — Code", "me@host: ~/code/spellbar"). Only repositories Spellbar
//! found in the project folders are recognised.

use super::{Developer, Project};

/// Folder names shorter than this are too likely to be an ordinary word of a title.
const MIN_NAME_CHARS: usize = 3;

/// The project a window title names, by its folder's name as a whole word; among projects
/// with the same name, the one changed last.
pub(crate) fn project_in_title<'a>(projects: &'a [Project], title: &str) -> Option<&'a Project> {
    let words: Vec<&str> = title
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '/' | '\\'
                        | ':'
                        | '|'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | '"'
                        | '\''
                        | '—'
                        | '–'
                        | '·'
                        | '•'
                        | '@'
                        | ','
                )
        })
        .filter(|word| !word.is_empty())
        .collect();
    projects
        .iter()
        .filter(|project| project.name.chars().count() >= MIN_NAME_CHARS)
        .filter(|project| {
            words
                .iter()
                .any(|word| word.eq_ignore_ascii_case(&project.name))
        })
        .max_by_key(|project| (project.changed_ms, project.name.len()))
}

impl Developer {
    /// The repository a window titled `title` works in, among the projects found last.
    /// Starts looking for projects in the background when nobody has yet.
    pub fn project_in_window(self: &std::sync::Arc<Self>, title: &str) -> Option<Project> {
        let (projects, scanned) = self.projects();
        if !scanned {
            self.scan_in_background();
            return None;
        }
        project_in_title(&projects, title).cloned()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn project(path: &str, changed_ms: i64) -> Project {
        let path = PathBuf::from(path);
        Project {
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path,
            branch: None,
            remote: None,
            changed_ms,
        }
    }

    #[test]
    fn finds_the_project_a_title_names() {
        let projects = [
            project("/code/spellbar", 1),
            project("/old/spellbar", 0),
            project("/code/api", 1),
            project("/code/ui", 1),
        ];
        let named = |title: &str| project_in_title(&projects, title).map(|p| p.path.clone());
        assert_eq!(
            named("main.rs — spellbar — Visual Studio Code"),
            Some(PathBuf::from("/code/spellbar")),
            "the one changed last"
        );
        assert_eq!(
            named("me@host: ~/code/API"),
            Some(PathBuf::from("/code/api"))
        );
        assert_eq!(named("spellbarista"), None, "whole words only");
        assert_eq!(named("ui"), None, "too short to tell");
        assert_eq!(named(""), None);
    }
}
