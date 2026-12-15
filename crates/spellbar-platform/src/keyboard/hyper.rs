//! The hyper key (BAR-14): one key, Caps Lock by default, turned into Control, Option (Alt),
//! Shift and Command (Super, the Windows key) held together, so that shortcuts with all four
//! never clash with an application's own. Pressed and released alone, quickly, it does
//! something else instead, such as Escape.
//!
//! | | How the key is taken over | How the modifiers are held |
//! | --- | --- | --- |
//! | macOS | the system's key remapping (`hidutil`, for this login session) turns the key into F18; an active `CGEventTap` swallows F18 | the tap adds the four modifier flags to every key and click while F18 is held |
//! | Windows | a `WH_KEYBOARD_LL` hook swallows the key | `SendInput` presses Control, Alt, Shift and the Windows key while it is held |
//! | Linux (X11) | the key's symbols and its place in the modifier map are cleared (core keyboard mapping), and its auto-repeat is turned off; XRecord reports its presses | XTest presses Control, Alt, Shift and Super while it is held |
//! | Wayland | not possible: clients cannot see or change other clients' input; [`Error::Unsupported`] | |
//!
//! Everything is put back when the [`HyperKey`] is dropped: the macOS mapping as it was
//! (mappings of other keys are kept), the X11 keyboard and modifier maps and auto-repeat.
//! On X11, if the desktop applies its keyboard layout again (a layout switch, a keyboard
//! plugged in), the key is taken over again.
//!
//! Should Spellbar end without dropping it (a crash, `SIGKILL`), the key would stay taken
//! over: the macOS mapping until the next login, the X11 one until the desktop applies its
//! layout again. A hyper key started with [`HyperKey::start_saving`] therefore writes what it
//! changed to a journal file before changing it, keeps the file current while the key is
//! taken over, and deletes it once everything is back; [`recover`] at the next start puts
//! back what a journal left behind says. Windows needs none: its hooks end with the process.
//!
//! # The quick press
//!
//! [`Machine`] decides, the same way on every platform: the key was pressed and released
//! without any other key or mouse button in between, within [`QUICK_PRESS_LIMIT`], so it
//! sends the [`QuickPress`] key instead. Where the modifiers are real key presses (Windows,
//! X11), a lone press and release of the Windows or Super key would open the Start menu or
//! the desktop's overview, so an unassigned key is pressed in between first (the "mask").
//!
//! # Permissions
//!
//! macOS needs Accessibility (an active tap changes events) and Input Monitoring; without
//! them [`HyperKey::start`] fails with [`Error::PermissionDenied`]. Windows' hook does not
//! reach elevated applications unless Spellbar runs elevated. X11 needs none.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

#[cfg(doc)]
use crate::Error;
use crate::Result;

/// Longest press that still counts as a quick press.
pub const QUICK_PRESS_LIMIT: Duration = Duration::from_millis(400);

/// The key that becomes the hyper key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HyperTrigger {
    /// Caps Lock.
    #[default]
    CapsLock,
    /// The right Control key.
    RightControl,
    /// The right Option key on macOS, right Alt elsewhere. On layouts with AltGr this is AltGr,
    /// which then no longer types characters.
    RightAlt,
    /// The right Command key on macOS, the right Windows or Super key elsewhere.
    RightMeta,
}

/// What a quick press of the hyper key alone does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum QuickPress {
    /// Nothing.
    Nothing,
    /// Presses Escape.
    #[default]
    Escape,
}

/// How the hyper key works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct HyperOptions {
    /// The key that becomes the hyper key.
    pub trigger: HyperTrigger,
    /// What a quick press alone does.
    pub quick_press: QuickPress,
}

/// The hyper key, working until dropped. See the [module documentation](self).
pub struct HyperKey {
    _backend: super::sys::Hyper,
}

impl fmt::Debug for HyperKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HyperKey").finish_non_exhaustive()
    }
}

impl HyperKey {
    /// Takes the key over until the returned value is dropped.
    ///
    /// Fails with [`Error::PermissionDenied`] on macOS without Accessibility or Input
    /// Monitoring, with [`Error::Unsupported`] on Wayland and platforms without a backend,
    /// and with [`Error::Os`] when the system refuses (no such key on the keyboard map,
    /// `hidutil` missing).
    pub fn start(options: HyperOptions) -> Result<Self> {
        Ok(Self {
            _backend: super::sys::Hyper::start(options, None)?,
        })
    }

    /// Like [`start`](Self::start), and saves what it changes to `journal` first, so that
    /// [`recover`] can put it back after Spellbar ended without dropping the key. The file is
    /// deleted once everything is back.
    pub fn start_saving(options: HyperOptions, journal: &Path) -> Result<Self> {
        Ok(Self {
            _backend: super::sys::Hyper::start(options, Some(journal))?,
        })
    }
}

