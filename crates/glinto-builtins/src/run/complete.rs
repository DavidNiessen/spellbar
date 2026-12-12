//! Completing what the user types into the run dialog: programs on the `PATH` for the first
//! word, files and folders for words that look like paths.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// What a completion completes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    /// A program on the `PATH`.
    Program,
    /// A folder.
    Folder,
    /// A file.
    File,
}

/// One completion of the whole line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// The line with the last word completed.
    pub line: String,
    /// The completed word alone, to show.
    pub label: String,
    /// What it is.
    pub kind: CompletionKind,
}

/// An entry of a folder: its name and whether it is a folder.
pub type Entry = (String, bool);

/// The separators of path words on this platform.
fn is_separator(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// Where the last word of `line` starts, in bytes. Words are separated by whitespace that is
/// not escaped with a backslash (on Unix) and not inside quotes.
pub fn last_word_start(line: &str) -> usize {
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if !cfg!(windows) && quote != Some('\'') => escaped = true,
            '"' | '\'' if quote.is_none() => quote = Some(c),
            c if Some(c) == quote => quote = None,
            c if c.is_whitespace() && quote.is_none() => start = index + c.len_utf8(),
            _ => {}
        }
    }
    start
}

/// A word without its quotes and backslash escapes, as the shell reads it.
fn unescape(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut escaped = false;
    for c in word.chars() {
        if escaped {
            out.push(c);
            escaped = false;
        } else if c == '\\' && !cfg!(windows) {
            escaped = true;
        } else if c != '"' && c != '\'' {
            out.push(c);
        }
    }
    out
}

