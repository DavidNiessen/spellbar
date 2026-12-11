//! Key presses to [`KeyEvent`]s: the symbol from the keymap, then dead keys and compose
//! sequences from the locale's compose table, as X input methods apply them.

use xkbcommon::xkb::{self, compose};
use xkeysym::{Keysym, key};

use super::keymap::Keymap;
use crate::keyboard::{Chord, Key, KeyEvent, PasteKey, ResetCause, classify, pc_chord};

/// Turns key presses into events, keeping the state of a started compose sequence.
pub(super) struct Translator {
    keymap: Keymap,
    compose: Option<compose::State>,
}

impl Translator {
    pub(super) fn new(keymap: Keymap) -> Self {
        Self {
            keymap,
            compose: locale_compose(),
        }
    }

    pub(super) fn set_keymap(&mut self, keymap: Keymap) {
        self.keymap = keymap;
    }

    /// Forgets a started dead key or compose sequence, as input methods do when the user
    /// clicks elsewhere.
    pub(super) fn reset(&mut self) {
        if let Some(compose) = &mut self.compose {
            compose.reset();
        }
    }

    /// The event for a key press with the core event `state`, if it is worth reporting.
    pub(super) fn press(&mut self, keycode: u8, state: u16) -> Option<KeyEvent> {
        let sym = self.keymap.keysym(keycode, state);
        let key = key_for(sym)?;
        let paste_key = match self.keymap.shortcut_keysym(keycode, state).raw() {
            key::v => PasteKey::V,
            key::Insert | key::KP_Insert => PasteKey::Insert,
            _ => PasteKey::Other,
        };
        let chord = pc_chord(paste_key, self.keymap.modifiers(state));
        if chord != Chord::Plain || !matches!(key, Key::Text(_) | Key::Other) {
            self.reset();
            return Some(classify(key, chord));
        }
        if let Some(compose) = &mut self.compose
            && compose.feed(sym) == compose::FeedResult::Accepted
        {
            match compose.status() {
                compose::Status::Composing => return None,
                compose::Status::Composed => {
                    let text = compose
                        .utf8()
                        .or_else(|| compose.keysym().and_then(text_of))
                        .unwrap_or_default();
                    compose.reset();
                    return Some(classify(Key::Text(text), Chord::Plain));
                }
                compose::Status::Cancelled => {
                    // Input methods drop the key that breaks a sequence.
                    compose.reset();
                    return Some(KeyEvent::Reset(ResetCause::Key));
                }
                compose::Status::Nothing => {}
            }
        }
        Some(classify(key, Chord::Plain))
    }
}

/// What a key with symbol `sym` is. `None` for modifier and lock keys, which do nothing on
/// their own.
fn key_for(sym: Keysym) -> Option<Key> {
    let key = match sym.raw() {
        key::BackSpace => Key::Backspace,
        key::Return | key::KP_Enter | key::ISO_Enter => Key::Enter,
        key::Tab | key::KP_Tab | key::ISO_Left_Tab => Key::Tab,
        key::Escape => Key::Escape,
        key::Scroll_Lock => return None,
        _ if sym.is_modifier_key() => return None,
        _ => text_of(sym).map_or(Key::Other, Key::Text),
    };
    Some(key)
}

/// The text a symbol stands for. Function keys and dead keys have none.
fn text_of(sym: Keysym) -> Option<String> {
    sym.key_char().map(String::from)
}

/// The compose table of the locale that text is typed in, which also defines what dead keys
/// produce. Without one, dead keys produce nothing.
fn locale_compose() -> Option<compose::State> {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "C".into());
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let Ok(table) = compose::Table::new_from_locale(&context, &locale, compose::COMPILE_NO_FLAGS)
    else {
        log::debug!("no compose table for the locale; dead keys are not translated");
        return None;
    };
    Some(compose::State::new(&table, compose::STATE_NO_FLAGS))
}

#[cfg(test)]
mod tests {
    use super::super::keymap::tests::{
        KEY_1, KEY_A, KEY_ALT, KEY_ALTGR, KEY_BACKSPACE, KEY_COMPOSE, KEY_CONTROL, KEY_DEAD_ACUTE,
        KEY_E, KEY_INSERT, KEY_LEFT, KEY_V, us,
    };
    use super::*;

    const SHIFT: u16 = 1;
    const CONTROL: u16 = 4;
    const MOD1: u16 = 8;
    const MOD5: u16 = 128;

    const COMPOSE: &str = "\
<dead_acute> <e> : \"é\" eacute
<dead_acute> <a> : \"á\" aacute
<Multi_key> <o> <c> : \"©\" copyright
";

    fn translator() -> Translator {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let table = compose::Table::new_from_buffer(
            &context,
            COMPOSE,
            "C",
            compose::FORMAT_TEXT_V1,
            compose::COMPILE_NO_FLAGS,
        )
        .expect("compose table");
        Translator {
            keymap: us(),
            compose: Some(compose::State::new(&table, compose::STATE_NO_FLAGS)),
        }
    }

