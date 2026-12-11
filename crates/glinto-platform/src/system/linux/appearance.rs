//! Light and dark appearance on Linux desktops.
//!
//! Reading uses the desktop portal's `org.freedesktop.appearance color-scheme` setting, which
//! GNOME, KDE Plasma and other portal backends provide, then desktop-specific settings.
//!
//! There is no cross-desktop way to change it, so switching is implemented per desktop:
//!
//! - GNOME (and desktops that report GNOME in `XDG_CURRENT_DESKTOP`): the
//!   `org.gnome.desktop.interface color-scheme` setting, as the Quick Settings "Dark Style"
//!   button does (`prefer-dark` or `default`). Needs GNOME 42 or later.
//! - KDE Plasma: the light and dark global themes the user chose for automatic switching
//!   (`DefaultLightLookAndFeel`, `DefaultDarkLookAndFeel` in `kdeglobals`), applied with
//!   `plasma-apply-lookandfeel`; otherwise the Breeze Light or Breeze Dark color scheme,
//!   applied with `plasma-apply-colorscheme`. The latter replaces a custom color scheme.
//! - Other desktops are not supported.

use std::path::PathBuf;

use zbus::zvariant::OwnedValue;

use super::session::{PROBE_TIMEOUT, connect};
use super::{find_program, run_tool};
use crate::system::Appearance;
use crate::{Error, Result};

const GNOME_SCHEMA: &str = "org.gnome.desktop.interface";
const GNOME_KEY: &str = "color-scheme";

/// The desktop environment, as far as appearance is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Desktop {
    Gnome,
    Kde,
    Other,
}

impl Desktop {
    pub(super) fn current() -> Self {
        Self::from_xdg(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
    }

    /// Interprets `XDG_CURRENT_DESKTOP`, a colon-separated list such as `ubuntu:GNOME`.
    pub(super) fn from_xdg(value: &str) -> Self {
        let names: Vec<String> = value.split(':').map(str::to_ascii_lowercase).collect();
        if names.iter().any(|name| name == "kde") {
            Self::Kde
        } else if names.iter().any(|name| name == "gnome") {
            Self::Gnome
        } else {
            Self::Other
        }
    }
}

/// Whether the appearance can be switched on this desktop.
pub(super) fn can_set() -> bool {
    match Desktop::current() {
        Desktop::Gnome => {
            find_program("gsettings").is_some()
                && run_tool("gsettings", &["writable", GNOME_SCHEMA, GNOME_KEY])
                    .is_ok_and(|out| out.trim() == "true")
        }
        Desktop::Kde => {
            find_program("plasma-apply-colorscheme").is_some() || kde_look_and_feel().is_some()
        }
        Desktop::Other => false,
    }
}

pub(super) fn read() -> Result<Appearance> {
    match read_portal() {
        Ok(Some(appearance)) => return Ok(appearance),
        Ok(None) => {}
        Err(err) => log::debug!("cannot read the color scheme from the desktop portal: {err}"),
    }
    match Desktop::current() {
        Desktop::Gnome => read_gnome(),
        Desktop::Kde => Ok(read_kde()),
        Desktop::Other => Err(Error::unsupported(
            "reading the appearance without a desktop portal",
        )),
    }
}

pub(super) fn set(appearance: Appearance) -> Result<()> {
    match Desktop::current() {
        Desktop::Gnome => {
            let value = match appearance {
                Appearance::Dark => "prefer-dark",
                Appearance::Light => "default",
            };
            run_tool("gsettings", &["set", GNOME_SCHEMA, GNOME_KEY, value]).map(drop)
        }
        Desktop::Kde => set_kde(appearance),
        Desktop::Other => Err(Error::unsupported(
            "switching the appearance on this desktop (supported: GNOME, KDE Plasma)",
        )),
    }
}

/// Reads the portal setting: `None` when the portal answers but has no preference.
fn read_portal() -> zbus::Result<Option<Appearance>> {
    let conn = connect(false, PROBE_TIMEOUT)?;
    let read = |method: &str| -> zbus::Result<OwnedValue> {
        let reply = conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            method,
            &("org.freedesktop.appearance", "color-scheme"),
        )?;
        reply.body().deserialize()
    };
    // ReadOne is the current method; Read (deprecated) wraps the value in another variant.
    let value = read("ReadOne").or_else(|err| {
        log::debug!("portal ReadOne failed, trying Read: {err}");
        read("Read")
    })?;
    Ok(portal_color_scheme(&value))
}

/// Interprets the portal's `color-scheme`: 0 no preference, 1 dark, 2 light.
pub(super) fn portal_color_scheme(value: &OwnedValue) -> Option<Appearance> {
    let mut value: &zbus::zvariant::Value<'_> = value;
    while let zbus::zvariant::Value::Value(inner) = value {
        value = inner;
    }
    match value.downcast_ref::<u32>() {
        Ok(1) => Some(Appearance::Dark),
        Ok(2) => Some(Appearance::Light),
        _ => None,
    }
}

