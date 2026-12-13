//! Key chords for global hotkeys, such as `Ctrl+Alt+T`.
//!
//! A [`Hotkey`] is written as `+`-separated tokens: modifiers first, then one key. Modifiers
//! are `Ctrl`, `Alt`, `Shift` and `Super` (also written `Cmd`, `Command`, `Meta` or `Win`;
//! on macOS it is the Command key). Keys are letters, digits, `F1` to `F24`, `Space`, `Enter`,
//! `Tab`, `Backspace`, `Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`, `Up`, `Down`,
//! `Left`, `Right`, `Escape` and the punctuation keys `` - = [ ] \ ; ' , . / ` ``. Tokens are
//! case-insensitive, and the names a browser gives physical keys (`KeyT`, `Digit1`,
//! `ArrowUp`, `Minus`) are accepted too, so the UI can pass `KeyboardEvent.code` through.
//!
//! Parsing normalises: `alt+ctrl+t` and `Control+Option+KeyT` both become `Ctrl+Alt+T`, so
//! two hotkeys are the same chord exactly when their texts are equal.

use std::fmt;
use std::str::FromStr;

/// A global hotkey: modifiers and one key.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each modifier is held or not, independently"
)]
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hotkey {
    /// Control.
    pub ctrl: bool,
    /// Alt (Option on macOS).
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Super: the Windows key, Command on macOS.
    pub meta: bool,
    key: Key,
}

/// The key of a hotkey, in its canonical spelling.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key(&'static str);

/// Why a text is not a hotkey.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    /// Nothing was given.
    Empty,
    /// Only modifiers were given.
    NoKey,
    /// More than one key was given; holds the second.
    TwoKeys(String),
    /// A token is neither a modifier nor a known key.
    UnknownKey(String),
    /// A letter, digit or other typing key needs Ctrl, Alt or Super, or it would fire while
    /// typing. Function keys may stand alone.
    NeedsModifier,
}

impl fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("No hotkey given"),
            Self::NoKey => f.write_str("Add a key to the modifiers"),
            Self::TwoKeys(key) => write!(f, "A hotkey has one key besides modifiers, not “{key}”"),
            Self::UnknownKey(key) => write!(f, "“{key}” is not a key Spellbar can use"),
            Self::NeedsModifier => {
                f.write_str("Add Ctrl, Alt or Super, or the hotkey would fire while typing")
            }
        }
    }
}

impl std::error::Error for HotkeyError {}

/// Keys in canonical spelling, with the other names they are accepted by (lowercase).
const KEYS: &[(&str, &[&str])] = &[
    ("Space", &["space", " "]),
    ("Enter", &["enter", "return", "numpadenter"]),
    ("Tab", &["tab"]),
    ("Backspace", &["backspace"]),
    ("Delete", &["delete", "del"]),
    ("Insert", &["insert", "ins"]),
    ("Home", &["home"]),
    ("End", &["end"]),
    ("PageUp", &["pageup", "pgup"]),
    ("PageDown", &["pagedown", "pgdn"]),
    ("Up", &["up", "arrowup"]),
    ("Down", &["down", "arrowdown"]),
    ("Left", &["left", "arrowleft"]),
    ("Right", &["right", "arrowright"]),
    ("Escape", &["escape", "esc"]),
    ("-", &["-", "minus"]),
    ("=", &["=", "equal"]),
    ("[", &["[", "bracketleft"]),
    ("]", &["]", "bracketright"]),
    ("\\", &["\\", "backslash"]),
    (";", &[";", "semicolon"]),
    ("'", &["'", "quote"]),
    (",", &[",", "comma"]),
    (".", &[".", "period"]),
    ("/", &["/", "slash"]),
    ("`", &["`", "backquote"]),
];

const LETTERS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const FUNCTION_KEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

