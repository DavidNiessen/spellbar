//! What contacts and calendars share: whether the system lets Spellbar read a store, and the
//! folders of vCard and iCalendar files that sync tools keep on disk.
//!
//! Sync tools such as vdirsyncer keep each address book or calendar as a folder (a "vdir")
//! with one file per contact or event, and optionally a `displayname` and a `color` file.
//! Exported files hold many entries in one file. [`files_below`] finds both kinds.

#[cfg(target_os = "linux")]
pub(crate) mod eds;

use std::path::{Path, PathBuf};

/// Whether Spellbar may read a store of contacts or events.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Access {
    /// Allowed.
    Granted,
    /// Not asked yet: requesting shows the system's prompt.
    NotDetermined,
    /// The user or a policy refused; only the system settings can change it.
    Denied,
    /// This system has no such store, or Spellbar cannot reach it; the text says why.
    Unavailable(String),
}

impl Access {
    /// Whether reading is allowed.
    pub fn is_granted(&self) -> bool {
        matches!(self, Self::Granted)
    }
}

/// Starts the first of `programs` found on the `PATH`, with `args`.
#[cfg(target_os = "linux")]
pub(crate) fn launch_first(programs: &[&str], args: &[String]) -> crate::Result<()> {
    let search = std::env::var_os("PATH").unwrap_or_default();
    let found = programs.iter().find_map(|program| {
        std::env::split_paths(&search)
            .map(|dir| dir.join(program))
            .find(|candidate| candidate.is_file())
    });
    let Some(program) = found else {
        return Err(crate::Error::unsupported(format!(
            "opening this without {}",
            programs.join(" or ")
        )));
    };
    let command_line: Vec<String> = std::iter::once(program.to_string_lossy().into_owned())
        .chain(args.iter().cloned())
        .collect();
    crate::process::spawn_detached(
        &crate::process::Detached {
            argv: &command_line,
            ..crate::process::Detached::default()
        },
        programs.first().copied().unwrap_or_default(),
    )
}

/// Most files read below one folder, so a wrongly chosen folder (the home folder) stays cheap.
const MAX_FILES: usize = 20_000;
/// How deep below a folder files are looked for: collections of an account of a sync tool
/// sit two or three levels down.
const MAX_DEPTH: usize = 4;

/// The files with extension `extension` (lowercase, without the dot) in and below each of
/// `folders`, sorted, each once. Hidden folders below the given ones are skipped, as are
/// unreadable ones; a given folder that does not exist gives nothing.
pub(crate) fn files_below(folders: &[PathBuf], extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in folders {
        walk(folder, extension, 0, &mut found);
    }
    found.sort();
    found.dedup();
    found
}

