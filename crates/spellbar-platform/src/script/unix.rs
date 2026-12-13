//! Scripts on macOS and Linux: the file runs itself through its shebang line, in a process
//! group of its own, with the login shell's `PATH`.

use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::{Launch, LaunchError};
use crate::Error;

/// Nothing to keep besides the process ID, which is also the process group's ID.
#[derive(Debug)]
pub(super) struct Tree;

/// Variables that describe Spellbar's own launch and must not leak into scripts.
const SCRUBBED_ENV: &[&str] = &["DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN"];

/// How long the login shell may take to report its `PATH`. Shells with heavy startup files
/// take a second or two; one that waits for input never answers.
const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(5);

/// Marks the `PATH` in the login shell's output, which may also contain greetings.
const MARKER: &str = "__SPELLBAR_PATH__";

pub(super) fn spawn(launch: &Launch<'_>) -> Result<(Child, Tree), LaunchError> {
    if !is_executable(launch.script) {
        return Err(LaunchError::NotExecutable(launch.script.to_path_buf()));
    }
    let mut command = Command::new(launch.script);
    command
        .args(launch.args)
        .current_dir(launch.working_dir)
        .stdin(if launch.stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for key in SCRUBBED_ENV {
        command.env_remove(key);
    }
    if let Some(path) = script_path() {
        command.env("PATH", path);
    }
    for (key, value) in launch.env {
        command.env(key, value);
    }
    let child = command.spawn().map_err(|source| LaunchError::Spawn {
        program: launch.script.display().to_string(),
        source,
    })?;
    Ok((child, Tree))
}

pub(super) fn terminate(pid: u32, _tree: &Tree) {
    signal_group(pid, libc::SIGTERM);
}

pub(super) fn kill(pid: u32, _tree: &Tree) {
    signal_group(pid, libc::SIGKILL);
}

fn signal_group(pid: u32, signal: libc::c_int) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    // SAFETY: kill has no memory-safety preconditions; a negative ID addresses the process
    // group that `spawn` created with the script as its leader.
    let result = unsafe { libc::kill(-pid, signal) };
    if result != 0 {
        log::debug!(
            "cannot signal script group {pid}: {}",
            std::io::Error::last_os_error()
        );
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the same signature as on Windows, where it can fail"
)]
pub(super) fn interpreter(script: &Path) -> Result<Vec<OsString>, LaunchError> {
    Ok(vec![script.as_os_str().to_owned()])
}

pub(super) fn is_executable(script: &Path) -> bool {
    std::fs::metadata(script)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

pub(super) fn make_executable(script: &Path) -> crate::Result<()> {
    let meta = std::fs::metadata(script).map_err(|err| Error::io(script, err))?;
    let mode = meta.permissions().mode();
    // Execute wherever read is allowed, as `chmod +x` does with a typical umask.
    let wanted = mode | ((mode & 0o444) >> 2);
    if wanted != mode {
        std::fs::set_permissions(script, std::fs::Permissions::from_mode(wanted))
            .map_err(|err| Error::io(script, err))?;
    }
    Ok(())
}

pub(super) fn prepare_environment() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let spawned = std::thread::Builder::new()
            .name("login-path".into())
            .spawn(|| {
                let _ = script_path();
            });
        if let Err(error) = spawned {
            log::warn!("cannot resolve the login shell's PATH in the background: {error}");
        }
    });
}

/// The `PATH` scripts run with: the login shell's folders, then the ones Spellbar has that the
/// shell does not. Resolved once; callers wait while another thread resolves it.
fn script_path() -> Option<&'static OsStr> {
    static PATH: OnceLock<Option<OsString>> = OnceLock::new();
    PATH.get_or_init(|| {
        let started = Instant::now();
        let current = std::env::var_os("PATH").unwrap_or_default();
        let login = login_shell_path();
        match &login {
            Some(_) => log::debug!("login shell PATH resolved in {:?}", started.elapsed()),
            None => log::info!("using Spellbar's own PATH for scripts"),
        }
        merge_paths(login.as_deref(), &current, &fallback_dirs())
    })
    .as_deref()
}

