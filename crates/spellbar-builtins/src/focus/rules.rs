//! What a focus session blocks or allows: presets of apps and sites, built-in categories of
//! common distractions, and telling whether the window in front breaks them.
//!
//! Presets live in `focus.json` in the config folder, edited in Settings › Focus or by hand.
//! A preset either blocks what it lists (`"mode": "block"`) or allows only what it lists
//! (`"mode": "allow"`), each with apps, sites and categories:
//!
//! ```json
//! { "presets": [
//!   { "id": "deep-work", "name": "Deep Work", "mode": "block",
//!     "categories": ["social", "video"], "apps": ["Slack"], "sites": ["news.example.com"] }
//! ] }
//! ```
//!
//! Apps are matched by name or ID (bundle identifier, executable, window class), sites by
//! domain, subdomains included. Sites are told from the browser window's title: the page's
//! host when the browser history knows the title, else the site's domain or name in the
//! title. Nothing reads the browser's traffic, so this is best effort.

use serde::{Deserialize, Serialize};

/// Whether a preset blocks what it lists or allows only that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "FocusMode")]
pub enum Mode {
    /// Block what is listed.
    #[default]
    Block,
    /// Allow only what is listed (and the system's own apps).
    Allow,
}

/// A saved set of apps and sites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "FocusPreset")]
pub struct Preset {
    /// Stable ID, derived from the name.
    #[serde(default)]
    pub id: String,
    /// Shown in the bar and settings.
    pub name: String,
    /// Block or allow.
    #[serde(default)]
    pub mode: Mode,
    /// Built-in categories (`social`, `video`…) whose apps and sites count as listed.
    #[serde(default)]
    pub categories: Vec<String>,
    /// Apps by name or ID.
    #[serde(default)]
    pub apps: Vec<String>,
    /// Sites by domain (`youtube.com`).
    #[serde(default)]
    pub sites: Vec<String>,
}

/// The presets file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetsFile {
    /// The presets, in the user's order.
    #[serde(default)]
    pub presets: Vec<Preset>,
}

/// A built-in category of distractions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Category {
    /// Its ID in presets.
    pub id: &'static str,
    /// Shown in settings.
    pub name: &'static str,
    /// Apps by name.
    pub apps: &'static [&'static str],
    /// Sites by domain, each with words its window titles carry when the domain itself is not
    /// in them (empty when the name in the domain is enough).
    pub sites: &'static [(&'static str, &'static str)],
}

/// The built-in categories.
pub const CATEGORIES: &[Category] = &[
    Category {
        id: "social",
        name: "Social Media",
        apps: &["Facebook", "Instagram", "TikTok", "Twitter", "Threads"],
        sites: &[
            ("facebook.com", ""),
            ("instagram.com", ""),
            ("x.com", "/ X"),
            ("twitter.com", ""),
            ("tiktok.com", ""),
            ("reddit.com", ""),
            ("linkedin.com", ""),
            ("threads.net", ""),
            ("bsky.app", "Bluesky"),
            ("mastodon.social", "Mastodon"),
            ("pinterest.com", ""),
            ("tumblr.com", ""),
        ],
    },
    Category {
        id: "video",
        name: "Video & Streaming",
        apps: &["Netflix", "Twitch", "Prime Video", "Disney+"],
        sites: &[
            ("youtube.com", ""),
            ("netflix.com", ""),
            ("twitch.tv", ""),
            ("vimeo.com", ""),
            ("primevideo.com", "Prime Video"),
            ("disneyplus.com", "Disney+"),
            ("hulu.com", ""),
        ],
    },
    Category {
        id: "news",
        name: "News",
        apps: &["News"],
        sites: &[
            ("news.ycombinator.com", "Hacker News"),
            ("news.google.com", "Google News"),
            ("cnn.com", ""),
            ("bbc.com", "BBC"),
            ("bbc.co.uk", "BBC"),
            ("nytimes.com", "New York Times"),
            ("theguardian.com", "The Guardian"),
            ("washingtonpost.com", "Washington Post"),
            ("reuters.com", ""),
            ("spiegel.de", "DER SPIEGEL"),
        ],
    },
    Category {
        id: "games",
        name: "Games",
        apps: &[
            "Steam",
            "Epic Games Launcher",
            "Battle.net",
            "Lutris",
            "Heroic Games Launcher",
            "Minecraft",
        ],
        sites: &[
            ("store.steampowered.com", ""),
            ("epicgames.com", ""),
            ("roblox.com", ""),
            ("chess.com", ""),
            ("lichess.org", ""),
        ],
    },
    Category {
        id: "shopping",
        name: "Shopping",
        apps: &[],
        sites: &[
            ("amazon.com", ""),
            ("amazon.de", ""),
            ("amazon.co.uk", ""),
            ("ebay.com", ""),
            ("etsy.com", ""),
            ("aliexpress.com", "AliExpress"),
            ("temu.com", ""),
        ],
    },
    Category {
        id: "chat",
        name: "Chat & Messages",
        apps: &[
            "Slack",
            "Discord",
            "Telegram",
            "Telegram Desktop",
            "WhatsApp",
            "Signal",
            "Messages",
            "Microsoft Teams",
            "Element",
        ],
        sites: &[
            ("discord.com", "Discord"),
            ("web.whatsapp.com", "WhatsApp"),
            ("web.telegram.org", "Telegram"),
            ("app.slack.com", "Slack"),
            ("messenger.com", "Messenger"),
        ],
    },
];

