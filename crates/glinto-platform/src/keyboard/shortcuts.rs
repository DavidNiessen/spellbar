//! Which key combinations paste and copy in which application.
//!
//! Most applications paste with Control-V and copy with Control-C (Command-V and Command-C
//! on macOS). Terminals on Linux and Windows cannot: Control-V and Control-C are control
//! characters for the program running in them, and Control-C interrupts it. So they paste
//! and copy with other chords, which [`Shortcuts::for_app`] looks up in [`TERMINALS`] by the
//! application in front. macOS terminals take Command-V and Command-C like every other
//! application there, so macOS needs no table.

use crate::clipboard::SourceApp;

/// A key combination that pastes the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PasteChord {
    /// Control-V, the paste shortcut of Windows and Linux applications.
    ControlV,
    /// Control-Shift-V, which most terminals on Linux paste with.
    ControlShiftV,
    /// Shift-Insert. It pastes the clipboard in Windows applications and in mintty and
    /// `PuTTY`. On X11 the terminals that paste only with it (xterm, urxvt) paste the PRIMARY
    /// selection instead, see [`PasteChord::pastes_primary`].
    ShiftInsert,
    /// Command-V, the paste shortcut of macOS.
    CommandV,
}

/// A key combination that copies the selection to the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CopyChord {
    /// Control-C, the copy shortcut of Windows and Linux applications.
    ControlC,
    /// Control-Shift-C, which most terminals on Linux copy with.
    ControlShiftC,
    /// Control-Insert, which copies in the consoles of Windows and in mintty.
    ControlInsert,
    /// Command-C, the copy shortcut of macOS.
    CommandC,
}

/// The chords that paste and copy in one application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shortcuts {
    /// The chord that pastes the clipboard.
    pub paste: PasteChord,
    /// The chord that copies the selection, `None` where every chord with C or Insert does
    /// something else (xterm sends Control-C to the program for Control-Shift-C too).
    pub copy: Option<CopyChord>,
}

impl Shortcuts {
    /// Control-V and Control-C.
    pub const CONTROL: Self = Self {
        paste: PasteChord::ControlV,
        copy: Some(CopyChord::ControlC),
    };
    /// Control-Shift-V and Control-Shift-C, as in most terminals on Linux.
    pub const CONTROL_SHIFT: Self = Self {
        paste: PasteChord::ControlShiftV,
        copy: Some(CopyChord::ControlShiftC),
    };
    /// Command-V and Command-C.
    pub const COMMAND: Self = Self {
        paste: PasteChord::CommandV,
        copy: Some(CopyChord::CommandC),
    };

    /// The chords of `app` on this platform: the ones the
    /// [table of terminals](crate::keyboard#paste-and-copy-chords) lists for it, or else the
    /// platform's own (Command-V and Command-C on macOS, Control-V and Control-C elsewhere).
    /// `None`, an application that is not known, gets the platform's own.
    pub fn for_app(app: Option<&SourceApp>) -> Self {
        Os::CURRENT.shortcuts(app)
    }

    /// The chords of the application in front, see [`Shortcuts::for_app`] and
    /// [`frontmost_app`](crate::keyboard::frontmost_app).
    pub fn for_frontmost_app() -> Self {
        Self::for_app(crate::keyboard::frontmost_app().as_ref())
    }
}

impl PasteChord {
    /// Whether this chord pastes the PRIMARY selection, the text selected last, rather than
    /// the clipboard, in the applications it is chosen for: Shift-Insert on X11. Pasting
    /// text there needs the text in the PRIMARY selection too.
    pub fn pastes_primary(self) -> bool {
        Os::CURRENT.pastes_primary(self)
    }

    /// The keys to press.
    pub(crate) fn keys(self) -> Keys {
        match self {
            Self::ControlV => Keys::new(&[Modifier::Control], Key::V),
            Self::ControlShiftV => Keys::new(&[Modifier::Control, Modifier::Shift], Key::V),
            Self::ShiftInsert => Keys::new(&[Modifier::Shift], Key::Insert),
            Self::CommandV => Keys::new(&[Modifier::Command], Key::V),
        }
    }
}

