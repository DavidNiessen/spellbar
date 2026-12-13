//! Installed applications: discovery, launching, icons and change notifications (APP-1, APP-2).
//!
//! | Platform | Sources | Launch | Icons | Applications for a file |
//! | --- | --- | --- | --- | --- |
//! | macOS | `.app` bundles in the standard application folders | `NSWorkspace` | `NSWorkspace` file icons | Launch Services |
//! | Windows | Start menu shortcuts and packaged (MSIX/UWP) apps from the Apps folder | `ShellExecuteExW`, `IApplicationActivationManager` | Shell image factory | `SHAssocEnumHandlers` |
//! | Linux | `.desktop` entries in the XDG data directories, including Flatpak and Snap exports | Own `Exec` expansion, or D-Bus activation | Freedesktop icon themes | shared-mime-info, `MimeType=` and `mimeapps.list` |
//!
//! [`discover`] is synchronous and meant to run on a background thread. Its result is
//! deduplicated and sorted by name, ready to be turned into a search snapshot. [`AppWatcher`]
//! calls back with a fresh list whenever an application folder changes.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;

use crate::Result;

mod icon;
mod running;
pub mod watcher;

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod bundle;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod cmdline;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod desktop_entry;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod exec;
#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod shortcut_filter;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unsupported;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use unsupported as sys;
#[cfg(windows)]
use win as sys;

pub use running::{is_app_process, is_running, quit, top_processes};
pub use watcher::AppWatcher;
#[cfg(windows)]
pub(crate) use win::{ComGuard, resolve_shortcut, shell_execute};

/// Stable identifier of an application, suitable as a key for aliases, hotkeys and frecency.
///
/// - macOS: the bundle identifier (`com.apple.Safari`), or the bundle path if it has none.
/// - Windows: the `AppUserModelID` of a packaged app, or the path of a Start menu shortcut.
/// - Linux: the desktop file ID (`org.gnome.Nautilus.desktop`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AppId(String);

impl AppId {
    /// Wraps a raw identifier.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The identifier as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for AppId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl From<&str> for AppId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

/// Where an application comes from, which decides how it is launched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AppKind {
    /// A macOS `.app` bundle.
    Bundle,
    /// A Windows Start menu shortcut (`.lnk`).
    Shortcut,
    /// A packaged Windows app (MSIX, UWP), started by its `AppUserModelID`.
    Packaged,
    /// A Linux `.desktop` entry of a natively installed application.
    DesktopEntry,
    /// A Linux `.desktop` entry exported by Flatpak.
    Flatpak,
    /// A Linux `.desktop` entry exported by Snap.
    Snap,
    /// A Windows file type handler that has no Start menu entry, such as a viewer that is
    /// part of the system. It only opens files, through the shell's association handler;
    /// [`handlers_for`] returns it, [`discover`] never does.
    FileHandler,
}

/// How to obtain an application's icon. Pass it to [`load_icon`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum IconRef {
    /// The application has no icon.
    #[default]
    None,
    /// An image file on disk (PNG everywhere, SVG on Linux).
    File(PathBuf),
    /// A freedesktop icon name, looked up in the current icon theme (Linux).
    Themed(String),
    /// A file, bundle or shell parsing name (`shell:AppsFolder\<AUMID>`) whose icon the
    /// operating system shell provides (macOS, Windows).
    System(PathBuf),
}

/// An installed application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    /// Stable identifier, see [`AppId`].
    pub id: AppId,
    /// Display name in the user's language.
    pub name: String,
    /// Alternate names to match in search: untranslated and other localized names, generic
    /// name, executable name, Linux `Keywords=`. Never contains [`AppEntry::name`].
    pub keywords: Vec<String>,
    /// The bundle, shortcut or desktop file. Used for reveal and copy path. For packaged
    /// Windows apps this is the package install folder, or the shell parsing name if unknown.
    pub path: PathBuf,
    /// Where the application comes from.
    pub kind: AppKind,
    /// A short description (Linux `Comment=`, shortcut description), if any.
    pub description: Option<String>,
    /// How to load the icon.
    pub icon: IconRef,
}

