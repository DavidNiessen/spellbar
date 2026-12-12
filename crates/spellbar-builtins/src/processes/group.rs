//! Which installed application each process belongs to.

use std::collections::HashMap;
use std::path::Path;

use spellbar_platform::apps::AppEntry;
use spellbar_platform::processes::ProcessInfo;

/// An application processes are grouped under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessApp {
    /// The application's ID, the key of its group.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its icon.
    pub icon: spellbar_core::protocol::Icon,
}

/// How far up the process tree a helper process looks for its application.
const MAX_DEPTH: usize = 16;

/// The application of every process, by index into `processes`.
///
/// A process belongs to the application `own` names for it. One that `own` knows nothing
/// about belongs to its parent's application when both run executables from the same
/// folder: the helper and renderer processes of a browser, say. Programs started from a
/// terminal run executables from elsewhere, so they stay on their own.
pub(crate) fn assign<'a>(
    processes: &[ProcessInfo],
    mut own: impl FnMut(&ProcessInfo) -> Option<&'a ProcessApp>,
) -> Vec<Option<&'a ProcessApp>> {
    let index: HashMap<u32, usize> = processes
        .iter()
        .enumerate()
        .map(|(at, process)| (process.pid, at))
        .collect();
    let own: Vec<Option<&ProcessApp>> = processes.iter().map(&mut own).collect();
    processes
        .iter()
        .enumerate()
        .map(|(at, process)| {
            if own[at].is_some() {
                return own[at];
            }
            let mut child = process;
            for _ in 0..MAX_DEPTH {
                let parent_at = child.parent.and_then(|pid| index.get(&pid).copied())?;
                let parent = &processes[parent_at];
                if parent.pid == child.pid || !same_folder(child, parent) {
                    return None;
                }
                if own[parent_at].is_some() {
                    return own[parent_at];
                }
                child = parent;
            }
            None
        })
        .collect()
}

fn same_folder(a: &ProcessInfo, b: &ProcessInfo) -> bool {
    match (
        a.exe.as_deref().and_then(Path::parent),
        b.exe.as_deref().and_then(Path::parent),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Whether `process` runs the installed application `entry`.
///
/// On macOS a process runs an application when its executable is inside the application's
/// bundle, helpers in nested bundles included. Elsewhere the process or executable name is
/// matched against the application's ID, name and keywords, which list the executable its
/// entry starts (`firefox`, `code`).
pub fn is_app_process(entry: &AppEntry, process: &ProcessInfo) -> bool {
    if let Some(exe) = &process.exe
        && entry
            .path
            .extension()
            .is_some_and(|extension| extension == "app")
    {
        return exe.starts_with(&entry.path);
    }
    let exe_name = process
        .exe
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    let names = [Some(process.name.as_str()), exe_name]
        .into_iter()
        .flatten()
        .map(|name| name.strip_suffix(".exe").unwrap_or(name))
        .filter(|name| !name.is_empty());
    let id = entry.id.as_str();
    let stem = id.strip_suffix(".desktop").unwrap_or(id);
    let last = stem.rsplit('.').next().unwrap_or(stem);
    names.into_iter().any(|name| {
        name.eq_ignore_ascii_case(stem)
            || name.eq_ignore_ascii_case(last)
            || name.eq_ignore_ascii_case(&entry.name)
            || entry
                .keywords
                .iter()
                .any(|keyword| name.eq_ignore_ascii_case(keyword))
    })
}
