//! OS automations on macOS (see [`crate::system::automation`]).
//!
//! Volume, hiding apps and the brightness keys go through AppleScript (`set volume`, System
//! Events), Wi-Fi through `networksetup`, Bluetooth through `blueutil` when the user installed
//! it, hidden files through Finder's `AppleShowAllFiles` default. Focus (Do Not Disturb) has no
//! public interface and showing the desktop has none that works without private APIs, so both
//! are left out.

use super::{osascript, run_tool};
use crate::system::automation::{
    Automation, parse_wifi_device, says_yes, switch_report, volume_report,
};
use crate::{Error, Result};

/// One step of the volume, as the volume keys take (100 / 16).
const STEP: u8 = 6;
/// Brightness keys for System Events' `key code`.
const BRIGHTNESS_UP: u8 = 144;
const BRIGHTNESS_DOWN: u8 = 145;
const NETWORKSETUP: &str = "/usr/sbin/networksetup";

fn blueutil() -> Option<String> {
    ["/opt/homebrew/bin/blueutil", "/usr/local/bin/blueutil"]
        .into_iter()
        .find(|path| std::path::Path::new(path).is_file())
        .map(str::to_owned)
}

fn wifi_device() -> Option<String> {
    parse_wifi_device(&run_tool(NETWORKSETUP, &["-listallhardwareports"]).ok()?)
}

pub(crate) fn available() -> Vec<Automation> {
    let mut found = vec![
        Automation::VolumeUp,
        Automation::VolumeDown,
        Automation::ToggleMute,
        Automation::SetVolume,
        Automation::HideAllApps,
        Automation::BrightnessUp,
        Automation::BrightnessDown,
        Automation::EmptyClipboard,
        Automation::ToggleHiddenFiles,
    ];
    if blueutil().is_some() {
        found.push(Automation::ToggleBluetooth);
    }
    if wifi_device().is_some() {
        found.push(Automation::ToggleWifi);
    }
    found
}

/// The volume (0–100) and whether the output is muted.
fn volume_state() -> Result<(u8, bool)> {
    let output = osascript(
        "System Events",
        "set s to get volume settings\nreturn (output volume of s as text) & \",\" & (output muted of s as text)",
    )?;
    let (level, muted) = output
        .trim()
        .split_once(',')
        .ok_or_else(|| Error::os("AppleScript", "unexpected volume settings"))?;
    let level: u8 = level
        .trim()
        .parse()
        .map_err(|_| Error::os("AppleScript", "unexpected volume"))?;
    Ok((level, says_yes(muted)))
}

pub(crate) fn run(automation: Automation, level: Option<u8>) -> Result<String> {
    let set_volume = |level: u8| {
        osascript(
            "System Events",
            &format!("set volume output volume {level} without output muted"),
        )
        .map(drop)
    };
    match automation {
        Automation::VolumeUp | Automation::VolumeDown => {
            let (current, _) = volume_state()?;
            let next = if automation == Automation::VolumeUp {
                current.saturating_add(STEP).min(100)
            } else {
                current.saturating_sub(STEP)
            };
            set_volume(next)?;
            Ok(volume_report(next, false))
        }
        Automation::SetVolume => {
            let level = level.ok_or_else(|| Error::os("volume", "no level given"))?;
            set_volume(level)?;
            Ok(volume_report(level, false))
        }
        Automation::ToggleMute => {
            let (current, muted) = volume_state()?;
            osascript(
                "System Events",
                &format!("set volume output muted {}", !muted),
            )?;
            Ok(volume_report(current, !muted))
        }
        Automation::HideAllApps => {
            osascript(
                "System Events",
                "tell application \"System Events\" to set visible of every application process \
                 whose visible is true and name is not \"Finder\" to false",
            )?;
            Ok("Apps Hidden".into())
        }
        Automation::BrightnessUp | Automation::BrightnessDown => {
            let key = if automation == Automation::BrightnessUp {
                BRIGHTNESS_UP
            } else {
                BRIGHTNESS_DOWN
            };
            osascript(
                "System Events",
                &format!("tell application \"System Events\" to key code {key}"),
            )?;
            Ok(if automation == Automation::BrightnessUp {
                "Brighter".into()
            } else {
                "Darker".into()
            })
        }
        Automation::ToggleBluetooth => {
            let tool = blueutil()
                .ok_or_else(|| Error::unsupported("toggling Bluetooth needs blueutil"))?;
            let on = says_yes(&run_tool(&tool, &["-p"])?);
            run_tool(&tool, &["-p", if on { "0" } else { "1" }])?;
            Ok(switch_report("Bluetooth", !on))
        }
        Automation::ToggleWifi => {
            let device =
                wifi_device().ok_or_else(|| Error::unsupported("this Mac has no Wi-Fi"))?;
            let on = says_yes(&run_tool(NETWORKSETUP, &["-getairportpower", &device])?);
            run_tool(
                NETWORKSETUP,
                &["-setairportpower", &device, if on { "off" } else { "on" }],
            )?;
            Ok(switch_report("Wi-Fi", !on))
        }
        Automation::ToggleHiddenFiles => {
            let shown = run_tool(
                "/usr/bin/defaults",
                &["read", "com.apple.finder", "AppleShowAllFiles"],
            )
            .is_ok_and(|value| says_yes(&value));
            run_tool(
                "/usr/bin/defaults",
                &[
                    "write",
                    "com.apple.finder",
                    "AppleShowAllFiles",
                    "-bool",
                    if shown { "false" } else { "true" },
                ],
            )?;
            // Finder reads the default when it starts.
            run_tool("/usr/bin/killall", &["Finder"])?;
            Ok(if shown {
                "Hidden Files Hidden".into()
            } else {
                "Hidden Files Shown".into()
            })
        }
        _ => Err(Error::unsupported(format!("{automation} on macOS"))),
    }
}

/// Whether notification banners are held back: macOS keeps its Focus modes private to the
/// system and its own apps.
pub(crate) fn do_not_disturb() -> Result<bool> {
    Err(Error::unsupported(
        "Do Not Disturb (macOS has no public API for Focus modes)",
    ))
}

pub(crate) fn set_do_not_disturb(_on: bool) -> Result<()> {
    Err(Error::unsupported(
        "Do Not Disturb (macOS has no public API for Focus modes)",
    ))
}
