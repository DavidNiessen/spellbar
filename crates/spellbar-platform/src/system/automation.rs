//! OS toggles: toggles and actions beyond the system commands, such as the volume,
//! Do Not Disturb, the desktop, brightness, radios, the clipboard and hidden files.
//!
//! [`available`] lists what this machine and session can do; [`run`] does it and returns a
//! short report for the HUD ("Volume 40%", "Wi-Fi Off"). What each platform uses:
//!
//! | Automation | macOS | Windows | Linux |
//! | --- | --- | --- | --- |
//! | Volume up, down, mute, set | `set volume` (AppleScript) | `IAudioEndpointVolume` | `wpctl`, else `pactl` |
//! | Do Not Disturb | – (no public API) | – (no public API) | GNOME `show-banners` |
//! | Show desktop | – | Win+D | `_NET_SHOWING_DESKTOP` (X11 window managers) |
//! | Hide all apps | System Events | Win+M (minimize all) | – (Show Desktop does it) |
//! | Brightness up, down | System Events brightness keys | – | `brightnessctl`, else GNOME's `Power.Screen` |
//! | Bluetooth on/off | `blueutil` when installed | – (needs the Windows Runtime radio API) | `bluetoothctl` |
//! | Wi-Fi on/off | `networksetup` | – (needs the Windows Runtime radio API) | `nmcli` |
//! | Empty clipboard | `NSPasteboard` | `EmptyClipboard` | the clipboard owner |
//! | Hidden files | Finder `AppleShowAllFiles` | Explorer `Hidden` | GTK file chooser `show-hidden` (GNOME Files) |
//!
//! None of them needs administrator rights. Toggling dark mode and ejecting disks are system
//! commands ([`super::SystemCommand`]). Every function may block on helper programs, D-Bus or
//! Apple Events: call them from a worker thread.

use std::fmt;

use crate::Result;

/// An OS automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Automation {
    /// Raises the output volume a step.
    VolumeUp,
    /// Lowers the output volume a step.
    VolumeDown,
    /// Mutes or unmutes the output.
    ToggleMute,
    /// Sets the output volume to a percentage ([`run`]'s `level`).
    SetVolume,
    /// Turns notification banners off or on.
    ToggleDoNotDisturb,
    /// Shows the desktop, or brings the windows back.
    ShowDesktop,
    /// Hides (or minimizes) every application window.
    HideAllApps,
    /// Raises the display brightness a step.
    BrightnessUp,
    /// Lowers the display brightness a step.
    BrightnessDown,
    /// Turns Bluetooth off or on.
    ToggleBluetooth,
    /// Turns Wi-Fi off or on.
    ToggleWifi,
    /// Empties the clipboard.
    EmptyClipboard,
    /// Shows or hides hidden files in the file manager.
    ToggleHiddenFiles,
}

/// How to present an [`Automation`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationInfo {
    /// The automation.
    pub automation: Automation,
    /// Stable identifier, such as `volume-up`.
    pub id: &'static str,
    /// Title.
    pub title: &'static str,
    /// One-line description.
    pub subtitle: &'static str,
    /// Other words to match in search.
    pub keywords: &'static [&'static str],
    /// A glyph name.
    pub icon: &'static str,
    /// Whether it takes a level, 0–100 ([`Automation::SetVolume`]).
    pub takes_level: bool,
}

impl Automation {
    /// Every automation, in display order.
    pub const ALL: [Self; 13] = [
        Self::VolumeUp,
        Self::VolumeDown,
        Self::ToggleMute,
        Self::SetVolume,
        Self::ToggleDoNotDisturb,
        Self::ShowDesktop,
        Self::HideAllApps,
        Self::BrightnessUp,
        Self::BrightnessDown,
        Self::ToggleBluetooth,
        Self::ToggleWifi,
        Self::EmptyClipboard,
        Self::ToggleHiddenFiles,
    ];