/// Puts back the key a hyper key left taken over when Spellbar ended without giving it back,
/// from `journal` (see [`HyperKey::start_saving`]), and deletes the journal. Returns whether
/// anything was put back; `false` when there is no journal or the key is no longer taken
/// over (the desktop applied its layout again, a new login). On failure the journal stays, for
/// the next try.
pub fn recover(journal: &Path) -> Result<bool> {
    let text = match fs::read_to_string(journal) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(crate::Error::io(journal, err)),
    };
    let restored = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(saved) => super::sys::Hyper::recover(&saved)?,
        Err(err) => {
            log::warn!("the hyper key's journal cannot be read: {err}");
            false
        }
    };
    remove_journal(journal);
    Ok(restored)
}

/// Writes `saved` to `journal`: a new file renamed over the old one, so the journal is always
/// whole.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos")),
    allow(dead_code, reason = "only these platforms leave state behind")
)]
pub(super) fn save_journal(journal: &Path, saved: &serde_json::Value) -> Result<()> {
    let partial = journal.with_extension("json.new");
    let written = journal
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&partial, saved.to_string()))
        .and_then(|()| fs::rename(&partial, journal));
    written.map_err(|err| {
        let _ = fs::remove_file(&partial);
        crate::Error::io(journal, err)
    })
}

/// Deletes `journal`, which is no longer needed; a failure is logged.
pub(super) fn remove_journal(journal: &Path) {
    match fs::remove_file(journal) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => log::warn!("could not delete {}: {err}", journal.display()),
    }
}

/// What the backend does after the hyper key was released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
pub(super) struct Release {
    /// Nothing happened while the key was held: press an unassigned key before letting the
    /// modifiers go, so that the Windows or Super key alone does not open a menu.
    pub(super) mask: bool,
    /// Send this key, for a quick press alone.
    pub(super) quick: Option<QuickPress>,
}

/// The hyper key's state, the same on every platform: is it held, and was anything else
/// pressed since.
#[derive(Debug, Clone)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
pub(super) struct Machine {
    quick_press: QuickPress,
    /// When the key went down, while it is held.
    held_since: Option<Instant>,
    /// Another key or a mouse button was pressed while it was held.
    used: bool,
}

#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
impl Machine {
    pub(super) fn new(quick_press: QuickPress) -> Self {
        Self {
            quick_press,
            held_since: None,
            used: false,
        }
    }

    /// Whether the hyper key is held.
    pub(super) fn held(&self) -> bool {
        self.held_since.is_some()
    }

    /// The key went down. Returns whether the modifiers are to be pressed now: not for the
    /// repeats of a key that is held.
    pub(super) fn press(&mut self, now: Instant) -> bool {
        if self.held() {
            return false;
        }
        self.held_since = Some(now);
        self.used = false;
        true
    }

    /// Another key or a mouse button was pressed.
    pub(super) fn other_input(&mut self) {
        if self.held() {
            self.used = true;
        }
    }

    /// The key went up. `None` when it was not held (it went down before the hyper key
    /// started).
    pub(super) fn release(&mut self, now: Instant) -> Option<Release> {
        let since = self.held_since.take()?;
        let alone = !self.used;
        let quick = alone
            && now.saturating_duration_since(since) <= QUICK_PRESS_LIMIT
            && self.quick_press != QuickPress::Nothing;
        Some(Release {
            mask: alone,
            quick: quick.then_some(self.quick_press),
        })
    }
}

/// The key mappings `hidutil property --get UserKeyMapping` printed, as (source, destination)
/// HID usages. The output is a property list in the old text format; `(null)` without any.
#[cfg(any(target_os = "macos", test))]
pub(super) fn parse_key_mappings(text: &str) -> Vec<(u64, u64)> {
    let value = |block: &str, key: &str| -> Option<u64> {
        let start = block.find(key)? + key.len();
        let rest = block[start..].trim_start().strip_prefix('=')?;
        let end = rest.find(';')?;
        let number = rest[..end].trim();
        number.strip_prefix("0x").map_or_else(
            || number.parse().ok(),
            |hex| u64::from_str_radix(hex, 16).ok(),
        )
    };
    text.split('}')
        .filter_map(|block| {
            Some((
                value(block, "HIDKeyboardModifierMappingSrc")?,
                value(block, "HIDKeyboardModifierMappingDst")?,
            ))
        })
        .collect()
}

/// The JSON `hidutil property --set` takes for `mappings`.
#[cfg(any(target_os = "macos", test))]
pub(super) fn key_mappings_json(mappings: &[(u64, u64)]) -> String {
    let entries: Vec<String> = mappings
        .iter()
        .map(|(source, destination)| {
            format!(
                "{{\"HIDKeyboardModifierMappingSrc\":{source},\"HIDKeyboardModifierMappingDst\":{destination}}}"
            )
        })
        .collect();
    format!("{{\"UserKeyMapping\":[{}]}}", entries.join(","))
}

#[cfg(any(target_os = "macos", test))]
/// The journal of a hyper key on `source` that found `previous`.
pub(super) fn hidutil_journal(source: u64, previous: &[(u64, u64)]) -> serde_json::Value {
    serde_json::json!({ "hidutil": { "source": source, "previous": previous } })
}