/// Options for [`launch`] (APP-2: run as administrator, arguments and environment presets).
///
/// | Option | macOS | Windows shortcut | Windows packaged app | Linux |
/// | --- | --- | --- | --- | --- |
/// | `args` | yes | yes | yes | yes |
/// | `env` | yes | yes, not with `elevated` | no | yes |
/// | `working_dir` | no | yes | no | yes |
/// | `elevated` | no | yes (`runas`) | no | yes (`pkexec`) |
///
/// Unsupported combinations fail with [`crate::Error::Unsupported`] rather than being ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    /// Extra command-line arguments.
    ///
    /// On Linux they take the place of the file or URL field code in `Exec` (`%f`, `%F`, `%u`,
    /// `%U`), or are appended when there is none. Elsewhere they are appended to the program's
    /// own arguments. macOS ignores them when the app is already running.
    pub args: Vec<String>,
    /// Environment variables to set for the new process, on top of the inherited environment.
    pub env: Vec<(String, String)>,
    /// Working directory for the new process. Defaults to the one the entry specifies, if any.
    pub working_dir: Option<PathBuf>,
    /// Run with administrator rights.
    pub elevated: bool,
}

impl LaunchOptions {
    /// True when no option differs from the defaults.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

/// Lists the installed applications of the current user.
///
/// The result is deduplicated by ID and by launch target (keeping the entry with the better
/// name and merging the other's names into its keywords) and sorted by name. Unreadable or
/// malformed entries are skipped and logged, so an error means the platform API itself failed.
///
/// This does blocking I/O; call it from a background thread.
pub fn discover() -> Result<Vec<AppEntry>> {
    let candidates = sys::discover()?;
    Ok(finish(candidates))
}

/// Starts an application returned by [`discover`].
///
/// Returns once the process was started or the OS accepted the activation request; it does
/// not wait for the application to finish launching. The new process is detached: it does not
/// inherit Spellbar's standard streams and keeps running when Spellbar exits.
pub fn launch(app: &AppEntry, options: &LaunchOptions) -> Result<()> {
    sys::launch(app, options)
}

/// Whether [`launch`] can start `app` with administrator rights ([`LaunchOptions::elevated`]):
/// Start menu shortcuts on Windows (`runas`, which shows the consent prompt), and natively
/// installed desktop entries on Linux when polkit's `pkexec` is installed. macOS has no
/// supported way to start an application bundle as another user, Flatpak and Snap sandboxes
/// cannot be elevated, and packaged Windows apps do not run elevated.
pub fn can_run_elevated(app: &AppEntry) -> bool {
    sys::can_run_elevated(app)
}

/// What [`open_with`] hands to an application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenTarget<'a> {
    /// A file or folder.
    Path(&'a std::path::Path),
    /// An absolute, percent-encoded URL, such as a web page or a custom scheme.
    Url(&'a str),
}

/// Opens a file, folder or URL with `app` instead of its default application.
///
/// - macOS: `NSWorkspace openURLs:withApplicationAtURL:`, which also reaches apps that are
///   already running.
/// - Windows: Start menu shortcuts start their target with the path or URL as an argument;
///   packaged apps are activated for the file or the URL's protocol.
/// - Linux: the entry's `Exec` with the path or URL in place of its file or URL field code.
///
/// # Errors
///
/// Fails when the path does not exist, the URL is not valid (see
/// [`crate::shell::validate_url`]), or the application cannot be started.
pub fn open_with(app: &AppEntry, target: OpenTarget<'_>) -> Result<()> {
    match target {
        OpenTarget::Path(path) => {
            if !path.exists() {
                return Err(crate::Error::io(path, std::io::ErrorKind::NotFound.into()));
            }
            let path = std::path::absolute(path).map_err(|err| crate::Error::io(path, err))?;
            sys::open_with(app, OpenTarget::Path(&path))
        }
        OpenTarget::Url(url) => {
            let url = crate::shell::validate_url(url)?;
            sys::open_with(app, OpenTarget::Url(url))
        }
    }
}

/// The applications that can open a file, as the file manager's "Open With" offers them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileHandlers {
    /// The application that opens the file when it is double-clicked, if the system knows
    /// one.
    pub default: Option<AppEntry>,
    /// The other applications registered for the file's type, most relevant first.
    pub suggested: Vec<AppEntry>,
}

/// Lists the applications that can open the file or folder at `path`.
///
/// `installed` are the applications from [`discover`]. A handler that is one of them comes
/// back as that entry, so its ID matches the one search uses; handlers that [`discover`] does
/// not list (Linux entries with `NoDisplay=true`, macOS apps outside the application
/// folders, Windows handlers without a Start menu entry) come back as entries of their own.
/// Either kind opens the file with [`open_with`].
///
/// - Linux: the file's MIME type from the shared-mime-info database (`inode/directory` for
///   folders), then the desktop entries whose `MimeType=` lists it or one of its parent types,
///   adjusted by the `mimeapps.list` files.
/// - macOS: Launch Services (`NSWorkspace URLsForApplicationsToOpenURL:` and
///   `URLForApplicationToOpenURL:`).
/// - Windows: `SHAssocEnumHandlers` for the file's extension, matched to Start menu entries
///   by their target. Folders and files without an extension have no handlers here.
///
/// This does blocking I/O; call it from a background thread.
///
/// # Errors
///
/// Fails when the path cannot be read or the platform API fails.
pub fn handlers_for(path: &std::path::Path, installed: &[AppEntry]) -> Result<FileHandlers> {
    let path = std::path::absolute(path).map_err(|err| crate::Error::io(path, err))?;
    if !path.exists() {
        return Err(crate::Error::io(&path, std::io::ErrorKind::NotFound.into()));
    }
    let mut handlers = sys::handlers_for(&path, installed)?;
    // A handler listed twice, or the default again among the others, shows once.
    let mut seen: Vec<AppId> = handlers.default.iter().map(|app| app.id.clone()).collect();
    handlers.suggested.retain(|app| {
        let new = !seen.contains(&app.id);
        seen.push(app.id.clone());
        new
    });
    Ok(handlers)
}

/// Renders an application icon as PNG bytes, scaled to fit `size_px` × `size_px`.
///
/// Returns `Ok(None)` when the entry has no icon or the icon cannot be found. Doing blocking
/// I/O and image decoding, it belongs on a background thread; callers should cache the result.
pub fn load_icon(icon: &IconRef, size_px: u32) -> Result<Option<Vec<u8>>> {
    if size_px == 0 {
        return Err(crate::Error::Icon(
            "icon size must be at least 1 pixel".into(),
        ));
    }
    match icon {
        IconRef::None => Ok(None),
        IconRef::File(path) => icon::load_file(path, size_px),
        IconRef::Themed(_) | IconRef::System(_) => sys::load_icon(icon, size_px),
    }
}

/// The folders that contain applications on this platform, in priority order. Folders that do
/// not exist are included; [`AppWatcher`] skips them.
pub fn app_dirs() -> Vec<PathBuf> {
    sys::app_dirs()
}

/// An entry produced by a platform scanner, before deduplication.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub entry: AppEntry,
    /// What the entry starts, normalised (case folded on Windows) so that two entries for the
    /// same program compare equal. `None` if unknown; such entries are only deduplicated by ID.
    pub target: Option<String>,
}