fn read_gnome() -> Result<Appearance> {
    let value = run_tool("gsettings", &["get", GNOME_SCHEMA, GNOME_KEY])?;
    Ok(gnome_color_scheme(&value))
}

/// Interprets `gsettings get` output such as `'prefer-dark'`.
pub(super) fn gnome_color_scheme(output: &str) -> Appearance {
    if output.trim().trim_matches('\'') == "prefer-dark" {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

fn kdeglobals() -> Option<String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .map(|home| home.join(".config"))
        })?;
    std::fs::read_to_string(config.join("kdeglobals")).ok()
}

fn read_kde() -> Appearance {
    let text = kdeglobals().unwrap_or_default();
    let scheme = ini_value(&text, "General", "ColorScheme").unwrap_or("BreezeLight");
    if scheme.to_ascii_lowercase().contains("dark") {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

/// The light and dark global themes and the program that applies them, if the user set
/// both up.
fn kde_look_and_feel() -> Option<(String, String, PathBuf)> {
    let text = kdeglobals()?;
    let light = ini_value(&text, "KDE", "DefaultLightLookAndFeel")?;
    let dark = ini_value(&text, "KDE", "DefaultDarkLookAndFeel")?;
    let tool =
        find_program("plasma-apply-lookandfeel").or_else(|| find_program("lookandfeeltool"))?;
    Some((light.to_owned(), dark.to_owned(), tool))
}

fn set_kde(appearance: Appearance) -> Result<()> {
    if let Some((light, dark, tool)) = kde_look_and_feel() {
        let theme = match appearance {
            Appearance::Light => light,
            Appearance::Dark => dark,
        };
        let tool = tool.to_string_lossy().into_owned();
        return run_tool(&tool, &["--apply", &theme]).map(drop);
    }
    let scheme = match appearance {
        Appearance::Light => "BreezeLight",
        Appearance::Dark => "BreezeDark",
    };
    run_tool("plasma-apply-colorscheme", &[scheme]).map(drop)
}

/// Looks up `key` in `[group]` of a KDE configuration file. Localized and flagged keys
/// (`key[de]`, `key[$e]`) are not matched.
pub(super) fn ini_value<'a>(text: &'a str, group: &str, key: &str) -> Option<&'a str> {
    let mut in_group = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_group = name == group;
        } else if in_group
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            let value = v.trim();
            return (!value.is_empty()).then_some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::Value;

    use super::*;

    #[test]
    fn detects_the_desktop() {
        assert_eq!(Desktop::from_xdg("GNOME"), Desktop::Gnome);
        assert_eq!(Desktop::from_xdg("ubuntu:GNOME"), Desktop::Gnome);
        assert_eq!(Desktop::from_xdg("KDE"), Desktop::Kde);
        assert_eq!(Desktop::from_xdg("X-Cinnamon"), Desktop::Other);
        assert_eq!(Desktop::from_xdg("XFCE"), Desktop::Other);
        assert_eq!(Desktop::from_xdg(""), Desktop::Other);
    }

    #[test]
    fn interprets_portal_values() {
        let owned = |value: Value<'static>| OwnedValue::try_from(value).expect("owned");
        assert_eq!(
            portal_color_scheme(&owned(Value::U32(1))),
            Some(Appearance::Dark)
        );
        assert_eq!(
            portal_color_scheme(&owned(Value::U32(2))),
            Some(Appearance::Light)
        );
        assert_eq!(portal_color_scheme(&owned(Value::U32(0))), None);
        let nested = Value::Value(Box::new(Value::U32(1)));
        assert_eq!(portal_color_scheme(&owned(nested)), Some(Appearance::Dark));
        assert_eq!(portal_color_scheme(&owned(Value::from("dark"))), None);
    }

    #[test]
    fn interprets_gsettings_output() {
        assert_eq!(gnome_color_scheme("'prefer-dark'\n"), Appearance::Dark);
        assert_eq!(gnome_color_scheme("'default'\n"), Appearance::Light);
        assert_eq!(gnome_color_scheme("'prefer-light'\n"), Appearance::Light);
    }

    #[test]
    fn reads_kde_configuration_values() {
        let text = "\
[General]
ColorScheme=BreezeDark
Name[de]=Breeze Dunkel

[KDE]
LookAndFeelPackage = org.kde.breezedark.desktop
DefaultDarkLookAndFeel=org.kde.breezedark.desktop
Empty=
";
        assert_eq!(
            ini_value(text, "General", "ColorScheme"),
            Some("BreezeDark")
        );
        assert_eq!(
            ini_value(text, "KDE", "LookAndFeelPackage"),
            Some("org.kde.breezedark.desktop")
        );
        assert_eq!(ini_value(text, "KDE", "ColorScheme"), None);
        assert_eq!(ini_value(text, "General", "Name"), None);
        assert_eq!(ini_value(text, "KDE", "Empty"), None);
        assert_eq!(ini_value(text, "Missing", "Key"), None);
    }
}
