//! Linux: freedesktop `.desktop` entries.
//!
//! Discovery follows the Desktop Entry and Base Directory specifications: every
//! `applications` folder under `$XDG_DATA_HOME` and `$XDG_DATA_DIRS` (plus the Flatpak and Snap
//! export folders when the session did not add them) is scanned recursively; the first file
//! with a given desktop file ID wins, and a winning file with `Hidden=true` hides the ID.
//!
//! Launching is implemented here rather than through `gtk-launch` or `gio launch`: those
//! tools are not installed everywhere and cannot pass extra arguments, environment variables
//! or elevation. Spellbar expands `Exec` itself, wraps `Terminal=true` apps in the user's
//! terminal, uses D-Bus activation for `DBusActivatable=true` apps when no options are given,
//! and starts the process detached (see [`crate::process::spawn_detached`]).
//!
//! The applications for a file ([`handlers_for`]) come from its MIME type ([`mime`]) and the
//! associations of desktop entries and `mimeapps.list` files ([`associations`]). The
//! desktop files are read again for each request rather than keeping every entry's
//! `MimeType=` with the search snapshot: the request is rare, takes a few milliseconds, and
//! sees associations changed since the last scan, including those of entries hidden from
//! menus (`NoDisplay=true`), which exist precisely to open files.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use super::desktop_entry::{DesktopEntry, Locale};
use super::exec::{self, FieldCodes};
use super::{
    AppEntry, AppId, AppKind, Candidate, FileHandlers, IconRef, LaunchOptions, OpenTarget,
};
use crate::process::{Detached, spawn_detached};
use crate::{Error, Result};

mod associations;
mod icons;
mod mime;

pub(crate) use icons::{load_icon, render_svg};

/// How long to wait for a D-Bus activated application to answer before assuming it is
/// starting. Activation of a cold app can take several seconds.
const DBUS_ACTIVATION_TIMEOUT: Duration = Duration::from_secs(5);

/// Desktop entry depth limit below an `applications` folder.
const MAX_DEPTH: usize = 4;

/// Programs that run another program; their name says nothing about the application.
const WRAPPERS: &[&str] = &[
    "env",
    "flatpak",
    "sh",
    "bash",
    "dash",
    "zsh",
    "python",
    "python3",
    "perl",
    "java",
    "wine",
    "pkexec",
    "sudo",
    "gtk-launch",
    "gio",
    "xdg-open",
    "snap",
    "dbus-send",
    "gapplication",
];

/// The process environment that discovery depends on, injectable for tests.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScanEnv {
    /// Data directories in priority order (each may contain an `applications` folder).
    pub data_dirs: Vec<PathBuf>,
    /// The desktop environments from `$XDG_CURRENT_DESKTOP`.
    pub desktops: Vec<String>,
    /// The message locale.
    pub locale: Option<Locale>,
    /// The directories of `$PATH`.
    pub path: Vec<PathBuf>,
    /// Data directories whose entries are Flatpak exports.
    pub flatpak_dirs: Vec<PathBuf>,
    /// Data directories whose entries are Snap exports.
    pub snap_dirs: Vec<PathBuf>,
}

impl ScanEnv {
    /// Reads the environment of the current process.
    pub(crate) fn from_process() -> Self {
        Self::from_vars(|key| std::env::var(key).ok())
    }