impl Candidate {
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos", windows)),
        allow(dead_code)
    )]
    pub(crate) fn new(entry: AppEntry, target: Option<String>) -> Self {
        Self { entry, target }
    }
}

/// Deduplicates and sorts scanner output. Earlier candidates win ties, so scanners emit
/// higher-priority sources first.
pub(crate) fn finish(candidates: Vec<Candidate>) -> Vec<AppEntry> {
    let mut kept: Vec<Candidate> = Vec::with_capacity(candidates.len());
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut by_target: HashMap<String, usize> = HashMap::new();

    for candidate in candidates {
        let id_key = candidate.entry.id.as_str().to_lowercase();
        let existing = by_id
            .get(&id_key)
            .or_else(|| candidate.target.as_ref().and_then(|t| by_target.get(t)))
            .copied();
        if let Some(index) = existing {
            let winner = &mut kept[index];
            let replace = name_quality(&candidate.entry.name) > name_quality(&winner.entry.name);
            let loser = if replace {
                std::mem::replace(winner, candidate)
            } else {
                candidate
            };
            let winner = &mut kept[index];
            merge_into(&mut winner.entry, loser.entry);
            by_id.insert(winner.entry.id.as_str().to_lowercase(), index);
            by_id.insert(id_key, index);
            if let Some(target) = winner.target.clone().or(loser.target) {
                by_target.insert(target, index);
            }
        } else {
            let index = kept.len();
            by_id.insert(id_key, index);
            if let Some(target) = &candidate.target {
                by_target.insert(target.clone(), index);
            }
            kept.push(candidate);
        }
    }

    let mut entries: Vec<AppEntry> = kept.into_iter().map(|c| c.entry).collect();
    for entry in &mut entries {
        normalize_keywords(entry);
    }
    entries.sort_by(compare_entries);
    entries
}

fn merge_into(winner: &mut AppEntry, loser: AppEntry) {
    winner.keywords.push(loser.name);
    winner.keywords.extend(loser.keywords);
    if winner.description.is_none() {
        winner.description = loser.description;
    }
    if winner.icon == IconRef::None {
        winner.icon = loser.icon;
    }
}