    /// The stable identifier.
    pub const fn id(self) -> &'static str {
        match self {
            Self::VolumeUp => "volume-up",
            Self::VolumeDown => "volume-down",
            Self::ToggleMute => "toggle-mute",
            Self::SetVolume => "set-volume",
            Self::ToggleDoNotDisturb => "toggle-do-not-disturb",
            Self::ShowDesktop => "show-desktop",
            Self::HideAllApps => "hide-all-apps",
            Self::BrightnessUp => "brightness-up",
            Self::BrightnessDown => "brightness-down",
            Self::ToggleBluetooth => "toggle-bluetooth",
            Self::ToggleWifi => "toggle-wifi",
            Self::EmptyClipboard => "empty-clipboard",
            Self::ToggleHiddenFiles => "toggle-hidden-files",
        }
    }

    /// Looks an automation up by its [`id`](Self::id).
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|automation| automation.id() == id)
    }

    /// Display information.
    #[allow(clippy::too_many_lines, reason = "one table")]
    pub fn info(self) -> AutomationInfo {
        let (title, subtitle, keywords, icon): (_, _, &'static [&'static str], _) = match self {
            Self::VolumeUp => (
                "Volume Up",
                "Raise the output volume",
                &["sound", "louder", "audio", "increase"],
                "volume",
            ),
            Self::VolumeDown => (
                "Volume Down",
                "Lower the output volume",
                &["sound", "quieter", "audio", "decrease"],
                "volume",
            ),
            Self::ToggleMute => (
                "Toggle Mute",
                "Mute or unmute the sound",
                &["sound", "silence", "unmute", "audio", "volume"],
                "volume",
            ),
            Self::SetVolume => (
                "Set Volume",
                "Set the output volume to a percentage",
                &["sound", "audio", "level"],
                "volume",
            ),
            Self::ToggleDoNotDisturb => (
                "Toggle Do Not Disturb",
                "Turn notification banners off or on",
                &["focus", "dnd", "notifications", "quiet", "silence"],
                "bell",
            ),
            Self::ShowDesktop => (
                "Show Desktop",
                "Move windows aside, or bring them back",
                &["desktop", "minimize", "windows", "peek"],
                "monitor",
            ),
            Self::HideAllApps => (
                "Hide All Apps",
                "Hide every app window",
                &["minimize", "windows", "clear", "desktop"],
                "eye",
            ),
            Self::BrightnessUp => (
                "Brightness Up",
                "Make the display brighter",
                &["screen", "display", "backlight", "increase"],
                "sun-moon",
            ),
            Self::BrightnessDown => (
                "Brightness Down",
                "Make the display darker",
                &["screen", "display", "backlight", "dim", "decrease"],
                "sun-moon",
            ),
            Self::ToggleBluetooth => (
                "Toggle Bluetooth",
                "Turn Bluetooth off or on",
                &["bluetooth", "wireless", "radio"],
                "bluetooth",
            ),
            Self::ToggleWifi => (
                "Toggle Wi-Fi",
                "Turn Wi-Fi off or on",
                &["wifi", "wlan", "wireless", "network", "airport"],
                "wifi",
            ),
            Self::EmptyClipboard => (
                "Empty Clipboard",
                "Clear what is on the clipboard",
                &["clear", "clipboard", "pasteboard", "copy"],
                "clipboard",
            ),
            Self::ToggleHiddenFiles => (
                "Toggle Hidden Files",
                "Show or hide hidden files in the file manager",
                &["dotfiles", "show hidden", "invisible", "finder", "explorer"],
                "eye",
            ),
        };
        AutomationInfo {
            automation: self,
            id: self.id(),
            title,
            subtitle,
            keywords,
            icon,
            takes_level: self == Self::SetVolume,
        }
    }
}

impl fmt::Display for Automation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// The automations this machine and session support, in display order. Checks for helper
/// programs and services, so it blocks briefly; the result changes rarely.
pub fn available() -> Vec<AutomationInfo> {
    let mut automations = super::sys::automation::available();
    automations.sort_unstable();
    automations.dedup();
    automations.into_iter().map(Automation::info).collect()
}

/// Runs an automation; `level` (0–100) is the volume for [`Automation::SetVolume`]. Returns
/// what changed, for the HUD, such as "Volume 40%" or "Wi-Fi Off".
pub fn run(automation: Automation, level: Option<u8>) -> Result<String> {
    log::info!("running automation {automation}");
    if automation == Automation::EmptyClipboard {
        return empty_clipboard();
    }
    super::sys::automation::run(automation, level.map(|level| level.min(100)))
}

/// Whether Do Not Disturb is on. Only GNOME lets apps read and change it; elsewhere this
/// fails with [`crate::Error::Unsupported`]. Focus sessions (FOCUS-1) turn it on and put it
/// back as it was.
pub fn do_not_disturb() -> Result<bool> {
    super::sys::automation::do_not_disturb()
}

/// Turns Do Not Disturb on or off, where the system lets apps (see [`do_not_disturb`]).
pub fn set_do_not_disturb(on: bool) -> Result<()> {
    super::sys::automation::set_do_not_disturb(on)
}

fn empty_clipboard() -> Result<String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|err| crate::Error::os("clipboard", err))?;
    clipboard
        .clear()
        .map_err(|err| crate::Error::os("clipboard", err))?;
    Ok("Clipboard Emptied".into())
}