    pub(crate) fn from_vars(get: impl Fn(&str) -> Option<String>) -> Self {
        let home = get("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
        let data_home = get("XDG_DATA_HOME")
            .filter(|v| Path::new(v).is_absolute())
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".local/share")));
        let system_dirs = get("XDG_DATA_DIRS")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());

        let user_flatpak = home
            .as_ref()
            .map(|h| h.join(".local/share/flatpak/exports/share"));
        let flatpak_dirs: Vec<PathBuf> = user_flatpak
            .into_iter()
            .chain([PathBuf::from("/var/lib/flatpak/exports/share")])
            .collect();
        let snap_dirs = vec![PathBuf::from("/var/lib/snapd/desktop")];

        let mut data_dirs: Vec<PathBuf> = Vec::new();
        let candidates = data_home
            .into_iter()
            .chain(std::env::split_paths(&system_dirs).filter(|p| p.is_absolute()))
            .chain(flatpak_dirs.iter().cloned())
            .chain(snap_dirs.iter().cloned());
        for dir in candidates {
            let dir = normalize_dir(&dir);
            if !data_dirs.contains(&dir) {
                data_dirs.push(dir);
            }
        }

        let desktops = get("XDG_CURRENT_DESKTOP")
            .map(|v| {
                v.split(':')
                    .filter(|d| !d.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let path = get("PATH")
            .map(|v| {
                std::env::split_paths(&v)
                    .filter(|p| p.is_absolute())
                    .collect()
            })
            .unwrap_or_default();
        Self {
            data_dirs,
            desktops,
            locale: Locale::from_env(&get),
            path,
            flatpak_dirs,
            snap_dirs,
        }
    }

    fn kind_of_dir(&self, data_dir: &Path) -> AppKind {
        if self.flatpak_dirs.iter().any(|d| d == data_dir) {
            AppKind::Flatpak
        } else if self.snap_dirs.iter().any(|d| d == data_dir) {
            AppKind::Snap
        } else {
            AppKind::DesktopEntry
        }
    }
}

fn normalize_dir(dir: &Path) -> PathBuf {
    // Trailing slashes are common in XDG_DATA_DIRS; components() drops them.
    dir.components().collect()
}

pub(crate) fn app_dirs() -> Vec<PathBuf> {
    ScanEnv::from_process()
        .data_dirs
        .iter()
        .map(|d| d.join("applications"))
        .collect()
}

#[expect(clippy::unnecessary_wraps, reason = "same signature on every platform")]
pub(crate) fn discover() -> Result<Vec<Candidate>> {
    Ok(scan(&ScanEnv::from_process()))
}

/// Which entries a scan keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Applications to list in search: entries with `NoDisplay=true` are left out.
    Menus,
    /// Applications that open files: entries hidden from menus are kept.
    Handlers,
}

/// Scans all data directories and evaluates the visible entries.
pub(crate) fn scan(env: &ScanEnv) -> Vec<Candidate> {
    scan_for(env, Purpose::Menus)
        .into_iter()
        .map(|(candidate, _)| candidate)
        .collect()
}

/// Scans all data directories for `purpose`; each candidate comes with its desktop entry.
fn scan_for(env: &ScanEnv, purpose: Purpose) -> Vec<(Candidate, DesktopEntry)> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut files = Vec::new();
    for data_dir in &env.data_dirs {
        let root = data_dir.join("applications");
        files.clear();
        collect_desktop_files(&root, &root, 0, &mut files);
        // Directory order is arbitrary; sort for deterministic results.
        files.sort();
        let kind = env.kind_of_dir(data_dir);
        for (id, path) in files.drain(..) {
            if !seen.insert(id.clone()) {
                continue; // Shadowed by a higher-priority directory.
            }
            let text = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(err) => {
                    log::debug!("skipping {}: {err}", path.display());
                    continue;
                }
            };
            match DesktopEntry::parse(&text) {
                Ok(entry) => {
                    if let Some(candidate) = evaluate_for(&entry, &id, &path, kind, env, purpose) {
                        out.push((candidate, entry));
                    }
                }
                Err(err) => log::debug!("skipping {}: {err}", path.display()),
            }
        }
    }
    out
}

/// Collects `(desktop file ID, path)` pairs below `root`.
fn collect_desktop_files(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    for item in read_dir.flatten() {
        let path = item.path();
        // Follow symlinks: Flatpak exports are symlinks into the app's files.
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            if depth < MAX_DEPTH {
                collect_desktop_files(root, &path, depth + 1, out);
            }
        } else if path.extension().is_some_and(|e| e == "desktop")
            && let Some(id) = desktop_file_id(root, &path)
        {
            out.push((id, path));
        }
    }
}

/// The desktop file ID: the path below `applications` with `/` replaced by `-`.
pub(crate) fn desktop_file_id(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = relative
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect();
    Some(parts?.join("-"))
}

/// Applies the visibility rules for menus and builds the entry, or returns `None` if it is
/// hidden.
#[cfg(test)]
pub(crate) fn evaluate(
    entry: &DesktopEntry,
    id: &str,
    path: &Path,
    dir_kind: AppKind,
    env: &ScanEnv,
) -> Option<Candidate> {
    evaluate_for(entry, id, path, dir_kind, env, Purpose::Menus)
}