impl CopyChord {
    /// The keys to press.
    pub(crate) fn keys(self) -> Keys {
        match self {
            Self::ControlC => Keys::new(&[Modifier::Control], Key::C),
            Self::ControlShiftC => Keys::new(&[Modifier::Control, Modifier::Shift], Key::C),
            Self::ControlInsert => Keys::new(&[Modifier::Control], Key::Insert),
            Self::CommandC => Keys::new(&[Modifier::Command], Key::C),
        }
    }
}

/// A modifier held for a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
pub(crate) enum Modifier {
    Control,
    Shift,
    /// Command on macOS; the Windows key, or Super, elsewhere.
    Command,
}

/// The key pressed while the modifiers of a chord are held. V and C are the keys that type
/// these letters in the current layout, as applications match their shortcuts that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
pub(crate) enum Key {
    V,
    C,
    Insert,
}

/// The keys of a chord: the modifiers, pressed in order and released in reverse, around
/// the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
pub(crate) struct Keys {
    pub(crate) modifiers: &'static [Modifier],
    pub(crate) key: Key,
}

impl Keys {
    const fn new(modifiers: &'static [Modifier], key: Key) -> Self {
        Self { modifiers, key }
    }
}

/// A terminal and its chords on each platform, `None` where it does not run or takes the
/// platform's own.
#[derive(Debug)]
struct Terminal {
    /// Names it is known by, compared as [`SourceApp::is_one_of`] does: `WM_CLASS` classes on
    /// X11, executable names on Windows.
    names: &'static [&'static str],
    x11: Option<Shortcuts>,
    windows: Option<Shortcuts>,
}

/// Shift-Insert to paste PRIMARY; no chord copies.
const XTERM: Shortcuts = Shortcuts {
    paste: PasteChord::ShiftInsert,
    copy: None,
};

/// Control-V pastes; Control-Insert copies (Control-C copies only while text is selected
/// and interrupts otherwise).
const WINDOWS_CONSOLE: Shortcuts = Shortcuts {
    paste: PasteChord::ControlV,
    copy: Some(CopyChord::ControlInsert),
};