/// The report of a volume change.
pub(crate) fn volume_report(level: u8, muted: bool) -> String {
    if muted {
        "Sound Muted".into()
    } else {
        format!("Volume {level}%")
    }
}

/// "<name> On" or "<name> Off".
pub(crate) fn switch_report(name: &str, on: bool) -> String {
    format!("{name} {}", if on { "On" } else { "Off" })
}

/// A percentage from a level between 0 and 1, rounded.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0–100 first"
)]
pub(crate) fn percent(level: f64) -> u8 {
    (level * 100.0).round().clamp(0.0, 100.0) as u8
}

/// The volume and mute state in `wpctl get-volume` output: `Volume: 0.40 [MUTED]`.
pub fn parse_wpctl(output: &str) -> Option<(u8, bool)> {
    let rest = output.trim().strip_prefix("Volume:")?.trim();
    let number = rest.split_whitespace().next()?;
    let level: f64 = number.parse().ok()?;
    Some((percent(level), rest.contains("[MUTED]")))
}

/// The first channel's percentage in `pactl get-sink-volume` output:
/// `Volume: front-left: 26214 /  40% / -23.88 dB,   front-right: …`.
pub fn parse_pactl_volume(output: &str) -> Option<u8> {
    output
        .split('/')
        .map(str::trim)
        .find_map(|part| part.strip_suffix('%')?.trim().parse::<u8>().ok())
}

/// The percentage in `brightnessctl -m` output: `intel_backlight,backlight,512,40%,1200`.
pub fn parse_brightnessctl(output: &str) -> Option<u8> {
    output
        .lines()
        .next()?
        .split(',')
        .nth(3)?
        .trim()
        .strip_suffix('%')?
        .parse()
        .ok()
}

/// The device of the Wi-Fi port in `networksetup -listallhardwareports` output.
pub fn parse_wifi_device(output: &str) -> Option<String> {
    let mut lines = output.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let Some(port) = line.strip_prefix("Hardware Port:") else {
            continue;
        };
        let port = port.trim();
        if port == "Wi-Fi" || port == "AirPort" {
            return lines
                .next()
                .and_then(|device| device.strip_prefix("Device:"))
                .map(|device| device.trim().to_owned());
        }
    }
    None
}

/// Whether a yes/no style answer says yes: `true`, `1`, `yes`, `on`, `enabled`, `Powered: yes`.
pub fn says_yes(output: &str) -> bool {
    let answer = output
        .trim()
        .rsplit([':', ' '])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(answer.as_str(), "true" | "1" | "yes" | "on" | "enabled")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_describe() {
        for automation in Automation::ALL {
            assert_eq!(Automation::from_id(automation.id()), Some(automation));
            let info = automation.info();
            assert!(!info.title.is_empty() && !info.keywords.is_empty());
        }
        assert!(Automation::SetVolume.info().takes_level);
        assert!(!Automation::VolumeUp.info().takes_level);
    }

    #[test]
    fn parses_helper_output() {
        assert_eq!(parse_wpctl("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_wpctl("Volume: 1.00 [MUTED]"), Some((100, true)));
        assert_eq!(parse_wpctl("nope"), None);
        assert_eq!(
            parse_pactl_volume(
                "Volume: front-left: 26214 /  40% / -23.88 dB,   front-right: 26214 /  40% / -23.88 dB"
            ),
            Some(40)
        );
        assert_eq!(
            parse_brightnessctl("intel_backlight,backlight,512,40%,1200\n"),
            Some(40)
        );
        assert_eq!(parse_brightnessctl(""), None);
        let ports = "Hardware Port: Ethernet\nDevice: en1\nEthernet Address: x\n\n\
                     Hardware Port: Wi-Fi\nDevice: en0\nEthernet Address: y\n";
        assert_eq!(parse_wifi_device(ports).as_deref(), Some("en0"));
        assert_eq!(parse_wifi_device("Hardware Port: USB\nDevice: en5"), None);
        assert!(says_yes("Wi-Fi Power (en0): On"));
        assert!(says_yes("\tPowered: yes"));
        assert!(says_yes("enabled\n") && says_yes("1") && says_yes("true"));
        assert!(!says_yes("disabled") && !says_yes("Powered: no") && !says_yes(""));
        assert_eq!(volume_report(40, false), "Volume 40%");
        assert_eq!(volume_report(40, true), "Sound Muted");
        assert_eq!(switch_report("Wi-Fi", false), "Wi-Fi Off");
    }
}