/// Applies the visibility rules for `purpose` and builds the entry, or returns `None` if it
/// is hidden. `Hidden=true` means deleted and always hides an entry; `NoDisplay=true` only
/// keeps it out of menus.
pub(crate) fn evaluate_for(
    entry: &DesktopEntry,
    id: &str,
    path: &Path,
    dir_kind: AppKind,
    env: &ScanEnv,
    purpose: Purpose,
) -> Option<Candidate> {
    if entry.string("Type").as_deref() != Some("Application") {
        return None;
    }
    if entry.bool("Hidden") == Some(true)
        || (purpose == Purpose::Menus && entry.bool("NoDisplay") == Some(true))
    {
        return None;
    }
    if !shown_in(entry, &env.desktops) {
        return None;
    }
    if let Some(try_exec) = entry.string("TryExec").filter(|t| !t.trim().is_empty())
        && find_executable(try_exec.trim(), &env.path).is_none()
    {
        return None;
    }
    let dbus = entry.bool("DBusActivatable") == Some(true);
    let argv = match entry.string("Exec") {
        Some(value) => match exec::split(&value) {
            Ok(argv) => Some(argv),
            Err(err) => {
                log::debug!("skipping {}: {err}", path.display());
                return None;
            }
        },
        None if dbus => None,
        None => return None,
    };

    let locale = env.locale.as_ref();
    let name = entry.localized("Name", locale)?.trim().to_owned();
    if name.is_empty() {
        return None;
    }

    let mut keywords = Vec::new();
    keywords.extend(entry.string("Name"));
    keywords.extend(entry.localized("GenericName", locale));
    keywords.extend(entry.string("GenericName"));
    keywords.extend(entry.localized_list("Keywords", locale));
    keywords.extend(entry.list("Keywords"));
    if let Some(program) = argv.as_deref().and_then(program_name) {
        keywords.push(program);
    }

    let kind = if entry.raw("X-Flatpak").is_some() {
        AppKind::Flatpak
    } else if entry.raw("X-SnapInstanceName").is_some() {
        AppKind::Snap
    } else {
        dir_kind
    };

    // Identical command lines start the same application, whichever file describes it.
    let target = argv
        .as_ref()
        .map(|argv| exec::expand(argv, &FieldCodes::default()).join("\u{1f}"));

    let mut app = AppEntry {
        id: AppId::new(id),
        name,
        keywords,
        path: path.to_path_buf(),
        kind,
        description: entry
            .localized("Comment", locale)
            .filter(|c| !c.trim().is_empty()),
        icon: icon_ref(entry.string("Icon").as_deref()),
    };
    super::normalize_keywords(&mut app);
    Some(Candidate::new(app, target))
}

/// Applies `OnlyShowIn` and `NotShowIn` to the current desktops (compared case-insensitively).
fn shown_in(entry: &DesktopEntry, desktops: &[String]) -> bool {
    let matches = |list: Vec<String>| {
        list.iter().any(|item| {
            desktops
                .iter()
                .any(|desktop| desktop.eq_ignore_ascii_case(item))
        })
    };
    let only = entry.list("OnlyShowIn");
    if !only.is_empty() && !matches(only) {
        return false;
    }
    !matches(entry.list("NotShowIn"))
}

/// The program a command line runs, skipping wrappers like `env VAR=1`. `None` for wrappers
/// such as `flatpak run`, whose name is not the application's.
fn program_name(command: &[String]) -> Option<String> {
    let mut args = command.iter();
    let mut program = args.next()?;
    let mut base = basename(program);
    if base == "env" {
        loop {
            let arg = args.next()?;
            match arg.as_str() {
                // Options that take a value.
                "-u" | "--unset" | "-C" | "--chdir" | "-S" | "--split-string" => {
                    args.next();
                }
                _ if arg.starts_with('-') || arg.contains('=') => {}
                _ => {
                    program = arg;
                    break;
                }
            }
        }
        base = basename(program);
    }
    if WRAPPERS.contains(&base) || base.is_empty() {
        None
    } else {
        Some(base.to_owned())
    }
}

fn basename(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

fn icon_ref(icon: Option<&str>) -> IconRef {
    let Some(icon) = icon.map(str::trim).filter(|i| !i.is_empty()) else {
        return IconRef::None;
    };
    if Path::new(icon).is_absolute() {
        return IconRef::File(PathBuf::from(icon));
    }
    // The specification forbids extensions in icon names, but they occur in the wild.
    let name = [".png", ".svg", ".xpm"]
        .iter()
        .find_map(|ext| icon.strip_suffix(ext))
        .unwrap_or(icon);
    IconRef::Themed(name.to_owned())
}

/// Finds an executable by absolute path or in `path`.
pub(crate) fn find_executable(program: &str, path: &[PathBuf]) -> Option<PathBuf> {
    let is_executable = |p: &Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        let candidate = PathBuf::from(program);
        return (candidate.is_absolute() && is_executable(&candidate)).then_some(candidate);
    }
    path.iter()
        .map(|dir| dir.join(program))
        .find(|candidate| is_executable(candidate))
}