/// The terminals whose chords differ from the platform's own.
const TERMINALS: &[Terminal] = &[
    // Terminals that paste with Control-Shift-V and copy with Control-Shift-C.
    Terminal {
        names: &["gnome-terminal", "gnome-terminal-server"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["org.gnome.Console", "kgx"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["org.gnome.Ptyxis", "ptyxis"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["konsole", "yakuake"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["xfce4-terminal"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &[
            "mate-terminal",
            "lxterminal",
            "qterminal",
            "deepin-terminal",
        ],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &[
            "tilix",
            "terminator",
            "guake",
            "tilda",
            "sakura",
            "terminology",
        ],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["com.raggesilver.BlackBox", "cool-retro-term"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["foot", "footclient"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    // st pastes the clipboard with Control-Shift-V and PRIMARY with Shift-Insert.
    Terminal {
        names: &["st", "st-256color"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    // Terminals that run on more than one platform.
    Terminal {
        names: &["kitty"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["alacritty"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: Some(Shortcuts::CONTROL_SHIFT),
    },
    Terminal {
        names: &["org.wezfurlong.wezterm", "wezterm", "wezterm-gui"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: Some(Shortcuts::CONTROL_SHIFT),
    },
    Terminal {
        names: &["com.mitchellh.ghostty", "ghostty"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: None,
    },
    Terminal {
        names: &["hyper", "tabby"],
        x11: Some(Shortcuts::CONTROL_SHIFT),
        windows: Some(Shortcuts::CONTROL_SHIFT),
    },
    // Terminals that paste PRIMARY with Shift-Insert and have no copy chord: the selection
    // is copied by selecting.
    Terminal {
        names: &["xterm", "uxterm"],
        x11: Some(XTERM),
        windows: None,
    },
    Terminal {
        names: &["urxvt", "rxvt", "urxvtc", "urxvtd"],
        x11: Some(XTERM),
        windows: None,
    },
    // Windows Terminal and the console host (whose windows belong to the shell's process).
    Terminal {
        names: &[
            "WindowsTerminal",
            "OpenConsole",
            "conhost",
            "cmd",
            "powershell",
            "pwsh",
        ],
        x11: None,
        windows: Some(WINDOWS_CONSOLE),
    },
    // mintty (Git Bash, Cygwin, MSYS2) pastes with Shift-Insert and copies with
    // Control-Insert; Control-V and Control-C go to the program.
    Terminal {
        names: &["mintty"],
        x11: None,
        windows: Some(Shortcuts {
            paste: PasteChord::ShiftInsert,
            copy: Some(CopyChord::ControlInsert),
        }),
    },
    // PuTTY pastes with Shift-Insert and copies by selecting.
    Terminal {
        names: &["putty"],
        x11: None,
        windows: Some(Shortcuts {
            paste: PasteChord::ShiftInsert,
            copy: None,
        }),
    },
];

/// The platforms, as far as their chords differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "outside tests only the platform built for is used"
    )
)]
enum Os {
    Mac,
    Windows,
    /// Linux and the other systems with X11.
    X11,
}

impl Os {
    #[cfg(target_os = "macos")]
    const CURRENT: Self = Self::Mac;
    #[cfg(windows)]
    const CURRENT: Self = Self::Windows;
    #[cfg(not(any(target_os = "macos", windows)))]
    const CURRENT: Self = Self::X11;

    fn shortcuts(self, app: Option<&SourceApp>) -> Shortcuts {
        let own = match self {
            Self::Mac => return Shortcuts::COMMAND,
            Self::Windows | Self::X11 => Shortcuts::CONTROL,
        };
        let Some(app) = app else {
            return own;
        };
        TERMINALS
            .iter()
            .filter(|terminal| app.is_one_of(terminal.names.iter().copied()))
            .find_map(|terminal| match self {
                Self::Windows => terminal.windows,
                Self::X11 | Self::Mac => terminal.x11,
            })
            .unwrap_or(own)
    }

    fn pastes_primary(self, chord: PasteChord) -> bool {
        self == Self::X11 && chord == PasteChord::ShiftInsert
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> SourceApp {
        SourceApp {
            id: id.into(),
            name: name.into(),
        }
    }

    fn x11(class: &str) -> Shortcuts {
        Os::X11.shortcuts(Some(&app(class, class)))
    }

    fn windows(path: &str, name: &str) -> Shortcuts {
        Os::Windows.shortcuts(Some(&app(path, name)))
    }

    #[test]
    fn ordinary_applications_get_the_platform_chords() {
        assert_eq!(Os::X11.shortcuts(None), Shortcuts::CONTROL);
        assert_eq!(Os::Windows.shortcuts(None), Shortcuts::CONTROL);
        assert_eq!(Os::Mac.shortcuts(None), Shortcuts::COMMAND);
        assert_eq!(x11("firefox"), Shortcuts::CONTROL);
        assert_eq!(
            windows(r"C:\Windows\notepad.exe", "Notepad"),
            Shortcuts::CONTROL
        );
    }

    #[test]
    fn terminals_on_x11_paste_with_control_shift_v() {
        // WM_CLASS classes as the terminals set them.
        for class in [
            "Gnome-terminal",
            "konsole",
            "Xfce4-terminal",
            "Tilix",
            "Terminator",
            "kitty",
            "Alacritty",
            "org.wezfurlong.wezterm",
            "foot",
            "St",
            "org.gnome.Ptyxis",
            "com.mitchellh.ghostty",
            "org.gnome.Console",
        ] {
            assert_eq!(x11(class), Shortcuts::CONTROL_SHIFT, "{class}");
        }
    }

    #[test]
    fn xterm_and_urxvt_paste_primary_and_have_no_copy_chord() {
        for class in ["XTerm", "UXTerm", "URxvt", "Rxvt"] {
            let shortcuts = x11(class);
            assert_eq!(shortcuts.paste, PasteChord::ShiftInsert, "{class}");
            assert_eq!(shortcuts.copy, None, "{class}");
            assert!(Os::X11.pastes_primary(shortcuts.paste));
        }
        // Shift-Insert pastes the clipboard on Windows.
        assert!(!Os::Windows.pastes_primary(PasteChord::ShiftInsert));
        assert!(!Os::X11.pastes_primary(PasteChord::ControlShiftV));
    }

    #[test]
    fn windows_terminals_are_found_by_their_executable() {
        let terminal = windows(
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.21\WindowsTerminal.exe",
            "Terminal",
        );
        assert_eq!(terminal, WINDOWS_CONSOLE);
        assert_eq!(
            windows(r"C:\Windows\System32\cmd.exe", "Windows Command Processor"),
            WINDOWS_CONSOLE
        );
        let mintty = windows(r"C:\Program Files\Git\usr\bin\mintty.exe", "Terminal");
        assert_eq!(mintty.paste, PasteChord::ShiftInsert);
        assert_eq!(mintty.copy, Some(CopyChord::ControlInsert));
        assert_eq!(
            windows(r"C:\Tools\Alacritty.EXE", "Alacritty"),
            Shortcuts::CONTROL_SHIFT
        );
    }

    #[test]
    fn terminals_keep_to_their_platform() {
        // A Windows program named like an X11 terminal, and the other way round.
        assert_eq!(windows(r"C:\Tools\st.exe", "st"), Shortcuts::CONTROL);
        assert_eq!(windows(r"C:\Tools\xterm.exe", "xterm"), Shortcuts::CONTROL);
        assert_eq!(x11("WindowsTerminal"), Shortcuts::CONTROL);
        assert_eq!(x11("mintty"), Shortcuts::CONTROL);
        // macOS terminals take Command-V and Command-C.
        let iterm = app("com.googlecode.iterm2", "iTerm2");
        assert_eq!(Os::Mac.shortcuts(Some(&iterm)), Shortcuts::COMMAND);
        let alacritty = app("org.alacritty", "Alacritty");
        assert_eq!(Os::Mac.shortcuts(Some(&alacritty)), Shortcuts::COMMAND);
    }

    #[test]
    fn no_terminal_copies_with_control_c() {
        for terminal in TERMINALS {
            for shortcuts in [terminal.x11, terminal.windows].into_iter().flatten() {
                assert_ne!(
                    shortcuts.copy,
                    Some(CopyChord::ControlC),
                    "{:?}",
                    terminal.names
                );
                assert_ne!(shortcuts, Shortcuts::CONTROL, "{:?}", terminal.names);
            }
            assert!(
                terminal.x11.is_some() || terminal.windows.is_some(),
                "{:?}",
                terminal.names
            );
        }
    }

    #[test]
    fn names_are_listed_once() {
        let mut names: Vec<String> = TERMINALS
            .iter()
            .flat_map(|terminal| terminal.names.iter().map(|name| name.to_lowercase()))
            .collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn chords_press_their_keys() {
        assert_eq!(
            PasteChord::ControlShiftV.keys(),
            Keys::new(&[Modifier::Control, Modifier::Shift], Key::V)
        );
        assert_eq!(
            PasteChord::ShiftInsert.keys(),
            Keys::new(&[Modifier::Shift], Key::Insert)
        );
        assert_eq!(
            CopyChord::ControlInsert.keys(),
            Keys::new(&[Modifier::Control], Key::Insert)
        );
        assert_eq!(
            CopyChord::CommandC.keys(),
            Keys::new(&[Modifier::Command], Key::C)
        );
    }
}
