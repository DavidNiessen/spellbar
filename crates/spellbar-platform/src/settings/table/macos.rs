//! macOS System Settings panes.
//!
//! macOS 13 (Ventura) replaced System Preferences with System Settings, whose panes are app
//! extensions with new identifiers. `legacy` names the System Preferences pane of macOS 12
//! and older; pages without one are only offered on macOS 13 and later. Privacy pages open
//! a section of Privacy & Security through an `?anchor`, which both versions understand.
//!
//! Left out on purpose: panes that recent releases removed or moved and whose links no
//! longer open them (Screen Saver, Passwords, Profiles, VPN).

use super::{
    ABOUT, ACCESSIBILITY, APPEARANCE, BLUETOOTH, CAMERA, DATE_TIME, DEFAULT_APPS, DISPLAY,
    KEYBOARD, LOCATION, LOCK_SCREEN, MICROPHONE, MOUSE, NETWORK, NIGHT_LIGHT, NOTIFICATIONS,
    ONLINE_ACCOUNTS, POWER, PRINTERS, PRIVACY, REGION, SHARING, SOUND, STARTUP_APPS, STORAGE,
    TOUCHPAD, UPDATES, USERS, WALLPAPER, WIFI, page,
};
use crate::settings::{Catalog, SettingsPage, Target};

/// The catalogs: System Settings.
pub const CATALOGS: &[Catalog] = &[Catalog {
    app: "System Settings",
    pages: PAGES,
}];

/// The app name before macOS 13.
pub const LEGACY_APP: &str = "System Preferences";

const fn pane(pane: &'static str, legacy: Option<&'static str>) -> Target {
    Target::MacPane { pane, legacy }
}