fn walk(dir: &Path, extension: &str, depth: usize, found: &mut Vec<PathBuf>) {
    if found.len() >= MAX_FILES {
        return;
    }
    // A single file names itself.
    if depth == 0 && dir.is_file() {
        if has_extension(dir, extension) {
            found.push(dir.to_path_buf());
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        // Links are followed: sync tools and users link collections into place.
        let is_dir = kind.is_dir() || (kind.is_symlink() && path.is_dir());
        if is_dir {
            if !hidden && depth < MAX_DEPTH {
                folders.push(path);
            }
        } else if !hidden && has_extension(&path, extension) {
            found.push(path);
            if found.len() >= MAX_FILES {
                return;
            }
        }
    }
    for folder in folders {
        walk(&folder, extension, depth + 1, found);
    }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

/// The first line of the vdir metadata file `name` (`displayname`, `color`) in `dir`.
pub(crate) fn vdir_meta(dir: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(name)).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// A color as `#rrggbb`, from `#rgb`, `#rrggbb`, `#rrggbbaa` (the alpha dropped) or a CSS
/// color name, which iCalendar's `COLOR` property uses.
pub fn normalize_color(color: &str) -> Option<String> {
    let color = color.trim();
    if let Some(hex) = color.strip_prefix('#') {
        if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => Some(format!(
                "#{}",
                hex.chars()
                    .flat_map(|c| [c, c])
                    .collect::<String>()
                    .to_ascii_lowercase()
            )),
            6 | 8 => Some(format!("#{}", hex[..6].to_ascii_lowercase())),
            _ => None,
        };
    }
    let lower = color.to_ascii_lowercase();
    CSS_COLORS
        .iter()
        .find(|(name, _)| *name == lower)
        .map(|(_, hex)| (*hex).to_owned())
}

/// The CSS color names calendars use most; iCalendar allows any of CSS3's.
const CSS_COLORS: &[(&str, &str)] = &[
    ("black", "#000000"),
    ("blue", "#0000ff"),
    ("brown", "#a52a2a"),
    ("coral", "#ff7f50"),
    ("crimson", "#dc143c"),
    ("cyan", "#00ffff"),
    ("darkblue", "#00008b"),
    ("darkgreen", "#006400"),
    ("darkorange", "#ff8c00"),
    ("darkred", "#8b0000"),
    ("gold", "#ffd700"),
    ("gray", "#808080"),
    ("green", "#008000"),
    ("grey", "#808080"),
    ("indigo", "#4b0082"),
    ("lime", "#00ff00"),
    ("magenta", "#ff00ff"),
    ("maroon", "#800000"),
    ("navy", "#000080"),
    ("olive", "#808000"),
    ("orange", "#ffa500"),
    ("pink", "#ffc0cb"),
    ("purple", "#800080"),
    ("red", "#ff0000"),
    ("royalblue", "#4169e1"),
    ("salmon", "#fa8072"),
    ("seagreen", "#2e8b57"),
    ("silver", "#c0c0c0"),
    ("skyblue", "#87ceeb"),
    ("steelblue", "#4682b4"),
    ("teal", "#008080"),
    ("tomato", "#ff6347"),
    ("turquoise", "#40e0d0"),
    ("violet", "#ee82ee"),
    ("white", "#ffffff"),
    ("yellow", "#ffff00"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_become_six_digit_hex() {
        assert_eq!(normalize_color("#ABC").as_deref(), Some("#aabbcc"));
        assert_eq!(normalize_color("#1BADF8FF").as_deref(), Some("#1badf8"));
        assert_eq!(normalize_color(" #1badf8 ").as_deref(), Some("#1badf8"));
        assert_eq!(normalize_color("Teal").as_deref(), Some("#008080"));
        assert_eq!(normalize_color("#12345"), None);
        assert_eq!(normalize_color("#gggggg"), None);
        assert_eq!(normalize_color("chartreuse-ish"), None);
    }

    #[test]
    fn finds_files_in_collections_and_skips_hidden_folders() {
        let root = tempfile::tempdir().expect("temp dir");
        let work = root.path().join("account/work");
        std::fs::create_dir_all(&work).expect("collection");
        std::fs::create_dir_all(root.path().join(".git")).expect("hidden");
        std::fs::write(work.join("a.ics"), "").expect("file");
        std::fs::write(work.join("B.ICS"), "").expect("file");
        std::fs::write(work.join("notes.txt"), "").expect("file");
        std::fs::write(root.path().join(".git/c.ics"), "").expect("file");
        std::fs::write(root.path().join("export.ics"), "").expect("file");
        let found = files_below(&[root.path().to_path_buf()], "ics");
        let names: Vec<_> = found
            .iter()
            .map(|path| path.strip_prefix(root.path()).expect("below").to_path_buf())
            .collect();
        assert_eq!(
            names,
            vec![
                PathBuf::from("account/work/B.ICS"),
                PathBuf::from("account/work/a.ics"),
                PathBuf::from("export.ics"),
            ]
        );
        // A file given directly counts, a missing folder gives nothing.
        let direct = files_below(
            &[root.path().join("export.ics"), root.path().join("missing")],
            "ics",
        );
        assert_eq!(direct, vec![root.path().join("export.ics")]);
    }

    #[test]
    fn reads_vdir_metadata() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("displayname"), "Work\n").expect("file");
        std::fs::write(dir.path().join("color"), "  \n").expect("file");
        assert_eq!(
            vdir_meta(dir.path(), "displayname").as_deref(),
            Some("Work")
        );
        assert_eq!(vdir_meta(dir.path(), "color"), None);
        assert_eq!(vdir_meta(dir.path(), "missing"), None);
    }
}