/// Folders where package managers put programs, for when the login shell cannot be asked.
fn fallback_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        dirs.extend(["/opt/homebrew/bin", "/opt/homebrew/sbin"].map(PathBuf::from));
    }
    dirs.extend(["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".local/bin"));
    }
    dirs.retain(|dir| dir.is_dir());
    dirs
}

/// `login`'s folders, then those of `current` and `fallback` that are not in it yet.
pub(super) fn merge_paths(
    login: Option<&OsStr>,
    current: &OsStr,
    fallback: &[PathBuf],
) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |dir: PathBuf| {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    login
        .into_iter()
        .flat_map(std::env::split_paths)
        .for_each(&mut add);
    std::env::split_paths(current).for_each(&mut add);
    fallback.iter().cloned().for_each(&mut add);
    std::env::join_paths(dirs).ok()
}

/// Asks the user's login shell for its `PATH`: interactive first, since many people set it
/// in `.bashrc` or `.zshrc`, then non-interactive for shells that refuse.
fn login_shell_path() -> Option<OsString> {
    let shell = user_shell()?;
    let print = format!("printf '\\n{MARKER}%s{MARKER}\\n' \"$PATH\"");
    [&["-l", "-i", "-c"][..], &["-l", "-c"][..]]
        .into_iter()
        .find_map(|flags| {
            let output = run_with_timeout(&shell, flags, &print, LOGIN_SHELL_TIMEOUT)?;
            parse_marked(&output)
        })
}

/// The user's shell: `$SHELL`, else the password database's entry.
fn user_shell() -> Option<PathBuf> {
    if let Some(shell) = std::env::var_os("SHELL").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(shell));
    }
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    // SAFETY: an all-zero passwd is a valid value for getpwuid_r to fill in.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: getuid cannot fail. getpwuid_r writes only into `entry` and `buffer`, whose
    // length it is given; its strings point into `buffer`, which outlives their use here.
    unsafe {
        let status = libc::getpwuid_r(
            libc::getuid(),
            &raw mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &raw mut result,
        );
        if status != 0 || result.is_null() || entry.pw_shell.is_null() {
            return None;
        }
        let shell = std::ffi::CStr::from_ptr(entry.pw_shell);
        Some(PathBuf::from(OsStr::from_bytes(shell.to_bytes())))
    }
}

/// Runs `shell flags… script` without a terminal and returns its standard output, or `None`
/// when it fails or takes longer than `timeout` (then it is killed with its group).
fn run_with_timeout(
    shell: &Path,
    flags: &[&str],
    script: &str,
    timeout: Duration,
) -> Option<Vec<u8>> {
    let mut child = Command::new(shell)
        .args(flags)
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("TERM", "dumb")
        .process_group(0)
        .spawn()
        .inspect_err(|error| log::debug!("cannot start {}: {error}", shell.display()))
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("login-path-read".into())
        .spawn(move || {
            let mut output = Vec::new();
            let _ = stdout.read_to_end(&mut output);
            let _ = sender.send(output);
        })
        .ok()?;
    let output = receiver.recv_timeout(timeout).ok();
    if output.is_none() {
        log::warn!(
            "{} took longer than {timeout:?} to report its PATH",
            shell.display()
        );
        if let Ok(pid) = libc::pid_t::try_from(child.id()) {
            // SAFETY: see `signal_group`.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
    }
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    output
}

/// The text between the two markers.
pub(super) fn parse_marked(output: &[u8]) -> Option<OsString> {
    let marker = MARKER.as_bytes();
    let start = find(output, marker)? + marker.len();
    let end = start + find(&output[start..], marker)?;
    let path = &output[start..end];
    (!path.is_empty()).then(|| OsStr::from_bytes(path).to_owned())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
