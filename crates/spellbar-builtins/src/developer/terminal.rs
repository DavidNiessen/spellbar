//! Editors and terminals: picking the user's, and the arguments each terminal takes to
//! start in a folder or to run a command.

use spellbar_platform::apps::AppEntry;

/// Editors looked for when the settings name none, most likely first.
const EDITORS: &[&str] = &[
    "Visual Studio Code",
    "Code",
    "Cursor",
    "Zed",
    "VSCodium",
    "Windsurf",
    "Sublime Text",
    "RustRover",
    "IntelliJ IDEA",
    "WebStorm",
    "PyCharm",
    "GoLand",
    "CLion",
    "PhpStorm",
    "Rider",
    "Fleet",
    "Nova",
    "Kate",
    "GNOME Builder",
    "Builder",
    "Xcode",
];

/// Terminals looked for when the settings name none, most likely first.
const TERMINALS: &[&str] = &[
    "Ghostty",
    "iTerm",
    "Warp",
    "WezTerm",
    "kitty",
    "Alacritty",
    "Windows Terminal",
    "Ptyxis",
    "Console",
    "Konsole",
    "GNOME Terminal",
    "Terminal",
    "Tilix",
    "Xfce Terminal",
    "foot",
    "XTerm",
];

/// The application the settings name, by ID or name, else the first installed one of
/// `known`.
fn pick(entries: &[AppEntry], setting: Option<&str>, known: &[&str]) -> Option<AppEntry> {
    if let Some(wanted) = setting.map(str::trim).filter(|wanted| !wanted.is_empty()) {
        return entries
            .iter()
            .find(|entry| entry.id.as_str() == wanted || entry.name.eq_ignore_ascii_case(wanted))
            .cloned();
    }
    known.iter().find_map(|name| {
        entries
            .iter()
            .find(|entry| {
                entry.name.eq_ignore_ascii_case(name)
                    || entry
                        .name
                        .to_lowercase()
                        .starts_with(&format!("{} ", name.to_lowercase()))
            })
            .cloned()
    })
}

/// The editor projects open in: the one the settings name, else a known one.
pub fn editor(entries: &[AppEntry], setting: Option<&str>) -> Option<AppEntry> {
    pick(entries, setting, EDITORS)
}

/// The terminal projects and SSH hosts open in: the one the settings name, else a known
/// one.
pub fn terminal(entries: &[AppEntry], setting: Option<&str>) -> Option<AppEntry> {
    pick(entries, setting, TERMINALS)
}

/// How a terminal is told what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal {
    /// GNOME Terminal, Console, Ptyxis: `--working-directory=`, `-- command`.
    Gnome,
    /// Konsole: `--workdir`, `-e`.
    Konsole,
    /// kitty: `--directory`, the command as it is.
    Kitty,
    /// Alacritty: `--working-directory`, `-e`.
    Alacritty,
    /// WezTerm: `start --cwd`, `start --`.
    WezTerm,
    /// Ghostty: `--working-directory=`, `-e`.
    Ghostty,
    /// foot: `--working-directory=`, the command as it is.
    Foot,
    /// Xfce Terminal: `--working-directory=`, `-x`.
    Xfce,
    /// Windows Terminal: `-d`, the command as it is.
    WindowsTerminal,
    /// Anything else: the working directory alone, `-e`.
    Other,
}

impl Terminal {
    /// Which terminal `entry` is, by its ID, name and keywords.
    pub fn of(entry: &AppEntry) -> Self {
        let id = entry.id.as_str().to_lowercase();
        let name = entry.name.to_lowercase();
        let has = |needle: &str| {
            id.contains(needle)
                || name.contains(needle)
                || entry
                    .keywords
                    .iter()
                    .any(|keyword| keyword.to_lowercase().contains(needle))
        };
        if has("windowsterminal") || name == "windows terminal" || has("wt.exe") {
            Self::WindowsTerminal
        } else if has("gnome-terminal")
            || has("gnome.terminal")
            || has("ptyxis")
            || has("kgx")
            || id.contains("gnome.console")
        {
            Self::Gnome
        } else if has("konsole") {
            Self::Konsole
        } else if has("kitty") {
            Self::Kitty
        } else if has("alacritty") {
            Self::Alacritty
        } else if has("wezterm") {
            Self::WezTerm
        } else if has("ghostty") {
            Self::Ghostty
        } else if has("foot") {
            Self::Foot
        } else if has("xfce4-terminal") || has("xfce terminal") {
            Self::Xfce
        } else {
            Self::Other
        }
    }

