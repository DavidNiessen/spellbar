//! OS automations on Linux (see [`crate::system::automation`]).
//!
//! | Automation | Available when |
//! | --- | --- |
//! | Volume | `wpctl` (PipeWire) or `pactl` (PulseAudio, also PipeWire's Pulse server) is installed |
//! | Do Not Disturb, hidden files | GNOME with `gsettings` |
//! | Show desktop | an X11 window manager supports `_NET_SHOWING_DESKTOP` (not on Wayland) |
//! | Brightness | `brightnessctl` is installed, or GNOME |
//! | Bluetooth | `bluetoothctl` (BlueZ) is installed |
//! | Wi-Fi | `nmcli` (NetworkManager) is installed |

use super::appearance::Desktop;
use super::session::connect;
use super::{find_program, run_tool};
use crate::system::automation::{
    Automation, parse_brightnessctl, parse_pactl_volume, parse_wpctl, says_yes, switch_report,
    volume_report,
};
use crate::{Error, Result};

/// One step of the volume and brightness keys, in percent.
const STEP: u8 = 5;
const NOTIFICATIONS: (&str, &str) = ("org.gnome.desktop.notifications", "show-banners");
/// The GTK 4 file chooser setting GNOME Files follows, and GTK 3's.
const HIDDEN_FILES: [(&str, &str); 2] = [
    ("org.gtk.gtk4.Settings.FileChooser", "show-hidden"),
    ("org.gtk.Settings.FileChooser", "show-hidden"),
];

/// The sound tool in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mixer {
    Wpctl,
    Pactl,
}

fn mixer() -> Option<Mixer> {
    if find_program("wpctl").is_some() {
        Some(Mixer::Wpctl)
    } else if find_program("pactl").is_some() {
        Some(Mixer::Pactl)
    } else {
        None
    }
}

fn gnome() -> bool {
    Desktop::current() == Desktop::Gnome && find_program("gsettings").is_some()
}

pub(crate) fn available() -> Vec<Automation> {
    let mut found = Vec::new();
    if mixer().is_some() {
        found.extend([
            Automation::VolumeUp,
            Automation::VolumeDown,
            Automation::ToggleMute,
            Automation::SetVolume,
        ]);
    }
    let gnome = gnome();
    if gnome {
        found.extend([
            Automation::ToggleDoNotDisturb,
            Automation::ToggleHiddenFiles,
        ]);
    }
    if crate::window::can_show_desktop() {
        found.push(Automation::ShowDesktop);
    }
    if gnome || find_program("brightnessctl").is_some() {
        found.extend([Automation::BrightnessUp, Automation::BrightnessDown]);
    }
    if find_program("bluetoothctl").is_some() {
        found.push(Automation::ToggleBluetooth);
    }
    if find_program("nmcli").is_some() {
        found.push(Automation::ToggleWifi);
    }
    found.push(Automation::EmptyClipboard);
    found
}

pub(crate) fn run(automation: Automation, level: Option<u8>) -> Result<String> {
    match automation {
        Automation::VolumeUp => volume(&Change::Up),
        Automation::VolumeDown => volume(&Change::Down),
        Automation::ToggleMute => volume(&Change::Mute),
        Automation::SetVolume => {
            let level = level.ok_or_else(|| Error::os("volume", "no level given"))?;
            volume(&Change::Set(level))
        }
        Automation::ToggleDoNotDisturb => {
            let (schema, key) = NOTIFICATIONS;
            let banners = says_yes(&run_tool("gsettings", &["get", schema, key])?);
            let value = if banners { "false" } else { "true" };
            run_tool("gsettings", &["set", schema, key, value])?;
            Ok(switch_report("Do Not Disturb", banners))
        }
        Automation::ShowDesktop => Ok(if crate::window::toggle_showing_desktop()? {
            "Desktop Shown".into()
        } else {
            "Windows Restored".into()
        }),
        Automation::BrightnessUp => brightness(true),
        Automation::BrightnessDown => brightness(false),
        Automation::ToggleBluetooth => {
            let powered = run_tool("bluetoothctl", &["show"])?
                .lines()
                .find(|line| line.trim_start().starts_with("Powered:"))
                .is_some_and(says_yes);
            run_tool(
                "bluetoothctl",
                &["power", if powered { "off" } else { "on" }],
            )?;
            Ok(switch_report("Bluetooth", !powered))
        }
        Automation::ToggleWifi => {
            let enabled = says_yes(&run_tool("nmcli", &["radio", "wifi"])?);
            run_tool(
                "nmcli",
                &["radio", "wifi", if enabled { "off" } else { "on" }],
            )?;
            Ok(switch_report("Wi-Fi", !enabled))
        }
        Automation::ToggleHiddenFiles => {
            let (schema, key) = HIDDEN_FILES[0];
            let shown = says_yes(&run_tool("gsettings", &["get", schema, key])?);
            let value = if shown { "false" } else { "true" };
            for (schema, key) in HIDDEN_FILES {
                // GTK 3's schema may be missing; GTK 4's decides.
                if let Err(error) = run_tool("gsettings", &["set", schema, key, value])
                    && schema == HIDDEN_FILES[0].0
                {
                    return Err(error);
                }
            }
            Ok(if shown {
                "Hidden Files Hidden".into()
            } else {
                "Hidden Files Shown".into()
            })
        }
        _ => Err(Error::unsupported(format!("{automation} on Linux"))),
    }
}

