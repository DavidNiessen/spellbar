//! Where each browser keeps its profiles, per operating system.

use std::path::{Path, PathBuf};

/// A browser Spellbar reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Browser {
    /// Google Chrome.
    Chrome,
    /// Microsoft Edge.
    Edge,
    /// Brave.
    Brave,
    /// Vivaldi.
    Vivaldi,
    /// Arc.
    Arc,
    /// Chromium.
    Chromium,
    /// Firefox.
    Firefox,
    /// Safari.
    Safari,
}

/// How a browser stores bookmarks and history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// A `Bookmarks` JSON file and a `History` SQLite database per profile.
    Chromium,
    /// `places.sqlite` per profile, listed in `profiles.ini`.
    Firefox,
    /// `Bookmarks.plist` and `History.db`.
    Safari,
}

/// The operating system whose folders are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
    /// Linux and other Unix systems.
    Linux,
}

impl Os {
    /// The system Spellbar runs on.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// The user's folders browsers keep their data in.
#[derive(Debug, Clone, Default)]
pub struct Folders {
    /// The home folder.
    pub home: Option<PathBuf>,
    /// `%LOCALAPPDATA%` on Windows.
    pub local_app_data: Option<PathBuf>,
    /// `%APPDATA%` on Windows.
    pub app_data: Option<PathBuf>,
}

impl Folders {
    /// The folders of the user Spellbar runs as.
    pub fn of_user() -> Self {
        Self {
            home: std::env::home_dir(),
            local_app_data: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            app_data: std::env::var_os("APPDATA").map(PathBuf::from),
        }
    }
}

impl Browser {
    /// Every browser, in the order bookmarks that several have are credited.
    pub const ALL: [Self; 8] = [
        Self::Chrome,
        Self::Safari,
        Self::Firefox,
        Self::Edge,
        Self::Brave,
        Self::Arc,
        Self::Vivaldi,
        Self::Chromium,
    ];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Chrome => "Google Chrome",
            Self::Edge => "Microsoft Edge",
            Self::Brave => "Brave",
            Self::Vivaldi => "Vivaldi",
            Self::Arc => "Arc",
            Self::Chromium => "Chromium",
            Self::Firefox => "Firefox",
            Self::Safari => "Safari",
        }
    }

    /// A short key for item IDs and settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
            Self::Brave => "brave",
            Self::Vivaldi => "vivaldi",
            Self::Arc => "arc",
            Self::Chromium => "chromium",
            Self::Firefox => "firefox",
            Self::Safari => "safari",
        }
    }

    /// Whether it is made for `os`: Safari only for macOS, Arc for macOS and Windows.
    pub fn exists_on(self, os: Os) -> bool {
        match self {
            Self::Safari => os == Os::MacOs,
            Self::Arc => os != Os::Linux,
            _ => true,
        }
    }

    /// The browsers made for `os`, in [`Browser::ALL`]'s order.
    pub fn on(os: Os) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(move |browser| browser.exists_on(os))
    }

    /// The browser a key names.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|browser| browser.key() == key)
    }

    /// How it stores its data.
    pub fn engine(self) -> Engine {
        match self {
            Self::Firefox => Engine::Firefox,
            Self::Safari => Engine::Safari,
            _ => Engine::Chromium,
        }
    }

    /// The IDs its installed application has: bundle identifiers on macOS, desktop file IDs
    /// on Linux (native, Flatpak and Snap). Windows matches by [`name`](Self::name).
    pub fn app_ids(self) -> &'static [&'static str] {
        match self {
            Self::Chrome => &[
                "com.google.Chrome",
                "google-chrome.desktop",
                "com.google.Chrome.desktop",
            ],
            Self::Edge => &[
                "com.microsoft.edgemac",
                "microsoft-edge.desktop",
                "com.microsoft.Edge.desktop",
            ],
            Self::Brave => &[
                "com.brave.Browser",
                "brave-browser.desktop",
                "com.brave.Browser.desktop",
            ],
            Self::Vivaldi => &[
                "com.vivaldi.Vivaldi",
                "vivaldi-stable.desktop",
                "com.vivaldi.Vivaldi.desktop",
            ],
            Self::Arc => &["company.thebrowser.Browser"],
            Self::Chromium => &[
                "org.chromium.Chromium",
                "chromium.desktop",
                "chromium-browser.desktop",
                "org.chromium.Chromium.desktop",
                "chromium_chromium.desktop",
            ],
            Self::Firefox => &[
                "org.mozilla.firefox",
                "firefox.desktop",
                "org.mozilla.firefox.desktop",
                "firefox_firefox.desktop",
                "firefox-esr.desktop",
            ],
            Self::Safari => &["com.apple.Safari"],
        }
    }

    /// The folders that may hold its data on `os`: the Chromium "User Data" folder, the
    /// Firefox folder with `profiles.ini`, or Safari's folder. Most do not exist.
    pub fn roots(self, os: Os, folders: &Folders) -> Vec<PathBuf> {
        let home = folders.home.as_deref();
        let at = |base: Option<&Path>, parts: &[&str]| {
            base.map(|base| {
                parts
                    .iter()
                    .fold(base.to_path_buf(), |path, part| path.join(part))
            })
        };
        let roots: Vec<Option<PathBuf>> = match os {
            Os::MacOs => {
                let support = at(home, &["Library", "Application Support"]);
                let support = support.as_deref();
                match self {
                    Self::Chrome => vec![at(support, &["Google", "Chrome"])],
                    Self::Edge => vec![at(support, &["Microsoft Edge"])],
                    Self::Brave => vec![at(support, &["BraveSoftware", "Brave-Browser"])],
                    Self::Vivaldi => vec![at(support, &["Vivaldi"])],
                    Self::Arc => vec![at(support, &["Arc", "User Data"])],
                    Self::Chromium => vec![at(support, &["Chromium"])],
                    Self::Firefox => vec![at(support, &["Firefox"])],
                    Self::Safari => vec![at(home, &["Library", "Safari"])],
                }
            }
            Os::Windows => {
                let local = folders.local_app_data.as_deref();
                match self {
                    Self::Chrome => vec![at(local, &["Google", "Chrome", "User Data"])],
                    Self::Edge => vec![at(local, &["Microsoft", "Edge", "User Data"])],
                    Self::Brave => {
                        vec![at(local, &["BraveSoftware", "Brave-Browser", "User Data"])]
                    }
                    Self::Vivaldi => vec![at(local, &["Vivaldi", "User Data"])],
                    Self::Arc => arc_on_windows(local),
                    Self::Chromium => vec![at(local, &["Chromium", "User Data"])],
                    Self::Firefox => {
                        vec![at(folders.app_data.as_deref(), &["Mozilla", "Firefox"])]
                    }
                    Self::Safari => Vec::new(),
                }
            }
            Os::Linux => {
                let config = at(home, &[".config"]);
                let config = config.as_deref();
                let flatpak = |app: &str, rest: &[&str]| {
                    at(home, &[".var", "app", app, "config"]).and_then(|base| at(Some(&base), rest))
                };
                match self {
                    Self::Chrome => vec![
                        at(config, &["google-chrome"]),
                        flatpak("com.google.Chrome", &["google-chrome"]),
                    ],
                    Self::Edge => vec![
                        at(config, &["microsoft-edge"]),
                        flatpak("com.microsoft.Edge", &["microsoft-edge"]),
                    ],
                    Self::Brave => vec![
                        at(config, &["BraveSoftware", "Brave-Browser"]),
                        flatpak("com.brave.Browser", &["BraveSoftware", "Brave-Browser"]),
                    ],
                    Self::Vivaldi => vec![at(config, &["vivaldi"])],
                    Self::Arc | Self::Safari => Vec::new(),
                    Self::Chromium => vec![
                        at(config, &["chromium"]),
                        flatpak("org.chromium.Chromium", &["chromium"]),
                        at(home, &["snap", "chromium", "common", "chromium"]),
                    ],
                    Self::Firefox => vec![
                        at(home, &[".mozilla", "firefox"]),
                        at(
                            home,
                            &[".var", "app", "org.mozilla.firefox", ".mozilla", "firefox"],
                        ),
                        at(home, &["snap", "firefox", "common", ".mozilla", "firefox"]),
                    ],
                }
            }
        };
        roots.into_iter().flatten().collect()
    }
}