const PAGES: &[SettingsPage] = &[
    page(
        "apple-account",
        "Apple Account",
        "user",
        pane(
            "com.apple.systempreferences.AppleIDSettings",
            Some("com.apple.preferences.AppleIDPrefPane"),
        ),
        &[&[
            "apple id",
            "icloud",
            "account",
            "sign in",
            "media purchases",
        ]],
    ),
    page(
        "family",
        "Family",
        "users",
        pane(
            "com.apple.Family-Settings.extension",
            Some("com.apple.preferences.FamilySharingPrefPane"),
        ),
        &[&["family sharing", "parental controls", "children", "kids"]],
    ),
    page(
        "wifi",
        "Wi-Fi",
        "wifi",
        pane(
            "com.apple.wifi-settings-extension",
            Some("com.apple.preference.network"),
        ),
        &[WIFI, &["airport"]],
    ),
    page(
        "bluetooth",
        "Bluetooth",
        "bluetooth",
        pane(
            "com.apple.BluetoothSettings",
            Some("com.apple.preferences.Bluetooth"),
        ),
        &[BLUETOOTH, &["airpods", "magic keyboard", "magic mouse"]],
    ),
    page(
        "network",
        "Network",
        "network",
        pane(
            "com.apple.Network-Settings.extension",
            Some("com.apple.preference.network"),
        ),
        &[NETWORK, &["firewall", "thunderbolt bridge", "vpn"]],
    ),
    page(
        "notifications",
        "Notifications",
        "bell",
        pane(
            "com.apple.Notifications-Settings.extension",
            Some("com.apple.preference.notifications"),
        ),
        &[NOTIFICATIONS, &["notification center"]],
    ),
    page(
        "sound",
        "Sound",
        "volume",
        pane(
            "com.apple.Sound-Settings.extension",
            Some("com.apple.preference.sound"),
        ),
        &[SOUND, &["startup sound", "balance"]],
    ),
    page(
        "focus",
        "Focus",
        "moon",
        pane("com.apple.Focus-Settings.extension", None),
        &[&[
            "focus",
            "do not disturb",
            "dnd",
            "sleep",
            "work",
            "quiet",
            "silence",
        ]],
    ),
    page(
        "screen-time",
        "Screen Time",
        "hourglass",
        pane(
            "com.apple.Screen-Time-Settings.extension",
            Some("com.apple.preference.screentime"),
        ),
        &[&[
            "screen time",
            "app limits",
            "downtime",
            "parental controls",
            "content restrictions",
            "usage",
            "wellbeing",
        ]],
    ),
    page(
        "general",
        "General",
        "settings",
        pane("com.apple.systempreferences.GeneralSettings", None),
        &[&["general", "system"]],
    ),
    page(
        "about",
        "About",
        "info",
        pane("com.apple.SystemProfiler.AboutExtension", None),
        &[ABOUT, &["about this mac", "macos version", "warranty"]],
    ),
    page(
        "software-update",
        "Software Update",
        "refresh",
        pane(
            "com.apple.Software-Update-Settings.extension",
            Some("com.apple.preferences.softwareupdate"),
        ),
        &[UPDATES, &["macos update", "automatic updates", "beta"]],
    ),
    page(
        "storage",
        "Storage",
        "hard-drive",
        pane("com.apple.settings.Storage", None),
        &[STORAGE, &["optimize storage", "purgeable"]],
    ),
    page(
        "airdrop-handoff",
        "AirDrop & Handoff",
        "share",
        pane("com.apple.AirDrop-Handoff-Settings.extension", None),
        &[&[
            "airdrop",
            "handoff",
            "airplay receiver",
            "continuity",
            "universal clipboard",
        ]],
    ),
    page(
        "startup-apps",
        "Login Items & Extensions",
        "rocket",
        pane("com.apple.LoginItems-Settings.extension", None),
        &[STARTUP_APPS, &["background items", "extensions"]],
    ),
    page(
        "region",
        "Language & Region",
        "languages",
        pane(
            "com.apple.Localization-Settings.extension",
            Some("com.apple.Localization"),
        ),
        &[REGION, &["preferred languages", "live text"]],
    ),
    page(
        "date-time",
        "Date & Time",
        "calendar-clock",
        pane(
            "com.apple.Date-Time-Settings.extension",
            Some("com.apple.preference.datetime"),
        ),
        &[DATE_TIME],
    ),
    page(
        "sharing",
        "Sharing",
        "share",
        pane(
            "com.apple.Sharing-Settings.extension",
            Some("com.apple.preferences.sharing"),
        ),
        &[
            SHARING,
            &[
                "remote management",
                "internet sharing",
                "computer name",
                "hostname",
                "local hostname",
                "content caching",
            ],
        ],
    ),
    page(
        "time-machine",
        "Time Machine",
        "archive",
        pane(
            "com.apple.Time-Machine-Settings.extension",
            Some("com.apple.prefs.backup"),
        ),
        &[&["backup", "back up", "restore", "time machine", "snapshots"]],
    ),
    page(
        "transfer-reset",
        "Transfer or Reset",
        "rotate-ccw",
        pane("com.apple.Transfer-Reset-Settings.extension", None),
        &[&[
            "erase all content and settings",
            "factory reset",
            "migration",
            "transfer",
        ]],
    ),
    page(
        "startup-disk",
        "Startup Disk",
        "hard-drive",
        pane(
            "com.apple.Startup-Disk-Settings.extension",
            Some("com.apple.preference.startupdisk"),
        ),
        &[&["boot", "startup disk", "boot volume", "target disk"]],
    ),
    page(
        "appearance",
        "Appearance",
        "sun-moon",
        pane(
            "com.apple.Appearance-Settings.extension",
            Some("com.apple.preference.general"),
        ),
        &[
            APPEARANCE,
            &["highlight color", "sidebar icon size", "scroll bars"],
        ],
    ),
    page(
        "accessibility",
        "Accessibility",
        "accessibility",
        pane(
            "com.apple.Accessibility-Settings.extension",
            Some("com.apple.preference.universalaccess"),
        ),
        &[
            ACCESSIBILITY,
            &["voiceover", "reduce motion", "spoken content", "captions"],
        ],
    ),
    page(
        "control-center",
        "Control Center",
        "sliders",
        pane(
            "com.apple.ControlCenter-Settings.extension",
            Some("com.apple.preference.dock"),
        ),
        &[&[
            "menu bar",
            "menu bar icons",
            "status bar",
            "clock options",
            "battery percentage",
        ]],
    ),
    page(
        "siri",
        "Siri",
        "mic",
        pane(
            "com.apple.Siri-Settings.extension",
            Some("com.apple.preference.speech"),
        ),
        &[&[
            "siri",
            "apple intelligence",
            "voice assistant",
            "hey siri",
            "dictation",
        ]],
    ),
    page(
        "privacy-security",
        "Privacy & Security",
        "shield",
        pane(
            "com.apple.settings.PrivacySecurity.extension",
            Some("com.apple.preference.security"),
        ),
        &[
            PRIVACY,
            &["filevault", "gatekeeper", "lockdown mode", "allow apps"],
        ],
    ),
    page(
        "location",
        "Location Services",
        "map-pin",
        pane(
            "com.apple.settings.PrivacySecurity.extension?Privacy_LocationServices",
            Some("com.apple.preference.security?Privacy_LocationServices"),
        ),
        &[LOCATION],
    ),
    page(
        "camera",
        "Camera Access",
        "camera",
        pane(
            "com.apple.settings.PrivacySecurity.extension?Privacy_Camera",
            Some("com.apple.preference.security?Privacy_Camera"),
        ),
        &[CAMERA],
    ),
    page(
        "microphone",
        "Microphone Access",
        "mic",
        pane(
            "com.apple.settings.PrivacySecurity.extension?Privacy_Microphone",
            Some("com.apple.preference.security?Privacy_Microphone"),
        ),
        &[MICROPHONE],
    ),
    page(
        "full-disk-access",
        "Full Disk Access",
        "hard-drive",
        pane(
            "com.apple.settings.PrivacySecurity.extension?Privacy_AllFiles",
            Some("com.apple.preference.security?Privacy_AllFiles"),
        ),
        &[&[
            "full disk access",
            "files and folders",
            "privacy",
            "permissions",
        ]],
    ),
    page(
        "accessibility-access",
        "Accessibility Access",
        "accessibility",
        pane(
            "com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility",
            Some("com.apple.preference.security?Privacy_Accessibility"),
        ),
        &[&[
            "control your computer",
            "privacy",
            "permissions",
            "automation",
        ]],
    ),
    page(
        "screen-recording",
        "Screen Recording Access",
        "monitor",
        pane(
            "com.apple.settings.PrivacySecurity.extension?Privacy_ScreenCapture",
            Some("com.apple.preference.security?Privacy_ScreenCapture"),
        ),
        &[&[
            "screen recording",
            "screen capture",
            "screenshot",
            "privacy",
            "permissions",
        ]],
    ),
    page(
        "desktop-dock",
        "Desktop & Dock",
        "panels",
        pane(
            "com.apple.Desktop-Settings.extension",
            Some("com.apple.preference.dock"),
        ),
        &[&[
            "dock",
            "desktop",
            "stage manager",
            "mission control",
            "hot corners",
            "window tiling",
            "default web browser",
            "minimize",
            "spaces",
        ]],
    ),
    page(
        "display",
        "Displays",
        "monitor",
        pane(
            "com.apple.Displays-Settings.extension",
            Some("com.apple.preference.displays"),
        ),
        &[
            DISPLAY,
            NIGHT_LIGHT,
            &["true tone", "retina", "sidecar", "airplay display"],
        ],
    ),
    page(
        "wallpaper",
        "Wallpaper",
        "image",
        pane(
            "com.apple.Wallpaper-Settings.extension",
            Some("com.apple.preference.desktopscreeneffect"),
        ),
        &[WALLPAPER],
    ),
    page(
        "power",
        "Battery",
        "battery",
        pane(
            "com.apple.Battery-Settings.extension",
            Some("com.apple.preference.battery"),
        ),
        &[
            POWER,
            &[
                "energy saver",
                "low power mode",
                "battery health",
                "charging",
            ],
        ],
    ),
    page(
        "lock-screen",
        "Lock Screen",
        "lock",
        pane("com.apple.Lock-Screen-Settings.extension", None),
        &[LOCK_SCREEN, &["turn display off"]],
    ),
    page(
        "touch-id-password",
        "Touch ID & Password",
        "fingerprint",
        pane(
            "com.apple.Touch-ID-Settings.extension",
            Some("com.apple.preferences.password"),
        ),
        &[&[
            "touch id",
            "fingerprint",
            "password",
            "change password",
            "biometrics",
            "apple watch unlock",
        ]],
    ),
    page(
        "users",
        "Users & Groups",
        "users",
        pane(
            "com.apple.Users-Groups-Settings.extension",
            Some("com.apple.preferences.users"),
        ),
        &[USERS, &["groups", "automatic login"]],
    ),
    page(
        "online-accounts",
        "Internet Accounts",
        "mail",
        pane(
            "com.apple.Internet-Accounts-Settings.extension",
            Some("com.apple.preferences.internetaccounts"),
        ),
        &[
            ONLINE_ACCOUNTS,
            &[
                "mail accounts",
                "exchange",
                "calendar accounts",
                "contacts accounts",
            ],
        ],
    ),
    page(
        "game-center",
        "Game Center",
        "gamepad",
        pane("com.apple.Game-Center-Settings.extension", None),
        &[&["game center", "games", "gaming", "friends"]],
    ),
    page(
        "wallet",
        "Wallet & Apple Pay",
        "wallet",
        pane(
            "com.apple.WalletSettingsExtension",
            Some("com.apple.preferences.wallet"),
        ),
        &[&["apple pay", "wallet", "credit card", "payment", "cards"]],
    ),
    page(
        "keyboard",
        "Keyboard",
        "keyboard",
        pane(
            "com.apple.Keyboard-Settings.extension",
            Some("com.apple.preference.keyboard"),
        ),
        &[
            KEYBOARD,
            &[
                "keyboard shortcuts",
                "dictation",
                "text replacements",
                "globe key",
                "fn key",
                "keyboard brightness",
            ],
        ],
    ),
    page(
        "mouse",
        "Mouse",
        "mouse",
        pane(
            "com.apple.Mouse-Settings.extension",
            Some("com.apple.preference.mouse"),
        ),
        &[MOUSE, &["tracking speed", "secondary click", "right click"]],
    ),
    page(
        "touchpad",
        "Trackpad",
        "touchpad",
        pane(
            "com.apple.Trackpad-Settings.extension",
            Some("com.apple.preference.trackpad"),
        ),
        &[
            TOUCHPAD,
            &[
                "force click",
                "tracking speed",
                "secondary click",
                "right click",
            ],
        ],
    ),
    page(
        "game-controllers",
        "Game Controllers",
        "gamepad",
        pane("com.apple.Game-Controller-Settings.extension", None),
        &[&[
            "game controller",
            "gamepad",
            "joystick",
            "xbox controller",
            "playstation controller",
        ]],
    ),
    page(
        "printers",
        "Printers & Scanners",
        "printer",
        pane(
            "com.apple.Print-Scan-Settings.extension",
            Some("com.apple.preference.printfax"),
        ),
        &[PRINTERS, &["fax"]],
    ),
    page(
        "extensions",
        "Extensions",
        "blocks",
        pane(
            "com.apple.ExtensionsPreferences",
            Some("com.apple.preferences.extensions"),
        ),
        &[&[
            "extensions",
            "share menu",
            "finder extensions",
            "quick look",
            "plugins",
        ]],
    ),
    page(
        "default-apps",
        "Default Web Browser",
        "globe",
        pane(
            "com.apple.Desktop-Settings.extension",
            Some("com.apple.preference.general"),
        ),
        &[DEFAULT_APPS],
    ),
];
