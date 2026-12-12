//! Handing things to the desktop: opening URLs and files with their default application,
//! and revealing files in the file manager.

use std::path::Path;

use crate::{Error, Result};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(windows)]
use win as sys;

/// Opens the file manager at the folder containing `path`, with the item selected.
///
/// - macOS: Finder via `NSWorkspace activateFileViewerSelectingURLs:`.
/// - Windows: Explorer via `SHOpenFolderAndSelectItems`, falling back to `explorer /select,`.
/// - Linux: the `org.freedesktop.FileManager1.ShowItems` D-Bus method, which most file
///   managers implement, falling back to opening the parent folder with `xdg-open`.
pub fn reveal(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::io(path, std::io::ErrorKind::NotFound.into()));
    }
    let path = std::path::absolute(path).map_err(|err| Error::io(path, err))?;
    reveal_impl(&path)
}

/// The longest URL [`open_url`] accepts. Browsers handle more, but nothing a launcher opens
/// legitimately comes close, and some platform APIs fail silently on very long input.
pub const MAX_URL_LEN: usize = 32 * 1024;

/// Opens a URL with the application registered for its scheme: web pages in the default
/// browser, `mailto:` in the mail app, custom schemes in the app that claims them.
///
/// The URL must be absolute (`scheme:rest`) and already percent-encoded: no spaces or control
/// characters. Schemes have at least two characters, so a Windows path such as `C:\x` is
/// rejected instead of being opened as a file.
///
/// - macOS: `NSWorkspace openURL:`.
/// - Windows: `ShellExecuteExW` with the `open` verb.
/// - Linux: `xdg-open`.
pub fn open_url(url: &str) -> Result<()> {
    let url = validate_url(url)?;
    open_url_impl(url)
}

/// Opens a file or folder with its default application (folders in the file manager).
pub fn open_path(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::io(path, std::io::ErrorKind::NotFound.into()));
    }
    let path = std::path::absolute(path).map_err(|err| Error::io(path, err))?;
    open_path_impl(&path)
}

/// Opens a text file for editing, never running it, which [`open_path`] may do with
/// scripts and batch files.
///
/// - macOS: the default text editor (`open -t`).
/// - Windows: the file type's `edit` verb, which opens scripts in an editor, else Notepad.
/// - Linux: `xdg-open`; desktops open scripts in the text editor that handles their type.
pub fn edit_file(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(Error::io(path, std::io::ErrorKind::NotFound.into()));
    }
    let path = std::path::absolute(path).map_err(|err| Error::io(path, err))?;
    edit_file_impl(&path)
}

/// Checks that `url` is an absolute, percent-encoded URL and returns it trimmed.
pub fn validate_url(url: &str) -> Result<&str> {
    let url = url.trim();
    let invalid = |why: &str| Err(Error::InvalidUrl(format!("{why}: {url:?}")));
    if url.len() > MAX_URL_LEN {
        return Err(Error::InvalidUrl(format!(
            "longer than {MAX_URL_LEN} bytes"
        )));
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return invalid("no scheme");
    };
    let mut chars = scheme.chars();
    let starts_with_letter = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    if !starts_with_letter
        || scheme.len() < 2
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return invalid("no valid scheme");
    }
    if rest.is_empty() {
        return invalid("nothing after the scheme");
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return invalid("spaces and control characters must be percent-encoded");
    }
    Ok(url)
}