/// Arc on Windows is a packaged app whose data is in its package folder.
fn arc_on_windows(local: Option<&Path>) -> Vec<Option<PathBuf>> {
    let Some(packages) = local.map(|local| local.join("Packages")) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&packages) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("TheBrowserCompany.Arc")
        })
        .map(|entry| {
            Some(
                entry
                    .path()
                    .join("LocalCache")
                    .join("Local")
                    .join("Arc")
                    .join("User Data"),
            )
        })
        .collect()
}

/// A browser profile with data on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Its browser.
    pub browser: Browser,
    /// Its name as the browser shows it ("Person 1", "default-release").
    pub name: String,
    /// Its folder.
    pub dir: PathBuf,
}

/// The profiles of every browser on `os`.
pub fn profiles(os: Os, folders: &Folders) -> Vec<Profile> {
    let mut found = Vec::new();
    for browser in Browser::ALL {
        for root in browser.roots(os, folders) {
            if !root.is_dir() {
                continue;
            }
            match browser.engine() {
                Engine::Chromium => found.extend(super::chromium::profiles(browser, &root)),
                Engine::Firefox => found.extend(super::firefox::profiles(&root)),
                Engine::Safari => found.push(Profile {
                    browser,
                    name: String::new(),
                    dir: root,
                }),
            }
        }
    }
    found
}