/// The applications for a file or folder: see [`super::handlers_for`] and the module
/// documentation.
pub(crate) fn handlers_for(path: &Path, installed: &[AppEntry]) -> Result<FileHandlers> {
    let env = ScanEnv::from_process();
    let db = mime::MimeDb::load(&env.data_dirs);
    let mime_type = db.detect(path)?;
    let lists: Vec<associations::MimeAppsList> =
        associations::mimeapps_paths(|key| std::env::var(key).ok(), &env.desktops, &env.data_dirs)
            .iter()
            .filter_map(|file| std::fs::read_to_string(file).ok())
            .map(|text| associations::MimeAppsList::parse(&text, |t| db.unalias(t)))
            .collect();
    let handlers = handler_entries(&env, &db);
    Ok(choose_handlers(
        &db.ancestors(&mime_type),
        &lists,
        &handlers,
        installed,
    ))
}

/// Every entry that may open files, with the canonical types of its `MimeType=` key.
fn handler_entries(env: &ScanEnv, db: &mime::MimeDb) -> Vec<(AppEntry, Vec<String>)> {
    scan_for(env, Purpose::Handlers)
        .into_iter()
        .map(|(candidate, entry)| {
            let mut types: Vec<String> = Vec::new();
            for mime_type in entry.list("MimeType") {
                let mime_type = db.unalias(&mime_type);
                if !mime_type.is_empty() && !types.contains(&mime_type) {
                    types.push(mime_type);
                }
            }
            (candidate.entry, types)
        })
        .collect()
}

/// Resolves the handlers of `chain` (a type and its parents) and turns their IDs into
/// entries, preferring the `installed` entry of the same ID.
pub(crate) fn choose_handlers(
    chain: &[String],
    lists: &[associations::MimeAppsList],
    handlers: &[(AppEntry, Vec<String>)],
    installed: &[AppEntry],
) -> FileHandlers {
    let declared: Vec<associations::Declared<'_>> = handlers
        .iter()
        .map(|(app, types)| associations::Declared {
            id: app.id.as_str(),
            mime_types: types,
        })
        .collect();
    let resolved = associations::resolve(chain, lists, &declared);
    let mut by_id: HashMap<&str, &AppEntry> = handlers
        .iter()
        .map(|(app, _)| (app.id.as_str(), app))
        .collect();
    by_id.extend(installed.iter().map(|app| (app.id.as_str(), app)));
    let entry = |id: &String| by_id.get(id.as_str()).map(|app| (*app).clone());
    FileHandlers {
        default: resolved.default.as_ref().and_then(entry),
        suggested: resolved.others.iter().filter_map(entry).collect(),
    }
}

/// Starts the entry with the path or URL in place of its file or URL field code (`%f`,
/// `%F`, `%u`, `%U`), which is how file managers open files with an application.
pub(crate) fn open_with(app: &AppEntry, target: OpenTarget<'_>) -> Result<()> {
    let argument = match target {
        OpenTarget::Path(path) => path.to_string_lossy().into_owned(),
        OpenTarget::Url(url) => url.to_owned(),
    };
    launch(
        app,
        &LaunchOptions {
            args: vec![argument],
            ..LaunchOptions::default()
        },
    )
}

pub(crate) fn can_run_elevated(app: &AppEntry) -> bool {
    app.kind == AppKind::DesktopEntry
        && find_executable("pkexec", &ScanEnv::from_process().path).is_some()
}

pub(crate) fn launch(app: &AppEntry, options: &LaunchOptions) -> Result<()> {
    let text = std::fs::read_to_string(&app.path).map_err(|err| Error::io(&app.path, err))?;
    let entry = DesktopEntry::parse(&text).map_err(|err| Error::Parse {
        path: app.path.clone(),
        message: err.to_string(),
    })?;
    let exec = entry.string("Exec");

    if entry.bool("DBusActivatable") == Some(true) && options.is_default() {
        match dbus_activate(app.id.as_str()) {
            Ok(()) => return Ok(()),
            Err(err) if exec.is_some() => {
                log::info!("D-Bus activation of {} failed, using Exec: {err}", app.id);
            }
            Err(err) => return Err(err),
        }
    }

    let exec = exec.ok_or_else(|| Error::launch(&app.name, "the entry has no Exec key"))?;
    let argv = exec::split(&exec).map_err(|err| Error::launch(&app.name, err))?;
    let icon = entry.string("Icon");
    let codes = FieldCodes {
        args: &options.args,
        icon: icon.as_deref(),
        name: &app.name,
        desktop_file: Some(&app.path),
    };
    let mut argv = exec::expand(&argv, &codes);
    let path = ScanEnv::from_process().path;
    if entry.bool("Terminal") == Some(true) {
        argv = terminal_command(argv, std::env::var("TERMINAL").ok().as_deref(), &path)
            .ok_or_else(|| Error::launch(&app.name, "no terminal emulator found"))?;
    }
    let mut env = options.env.as_slice();
    let elevated_env;
    if options.elevated {
        if find_executable("pkexec", &path).is_none() {
            return Err(Error::unsupported(
                "running as administrator needs pkexec (polkit)",
            ));
        }
        argv = pkexec_command(argv, &options.env, |key| std::env::var(key).ok());
        // pkexec clears the environment; the variables are passed through `env` instead.
        elevated_env = Vec::new();
        env = &elevated_env;
    }
    let entry_dir = entry
        .string("Path")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from);
    let working_dir = options.working_dir.as_deref().or(entry_dir.as_deref());
    spawn_detached(
        &Detached {
            argv: &argv,
            env,
            working_dir,
        },
        &app.name,
    )
}