/// Removes empty keywords, duplicates (case-insensitively) and copies of the name.
pub(crate) fn normalize_keywords(entry: &mut AppEntry) {
    let mut seen = vec![entry.name.to_lowercase()];
    entry.keywords.retain(|keyword| {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return false;
        }
        let folded = keyword.to_lowercase();
        if seen.contains(&folded) {
            false
        } else {
            seen.push(folded);
            true
        }
    });
    for keyword in &mut entry.keywords {
        if keyword.trim().len() != keyword.len() {
            *keyword = keyword.trim().to_owned();
        }
    }
}

fn compare_entries(a: &AppEntry, b: &AppEntry) -> Ordering {
    a.name
        .to_lowercase()
        .cmp(&b.name.to_lowercase())
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.id.cmp(&b.id))
}

/// Scores how much a name looks like a human-facing title rather than a file or program name.
/// Higher is better.
pub(crate) fn name_quality(name: &str) -> u8 {
    let name = name.trim();
    if name.is_empty() {
        return 0;
    }
    let lower = name.to_lowercase();
    let looks_like_file = [".exe", ".lnk", ".app", ".desktop"]
        .iter()
        .any(|ext| lower.ends_with(ext))
        || name.contains(['/', '\\']);
    if looks_like_file {
        return 1;
    }
    let mut score = 2;
    if name.chars().any(char::is_uppercase) || !name.is_ascii() {
        score += 1;
    }
    if !name.contains(['_', '.']) {
        score += 1;
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str) -> AppEntry {
        AppEntry {
            id: AppId::new(id),
            name: name.into(),
            keywords: Vec::new(),
            path: PathBuf::from(format!("/apps/{id}")),
            kind: AppKind::DesktopEntry,
            description: None,
            icon: IconRef::None,
        }
    }

    fn names(entries: &[AppEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn sorts_case_insensitively() {
        let out = finish(vec![
            Candidate::new(entry("c", "zed"), None),
            Candidate::new(entry("a", "Alpha"), None),
            Candidate::new(entry("b", "beta"), None),
        ]);
        assert_eq!(names(&out), ["Alpha", "beta", "zed"]);
    }

    #[test]
    fn first_entry_with_same_id_wins_on_equal_names() {
        let mut first = entry("app", "Editor");
        first.description = None;
        let mut second = entry("APP", "Editor");
        second.description = Some("Edits text".into());
        second.path = PathBuf::from("/other");
        let out = finish(vec![
            Candidate::new(first, None),
            Candidate::new(second, None),
        ]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].path, PathBuf::from("/apps/app"));
        // Missing fields are filled from the duplicate.
        assert_eq!(out[0].description.as_deref(), Some("Edits text"));
    }

    #[test]
    fn dedupes_by_target_and_prefers_the_better_name() {
        let out = finish(vec![
            Candidate::new(entry("1", "code.exe"), Some("c:\\code\\code.exe".into())),
            Candidate::new(
                entry("2", "Visual Editor"),
                Some("c:\\code\\code.exe".into()),
            ),
            Candidate::new(entry("3", "Other"), Some("c:\\other.exe".into())),
        ]);
        assert_eq!(names(&out), ["Other", "Visual Editor"]);
        assert_eq!(out[1].id.as_str(), "2");
        assert_eq!(out[1].keywords, ["code.exe"]);
    }

    #[test]
    fn dedupe_chains_through_id_and_target() {
        // B shares A's target, C shares B's ID: all three are one app.
        let out = finish(vec![
            Candidate::new(entry("a", "term"), Some("t".into())),
            Candidate::new(entry("b", "Terminal"), Some("t".into())),
            Candidate::new(entry("b", "terminal"), None),
        ]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "Terminal");
        assert_eq!(out[0].keywords, ["term"]);
    }

    #[test]
    fn keywords_are_trimmed_and_deduplicated() {
        let mut e = entry("x", "Files");
        e.keywords = vec![
            " files ".into(),
            String::new(),
            "Folder".into(),
            "folder".into(),
            " Nautilus".into(),
        ];
        normalize_keywords(&mut e);
        assert_eq!(e.keywords, ["Folder", "Nautilus"]);
    }

    #[test]
    fn name_quality_prefers_titles() {
        assert!(name_quality("Visual Editor") > name_quality("code.exe"));
        assert!(name_quality("Firefox") > name_quality("firefox_bin"));
        assert!(name_quality("Firefox") > name_quality("firefox"));
        assert!(name_quality("firefox") > name_quality(""));
        assert_eq!(name_quality("Calculator"), name_quality("Rechner"));
    }

    #[test]
    fn default_launch_options() {
        assert!(LaunchOptions::default().is_default());
        let options = LaunchOptions {
            elevated: true,
            ..LaunchOptions::default()
        };
        assert!(!options.is_default());
    }
}