/// The user's shell, which runs what the run dialog is given (RUN-1): `$SHELL` on Unix
/// (`/bin/sh` without it), `%ComSpec%` on Windows (`cmd.exe` without it).
pub fn user_shell() -> String {
    let (variable, fallback) = if cfg!(windows) {
        ("ComSpec", "cmd.exe")
    } else {
        ("SHELL", "/bin/sh")
    };
    std::env::var(variable)
        .ok()
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// Program and arguments that run `command` with `shell`. Unix shells run it as a login
/// shell, so the `PATH` of the user's profile applies (applications started from a desktop
/// often have a shorter one); with `keep_open` the shell stays for more commands afterwards,
/// for a terminal window. `cmd.exe` gets `/C`, or `/K` to stay; PowerShell `-Command`, with
/// `-NoExit` to stay.
pub fn shell_argv(shell: &str, command: &str, keep_open: bool) -> Vec<String> {
    // The program's name without folder and extension, whatever the separators.
    let file = shell.rsplit(['/', '\\']).next().unwrap_or(shell);
    let name = file
        .rsplit_once('.')
        .map_or(file, |(stem, _)| stem)
        .to_ascii_lowercase();
    match name.as_str() {
        "cmd" => vec![
            shell.to_owned(),
            "/D".into(),
            if keep_open { "/K" } else { "/C" }.into(),
            command.to_owned(),
        ],
        "powershell" | "pwsh" => {
            let mut argv = vec![shell.to_owned(), "-NoLogo".into()];
            if keep_open {
                argv.push("-NoExit".into());
            }
            argv.extend(["-Command".into(), command.to_owned()]);
            argv
        }
        _ => {
            let script = if keep_open {
                // A new line rather than `;` ends the command in every shell, fish included.
                format!("{command}\nexec {}", quote_sh(shell))
            } else {
                command.to_owned()
            };
            vec![shell.to_owned(), "-l".into(), "-c".into(), script]
        }
    }
}

/// `text` quoted for a POSIX shell.
fn quote_sh(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:,@".contains(c))
    {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Runs `command` in the user's shell ([`user_shell`], [`shell_argv`]), detached from Spellbar
/// and without a window of its own, in `working_dir`. Programs with windows show them as
/// usual. Returns once the shell started; what the command does afterwards is not reported.
pub fn run_command(command: &str, working_dir: Option<&Path>) -> Result<()> {
    let argv = shell_argv(&user_shell(), command, false);
    run_command_impl(&argv, working_dir, command)
}

#[cfg(unix)]
fn run_command_impl(argv: &[String], working_dir: Option<&Path>, target: &str) -> Result<()> {
    use std::os::unix::process::CommandExt as _;
    let Some((program, arguments)) = argv.split_first() else {
        return Err(Error::launch(target, "empty command line"));
    };
    let mut command = std::process::Command::new(program);
    // Its own process group, so signals to Spellbar's group do not reach it.
    command
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .env_remove("DESKTOP_STARTUP_ID")
        .env_remove("XDG_ACTIVATION_TOKEN");
    if let Some(dir) = working_dir.filter(|dir| dir.is_dir()) {
        command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .map_err(|err| Error::launch(target, format!("cannot run {program}: {err}")))?;
    // Waited for, so it never lingers as a zombie.
    std::thread::Builder::new()
        .name("spellbar-run".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let _ = child.wait();
        })
        .map(drop)
        .map_err(|err| Error::launch(target, err))
}

#[cfg(windows)]
fn run_command_impl(argv: &[String], working_dir: Option<&Path>, target: &str) -> Result<()> {
    use std::os::windows::process::CommandExt as _;
    /// No console window for the shell; programs it starts open their own windows.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    let Some((program, arguments)) = argv.split_first() else {
        return Err(Error::launch(target, "empty command line"));
    };
    let mut command = std::process::Command::new(program);
    command
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    if let Some(dir) = working_dir.filter(|dir| dir.is_dir()) {
        command.current_dir(dir);
    }
    command
        .spawn()
        .map(drop)
        .map_err(|err| Error::launch(target, format!("cannot run {program}: {err}")))
}

#[cfg(not(any(unix, windows)))]
fn run_command_impl(_argv: &[String], _working_dir: Option<&Path>, _target: &str) -> Result<()> {
    Err(Error::unsupported("running commands"))
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn reveal_impl(path: &Path) -> Result<()> {
    sys::reveal(path)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn open_url_impl(url: &str) -> Result<()> {
    sys::open_url(url)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn open_path_impl(path: &Path) -> Result<()> {
    sys::open_path(path)
}

#[cfg(target_os = "linux")]
fn edit_file_impl(path: &Path) -> Result<()> {
    sys::open_path(path)
}

#[cfg(any(target_os = "macos", windows))]
fn edit_file_impl(path: &Path) -> Result<()> {
    sys::edit_file(path)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn edit_file_impl(_path: &Path) -> Result<()> {
    Err(Error::unsupported("editing files on this platform"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn reveal_impl(_path: &Path) -> Result<()> {
    Err(Error::unsupported("revealing files on this platform"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_url_impl(_url: &str) -> Result<()> {
    Err(Error::unsupported("opening URLs on this platform"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_path_impl(_path: &Path) -> Result<()> {
    Err(Error::unsupported("opening files on this platform"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_get_their_own_arguments() {
        assert_eq!(
            shell_argv("/bin/zsh", "ls -la", false),
            ["/bin/zsh", "-l", "-c", "ls -la"]
        );
        assert_eq!(
            shell_argv("/usr/bin/fish", "htop", true),
            ["/usr/bin/fish", "-l", "-c", "htop\nexec /usr/bin/fish"]
        );
        assert_eq!(
            shell_argv("/opt/my shell/sh", "x", true)[3],
            "x\nexec '/opt/my shell/sh'"
        );
        assert_eq!(
            shell_argv(r"C:\Windows\System32\cmd.exe", "dir", false)[1..],
            ["/D", "/C", "dir"]
        );
        assert_eq!(shell_argv("cmd.exe", "dir", true)[2], "/K");
        assert_eq!(
            shell_argv("pwsh", "Get-Date", true),
            ["pwsh", "-NoLogo", "-NoExit", "-Command", "Get-Date"]
        );
        assert_eq!(quote_sh("it's"), r"'it'\''s'");
    }

    #[cfg(unix)]
    #[test]
    fn runs_commands_in_the_shell() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = dir.path().join("ran");
        run_command(&format!("echo hi > {}", marker.display()), Some(dir.path())).expect("starts");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !marker.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "the command did not run"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn reveal_rejects_missing_paths() {
        let err = reveal(Path::new("/nonexistent/spellbar/file")).expect_err("must fail");
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }

    #[test]
    fn edit_file_rejects_missing_files_and_folders() {
        let err = edit_file(Path::new("/nonexistent/spellbar/file")).expect_err("must fail");
        assert!(matches!(err, Error::Io { .. }), "{err}");
        let dir = std::env::temp_dir();
        assert!(edit_file(&dir).is_err());
    }

    #[test]
    fn open_path_rejects_missing_paths() {
        let err = open_path(Path::new("/nonexistent/spellbar/file")).expect_err("must fail");
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }

    #[test]
    fn accepts_absolute_urls() {
        for url in [
            "https://example.com/a?b=c#d",
            "  http://localhost:8080/  ",
            "mailto:someone@example.com",
            "x-custom+app.v2:open?id=1",
            "file:///tmp/a%20b",
        ] {
            assert_eq!(validate_url(url).expect(url), url.trim());
        }
    }

    #[test]
    fn rejects_what_is_not_an_absolute_url() {
        for url in [
            "",
            "example.com",
            "C:\\Windows\\notepad.exe",
            "1http://x",
            "ht tp://x",
            "https:",
            "https://example.com/a b",
            "https://example.com/\nx",
            "-https://x",
        ] {
            let err = validate_url(url).expect_err(url);
            assert!(matches!(err, Error::InvalidUrl(_)), "{url}: {err}");
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
        assert!(validate_url(&long).is_err());
    }
}