/// Known terminals and the arguments that precede the command to run.
const TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("x-terminal-emulator", &["-e"]),
    ("kgx", &["--"]),
    ("ptyxis", &["--"]),
    ("gnome-terminal", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("tilix", &["-e"]),
    ("terminator", &["-x"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("wezterm", &["start", "--"]),
    ("ghostty", &["-e"]),
    ("xterm", &["-e"]),
];

/// Wraps a command line so it runs in a terminal: `$TERMINAL` first, then the first known
/// terminal found in `path`.
pub(crate) fn terminal_command(
    argv: Vec<String>,
    terminal_var: Option<&str>,
    path: &[PathBuf],
) -> Option<Vec<String>> {
    let prefix_for = |program: &str| -> Vec<String> {
        let base = basename(program);
        let flags = TERMINALS
            .iter()
            .find(|(name, _)| *name == base)
            .map_or(&["-e"][..], |t| t.1);
        std::iter::once(program.to_owned())
            .chain(flags.iter().map(|a| (*a).to_owned()))
            .collect()
    };
    let mut prefix = None;
    if let Some(terminal) = terminal_var.map(str::trim).filter(|t| !t.is_empty())
        && find_executable(terminal, path).is_some()
    {
        prefix = Some(prefix_for(terminal));
    }
    if prefix.is_none() {
        prefix = TERMINALS
            .iter()
            .find(|(name, _)| find_executable(name, path).is_some())
            .map(|(name, _)| prefix_for(name));
    }
    let mut command = prefix?;
    command.extend(argv);
    Some(command)
}

/// Variables a graphical program needs to reach the user's session; pkexec removes them.
const SESSION_VARS: &[&str] = &[
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Builds `pkexec env VAR=value... argv`, keeping the session variables and adding `extra`.
pub(crate) fn pkexec_command(
    argv: Vec<String>,
    extra: &[(String, String)],
    get: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut command = vec!["pkexec".to_owned(), "env".to_owned()];
    for key in SESSION_VARS {
        if let Some(value) = get(key).filter(|v| !v.is_empty()) {
            command.push(format!("{key}={value}"));
        }
    }
    command.extend(extra.iter().map(|(key, value)| format!("{key}={value}")));
    command.extend(argv);
    command
}

/// Activates an application through `org.freedesktop.Application.Activate`.
fn dbus_activate(app_id: &str) -> Result<()> {
    let name = app_id.strip_suffix(".desktop").unwrap_or(app_id).to_owned();
    let path = format!("/{}", name.replace('.', "/").replace('-', "_"));
    let (sender, receiver) = mpsc::channel();
    let thread_name = name.clone();
    std::thread::Builder::new()
        .name("spellbar-dbus-activate".into())
        .spawn(move || {
            let result = (|| -> zbus::Result<()> {
                let connection = zbus::blocking::Connection::session()?;
                let platform_data: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
                connection.call_method(
                    Some(thread_name.as_str()),
                    path.as_str(),
                    Some("org.freedesktop.Application"),
                    "Activate",
                    &(platform_data,),
                )?;
                Ok(())
            })();
            let _ = sender.send(result);
        })
        .map_err(|err| Error::os("D-Bus activation", err))?;
    match receiver.recv_timeout(DBUS_ACTIVATION_TIMEOUT) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(Error::os("D-Bus activation", err)),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            log::debug!("{name} is still starting after D-Bus activation");
            Ok(())
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::os(
            "D-Bus activation",
            "worker thread ended unexpectedly",
        )),
    }
}

#[cfg(test)]
mod tests;
