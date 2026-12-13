//! Running applications: which processes run an installed application, and quitting or force
//! quitting it (APP-1).
//!
//! | Platform | Quit | Force quit |
//! | --- | --- | --- |
//! | macOS | `NSRunningApplication terminate` for the bundle ID (the app's own Quit) | `forceTerminate` |
//! | Windows | `WM_CLOSE` to the windows of the app's processes | `TerminateProcess` |
//! | Linux | `SIGTERM` | `SIGKILL` |
//!
//! Outside macOS, and for macOS bundles without a bundle ID, the processes of an application
//! are found by [`is_app_process`]. Only the top of each tree is asked to quit: the helpers a
//! browser starts end with it.

use std::path::Path;

use super::AppEntry;
use crate::Result;
use crate::processes::{self, ProcessInfo};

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

/// The processes of `entry` that no other process of it started, from `processes`.
/// Spellbar itself is never among them.
pub fn top_processes<'a>(entry: &AppEntry, processes: &'a [ProcessInfo]) -> Vec<&'a ProcessInfo> {
    let own = std::process::id();
    let matching: Vec<&ProcessInfo> = processes
        .iter()
        .filter(|process| process.pid != own && is_app_process(entry, process))
        .collect();
    matching
        .iter()
        .filter(|process| {
            process
                .parent
                .is_none_or(|parent| !matching.iter().any(|other| other.pid == parent))
        })
        .copied()
        .collect()
}

/// Whether the application runs now.
///
/// This reads the process table; call it from a background thread.
///
/// # Errors
///
/// When the process table cannot be read.
pub fn is_running(entry: &AppEntry) -> Result<bool> {
    #[cfg(target_os = "macos")]
    if let Some(running) = macos::is_running(entry) {
        return Ok(running);
    }
    let processes = processes::Sampler::new().sample()?;
    Ok(!top_processes(entry, &processes).is_empty())
}

/// Asks a running application to quit (`force == false`), as its own Quit command would, so
/// it may save work or ask first; or ends it at once (`force == true`).
///
/// Returns how many instances were asked, 0 when it does not run.
///
/// # Errors
///
/// When the process table cannot be read, or not one instance could be asked (it belongs to
/// another user, say). Instances that end on their own meanwhile are not errors.
pub fn quit(entry: &AppEntry, force: bool) -> Result<usize> {
    #[cfg(target_os = "macos")]
    if let Some(result) = macos::quit(entry, force) {
        return result;
    }
    let processes = processes::Sampler::new().sample()?;
    let targets = top_processes(entry, &processes);
    let mut asked = 0;
    let mut failure = None;
    for process in &targets {
        let result = if force {
            processes::force_quit(process.pid)
        } else {
            processes::quit(process.pid)
        };
        match result {
            Ok(()) => asked += 1,
            Err(error) => {
                log::info!("could not end {} ({}): {error}", process.name, process.pid);
                failure.get_or_insert(error);
            }
        }
    }
    match failure {
        Some(error) if asked == 0 => Err(error),
        _ => Ok(asked),
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;

    use super::AppEntry;
    use crate::{Error, Result};

    /// The bundle identifier of an entry, when it has one (its ID is not a path).
    fn bundle_id(entry: &AppEntry) -> Option<&str> {
        let id = entry.id.as_str();
        (!id.starts_with('/')).then_some(id)
    }

    /// `None` when the entry has no bundle ID, so the caller looks at the processes.
    pub(super) fn is_running(entry: &AppEntry) -> Option<bool> {
        let id = bundle_id(entry)?;
        let running =
            NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id));
        Some(running.count() > 0)
    }

    /// `None` when the entry has no bundle ID, so the caller looks at the processes.
    pub(super) fn quit(entry: &AppEntry, force: bool) -> Option<Result<usize>> {
        let id = bundle_id(entry)?;
        let running =
            NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id));
        let mut asked = 0;
        for app in &running {
            let done = if force {
                app.forceTerminate()
            } else {
                app.terminate()
            };
            if done {
                asked += 1;
            }
        }
        if asked == 0 && running.count() > 0 {
            return Some(Err(Error::os(
                "terminate",
                "the application could not be asked to quit",
            )));
        }
        Some(Ok(asked))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::apps::{AppId, AppKind, IconRef};

    fn entry(id: &str, name: &str, path: &str) -> AppEntry {
        AppEntry {
            id: AppId::new(id),
            name: name.into(),
            keywords: vec!["firefox".into()],
            path: PathBuf::from(path),
            kind: AppKind::DesktopEntry,
            description: None,
            icon: IconRef::None,
        }
    }

    fn process(pid: u32, parent: Option<u32>, name: &str, exe: &str) -> ProcessInfo {
        ProcessInfo {
            pid,
            parent,
            name: name.into(),
            exe: Some(PathBuf::from(exe)),
            command: Vec::new(),
            cpu: 0.0,
            memory: 0,
            started: 0,
        }
    }

    #[test]
    fn matches_bundles_by_path_and_others_by_name() {
        let bundle = entry(
            "org.mozilla.firefox",
            "Firefox",
            "/Applications/Firefox.app",
        );
        assert!(is_app_process(
            &bundle,
            &process(
                1,
                None,
                "plugin-container",
                "/Applications/Firefox.app/Contents/MacOS/plugin-container"
            )
        ));
        assert!(!is_app_process(
            &bundle,
            &process(1, None, "firefox", "/opt/firefox/firefox")
        ));
        let desktop = entry(
            "firefox.desktop",
            "Firefox Web Browser",
            "/usr/share/applications/firefox.desktop",
        );
        assert!(is_app_process(
            &desktop,
            &process(1, None, "firefox", "/usr/lib/firefox/firefox")
        ));
        assert!(!is_app_process(
            &desktop,
            &process(1, None, "bash", "/usr/bin/bash")
        ));
    }

    #[test]
    fn only_the_top_of_each_tree_is_asked() {
        let desktop = entry(
            "firefox.desktop",
            "Firefox",
            "/usr/share/applications/firefox.desktop",
        );
        let processes = [
            process(10, Some(1), "firefox", "/usr/lib/firefox/firefox"),
            process(11, Some(10), "firefox", "/usr/lib/firefox/firefox"),
            process(12, Some(10), "bash", "/usr/bin/bash"),
            process(20, Some(1), "firefox", "/usr/lib/firefox/firefox"),
            process(std::process::id(), Some(1), "firefox", "/x/firefox"),
        ];
        let top: Vec<u32> = top_processes(&desktop, &processes)
            .iter()
            .map(|process| process.pid)
            .collect();
        assert_eq!(top, [10, 20]);
    }
}
