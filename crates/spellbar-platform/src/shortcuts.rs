//! The user's automations in the macOS Shortcuts app (SYS-3), through its `shortcuts`
//! command-line tool (macOS 12 and later).
//!
//! `shortcuts list --folders` names the folders, `shortcuts list --folder-name <folder>
//! --show-identifiers` the shortcuts in each, `shortcuts list --show-identifiers` all of them
//! (each line `Name (identifier)`). `shortcuts run <identifier>` runs one with
//! `--input-path` (a temporary file with the input text) and writes what it returns to
//! `--output-path` as plain text. Shortcuts may ask the user something while they run, so
//! runs block for up to [`RUN_TIMEOUT`]; call them from a worker thread.
//!
//! Other systems have no such app: their automations are script commands (SCRIPT-1), so
//! [`available`] is `false` there and every call returns [`Error::Unsupported`].

use std::time::Duration;

#[cfg(target_os = "macos")]
use crate::Error;
use crate::Result;

/// The longest a shortcut may run.
pub const RUN_TIMEOUT: Duration = Duration::from_mins(5);
/// The tool.
#[cfg(target_os = "macos")]
const TOOL: &str = "/usr/bin/shortcuts";

/// A shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shortcut {
    /// Its name.
    pub name: String,
    /// Its identifier, when the tool reported one.
    pub id: Option<String>,
    /// The folder it is in, if any.
    pub folder: Option<String>,
}

impl Shortcut {
    /// What `shortcuts run` is given: the identifier, else the name.
    pub fn reference(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.name)
    }
}

/// Whether the Shortcuts app's tool is installed.
pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::path::Path::new(TOOL).exists()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Every shortcut, with its folder.
///
/// # Errors
///
/// When the tool is missing or fails.
pub fn list() -> Result<Vec<Shortcut>> {
    #[cfg(target_os = "macos")]
    {
        let folders = parse_folders(&tool(&["list", "--folders"])?);
        let mut shortcuts = Vec::new();
        for folder in &folders {
            let listed = tool(&["list", "--folder-name", folder, "--show-identifiers"])?;
            shortcuts.extend(parse_list(&listed, Some(folder)));
        }
        let all = parse_list(&tool(&["list", "--show-identifiers"])?, None);
        Ok(merge(shortcuts, all))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(crate::Error::Unsupported("the Shortcuts app".into()))
    }
}

/// Runs `shortcut` with `input` as its input text, and returns its output as text.
///
/// # Errors
///
/// When the shortcut fails, takes longer than [`RUN_TIMEOUT`] or does not exist.
pub fn run(shortcut: &str, input: Option<&str>) -> Result<String> {
    #[cfg(target_os = "macos")]
    {
        macos::run(shortcut, input)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (shortcut, input);
        Err(crate::Error::Unsupported("the Shortcuts app".into()))
    }
}

/// Opens `shortcut` in the Shortcuts app.
///
/// # Errors
///
/// When the app cannot open it.
pub fn open(shortcut: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        tool(&["view", shortcut]).map(drop)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = shortcut;
        Err(crate::Error::Unsupported("the Shortcuts app".into()))
    }
}