#[cfg(any(target_os = "macos", test))]
/// The source key and the mappings before it from a journal.
pub(super) fn parse_hidutil_journal(saved: &serde_json::Value) -> Option<(u64, Vec<(u64, u64)>)> {
    let saved = saved.get("hidutil")?;
    let source = saved.get("source")?.as_u64()?;
    let previous = saved
        .get("previous")?
        .as_array()?
        .iter()
        .map(|pair| Some((pair.get(0)?.as_u64()?, pair.get(1)?.as_u64()?)))
        .collect::<Option<Vec<_>>>()?;
    Some((source, previous))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_quick_press_alone_sends_the_quick_press_key() {
        let start = Instant::now();
        let mut machine = Machine::new(QuickPress::Escape);
        assert!(machine.press(start));
        assert!(machine.held());
        assert_eq!(
            machine.release(at(start, 120)),
            Some(Release {
                mask: true,
                quick: Some(QuickPress::Escape)
            })
        );
        assert!(!machine.held());
    }

    #[test]
    fn a_long_press_alone_only_lets_go() {
        let start = Instant::now();
        let mut machine = Machine::new(QuickPress::Escape);
        machine.press(start);
        assert_eq!(
            machine.release(at(start, 401)),
            Some(Release {
                mask: true,
                quick: None
            })
        );
    }

    #[test]
    fn a_press_with_other_keys_is_a_shortcut() {
        let start = Instant::now();
        let mut machine = Machine::new(QuickPress::Escape);
        // Input before the hyper key went down does not count.
        machine.other_input();
        machine.press(start);
        machine.other_input();
        assert_eq!(
            machine.release(at(start, 50)),
            Some(Release {
                mask: false,
                quick: None
            })
        );
        // The next press starts afresh.
        machine.press(at(start, 100));
        assert_eq!(
            machine
                .release(at(start, 150))
                .and_then(|release| release.quick),
            Some(QuickPress::Escape)
        );
    }

    #[test]
    fn repeats_do_not_press_again_and_a_stray_release_does_nothing() {
        let start = Instant::now();
        let mut machine = Machine::new(QuickPress::Escape);
        assert_eq!(machine.release(start), None);
        assert!(machine.press(start));
        assert!(!machine.press(at(start, 30)));
        assert!(!machine.press(at(start, 60)));
        // Repeats are measured from the first press.
        assert_eq!(
            machine.release(at(start, 500)),
            Some(Release {
                mask: true,
                quick: None
            })
        );
    }

    #[test]
    fn without_a_quick_press_key_nothing_is_sent() {
        let start = Instant::now();
        let mut machine = Machine::new(QuickPress::Nothing);
        machine.press(start);
        assert_eq!(
            machine.release(at(start, 10)),
            Some(Release {
                mask: true,
                quick: None
            })
        );
    }

    #[test]
    fn hidutil_journals_round_trip() {
        let previous = [
            (0x7_0000_0039, 0x7_0000_0029),
            (0x7_0000_00E4, 0x7_0000_00E0),
        ];
        let saved = hidutil_journal(0x7_0000_0039, &previous);
        let text = saved.to_string();
        let read: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(
            parse_hidutil_journal(&read),
            Some((0x7_0000_0039, previous.to_vec()))
        );
        assert_eq!(
            parse_hidutil_journal(&serde_json::json!({ "x11": {} })),
            None
        );
    }

    #[test]
    fn a_journal_is_written_whole_and_recovered_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let journal = dir.path().join("hyper-key.json");
        assert!(!recover(&journal).expect("no journal"));
        save_journal(&journal, &serde_json::json!({ "other": 1 })).expect("saved");
        assert!(journal.exists());
        assert!(!dir.path().join("hyper-key.json.new").exists());
        // A journal of another platform puts nothing back, and goes.
        assert!(!recover(&journal).expect("recovered"));
        assert!(!journal.exists());
        // So does one that cannot be read.
        fs::write(&journal, "{").expect("written");
        assert!(!recover(&journal).expect("recovered"));
        assert!(!journal.exists());
    }

    #[test]
    fn reads_and_writes_hidutil_mappings() {
        let printed = "(\n        {\n        HIDKeyboardModifierMappingDst = 30064771181;\n        HIDKeyboardModifierMappingSrc = 30064771129;\n    },\n        {\n        HIDKeyboardModifierMappingDst = 0x7000000e7;\n        HIDKeyboardModifierMappingSrc = 30064771299;\n    }\n)\n";
        assert_eq!(
            parse_key_mappings(printed),
            [
                (0x7_0000_0039, 0x7_0000_006D),
                (0x7_0000_00E3, 0x7_0000_00E7)
            ]
        );
        assert!(parse_key_mappings("(null)\n").is_empty());
        assert_eq!(
            key_mappings_json(&[(1, 2), (3, 4)]),
            "{\"UserKeyMapping\":[{\"HIDKeyboardModifierMappingSrc\":1,\"HIDKeyboardModifierMappingDst\":2},{\"HIDKeyboardModifierMappingSrc\":3,\"HIDKeyboardModifierMappingDst\":4}]}"
        );
        assert_eq!(key_mappings_json(&[]), "{\"UserKeyMapping\":[]}");
    }
}