    /// Arguments that start the terminal in `folder`. The working directory is set as well,
    /// for terminals that start where they are started.
    pub fn folder_args(self, folder: &str) -> Vec<String> {
        let owned = |parts: &[&str]| parts.iter().map(|part| (*part).to_owned()).collect();
        match self {
            Self::Gnome | Self::Ghostty | Self::Foot | Self::Xfce => {
                vec![format!("--working-directory={folder}")]
            }
            Self::Konsole => owned(&["--workdir", folder]),
            Self::Kitty => owned(&["--directory", folder]),
            Self::Alacritty => owned(&["--working-directory", folder]),
            Self::WezTerm => owned(&["start", "--cwd", folder]),
            Self::WindowsTerminal => owned(&["-d", folder]),
            Self::Other => Vec::new(),
        }
    }

    /// Arguments that run `command` in a new terminal window.
    pub fn command_args(self, command: &[String]) -> Vec<String> {
        let prefix: &[&str] = match self {
            Self::Gnome => &["--"],
            Self::WezTerm => &["start", "--"],
            Self::Kitty | Self::Foot | Self::WindowsTerminal => &[],
            Self::Xfce => &["-x"],
            Self::Konsole | Self::Alacritty | Self::Ghostty | Self::Other => &["-e"],
        };
        prefix
            .iter()
            .map(|part| (*part).to_owned())
            .chain(command.iter().cloned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use spellbar_platform::apps::{AppId, AppKind, IconRef};

    use super::*;

    fn app(id: &str, name: &str) -> AppEntry {
        AppEntry {
            id: AppId::new(id),
            name: name.into(),
            keywords: Vec::new(),
            path: PathBuf::from(id),
            kind: AppKind::DesktopEntry,
            description: None,
            icon: IconRef::None,
        }
    }

    #[test]
    fn picks_the_setting_else_a_known_app() {
        let apps = vec![
            app("org.gnome.TextEditor.desktop", "Text Editor"),
            app("code.desktop", "Visual Studio Code"),
            app("zed.desktop", "Zed"),
            app("jetbrains-idea.desktop", "IntelliJ IDEA Ultimate"),
            app("org.gnome.Ptyxis.desktop", "Ptyxis"),
            app("kitty.desktop", "kitty"),
        ];
        assert_eq!(
            editor(&apps, None).map(|a| a.name),
            Some("Visual Studio Code".into())
        );
        assert_eq!(
            editor(&apps, Some("zed.desktop")).map(|a| a.name),
            Some("Zed".into())
        );
        assert_eq!(
            editor(&apps, Some("zed")).map(|a| a.name),
            Some("Zed".into())
        );
        assert_eq!(editor(&apps, Some("Missing")), None);
        assert_eq!(
            editor(&apps[3..], None).map(|a| a.name),
            Some("IntelliJ IDEA Ultimate".into())
        );
        assert_eq!(terminal(&apps, None).map(|a| a.name), Some("kitty".into()));
        assert_eq!(terminal(&apps[..1], None), None);
    }

    #[test]
    fn knows_how_terminals_take_folders_and_commands() {
        let ssh = vec!["ssh".to_owned(), "web".to_owned()];
        let gnome = Terminal::of(&app("org.gnome.Terminal.desktop", "Terminal"));
        assert_eq!(gnome, Terminal::Gnome);
        assert_eq!(gnome.command_args(&ssh), vec!["--", "ssh", "web"]);
        assert_eq!(gnome.folder_args("/p"), vec!["--working-directory=/p"]);
        let kitty = Terminal::of(&app("kitty.desktop", "kitty"));
        assert_eq!(kitty.command_args(&ssh), vec!["ssh", "web"]);
        assert_eq!(kitty.folder_args("/p"), vec!["--directory", "/p"]);
        let wt = Terminal::of(&app(
            "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
            "Terminal",
        ));
        assert_eq!(wt, Terminal::WindowsTerminal);
        assert_eq!(wt.folder_args("C:\\p"), vec!["-d", "C:\\p"]);
        let wezterm = Terminal::of(&app("org.wezfurlong.wezterm.desktop", "WezTerm"));
        assert_eq!(
            wezterm.command_args(&ssh),
            vec!["start", "--", "ssh", "web"]
        );
        let xterm = Terminal::of(&app("xterm.desktop", "XTerm"));
        assert_eq!(xterm.command_args(&ssh), vec!["-e", "ssh", "web"]);
        assert!(xterm.folder_args("/p").is_empty());
    }
}
