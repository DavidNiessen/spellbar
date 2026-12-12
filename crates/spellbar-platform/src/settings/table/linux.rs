//! Settings pages of the Linux desktops: GNOME, KDE Plasma, Cinnamon and Xfce.
//!
//! - GNOME: the panel names of `gnome-control-center` (GNOME 46 and later), with subpages of
//!   the System and Privacy hub panels as a second argument. `fallback` names the panel that
//!   GNOME 45 and older had instead; the available panels are told apart by their
//!   `gnome-<panel>-panel.desktop` files.
//! - KDE Plasma: KCM plugin names for `systemsettings`, with the Plasma 5 name where it
//!   differs.
//! - Cinnamon: modules of `cinnamon-settings`, named after its `cs_<module>.py` files.
//! - Xfce: each settings dialog is its own program.
//!
//! Cinnamon and Xfce use separate tools for network connections, Bluetooth and printers;
//! [`TOOLS`] lists them.

use super::{
    ABOUT, ACCESSIBILITY, APPEARANCE, BLUETOOTH, CAMERA, DATE_TIME, DEFAULT_APPS, DISPLAY, FONTS,
    KEYBOARD, LOCATION, LOCK_SCREEN, MOUSE, MULTITASKING, NETWORK, NIGHT_LIGHT, NOTIFICATIONS,
    ONLINE_ACCOUNTS, POWER, PRINTERS, PRIVACY, REGION, REMOTE_DESKTOP, SHARING, SHORTCUTS, SOUND,
    STARTUP_APPS, TOUCHPAD, UPDATES, USERS, WALLPAPER, WIFI, page,
};
use crate::settings::{Catalog, SettingsPage, Target};

/// GNOME Settings.
pub const GNOME_CATALOGS: &[Catalog] = &[Catalog {
    app: "GNOME Settings",
    pages: GNOME,
}];

/// KDE Plasma System Settings.
pub const KDE_CATALOGS: &[Catalog] = &[Catalog {
    app: "System Settings",
    pages: KDE,
}];

/// Cinnamon System Settings and the separate tools.
pub const CINNAMON_CATALOGS: &[Catalog] = &[
    Catalog {
        app: "System Settings",
        pages: CINNAMON,
    },
    Catalog {
        app: "Settings",
        pages: TOOLS,
    },
];

/// The Xfce settings dialogs and the separate tools.
pub const XFCE_CATALOGS: &[Catalog] = &[
    Catalog {
        app: "Xfce Settings",
        pages: XFCE,
    },
    Catalog {
        app: "Settings",
        pages: TOOLS,
    },
];

const fn gnome(args: &'static [&'static str]) -> Target {
    Target::Gnome {
        args,
        fallback: None,
    }
}

const fn gnome_or(args: &'static [&'static str], fallback: &'static [&'static str]) -> Target {
    Target::Gnome {
        args,
        fallback: Some(fallback),
    }
}

/// A KCM with the same name in Plasma 5 and 6.
const fn kcm(module: &'static str) -> Target {
    Target::Kde {
        module,
        plasma5: Some(module),
    }
}

/// A KCM with another name, or none, in Plasma 5.
const fn kcm6(module: &'static str, plasma5: Option<&'static str>) -> Target {
    Target::Kde { module, plasma5 }
}

const fn cinnamon(module: &'static str) -> Target {
    Target::Cinnamon(module)
}