/// A name escaped to be typed into a shell: spaces and quotes get a backslash on Unix; on
/// Windows a name with spaces is quoted.
fn escape(name: &str) -> String {
    if cfg!(windows) {
        return if name.contains(' ') {
            format!("\"{name}\"")
        } else {
            name.to_owned()
        };
    }
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_whitespace() || "\"'\\$`&;|()<>*?!#".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Whether the word is a path rather than a program name.
fn looks_like_path(word: &str) -> bool {
    word.starts_with('~')
        || word.starts_with('.')
        || word.contains(is_separator)
        || (cfg!(windows) && word.as_bytes().get(1) == Some(&b':'))
}

/// Completions of the last word of `line`, best first, at most `limit`.
///
/// The first word completes to programs (`programs`, sorted, without duplicates) that start
/// with it; a word that looks like a path (`~/Doc`, `./`, `/usr/b`) completes to the entries
/// of its folder, which `list` reads. Relative paths are relative to `home`, where commands
/// run. Hidden entries only complete a word that starts with a dot. Names compare without
/// regard to case, those with the same case first.
pub fn complete(
    line: &str,
    programs: &[String],
    list: &dyn Fn(&Path) -> Vec<Entry>,
    home: Option<&Path>,
    limit: usize,
) -> Vec<Completion> {
    let start = last_word_start(line);
    let (before, word) = line.split_at(start);
    if word.is_empty() {
        return Vec::new();
    }
    let first = before.trim().is_empty();
    if first && !looks_like_path(word) {
        return complete_program(before, word, programs, limit);
    }
    if !looks_like_path(word) {
        return Vec::new();
    }
    complete_path(before, word, list, home, limit)
}

fn complete_program(
    before: &str,
    word: &str,
    programs: &[String],
    limit: usize,
) -> Vec<Completion> {
    let lower = word.to_lowercase();
    let mut found: Vec<&String> = programs
        .iter()
        .filter(|program| program.to_lowercase().starts_with(&lower) && program.as_str() != word)
        .collect();
    found.sort_by_key(|program| (!program.starts_with(word), program.len(), program.as_str()));
    found
        .into_iter()
        .take(limit)
        .map(|program| Completion {
            line: format!("{before}{} ", escape(program)),
            label: program.clone(),
            kind: CompletionKind::Program,
        })
        .collect()
}

fn complete_path(
    before: &str,
    word: &str,
    list: &dyn Fn(&Path) -> Vec<Entry>,
    home: Option<&Path>,
    limit: usize,
) -> Vec<Completion> {
    // The folder part as typed (kept), and the start of the name to complete.
    let split = word.rfind(is_separator).map_or(0, |at| at + 1);
    let (typed_folder, typed_name) = word.split_at(split);
    let folder = unescape(typed_folder);
    let name = unescape(typed_name);
    let folder_path = if folder.is_empty() {
        // `~` alone, `.x` and `..`: relative to home, or home itself.
        match name.as_str() {
            "~" => {
                return vec![Completion {
                    line: format!("{before}~{}", std::path::MAIN_SEPARATOR),
                    label: "~".into(),
                    kind: CompletionKind::Folder,
                }];
            }
            _ => home.map(Path::to_path_buf),
        }
    } else if let Some(rest) = folder.strip_prefix('~') {
        home.map(|home| home.join(rest.trim_start_matches(is_separator)))
    } else if Path::new(&folder).is_absolute() {
        Some(PathBuf::from(&folder))
    } else {
        home.map(|home| home.join(&folder))
    };
    let Some(folder_path) = folder_path else {
        return Vec::new();
    };
    // Without `.` parts and a trailing separator: `~/./` lists home.
    let folder_path: PathBuf = folder_path.components().collect();
    let lower = name.to_lowercase();
    let mut entries: Vec<Entry> = list(&folder_path)
        .into_iter()
        .filter(|(entry, _)| {
            entry.to_lowercase().starts_with(&lower)
                && (name.starts_with('.') || !entry.starts_with('.'))
                && *entry != name
        })
        .collect();
    entries.sort_by(|(a, a_dir), (b, b_dir)| {
        (!a.starts_with(&name), !a_dir, a.to_lowercase()).cmp(&(
            !b.starts_with(&name),
            !b_dir,
            b.to_lowercase(),
        ))
    });
    entries
        .into_iter()
        .take(limit)
        .map(|(entry, is_dir)| {
            let tail = if is_dir {
                std::path::MAIN_SEPARATOR.to_string()
            } else {
                " ".to_owned()
            };
            Completion {
                line: format!("{before}{typed_folder}{}{tail}", escape(&entry)),
                label: entry,
                kind: if is_dir {
                    CompletionKind::Folder
                } else {
                    CompletionKind::File
                },
            }
        })
        .collect()
}

/// The longest start every completion's line shares, when it is longer than `line`: what Tab
/// fills in when several completions remain.
pub fn common_line(line: &str, completions: &[Completion]) -> Option<String> {
    let first = &completions.first()?.line;
    let mut end = first.len();
    for completion in &completions[1..] {
        end = end.min(
            first
                .char_indices()
                .zip(completion.line.chars())
                .find(|((_, a), b)| a != b)
                .map_or(first.len().min(completion.line.len()), |((index, _), _)| {
                    index
                }),
        );
    }
    let common = &first[..end];
    (common.len() > line.len()).then(|| common.to_owned())
}

/// The programs on the `PATH`: executable files in its folders, by name, sorted and without
/// duplicates. On Windows the extensions of `PATHEXT` mark programs and are left off.
pub fn programs(path: &OsStr) -> Vec<String> {
    let mut names = BTreeSet::new();
    for folder in std::env::split_paths(path) {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if let Some(name) = program_name(&entry) {
                names.insert(name);
            }
        }
    }
    names.into_iter().collect()
}