impl Key {
    fn parse(token: &str) -> Option<Self> {
        let lower = token.to_ascii_lowercase();
        let bare = lower
            .strip_prefix("key")
            .filter(|rest| rest.len() == 1)
            .or_else(|| lower.strip_prefix("digit").filter(|rest| rest.len() == 1))
            .unwrap_or(&lower);
        let found = LETTERS
            .iter()
            .chain(&DIGITS)
            .chain(&FUNCTION_KEYS)
            .find(|name| name.eq_ignore_ascii_case(bare))
            .copied()
            .or_else(|| {
                KEYS.iter()
                    .find(|(_, names)| names.contains(&bare))
                    .map(|(name, _)| *name)
            });
        found.map(Self)
    }

    fn is_function_key(&self) -> bool {
        FUNCTION_KEYS.contains(&self.0)
    }
}

impl Hotkey {
    /// The key, in its canonical spelling (`"T"`, `"F5"`, `"Space"`, `"-"`).
    pub fn key(&self) -> &'static str {
        self.key.0
    }

    /// Whether Ctrl, Alt or Super is held: Shift alone only changes what a key types.
    pub fn has_command_modifier(&self) -> bool {
        self.ctrl || self.alt || self.meta
    }

    /// The chord as the XDG shortcuts specification writes a trigger, which the desktop
    /// portal's `GlobalShortcuts` takes as `preferred_trigger`: modifiers `CTRL`, `ALT`,
    /// `SHIFT` and `LOGO`, then the key's XKB keysym name (`CTRL+ALT+t`, `LOGO+space`).
    pub fn to_xdg_trigger(&self) -> String {
        let key = self.key.0;
        let keysym = match key {
            "Space" => "space",
            "Enter" => "Return",
            "Backspace" => "BackSpace",
            "PageUp" => "Page_Up",
            "PageDown" => "Page_Down",
            "-" => "minus",
            "=" => "equal",
            "[" => "bracketleft",
            "]" => "bracketright",
            "\\" => "backslash",
            ";" => "semicolon",
            "'" => "apostrophe",
            "," => "comma",
            "." => "period",
            "/" => "slash",
            "`" => "grave",
            _ => "",
        };
        let keysym = if !keysym.is_empty() {
            keysym.to_owned()
        } else if LETTERS.contains(&key) {
            key.to_ascii_lowercase()
        } else {
            // Digits, F1–F24, Tab, Delete, Insert, Home, End, arrows and Escape are spelled
            // as their keysyms already.
            key.to_owned()
        };
        let modifiers = [
            (self.ctrl, "CTRL"),
            (self.alt, "ALT"),
            (self.shift, "SHIFT"),
            (self.meta, "LOGO"),
        ];
        modifiers
            .iter()
            .filter(|(held, _)| *held)
            .map(|(_, name)| *name)
            .chain(std::iter::once(keysym.as_str()))
            .collect::<Vec<_>>()
            .join("+")
    }
}

impl FromStr for Hotkey {
    type Err = HotkeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.is_empty() {
            return Err(HotkeyError::Empty);
        }
        let (mut ctrl, mut alt, mut shift, mut meta) = (false, false, false, false);
        let mut key = None;
        // `+` as a separator; a trailing `+` would be the plus key, which is not supported.
        for raw in text.split('+') {
            let token = raw.trim();
            match token.to_ascii_lowercase().as_str() {
                "" => return Err(HotkeyError::UnknownKey("+".into())),
                "ctrl" | "control" => ctrl = true,
                "alt" | "option" | "opt" => alt = true,
                "shift" => shift = true,
                "super" | "cmd" | "command" | "meta" | "win" | "windows" => meta = true,
                _ => {
                    if key.is_some() {
                        return Err(HotkeyError::TwoKeys(token.to_owned()));
                    }
                    key = Some(
                        Key::parse(token)
                            .ok_or_else(|| HotkeyError::UnknownKey(token.to_owned()))?,
                    );
                }
            }
        }
        let key = key.ok_or(HotkeyError::NoKey)?;
        let hotkey = Self {
            ctrl,
            alt,
            shift,
            meta,
            key,
        };
        if !hotkey.has_command_modifier() && !hotkey.key.is_function_key() {
            return Err(HotkeyError::NeedsModifier);
        }
        Ok(hotkey)
    }
}