/// Runs the tool and returns what it printed.
#[cfg(target_os = "macos")]
fn tool(args: &[&str]) -> Result<String> {
    let output = std::process::Command::new(TOOL)
        .args(args)
        .output()
        .map_err(|error| Error::Launch {
            target: TOOL.into(),
            message: error.to_string(),
        })?;
    if !output.status.success() {
        return Err(Error::Os {
            api: "shortcuts",
            message: first_line(&String::from_utf8_lossy(&output.stderr))
                .unwrap_or("the Shortcuts tool failed")
                .to_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The first line of `text` that is not blank.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

/// The folder names `shortcuts list --folders` printed.
pub fn parse_folders(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The shortcuts `shortcuts list --show-identifiers` printed, each in `folder`. A line is
/// `Name (identifier)`; a line without an identifier is a name alone.
pub fn parse_list(text: &str, folder: Option<&str>) -> Vec<Shortcut> {
    text.lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (name, id) = split_identifier(line);
            Shortcut {
                name: name.to_owned(),
                id: id.map(str::to_owned),
                folder: folder.map(str::to_owned),
            }
        })
        .collect()
}

/// `Name (8C2F…-…)` as the name and the identifier: a UUID in parentheses at the end.
fn split_identifier(line: &str) -> (&str, Option<&str>) {
    let Some(rest) = line.strip_suffix(')') else {
        return (line, None);
    };
    let Some(open) = rest.rfind('(') else {
        return (line, None);
    };
    let id = &rest[open + 1..];
    let is_uuid = id.len() == 36
        && id.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        });
    if is_uuid {
        (rest[..open].trim_end(), Some(id))
    } else {
        (line, None)
    }
}

/// The shortcuts of the folders, then those of `all` that are in none, in the order listed.
pub fn merge(in_folders: Vec<Shortcut>, all: Vec<Shortcut>) -> Vec<Shortcut> {
    let mut merged = in_folders;
    for shortcut in all {
        let known = merged.iter().any(|known| match (&known.id, &shortcut.id) {
            (Some(a), Some(b)) => a == b,
            _ => known.name == shortcut.name,
        });
        if !known {
            merged.push(shortcut);
        }
    }
    merged
}

#[cfg(target_os = "macos")]
mod macos {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use super::{RUN_TIMEOUT, TOOL, first_line};
    use crate::{Error, Result};

    pub(super) fn run(shortcut: &str, input: Option<&str>) -> Result<String> {
        let dir = std::env::temp_dir().join(format!(
            "spellbar-shortcut-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos())
        ));
        std::fs::create_dir_all(&dir).map_err(|source| Error::Io {
            path: dir.clone(),
            source,
        })?;
        let result = run_in(&dir, shortcut, input);
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    fn run_in(dir: &std::path::Path, shortcut: &str, input: Option<&str>) -> Result<String> {
        let output_path = dir.join("output.txt");
        let mut command = Command::new(TOOL);
        command.arg("run").arg(shortcut);
        if let Some(input) = input {
            let input_path = dir.join("input.txt");
            std::fs::File::create(&input_path)
                .and_then(|mut file| file.write_all(input.as_bytes()))
                .map_err(|source| Error::Io {
                    path: input_path.clone(),
                    source,
                })?;
            command.arg("--input-path").arg(&input_path);
        }
        command
            .arg("--output-path")
            .arg(&output_path)
            .arg("--output-type")
            .arg("public.plain-text")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| Error::Launch {
            target: TOOL.into(),
            message: error.to_string(),
        })?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|error| Error::Os {
                api: "shortcuts",
                message: error.to_string(),
            })? {
                break status;
            }
            if started.elapsed() > RUN_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Os {
                    api: "shortcuts",
                    message: "the shortcut took too long".into(),
                });
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        if !status.success() {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                use std::io::Read as _;
                let _ = pipe.read_to_string(&mut stderr);
            }
            return Err(Error::Os {
                api: "shortcuts",
                message: first_line(&stderr)
                    .unwrap_or("the shortcut failed")
                    .to_owned(),
            });
        }
        Ok(std::fs::read(&output_path)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID_A: &str = "8C2F7B1E-1A2B-4C3D-9E8F-0123456789AB";
    const ID_B: &str = "00000000-1111-2222-3333-444444444444";

    #[test]
    fn lists_names_and_identifiers() {
        let text = format!(
            "Translate (Clipboard) ({ID_A})\nNo Identifier (here)\n\n  Plain  \nWeird (00000000-1111-2222-3333-44444444444Z)\n"
        );
        let found = parse_list(&text, Some("Work"));
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].name, "Translate (Clipboard)");
        assert_eq!(found[0].id.as_deref(), Some(ID_A));
        assert_eq!(found[0].folder.as_deref(), Some("Work"));
        assert_eq!(found[0].reference(), ID_A);
        assert_eq!(found[1].name, "No Identifier (here)");
        assert_eq!(found[1].id, None);
        assert_eq!(found[1].reference(), "No Identifier (here)");
        assert_eq!(found[2].name, "  Plain");
        assert_eq!(found[3].id, None, "not a UUID");
    }

    #[test]
    fn folders_and_merging() {
        assert_eq!(parse_folders("Work\n\n Home \n"), ["Work", "Home"]);
        let in_folders = parse_list(&format!("A ({ID_A})"), Some("Work"));
        let all = parse_list(&format!("A ({ID_A})\nB ({ID_B})\nC"), None);
        let merged = merge(in_folders, all);
        let names: Vec<(&str, Option<&str>)> = merged
            .iter()
            .map(|s| (s.name.as_str(), s.folder.as_deref()))
            .collect();
        assert_eq!(names, [("A", Some("Work")), ("B", None), ("C", None)]);
        assert_eq!(
            first_line("\n  \n error: no shortcut \n"),
            Some("error: no shortcut")
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn other_systems_have_none() {
        assert!(!available());
        assert!(matches!(list(), Err(crate::Error::Unsupported(_))));
        assert!(run("x", None).is_err());
        assert!(open("x").is_err());
    }
}