enum Change {
    Up,
    Down,
    Mute,
    Set(u8),
}

fn volume(change: &Change) -> Result<String> {
    match mixer().ok_or_else(|| Error::unsupported("changing the volume needs wpctl or pactl"))? {
        Mixer::Wpctl => {
            const SINK: &str = "@DEFAULT_AUDIO_SINK@";
            match change {
                Change::Up => run_tool(
                    "wpctl",
                    &["set-volume", "-l", "1.0", SINK, &format!("{STEP}%+")],
                )?,
                Change::Down => run_tool("wpctl", &["set-volume", SINK, &format!("{STEP}%-")])?,
                Change::Mute => run_tool("wpctl", &["set-mute", SINK, "toggle"])?,
                Change::Set(level) => {
                    run_tool("wpctl", &["set-volume", SINK, &format!("{level}%")])?
                }
            };
            if matches!(change, Change::Up | Change::Down | Change::Set(_)) {
                // Changing the level unmutes, as the volume keys do.
                run_tool("wpctl", &["set-mute", SINK, "0"])?;
            }
            let (level, muted) = parse_wpctl(&run_tool("wpctl", &["get-volume", SINK])?)
                .ok_or_else(|| Error::os("wpctl", "unexpected output"))?;
            Ok(volume_report(level, muted))
        }
        Mixer::Pactl => {
            const SINK: &str = "@DEFAULT_SINK@";
            match change {
                Change::Up => {
                    let level = parse_pactl_volume(&run_tool("pactl", &["get-sink-volume", SINK])?)
                        .unwrap_or(0);
                    let target = level.saturating_add(STEP).min(100);
                    run_tool("pactl", &["set-sink-volume", SINK, &format!("{target}%")])?
                }
                Change::Down => {
                    run_tool("pactl", &["set-sink-volume", SINK, &format!("-{STEP}%")])?
                }
                Change::Mute => run_tool("pactl", &["set-sink-mute", SINK, "toggle"])?,
                Change::Set(level) => {
                    run_tool("pactl", &["set-sink-volume", SINK, &format!("{level}%")])?
                }
            };
            if matches!(change, Change::Up | Change::Down | Change::Set(_)) {
                run_tool("pactl", &["set-sink-mute", SINK, "0"])?;
            }
            let level = parse_pactl_volume(&run_tool("pactl", &["get-sink-volume", SINK])?)
                .ok_or_else(|| Error::os("pactl", "unexpected output"))?;
            let muted = says_yes(&run_tool("pactl", &["get-sink-mute", SINK])?);
            Ok(volume_report(level, muted))
        }
    }
}

fn brightness(up: bool) -> Result<String> {
    if find_program("brightnessctl").is_some() {
        let step = format!("{STEP}%{}", if up { "+" } else { "-" });
        run_tool("brightnessctl", &["-q", "set", &step])?;
        let level = parse_brightnessctl(&run_tool("brightnessctl", &["-m"])?)
            .ok_or_else(|| Error::os("brightnessctl", "unexpected output"))?;
        return Ok(format!("Brightness {level}%"));
    }
    // GNOME's settings daemon steps the backlight it manages.
    let connection =
        connect(false, std::time::Duration::from_secs(5)).map_err(|err| Error::os("D-Bus", err))?;
    let reply = connection
        .call_method(
            Some("org.gnome.SettingsDaemon.Power"),
            "/org/gnome/SettingsDaemon/Power",
            Some("org.gnome.SettingsDaemon.Power.Screen"),
            if up { "StepUp" } else { "StepDown" },
            &(),
        )
        .map_err(|err| Error::os("brightness", err))?;
    let (level, _connector): (i32, String) = reply
        .body()
        .deserialize()
        .map_err(|err| Error::os("brightness", err))?;
    Ok(format!("Brightness {level}%"))
}

/// Whether notification banners are held back: GNOME's `show-banners` is off.
pub(crate) fn do_not_disturb() -> Result<bool> {
    if !gnome() {
        return Err(Error::unsupported(
            "Do Not Disturb outside GNOME (other desktops have no shared setting)",
        ));
    }
    let (schema, key) = NOTIFICATIONS;
    Ok(!says_yes(&run_tool("gsettings", &["get", schema, key])?))
}

/// Holds notification banners back, or lets them show again.
pub(crate) fn set_do_not_disturb(on: bool) -> Result<()> {
    if !gnome() {
        return Err(Error::unsupported(
            "Do Not Disturb outside GNOME (other desktops have no shared setting)",
        ));
    }
    let (schema, key) = NOTIFICATIONS;
    run_tool(
        "gsettings",
        &["set", schema, key, if on { "false" } else { "true" }],
    )?;
    Ok(())
}
