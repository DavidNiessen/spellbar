//! The sound of an alert the app shows in place of a notification: the one a timer's
//! notification would have played.

/// Plays the system's alarm sound without waiting for it: “Glass” on macOS, the
/// `alarm-clock-elapsed` sound of the freedesktop sound theme on Linux (through
/// `canberra-gtk-play`, else `pw-play` or `paplay`), the default beep on Windows.
/// Returns whether a sound was started; without a sound player it logs why not.
pub fn play_alert_sound() -> bool {
    imp::play()
}

#[cfg(target_os = "linux")]
mod imp {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use crate::process::spawn_helper;

    /// The sound's name in the freedesktop sound theme.
    const NAME: &str = "alarm-clock-elapsed";
    /// Files of the freedesktop theme to play when `canberra-gtk-play` is missing, best first.
    const FILES: &[&str] = &["alarm-clock-elapsed.oga", "complete.oga", "bell.oga"];
    /// Players of a sound file, best first.
    const PLAYERS: &[&str] = &["pw-play", "paplay"];

    pub(super) fn play() -> bool {
        // Knows the user's sound theme and whether event sounds are turned off.
        let args = [OsStr::new("--id"), OsStr::new(NAME)];
        if spawn_helper("canberra-gtk-play", &args).is_ok() {
            return true;
        }
        let Some(file) = theme_file() else {
            log::info!("no alert sound: neither canberra-gtk-play nor the freedesktop sounds");
            return false;
        };
        let played = PLAYERS
            .iter()
            .any(|player| spawn_helper(player, &[file.as_os_str()]).is_ok());
        if !played {
            log::info!("no alert sound: no player for {}", file.display());
        }
        played
    }

    /// The first of [`FILES`] in the freedesktop sound theme's folder of a data directory.
    fn theme_file() -> Option<PathBuf> {
        let home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")));
        let system = std::env::var_os("XDG_DATA_DIRS")
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let dirs: Vec<PathBuf> = home
            .into_iter()
            .chain(std::env::split_paths(&system))
            .collect();
        FILES.iter().find_map(|file| {
            dirs.iter()
                .map(|dir| dir.join("sounds/freedesktop/stereo").join(file))
                .find(|path| path.is_file())
        })
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::process::{Command, Stdio};

    /// A sound every Mac has.
    const FILE: &str = "/System/Library/Sounds/Glass.aiff";

    pub(super) fn play() -> bool {
        let spawned = Command::new("/usr/bin/afplay")
            .arg(FILE)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                // Waited for, so it does not linger as a zombie.
                std::thread::spawn(move || child.wait());
                true
            }
            Err(error) => {
                log::warn!("could not play the alert sound: {error}");
                false
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;

    pub(super) fn play() -> bool {
        // SAFETY: plays a system sound asynchronously; no pointers are involved.
        unsafe { MessageBeep(MB_ICONASTERISK) }
            .inspect_err(|error| log::warn!("could not play the alert sound: {error}"))
            .is_ok()
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    pub(super) fn play() -> bool {
        false
    }
}