const fn program(program: &'static str, args: &'static [&'static str]) -> Target {
    Target::Program { program, args }
}

const GNOME: &[SettingsPage] = &[
    page("wifi", "Wi-Fi", "wifi", gnome(&["wifi"]), &[WIFI]),
    page(
        "network",
        "Network",
        "network",
        gnome(&["network"]),
        &[NETWORK, &["vpn", "wired"]],
    ),
    page(
        "mobile-network",
        "Mobile Network",
        "smartphone",
        gnome(&["wwan"]),
        &[&[
            "mobile network",
            "mobile broadband",
            "cellular",
            "wwan",
            "lte",
            "5g",
            "sim",
        ]],
    ),
    page(
        "bluetooth",
        "Bluetooth",
        "bluetooth",
        gnome(&["bluetooth"]),
        &[BLUETOOTH],
    ),
    page(
        "display",
        "Displays",
        "monitor",
        gnome(&["display"]),
        &[DISPLAY, NIGHT_LIGHT, &["fractional scaling"]],
    ),
    page("sound", "Sound", "volume", gnome(&["sound"]), &[SOUND]),
    page(
        "power",
        "Power",
        "battery",
        gnome(&["power"]),
        &[
            POWER,
            &["power button", "automatic suspend", "battery percentage"],
        ],
    ),
    page(
        "multitasking",
        "Multitasking",
        "layout-grid",
        gnome(&["multitasking"]),
        &[MULTITASKING, &["active screen edges"]],
    ),
    page(
        "appearance",
        "Appearance",
        "sun-moon",
        gnome(&["background"]),
        &[APPEARANCE, WALLPAPER, &["dark style"]],
    ),
    page(
        "notifications",
        "Notifications",
        "bell",
        gnome(&["notifications"]),
        &[NOTIFICATIONS, &["lock screen notifications"]],
    ),
    page(
        "search",
        "Search",
        "search",
        gnome(&["search"]),
        &[&[
            "search",
            "search locations",
            "activities search",
            "indexing",
            "tracker",
        ]],
    ),
    page(
        "apps",
        "Apps",
        "app",
        gnome(&["applications"]),
        &[&[
            "apps",
            "applications",
            "app permissions",
            "flatpak permissions",
            "storage",
        ]],
    ),
    page(
        "default-apps",
        "Default Apps",
        "app",
        gnome_or(&["default-apps"], &["applications"]),
        &[DEFAULT_APPS],
    ),
    page(
        "online-accounts",
        "Online Accounts",
        "cloud",
        gnome(&["online-accounts"]),
        &[ONLINE_ACCOUNTS],
    ),
    page(
        "sharing",
        "Sharing",
        "share",
        gnome(&["sharing"]),
        &[SHARING, &["device name", "hostname", "computer name"]],
    ),
    page(
        "wellbeing",
        "Wellbeing",
        "hourglass",
        gnome(&["wellbeing"]),
        &[&[
            "wellbeing",
            "screen time",
            "break reminders",
            "eye strain",
            "usage limits",
        ]],
    ),
    page(
        "privacy-security",
        "Privacy & Security",
        "shield",
        gnome(&["privacy"]),
        &[PRIVACY, &["thunderbolt", "device security", "diagnostics"]],
    ),
    page(
        "location",
        "Location",
        "map-pin",
        gnome_or(&["privacy", "location"], &["location"]),
        &[LOCATION],
    ),
    page(
        "camera",
        "Camera",
        "camera",
        gnome_or(&["privacy", "camera"], &["camera"]),
        &[CAMERA],
    ),
    page(
        "lock-screen",
        "Screen Lock",
        "lock",
        gnome_or(&["privacy", "screenlock"], &["screen"]),
        &[
            LOCK_SCREEN,
            &["blank screen delay", "automatic screen lock"],
        ],
    ),
    page(
        "file-history",
        "File History & Trash",
        "trash",
        gnome_or(&["privacy", "usage"], &["usage"]),
        &[&[
            "file history",
            "recent files",
            "trash",
            "temporary files",
            "usage",
            "privacy",
        ]],
    ),
    page(
        "mouse",
        "Mouse & Touchpad",
        "mouse",
        gnome(&["mouse"]),
        &[MOUSE, TOUCHPAD],
    ),
    page(
        "keyboard",
        "Keyboard",
        "keyboard",
        gnome(&["keyboard"]),
        &[
            KEYBOARD,
            &["input sources", "compose key", "special character entry"],
        ],
    ),
    page(
        "shortcuts",
        "Keyboard Shortcuts",
        "command",
        gnome(&["keyboard", "shortcuts"]),
        &[SHORTCUTS, &["custom shortcuts"]],
    ),
    page(
        "printers",
        "Printers",
        "printer",
        gnome(&["printers"]),
        &[PRINTERS],
    ),
    page(
        "drawing-tablet",
        "Wacom Tablet",
        "pen",
        gnome(&["wacom"]),
        &[&[
            "wacom",
            "drawing tablet",
            "graphics tablet",
            "stylus",
            "pen",
        ]],
    ),
    page(
        "color",
        "Color",
        "palette",
        gnome(&["color"]),
        &[&[
            "color",
            "color profiles",
            "color management",
            "icc",
            "calibrate",
        ]],
    ),
    page(
        "accessibility",
        "Accessibility",
        "accessibility",
        gnome(&["universal-access"]),
        &[
            ACCESSIBILITY,
            &["on-screen keyboard", "sticky keys", "large text"],
        ],
    ),
    page(
        "system",
        "System",
        "settings",
        gnome(&["system"]),
        &[&["system", "secure shell"]],
    ),
    page(
        "region",
        "Region & Language",
        "languages",
        gnome_or(&["system", "region"], &["region"]),
        &[REGION],
    ),
    page(
        "date-time",
        "Date & Time",
        "calendar-clock",
        gnome_or(&["system", "datetime"], &["datetime"]),
        &[DATE_TIME, &["automatic time zone"]],
    ),
    page(
        "users",
        "Users",
        "users",
        gnome_or(&["system", "users"], &["user-accounts"]),
        &[USERS, &["fingerprint login", "automatic login"]],
    ),
    page(
        "remote-desktop",
        "Remote Desktop",
        "monitor",
        gnome_or(&["system", "remote-desktop"], &["sharing"]),
        &[REMOTE_DESKTOP, &["remote login"]],
    ),
    page(
        "about",
        "About",
        "info",
        gnome_or(&["system", "about"], &["info-overview"]),
        &[ABOUT, &["os name", "gnome version", "device name"]],
    ),
];

const KDE: &[SettingsPage] = &[
    page(
        "network",
        "Wi-Fi & Networking",
        "wifi",
        kcm("kcm_networkmanagement"),
        &[WIFI, NETWORK, &["connections", "vpn"]],
    ),
    page(
        "bluetooth",
        "Bluetooth",
        "bluetooth",
        kcm("kcm_bluetooth"),
        &[BLUETOOTH],
    ),
    page(
        "online-accounts",
        "Online Accounts",
        "cloud",
        kcm("kcm_kaccounts"),
        &[ONLINE_ACCOUNTS],
    ),
    page(
        "firewall",
        "Firewall",
        "firewall",
        kcm("kcm_firewall"),
        &[&["firewall", "ufw", "firewalld", "ports", "rules"]],
    ),
    page(
        "keyboard",
        "Keyboard",
        "keyboard",
        kcm("kcm_keyboard"),
        &[KEYBOARD, &["num lock", "compose key"]],
    ),
    page(
        "shortcuts",
        "Shortcuts",
        "command",
        kcm("kcm_keys"),
        &[SHORTCUTS, &["global shortcuts"]],
    ),
    page("mouse", "Mouse", "mouse", kcm("kcm_mouse"), &[MOUSE]),
    page(
        "touchpad",
        "Touchpad",
        "touchpad",
        kcm("kcm_touchpad"),
        &[TOUCHPAD],
    ),
    page(
        "drawing-tablet",
        "Drawing Tablet",
        "pen",
        kcm("kcm_tablet"),
        &[&[
            "drawing tablet",
            "graphics tablet",
            "wacom",
            "stylus",
            "pen",
        ]],
    ),
    page(
        "game-controllers",
        "Game Controller",
        "gamepad",
        kcm6("kcm_gamecontroller", None),
        &[&["game controller", "gamepad", "joystick"]],
    ),
    page(
        "display",
        "Display Configuration",
        "monitor",
        kcm("kcm_kscreen"),
        &[DISPLAY],
    ),
    page(
        "night-light",
        "Night Light",
        "moon",
        kcm6("kcm_nightlight", Some("kcm_nightcolor")),
        &[NIGHT_LIGHT],
    ),
    page(
        "sound",
        "Sound",
        "volume",
        kcm("kcm_pulseaudio"),
        &[SOUND, &["pulseaudio", "pipewire"]],
    ),
    page(
        "printers",
        "Printers",
        "printer",
        kcm("kcm_printer_manager"),
        &[PRINTERS],
    ),
    page(
        "power",
        "Power Management",
        "battery",
        kcm("kcm_powerdevilprofilesconfig"),
        &[POWER, &["energy saving", "powerdevil"]],
    ),
    page(
        "notifications",
        "Notifications",
        "bell",
        kcm("kcm_notifications"),
        &[NOTIFICATIONS],
    ),
    page(
        "region",
        "Region & Language",
        "languages",
        kcm("kcm_regionandlang"),
        &[REGION],
    ),
    page(
        "date-time",
        "Date & Time",
        "calendar-clock",
        kcm("kcm_clock"),
        &[DATE_TIME],
    ),
    page(
        "accessibility",
        "Accessibility",
        "accessibility",
        kcm("kcm_access"),
        &[ACCESSIBILITY, &["bell", "modifier keys", "sticky keys"]],
    ),
    page(
        "default-apps",
        "Default Applications",
        "app",
        kcm("kcm_componentchooser"),
        &[DEFAULT_APPS],
    ),
    page(
        "file-associations",
        "File Associations",
        "file",
        kcm("kcm_filetypes"),
        &[&["file associations", "file types", "mime types", "open with"]],
    ),
    page(
        "startup-apps",
        "Autostart",
        "rocket",
        kcm("kcm_autostart"),
        &[STARTUP_APPS, &["login scripts"]],
    ),
    page(
        "file-search",
        "File Search",
        "search",
        kcm("kcm_baloofile"),
        &[&["file search", "baloo", "indexing", "file indexer"]],
    ),
    page("users", "Users", "users", kcm("kcm_users"), &[USERS]),
    page(
        "login-screen",
        "Login Screen (SDDM)",
        "lock",
        kcm("kcm_sddm"),
        &[&[
            "login screen",
            "sddm",
            "display manager",
            "greeter",
            "autologin",
        ]],
    ),
    page(
        "lock-screen",
        "Screen Locking",
        "lock",
        kcm("kcm_screenlocker"),
        &[LOCK_SCREEN],
    ),
    page(
        "virtual-desktops",
        "Virtual Desktops",
        "layout-grid",
        kcm("kcm_kwin_virtualdesktops"),
        &[MULTITASKING],
    ),
    page(
        "global-theme",
        "Global Theme",
        "sun-moon",
        kcm("kcm_lookandfeel"),
        &[APPEARANCE, &["global theme", "look and feel", "breeze"]],
    ),
    page(
        "appearance",
        "Colors",
        "palette",
        kcm("kcm_colors"),
        &[&[
            "colors",
            "color scheme",
            "accent color",
            "dark mode",
            "light mode",
        ]],
    ),
    page(
        "wallpaper",
        "Wallpaper",
        "image",
        kcm6("kcm_wallpaper", None),
        &[WALLPAPER],
    ),
    page(
        "fonts",
        "Fonts",
        "type",
        kcm("kcm_fonts"),
        &[FONTS, &["anti-aliasing"]],
    ),
    page(
        "icons",
        "Icons",
        "layout-grid",
        kcm("kcm_icons"),
        &[&["icons", "icon theme"]],
    ),
    page(
        "cursors",
        "Cursors",
        "mouse",
        kcm("kcm_cursortheme"),
        &[&["cursors", "cursor theme", "cursor size", "pointer"]],
    ),
    page(
        "updates",
        "Software Update",
        "refresh",
        kcm("kcm_updates"),
        &[UPDATES, &["discover", "offline updates"]],
    ),
    page(
        "about",
        "About this System",
        "info",
        kcm("kcm_about-distro"),
        &[ABOUT, &["kde plasma version", "distribution"]],
    ),
];

const CINNAMON: &[SettingsPage] = &[
    page(
        "appearance",
        "Themes",
        "sun-moon",
        cinnamon("themes"),
        &[APPEARANCE, &["themes", "icons", "cursor", "window borders"]],
    ),
    page(
        "wallpaper",
        "Backgrounds",
        "image",
        cinnamon("backgrounds"),
        &[WALLPAPER],
    ),
    page(
        "desktop",
        "Desktop",
        "app",
        cinnamon("desktop"),
        &[&["desktop", "desktop icons", "home icon", "trash icon"]],
    ),
    page(
        "fonts",
        "Font Selection",
        "type",
        cinnamon("fonts"),
        &[FONTS],
    ),
    page(
        "panel",
        "Panel",
        "panels",
        cinnamon("panel"),
        &[&["panel", "taskbar", "auto hide", "panel height"]],
    ),
    page(
        "windows",
        "Windows",
        "app",
        cinnamon("windows"),
        &[&["windows", "titlebar", "alt tab", "focus", "window behavior"]],
    ),
    page(
        "multitasking",
        "Workspaces",
        "layout-grid",
        cinnamon("workspaces"),
        &[MULTITASKING],
    ),
    page(
        "hot-corners",
        "Hot Corners",
        "layout-grid",
        cinnamon("hotcorner"),
        &[&["hot corners", "hot corner", "expo", "scale"]],
    ),
    page(
        "startup-apps",
        "Startup Applications",
        "rocket",
        cinnamon("startup"),
        &[STARTUP_APPS],
    ),
    page(
        "default-apps",
        "Preferred Applications",
        "app",
        cinnamon("default"),
        &[DEFAULT_APPS, &["removable media"]],
    ),
    page(
        "notifications",
        "Notifications",
        "bell",
        cinnamon("notifications"),
        &[NOTIFICATIONS],
    ),
    page(
        "privacy-security",
        "Privacy",
        "shield",
        cinnamon("privacy"),
        &[PRIVACY, &["recent files"]],
    ),
    page(
        "accessibility",
        "Accessibility",
        "accessibility",
        cinnamon("accessibility"),
        &[ACCESSIBILITY],
    ),
    page(
        "general",
        "General",
        "settings",
        cinnamon("general"),
        &[&["general", "scaling", "compositing"]],
    ),
    page(
        "lock-screen",
        "Screensaver",
        "lock",
        cinnamon("screensaver"),
        &[LOCK_SCREEN],
    ),
    page(
        "date-time",
        "Date & Time",
        "calendar-clock",
        cinnamon("calendar"),
        &[DATE_TIME],
    ),
    page(
        "account",
        "Account Details",
        "user",
        cinnamon("user"),
        &[&[
            "account details",
            "account",
            "password",
            "change password",
            "picture",
        ]],
    ),
    page(
        "users",
        "Users and Groups",
        "users",
        program("cinnamon-settings-users", &[]),
        &[USERS, &["groups"]],
    ),
    page(
        "display",
        "Display",
        "monitor",
        cinnamon("display"),
        &[DISPLAY],
    ),
    page(
        "night-light",
        "Night Light",
        "moon",
        cinnamon("nightlight"),
        &[NIGHT_LIGHT],
    ),
    page("sound", "Sound", "volume", cinnamon("sound"), &[SOUND]),
    page(
        "power",
        "Power Management",
        "battery",
        cinnamon("power"),
        &[POWER],
    ),
    page(
        "keyboard",
        "Keyboard",
        "keyboard",
        cinnamon("keyboard"),
        &[KEYBOARD, SHORTCUTS],
    ),
    page(
        "mouse",
        "Mouse and Touchpad",
        "mouse",
        cinnamon("mouse"),
        &[MOUSE, TOUCHPAD],
    ),
    page(
        "gestures",
        "Gestures",
        "hand",
        cinnamon("gestures"),
        &[&["gestures", "touchpad gestures", "swipe", "pinch"]],
    ),
    page("about", "System Info", "info", cinnamon("info"), &[ABOUT]),
];

const XFCE: &[SettingsPage] = &[
    page(
        "settings-manager",
        "Settings Manager",
        "settings",
        program("xfce4-settings-manager", &[]),
        &[&[
            "settings manager",
            "all settings",
            "control center",
            "xfce settings",
        ]],
    ),
    page(
        "appearance",
        "Appearance",
        "sun-moon",
        program("xfce4-appearance-settings", &[]),
        &[APPEARANCE, &["icons", "gtk theme", "fonts"]],
    ),
    page(
        "wallpaper",
        "Desktop",
        "image",
        program("xfdesktop-settings", &[]),
        &[WALLPAPER, &["desktop icons"]],
    ),
    page(
        "display",
        "Display",
        "monitor",
        program("xfce4-display-settings", &[]),
        &[DISPLAY],
    ),
    page(
        "keyboard",
        "Keyboard",
        "keyboard",
        program("xfce4-keyboard-settings", &[]),
        &[KEYBOARD, SHORTCUTS],
    ),
    page(
        "mouse",
        "Mouse and Touchpad",
        "mouse",
        program("xfce4-mouse-settings", &[]),
        &[MOUSE, TOUCHPAD],
    ),
    page(
        "panel",
        "Panel",
        "panels",
        program("xfce4-panel", &["--preferences"]),
        &[&["panel", "taskbar", "panel preferences"]],
    ),
    page(
        "window-manager",
        "Window Manager",
        "app",
        program("xfwm4-settings", &[]),
        &[&[
            "window manager",
            "xfwm",
            "window theme",
            "title bar",
            "window shortcuts",
        ]],
    ),
    page(
        "window-manager-tweaks",
        "Window Manager Tweaks",
        "sliders",
        program("xfwm4-tweaks-settings", &[]),
        &[&[
            "window manager tweaks",
            "compositor",
            "compositing",
            "shadows",
            "transparency",
        ]],
    ),
    page(
        "multitasking",
        "Workspaces",
        "layout-grid",
        program("xfwm4-workspace-settings", &[]),
        &[MULTITASKING],
    ),
    page(
        "notifications",
        "Notifications",
        "bell",
        program("xfce4-notifyd-config", &[]),
        &[NOTIFICATIONS],
    ),
    page(
        "power",
        "Power Manager",
        "battery",
        program("xfce4-power-manager-settings", &[]),
        &[POWER],
    ),
    page(
        "startup-apps",
        "Session and Startup",
        "rocket",
        program("xfce4-session-settings", &[]),
        &[STARTUP_APPS, &["session", "logout settings"]],
    ),
    page(
        "default-apps",
        "Default Applications",
        "app",
        program("xfce4-mime-settings", &[]),
        &[DEFAULT_APPS, &["mime types"]],
    ),
    page(
        "accessibility",
        "Accessibility",
        "accessibility",
        program("xfce4-accessibility-settings", &[]),
        &[ACCESSIBILITY],
    ),
    page(
        "color",
        "Color Profiles",
        "palette",
        program("xfce4-color-settings", &[]),
        &[&["color profiles", "color management", "icc", "calibrate"]],
    ),
    page(
        "removable-media",
        "Removable Drives and Media",
        "usb",
        program("thunar-volman-settings", &[]),
        &[&[
            "removable drives",
            "removable media",
            "automount",
            "autorun",
            "usb stick",
        ]],
    ),
    page(
        "lock-screen",
        "Screensaver",
        "lock",
        program("xfce4-screensaver-preferences", &[]),
        &[LOCK_SCREEN],
    ),
    page(
        "sound",
        "Volume Control",
        "volume",
        program("pavucontrol", &[]),
        &[SOUND, &["pulseaudio", "pipewire"]],
    ),
];

/// Network, Bluetooth and printer tools that desktops without their own panels use.
const TOOLS: &[SettingsPage] = &[
    page(
        "network",
        "Network Connections",
        "network",
        program("nm-connection-editor", &[]),
        &[NETWORK, WIFI, &["vpn", "networkmanager"]],
    ),
    page(
        "bluetooth",
        "Bluetooth",
        "bluetooth",
        program("blueman-manager", &[]),
        &[BLUETOOTH, &["blueman"]],
    ),
    page(
        "printers",
        "Printers",
        "printer",
        program("system-config-printer", &[]),
        &[PRINTERS],
    ),
];
