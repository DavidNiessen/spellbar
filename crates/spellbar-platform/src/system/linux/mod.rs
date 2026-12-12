//! Linux: logind and desktop session managers over D-Bus, the freedesktop trash, desktop
//! appearance settings and `UDisks2`.
//!
//! | Command | Available when |
//! | --- | --- |
//! | Lock screen | a screen saver service runs, or logind knows the user's session |
//! | Sleep | logind allows suspending (`CanSuspend` is `yes` or `challenge`) |
//! | Restart, shut down | logind allows it; without logind, a session manager runs |
//! | Log out | a session manager runs, or logind knows the user's session |
//! | Empty trash, open trash | the home folder is known |
//! | Toggle appearance | GNOME 42+ with `gsettings`, or KDE Plasma with its theme tools |
//! | Eject all disks | `UDisks2` is running or can be started |

use std::ffi::OsStr;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::{Appearance, SystemCommand, TrashInfo};
use crate::apps::linux::find_executable;
use crate::process::spawn_helper;
use crate::{Error, Result};

mod appearance;
pub(super) mod automation;
mod disks;
mod session;
mod trash;

use session::{EndSession, Logind, PROBE_TIMEOUT, connect};
use trash::Trash;

pub(super) fn available() -> Vec<SystemCommand> {
    Probe::run().commands()
}

pub(super) fn run(command: SystemCommand) -> Result<()> {
    match command {
        SystemCommand::LockScreen => session::lock_screen(),
        SystemCommand::Sleep => session::suspend(),
        SystemCommand::Restart => session::end_session(EndSession::Restart),
        SystemCommand::ShutDown => session::end_session(EndSession::PowerOff),
        SystemCommand::LogOut => session::end_session(EndSession::LogOut),
        SystemCommand::EmptyTrash => Trash::current().empty(),
        SystemCommand::OpenTrash => open_trash(),
        SystemCommand::ToggleAppearance => super::toggle_appearance(),
        SystemCommand::EjectAll => disks::eject_all(),
    }
}

#[allow(clippy::unnecessary_wraps, reason = "same signature on every platform")]
pub(super) fn trash_info() -> Result<TrashInfo> {
    Ok(Trash::current().info())
}

pub(super) fn move_to_trash(path: &std::path::Path) -> Result<()> {
    trash::put(path).map(drop)
}

pub(super) fn appearance() -> Result<Appearance> {
    appearance::read()
}

pub(super) fn set_appearance(appearance: Appearance) -> Result<()> {
    appearance::set(appearance)
}

/// What the system and session offer, gathered once for [`available`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "one flag per probed service")]
struct Probe {
    /// `None` when logind is not reachable.
    logind: Option<Logind>,
    screen_saver: bool,
    session_manager: bool,
    trash: bool,
    appearance: bool,
    udisks: bool,
}

impl Probe {
    fn run() -> Self {
        let system = connect(true, PROBE_TIMEOUT)
            .inspect_err(|err| log::debug!("no system bus: {err}"))
            .ok();
        let session = connect(false, PROBE_TIMEOUT)
            .inspect_err(|err| log::debug!("no session bus: {err}"))
            .ok();
        Self {
            logind: system.as_ref().and_then(Logind::probe),
            screen_saver: session.as_ref().is_some_and(session::has_screen_saver),
            session_manager: session
                .as_ref()
                .is_some_and(|s| !session::running_session_managers(s).is_empty()),
            trash: Trash::home_files().is_some(),
            appearance: appearance::can_set(),
            udisks: system
                .as_ref()
                .is_some_and(|s| session::is_reachable(s, disks::SERVICE)),
        }
    }

    fn commands(&self) -> Vec<SystemCommand> {
        let logind_session = self.logind.is_some_and(|l| l.session);
        // Session managers end up asking logind, so its answer wins when it is reachable.
        let power = |ability: fn(&Logind) -> session::Ability| {
            self.logind
                .as_ref()
                .map_or(self.session_manager, |l| ability(l).is_usable())
        };
        SystemCommand::ALL
            .into_iter()
            .filter(|command| match command {
                SystemCommand::LockScreen => self.screen_saver || logind_session,
                SystemCommand::Sleep => self.logind.is_some_and(|l| l.suspend.is_usable()),
                SystemCommand::Restart => power(|l| l.reboot),
                SystemCommand::ShutDown => power(|l| l.power_off),
                SystemCommand::LogOut => self.session_manager || logind_session,
                SystemCommand::EmptyTrash | SystemCommand::OpenTrash => self.trash,
                SystemCommand::ToggleAppearance => self.appearance,
                SystemCommand::EjectAll => self.udisks,
            })
            .collect()
    }
}