    fn text(text: &str) -> KeyEvent {
        KeyEvent::Text(text.into())
    }

    #[test]
    fn letters_digits_and_altgr_are_text() {
        let mut t = translator();
        assert_eq!(t.press(KEY_A, 0), Some(text("a")));
        assert_eq!(t.press(KEY_A, SHIFT), Some(text("A")));
        assert_eq!(t.press(KEY_1, SHIFT), Some(text("!")));
        assert_eq!(t.press(KEY_E, MOD5), Some(text("€")));
        assert_eq!(t.press(KEY_A, 1 << 13), Some(text("ф")));
    }

    #[test]
    fn modifiers_alone_report_nothing() {
        let mut t = translator();
        assert_eq!(t.press(KEY_CONTROL, 0), None);
        assert_eq!(t.press(KEY_ALT, CONTROL), None);
        assert_eq!(t.press(KEY_ALTGR, 0), None);
    }

    #[test]
    fn editing_navigation_and_shortcuts() {
        let mut t = translator();
        assert_eq!(t.press(KEY_BACKSPACE, 0), Some(KeyEvent::Backspace));
        assert_eq!(t.press(KEY_BACKSPACE, SHIFT), Some(KeyEvent::Backspace));
        assert_eq!(
            t.press(KEY_BACKSPACE, CONTROL),
            Some(KeyEvent::Reset(ResetCause::Shortcut))
        );
        assert_eq!(t.press(KEY_LEFT, 0), Some(KeyEvent::Reset(ResetCause::Key)));
        assert_eq!(
            t.press(KEY_A, MOD1),
            Some(KeyEvent::Reset(ResetCause::Shortcut))
        );
        assert_eq!(
            t.press(KEY_A, CONTROL | SHIFT),
            Some(KeyEvent::Reset(ResetCause::Shortcut))
        );
    }

    #[test]
    fn paste_shortcuts() {
        let mut t = translator();
        let paste = Some(KeyEvent::Reset(ResetCause::Paste));
        assert_eq!(t.press(KEY_V, CONTROL), paste);
        assert_eq!(t.press(KEY_V, CONTROL | SHIFT), paste);
        assert_eq!(t.press(KEY_INSERT, SHIFT), paste);
        // The Russian group's key at the V position still pastes.
        assert_eq!(t.press(KEY_V, CONTROL | 1 << 13), paste);
        assert_eq!(
            t.press(KEY_V, CONTROL | MOD1),
            Some(KeyEvent::Reset(ResetCause::Shortcut))
        );
        assert_eq!(
            t.press(KEY_INSERT, CONTROL),
            Some(KeyEvent::Reset(ResetCause::Shortcut))
        );
        assert_eq!(
            t.press(KEY_INSERT, 0),
            Some(KeyEvent::Reset(ResetCause::Key))
        );
        assert_eq!(t.press(KEY_V, SHIFT), Some(text("V")));
        // A paste interrupts a started dead key sequence.
        assert_eq!(t.press(KEY_DEAD_ACUTE, 0), None);
        assert_eq!(t.press(KEY_V, CONTROL), paste);
        assert_eq!(t.press(KEY_E, 0), Some(text("e")));
    }

    #[test]
    fn dead_keys_and_compose_sequences() {
        let mut t = translator();
        assert_eq!(t.press(KEY_DEAD_ACUTE, 0), None);
        assert_eq!(t.press(KEY_E, 0), Some(text("é")));
        assert_eq!(t.press(KEY_E, 0), Some(text("e")));

        assert_eq!(t.press(KEY_COMPOSE, 0), None);
        assert_eq!(
            t.press(KEY_A, SHIFT),
            Some(KeyEvent::Reset(ResetCause::Key))
        );
        assert_eq!(t.press(KEY_A, 0), Some(text("a")));
    }

    #[test]
    fn interruptions_forget_a_started_sequence() {
        let mut t = translator();
        assert_eq!(t.press(KEY_DEAD_ACUTE, 0), None);
        assert_eq!(t.press(KEY_BACKSPACE, 0), Some(KeyEvent::Backspace));
        assert_eq!(t.press(KEY_A, 0), Some(text("a")));

        assert_eq!(t.press(KEY_DEAD_ACUTE, 0), None);
        t.reset();
        assert_eq!(t.press(KEY_A, 0), Some(text("a")));
    }

    #[test]
    fn without_a_compose_table_dead_keys_reset() {
        let mut t = Translator {
            keymap: us(),
            compose: None,
        };
        assert_eq!(
            t.press(KEY_DEAD_ACUTE, 0),
            Some(KeyEvent::Reset(ResetCause::Key))
        );
        assert_eq!(t.press(KEY_E, 0), Some(text("e")));
    }
}