/// Apps every session allows: the desktop's own file manager and settings, so an allow list
/// never fights the system.
const ALWAYS_ALLOWED: &[&str] = &[
    "com.apple.finder",
    "com.apple.systempreferences",
    "com.apple.Preferences",
    "com.apple.loginwindow",
    "explorer.exe",
    "explorer",
    "SystemSettings.exe",
    "org.gnome.Nautilus",
    "nautilus",
    "dolphin",
    "gnome-control-center",
    "systemsettings",
    "gnome-shell",
    "plasmashell",
];

/// The presets a new presets file starts with.
pub fn default_presets() -> Vec<Preset> {
    vec![
        Preset {
            id: "deep-work".into(),
            name: "Deep Work".into(),
            mode: Mode::Block,
            categories: vec![
                "social".into(),
                "video".into(),
                "news".into(),
                "games".into(),
                "shopping".into(),
            ],
            apps: Vec::new(),
            sites: Vec::new(),
        },
        Preset {
            id: "no-chat".into(),
            name: "Deep Work, No Chat".into(),
            mode: Mode::Block,
            categories: vec![
                "social".into(),
                "video".into(),
                "news".into(),
                "games".into(),
                "shopping".into(),
                "chat".into(),
            ],
            apps: Vec::new(),
            sites: Vec::new(),
        },
    ]
}

impl PresetsFile {
    /// Reads the file's text; IDs missing or used twice are derived from the names.
    ///
    /// # Errors
    ///
    /// When the text is not a presets file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut file: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        file.normalize();
        Ok(file)
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Gives every preset a unique ID and drops empty entries.
    pub fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for preset in &mut self.presets {
            preset.name = preset.name.trim().to_owned();
            if preset.name.is_empty() {
                preset.name = "Preset".into();
            }
            let base = if preset.id.trim().is_empty() {
                spellbar_config::list::slug(&preset.name, "preset")
            } else {
                preset.id.trim().to_owned()
            };
            let mut id = base.clone();
            let mut number = 2;
            while !seen.insert(id.clone()) {
                id = format!("{base}-{number}");
                number += 1;
            }
            preset.id = id;
            for list in [&mut preset.apps, &mut preset.sites, &mut preset.categories] {
                for entry in list.iter_mut() {
                    *entry = entry.trim().to_owned();
                }
                list.retain(|entry| !entry.is_empty());
                let mut unique = std::collections::HashSet::new();
                list.retain(|entry| unique.insert(entry.to_lowercase()));
            }
            for site in &mut preset.sites {
                *site = site_domain(site);
            }
        }
    }

    /// The preset with `id`.
    pub fn get(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|preset| preset.id == id)
    }
}

/// `https://www.YouTube.com/watch?v=1` → `youtube.com`.
pub fn site_domain(site: &str) -> String {
    let site = site.trim().to_lowercase();
    let site = site
        .split_once("://")
        .map_or(site.as_str(), |(_, rest)| rest);
    let site = site.split(['/', '?', '#']).next().unwrap_or_default();
    let site = site.split(':').next().unwrap_or_default();
    let site = site.trim_start_matches("*.");
    site.strip_prefix("www.").unwrap_or(site).to_owned()
}

/// The window in front, as focus sessions look at it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrontWindow {
    /// The window, by its raw platform ID.
    pub window: u64,
    /// The app's name.
    pub app_name: String,
    /// The app's ID: bundle identifier, executable path or window class.
    pub app_id: String,
    /// The window class's instance name on X11.
    pub instance: Option<String>,
    /// The app's executable or bundle.
    pub path: Option<String>,
    /// The window's title.
    pub title: String,
    /// Whether the app is a web browser.
    pub browser: bool,
    /// The page's host, when the browser history knows the title.
    pub host: Option<String>,
}

/// What a session thinks of the window in front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Fine.
    Allowed,
    /// The app is blocked (or not on the allow list).
    App {
        /// The app's name.
        name: String,
        /// The key [`allowing`] an app for the session uses.
        key: String,
    },
    /// The site is blocked (or not on the allow list).
    Site {
        /// The site's domain.
        domain: String,
    },
}

/// A preset with its categories spelled out, ready to judge windows.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    mode: Mode,
    apps: Vec<String>,
    /// Domains with title words.
    sites: Vec<(String, String)>,
}