#[cfg(unix)]
fn program_name(entry: &std::fs::DirEntry) -> Option<String> {
    use std::os::unix::fs::PermissionsExt as _;
    // Follows links: most of `/usr/bin` on some systems links elsewhere.
    let metadata = std::fs::metadata(entry.path()).ok()?;
    (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .then(|| entry.file_name().to_string_lossy().into_owned())
}

#[cfg(windows)]
fn program_name(entry: &std::fs::DirEntry) -> Option<String> {
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let path = entry.path();
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    extensions
        .split(';')
        .any(|wanted| {
            wanted
                .trim_start_matches('.')
                .eq_ignore_ascii_case(&extension)
        })
        .then(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .flatten()
}

#[cfg(not(any(unix, windows)))]
fn program_name(_entry: &std::fs::DirEntry) -> Option<String> {
    None
}

/// The entries of a folder, for [`complete`]; an empty list when it cannot be read.
pub fn list_folder(folder: &Path) -> Vec<Entry> {
    std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .take(5_000)
                .map(|entry| {
                    let is_dir = std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir());
                    (entry.file_name().to_string_lossy().into_owned(), is_dir)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn programs_list() -> Vec<String> {
        ["firefox", "find", "fish", "Files", "git", "gitk"]
            .into_iter()
            .map(String::from)
            .collect()
    }

    fn fs(folder: &Path) -> Vec<Entry> {
        let entries: &[(&str, bool)] = match folder.to_str() {
            Some("/home/me") => &[
                ("Documents", true),
                ("Downloads", true),
                ("dotfile", false),
                (".config", true),
                ("My Notes.txt", false),
            ],
            Some("/home/me/Documents") => &[("report.pdf", false), ("Receipts", true)],
            Some("/usr/bin") => &[("python3", false), ("pip", false)],
            _ => &[],
        };
        entries
            .iter()
            .map(|(name, dir)| ((*name).to_owned(), *dir))
            .collect()
    }

    fn lines(line: &str) -> Vec<String> {
        complete(line, &programs_list(), &fs, Some(Path::new("/home/me")), 10)
            .into_iter()
            .map(|c| c.line)
            .collect()
    }

    #[test]
    fn words_split_on_unescaped_unquoted_spaces() {
        assert_eq!(last_word_start("ls -la ~/Doc"), 7);
        assert_eq!(last_word_start(r"cat My\ No"), 4);
        assert_eq!(last_word_start(r#"open "My No"#), 5);
        assert_eq!(last_word_start("x "), 2);
        assert_eq!(last_word_start(""), 0);
    }

    #[test]
    fn first_words_complete_to_programs() {
        assert_eq!(lines("fi"), ["find ", "fish ", "firefox ", "Files "]);
        assert_eq!(lines("git"), ["gitk "]);
        assert!(lines("zzz").is_empty());
        assert!(lines("git st").is_empty(), "later words are no programs");
        assert!(lines("").is_empty());
    }

    #[test]
    fn paths_complete_to_entries() {
        // Names compare without case; those with the same case come first.
        assert_eq!(
            lines("ls ~/Do"),
            ["ls ~/Documents/", "ls ~/Downloads/", "ls ~/dotfile "]
        );
        assert_eq!(
            lines("~/Documents/r"),
            ["~/Documents/report.pdf ", "~/Documents/Receipts/"]
        );
        assert_eq!(lines("cat ./My"), [r"cat ./My\ Notes.txt "]);
        assert_eq!(lines(r"cat ./My\ N"), [r"cat ./My\ Notes.txt "]);
        assert_eq!(lines("/usr/bin/py"), ["/usr/bin/python3 "]);
        assert_eq!(lines("ls ./."), ["ls ./.config/"]);
        assert_eq!(
            lines("ls ./d"),
            ["ls ./dotfile ", "ls ./Documents/", "ls ./Downloads/"]
        );
        assert_eq!(lines("~"), ["~/"]);
    }

    #[test]
    fn tab_fills_the_common_start() {
        let found = complete("gi", &programs_list(), &fs, None, 10);
        assert_eq!(common_line("gi", &found).as_deref(), Some("git"));
        let found = complete("ls ~/Doc", &[], &fs, Some(Path::new("/home/me")), 10);
        assert_eq!(
            common_line("ls ~/Doc", &found).as_deref(),
            Some("ls ~/Documents/")
        );
        let found = complete("ls ~/D", &[], &fs, Some(Path::new("/home/me")), 10);
        assert_eq!(
            common_line("ls ~/D", &found),
            None,
            "dotfile differs at once"
        );
        assert!(complete("gitk", &programs_list(), &fs, None, 10).is_empty());
        assert_eq!(common_line("x", &[]), None);
    }

    #[test]
    fn programs_are_executable_files_on_the_path() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let tool = dir.path().join("tool");
        std::fs::write(&tool, "#!/bin/sh\n").expect("write");
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        std::fs::write(dir.path().join("data"), "").expect("write");
        std::fs::create_dir(dir.path().join("folder")).expect("mkdir");
        let path = std::env::join_paths([dir.path(), dir.path(), Path::new("/nonexistent")])
            .expect("path");
        assert_eq!(programs(&path), ["tool"]);
    }
}
