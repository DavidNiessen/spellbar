//! The settings pages of each platform, as plain data.
//!
//! Keep the tables in the order the settings application shows its pages. Keywords are what
//! people type when they look for a page but do not know its name: synonyms ("wlan",
//! "wireless"), other platforms' names ("night shift" for night light), and the main
//! settings on the page ("resolution" for the display page). Page IDs are shared between
//! platforms for the same page, so keep `wifi`, `bluetooth`, `display`, `sound` and the like
//! consistent when adding pages.

use super::{SettingsPage, Target};

pub mod linux;
pub mod macos;
pub mod windows;

/// A page; keeps the tables short.
const fn page(
    id: &'static str,
    title: &'static str,
    icon: &'static str,
    target: Target,
    keywords: &'static [&'static [&'static str]],
) -> SettingsPage {
    SettingsPage {
        id,
        title,
        keywords,
        icon,
        target,
    }
}

// Keywords for pages that exist on most platforms. Platform tables add their own wording.

const WIFI: &[&str] = &[
    "wifi", "wi-fi", "wlan", "wireless", "internet", "network", "hotspot", "ssid", "router",
];
const NETWORK: &[&str] = &[
    "internet",
    "ethernet",
    "lan",
    "wired",
    "ip address",
    "dns",
    "proxy",
    "connection",
    "network adapter",
];
const VPN: &[&str] = &[
    "vpn",
    "virtual private network",
    "tunnel",
    "wireguard",
    "openvpn",
];
const BLUETOOTH: &[&str] = &[
    "bluetooth",
    "wireless",
    "pair",
    "headphones",
    "earbuds",
    "devices",
    "speaker",
];
const DISPLAY: &[&str] = &[
    "display",
    "monitor",
    "screen",
    "resolution",
    "scale",
    "scaling",
    "refresh rate",
    "brightness",
    "orientation",
    "rotate",
    "multiple displays",
    "external monitor",
];
const NIGHT_LIGHT: &[&str] = &[
    "night light",
    "night shift",
    "night color",
    "blue light",
    "warm",
    "color temperature",
    "redshift",
];
const SOUND: &[&str] = &[
    "sound",
    "audio",
    "volume",
    "speakers",
    "output",
    "input",
    "microphone",
    "headphones",
    "alert sound",
    "mute",
];
const NOTIFICATIONS: &[&str] = &[
    "notifications",
    "alerts",
    "banners",
    "badges",
    "do not disturb",
    "dnd",
    "focus",
    "quiet hours",
];
const POWER: &[&str] = &[
    "power",
    "battery",
    "energy",
    "sleep",
    "suspend",
    "power saving",
    "power mode",
    "low power",
    "screen timeout",
    "hibernate",
    "lid",
];
const KEYBOARD: &[&str] = &[
    "keyboard",
    "keys",
    "typing",
    "layout",
    "input source",
    "key repeat",
    "language input",
];
const SHORTCUTS: &[&str] = &[
    "keyboard shortcuts",
    "hotkeys",
    "key bindings",
    "keybindings",
    "shortcut",
];
const MOUSE: &[&str] = &[
    "mouse",
    "pointer",
    "cursor speed",
    "scrolling",
    "natural scrolling",
    "click",
    "buttons",
];
const TOUCHPAD: &[&str] = &[
    "touchpad",
    "trackpad",
    "gestures",
    "tap to click",
    "scrolling",
    "natural scrolling",
];
const PRINTERS: &[&str] = &[
    "printers", "printer", "scanners", "scanner", "print", "scan", "cups",
];
const APPEARANCE: &[&str] = &[
    "appearance",
    "dark mode",
    "light mode",
    "theme",
    "accent color",
    "colors",
    "style",
];
const WALLPAPER: &[&str] = &[
    "wallpaper",
    "background",
    "desktop background",
    "desktop picture",
    "screen saver",
];
const LOCK_SCREEN: &[&str] = &[
    "lock screen",
    "screen lock",
    "auto lock",
    "screen saver",
    "screensaver",
    "blank screen",
    "password after sleep",
];
const DATE_TIME: &[&str] = &[
    "date",
    "time",
    "clock",
    "time zone",
    "timezone",
    "ntp",
    "24-hour",
    "calendar",
];
const REGION: &[&str] = &[
    "language",
    "region",
    "locale",
    "formats",
    "units",
    "translation",
    "country",
    "date format",
    "number format",
];
const USERS: &[&str] = &[
    "users",
    "accounts",
    "user accounts",
    "password",
    "login",
    "family",
    "guest",
    "administrator",
    "profile picture",
];
const ACCESSIBILITY: &[&str] = &[
    "accessibility",
    "a11y",
    "universal access",
    "ease of access",
    "vision",
    "hearing",
    "zoom",
    "magnifier",
    "screen reader",
    "contrast",
    "larger text",
];
const PRIVACY: &[&str] = &[
    "privacy",
    "security",
    "permissions",
    "location",
    "camera",
    "microphone",
    "tracking",
];
const UPDATES: &[&str] = &[
    "updates",
    "update",
    "software update",
    "upgrade",
    "patches",
    "new version",
];
const ABOUT: &[&str] = &[
    "about",
    "system information",
    "system info",
    "specs",
    "version",
    "computer name",
    "hostname",
    "hardware",
    "serial number",
    "memory",
    "processor",
];
const DEFAULT_APPS: &[&str] = &[
    "default apps",
    "default applications",
    "default browser",
    "default mail",
    "open with",
    "file associations",
    "preferred applications",
];
const STARTUP_APPS: &[&str] = &[
    "startup apps",
    "login items",
    "autostart",
    "launch at login",
    "start at login",
    "startup programs",
];
const ONLINE_ACCOUNTS: &[&str] = &[
    "online accounts",
    "internet accounts",
    "email accounts",
    "google",
    "microsoft account",
    "nextcloud",
    "cloud",
];
const SHARING: &[&str] = &[
    "sharing",
    "file sharing",
    "screen sharing",
    "remote login",
    "ssh",
    "media sharing",
];
const REMOTE_DESKTOP: &[&str] = &[
    "remote desktop",
    "rdp",
    "vnc",
    "remote access",
    "screen sharing",
];
const STORAGE: &[&str] = &[
    "storage",
    "disk space",
    "free space",
    "disk usage",
    "clean up",
];
const MULTITASKING: &[&str] = &[
    "multitasking",
    "workspaces",
    "virtual desktops",
    "snap windows",
    "hot corner",
    "window tiling",
    "spaces",
];
const LOCATION: &[&str] = &[
    "location services",
    "gps",
    "geolocation",
    "where am i",
    "privacy",
];
const CAMERA: &[&str] = &["camera", "webcam", "privacy", "permissions"];
const MICROPHONE: &[&str] = &["microphone", "mic", "privacy", "permissions"];
const FONTS: &[&str] = &["fonts", "typefaces", "text", "font size"];