/// Opens the trash in the file manager through `org.freedesktop.FileManager1`, or opens the
/// home trash folder with `xdg-open` when no file manager offers that interface.
fn open_trash() -> Result<()> {
    let shown = connect(false, PROBE_TIMEOUT).and_then(|conn| {
        conn.call_method(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            Some("org.freedesktop.FileManager1"),
            "ShowFolders",
            &(vec!["trash:///"], ""),
        )
        .map(drop)
    });
    match shown {
        Ok(()) => Ok(()),
        Err(err) => {
            log::debug!("FileManager1.ShowFolders failed, opening the folder instead: {err}");
            let files = Trash::home_files()
                .ok_or_else(|| Error::unsupported("the trash without a home folder"))?;
            // The specification lets implementations create the home trash when needed.
            if let Some(trash) = files.parent() {
                for dir in [files.clone(), trash.join("info")] {
                    std::fs::DirBuilder::new()
                        .recursive(true)
                        .mode(0o700)
                        .create(&dir)
                        .map_err(|err| Error::io(&dir, err))?;
                }
            }
            spawn_helper("xdg-open", &[files.as_os_str()])
        }
    }
}

/// Finds a program in `$PATH`.
fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    find_executable(name, &dirs)
}

/// Runs a short-lived helper program and returns its standard output. Fails if it cannot be
/// started or exits with an error, with its error output in the message.
fn run_tool(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args.iter().map(OsStr::new))
        .stdin(Stdio::null())
        .output()
        .map_err(|err| Error::launch(program, err))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(Error::launch(
            program,
            format!("{}: {}", output.status, stderr.trim()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::session::Ability;
    use super::*;

    fn logind(suspend: Ability, reboot: Ability, power_off: Ability, session: bool) -> Logind {
        Logind {
            suspend,
            reboot,
            power_off,
            session,
        }
    }

    #[test]
    fn full_desktop_offers_everything() {
        let probe = Probe {
            logind: Some(logind(Ability::Yes, Ability::Yes, Ability::Challenge, true)),
            screen_saver: true,
            session_manager: true,
            trash: true,
            appearance: true,
            udisks: true,
        };
        assert_eq!(probe.commands(), SystemCommand::ALL);
    }

    #[test]
    fn nothing_is_offered_without_services() {
        let probe = Probe::default();
        assert!(probe.commands().is_empty(), "{:?}", probe.commands());
    }

    #[test]
    fn logind_decides_power_commands() {
        let probe = Probe {
            logind: Some(logind(
                Ability::NotApplicable,
                Ability::No,
                Ability::Yes,
                false,
            )),
            session_manager: true,
            trash: true,
            ..Probe::default()
        };
        assert_eq!(
            probe.commands(),
            [
                SystemCommand::ShutDown,
                SystemCommand::LogOut,
                SystemCommand::EmptyTrash,
                SystemCommand::OpenTrash
            ]
        );
    }

    #[test]
    fn session_manager_alone_offers_restart_and_shut_down() {
        let probe = Probe {
            session_manager: true,
            ..Probe::default()
        };
        assert_eq!(
            probe.commands(),
            [
                SystemCommand::Restart,
                SystemCommand::ShutDown,
                SystemCommand::LogOut
            ]
        );
    }

    #[test]
    fn logind_session_allows_locking_and_logging_out() {
        let probe = Probe {
            logind: Some(logind(Ability::No, Ability::No, Ability::No, true)),
            ..Probe::default()
        };
        assert_eq!(
            probe.commands(),
            [SystemCommand::LockScreen, SystemCommand::LogOut]
        );
    }

    #[test]
    fn run_tool_reports_failures() {
        let err = run_tool("sh", &["-c", "echo oops >&2; exit 3"]).expect_err("must fail");
        assert!(err.to_string().contains("oops"), "{err}");
        assert_eq!(run_tool("sh", &["-c", "printf ok"]).expect("runs"), "ok");
        assert!(run_tool("/nonexistent/spellbar-tool", &[]).is_err());
    }
}