impl fmt::Display for Hotkey {
    /// The canonical text: `Ctrl+Alt+Shift+Super+Key`, with `Cmd` for Super on macOS.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let meta = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Super"
        };
        for (held, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.meta, meta),
        ] {
            if held {
                f.write_str(name)?;
                f.write_str("+")?;
            }
        }
        f.write_str(self.key.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<String, HotkeyError> {
        text.parse::<Hotkey>().map(|hotkey| hotkey.to_string())
    }

    #[test]
    fn normalises_spelling_and_order() {
        assert_eq!(parse("alt+ctrl+t").as_deref(), Ok("Ctrl+Alt+T"));
        assert_eq!(
            parse("Control + Option + KeyT").as_deref(),
            Ok("Ctrl+Alt+T")
        );
        assert_eq!(parse("Shift+Ctrl+Digit1").as_deref(), Ok("Ctrl+Shift+1"));
        assert_eq!(parse("ctrl+arrowup").as_deref(), Ok("Ctrl+Up"));
        assert_eq!(parse("Alt+Minus").as_deref(), Ok("Alt+-"));
        assert_eq!(parse("alt+space").as_deref(), Ok("Alt+Space"));
        assert_eq!(parse("f5").as_deref(), Ok("F5"));
        let meta = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Super"
        };
        assert_eq!(parse("cmd+shift+k"), Ok(format!("Shift+{meta}+K")));
        assert_eq!(parse("Win+K"), Ok(format!("{meta}+K")));
    }

    #[test]
    fn same_chord_same_value() {
        let a: Hotkey = "ctrl+alt+t".parse().expect("valid");
        let b: Hotkey = "Alt+Control+KeyT".parse().expect("valid");
        assert_eq!(a, b);
        assert_eq!(a.key(), "T");
        assert!(a.has_command_modifier());
    }

    #[test]
    fn rejects_what_cannot_be_a_hotkey() {
        assert_eq!(parse(""), Err(HotkeyError::Empty));
        assert_eq!(parse("ctrl+alt"), Err(HotkeyError::NoKey));
        assert_eq!(parse("ctrl+a+b"), Err(HotkeyError::TwoKeys("b".into())));
        assert_eq!(parse("ctrl+ü"), Err(HotkeyError::UnknownKey("ü".into())));
        assert_eq!(parse("ctrl++"), Err(HotkeyError::UnknownKey("+".into())));
        assert_eq!(parse("t"), Err(HotkeyError::NeedsModifier));
        assert_eq!(parse("shift+t"), Err(HotkeyError::NeedsModifier));
        assert_eq!(parse("shift+f13").as_deref(), Ok("Shift+F13"));
    }

    #[test]
    fn xdg_triggers_use_keysym_names() {
        let trigger = |text: &str| text.parse::<Hotkey>().expect("a hotkey").to_xdg_trigger();
        assert_eq!(trigger("Ctrl+Alt+T"), "CTRL+ALT+t");
        assert_eq!(trigger("Super+Space"), "LOGO+space");
        assert_eq!(trigger("Alt+Shift+Enter"), "ALT+SHIFT+Return");
        assert_eq!(trigger("Ctrl+PageDown"), "CTRL+Page_Down");
        assert_eq!(trigger("Ctrl+Alt+Left"), "CTRL+ALT+Left");
        assert_eq!(trigger("Ctrl+/"), "CTRL+slash");
        assert_eq!(trigger("Ctrl+\\"), "CTRL+backslash");
        assert_eq!(trigger("F5"), "F5");
        assert_eq!(trigger("Alt+1"), "ALT+1");
    }
}