impl Rules {
    /// The rules of `preset`.
    pub fn of(preset: &Preset) -> Self {
        // A Linux launcher entry (`firefox.desktop`) names the app its windows report without
        // the extension.
        let mut apps: Vec<String> = preset
            .apps
            .iter()
            .map(|app| {
                let app = app.trim().to_lowercase();
                app.strip_suffix(".desktop")
                    .map_or_else(|| app.clone(), str::to_owned)
            })
            .collect();
        let mut sites: Vec<(String, String)> = preset
            .sites
            .iter()
            .map(|site| (site_domain(site), String::new()))
            .collect();
        for id in &preset.categories {
            if let Some(category) = CATEGORIES.iter().find(|category| category.id == id) {
                apps.extend(category.apps.iter().map(|app| app.to_lowercase()));
                sites.extend(
                    category
                        .sites
                        .iter()
                        .map(|(domain, words)| ((*domain).to_owned(), (*words).to_owned())),
                );
            }
        }
        Self {
            mode: preset.mode,
            apps,
            sites,
        }
    }

    /// Whether these rules block nothing at all.
    pub fn is_empty(&self) -> bool {
        self.mode == Mode::Block && self.apps.is_empty() && self.sites.is_empty()
    }

    /// What the rules think of `front`, with `allowed` apps let through for this session.
    pub fn judge(&self, front: &FrontWindow, allowed: &[String]) -> Verdict {
        let key = app_key(front);
        let names = app_names(front);
        let always = names.iter().any(|name| {
            ALWAYS_ALLOWED
                .iter()
                .any(|always| always.eq_ignore_ascii_case(name))
        });
        if always || allowed.iter().any(|app| app.eq_ignore_ascii_case(&key)) {
            return Verdict::Allowed;
        }
        let listed_app = names
            .iter()
            .any(|name| self.apps.iter().any(|app| app == &name.to_lowercase()));
        let site = front.browser.then(|| self.site_in(front)).flatten();
        match self.mode {
            Mode::Block => {
                if listed_app {
                    return Verdict::App {
                        name: front.app_name.clone(),
                        key,
                    };
                }
                match site {
                    Some(domain) => Verdict::Site { domain },
                    None => Verdict::Allowed,
                }
            }
            Mode::Allow => {
                if front.browser && !self.sites.is_empty() {
                    // Listing sites lets browsers in, for those sites only. A page whose host
                    // is unknown is let through rather than guessed at.
                    return match &front.host {
                        Some(host) if site.is_none() => Verdict::Site {
                            domain: site_domain(host),
                        },
                        _ => Verdict::Allowed,
                    };
                }
                if listed_app {
                    Verdict::Allowed
                } else {
                    Verdict::App {
                        name: front.app_name.clone(),
                        key,
                    }
                }
            }
        }
    }

    /// The listed site the browser window shows, if any.
    fn site_in(&self, front: &FrontWindow) -> Option<String> {
        let host = front.host.as_deref().map(site_domain);
        let title = front.title.to_lowercase();
        self.sites.iter().find_map(|(domain, words)| {
            let by_host = host
                .as_deref()
                .is_some_and(|host| host == domain || host.ends_with(&format!(".{domain}")));
            let by_title = host.is_none()
                && (title.contains(domain.as_str())
                    || (!words.is_empty() && title.contains(&words.to_lowercase()))
                    || name_in_title(domain, &title));
            (by_host || by_title).then(|| domain.clone())
        })
    }
}

/// Whether the name in `domain` (`youtube` in `youtube.com`, five letters at least, so short
/// names do not match everyday words) is a word of `title`.
fn name_in_title(domain: &str, title: &str) -> bool {
    let labels: Vec<&str> = domain.split('.').collect();
    let Some(name) = labels.len().checked_sub(2).and_then(|at| labels.get(at)) else {
        return false;
    };
    if name.chars().count() < 5 {
        return false;
    }
    title
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word == *name)
}

/// The names an app goes by: its name, ID, instance and executable name.
fn app_names(front: &FrontWindow) -> Vec<String> {
    let mut names = vec![front.app_name.clone(), front.app_id.clone()];
    names.extend(front.instance.clone());
    // Paths (the executable, or the ID on Windows) count by their file name, with and without
    // the extension, whichever system wrote them.
    for path in front.path.iter().chain(std::iter::once(&front.app_id)) {
        let Some(file) = path.rsplit(['/', '\\']).next().filter(|file| *file != path) else {
            continue;
        };
        names.push(file.to_owned());
        if let Some((stem, _)) = file.rsplit_once('.') {
            names.push(stem.to_owned());
        }
    }
    names.retain(|name| !name.is_empty());
    names
}

/// The key an app is allowed by for the rest of a session.
pub fn app_key(front: &FrontWindow) -> String {
    if front.app_id.is_empty() {
        front.app_name.clone()
    } else {
        front.app_id.clone()
    }
}
