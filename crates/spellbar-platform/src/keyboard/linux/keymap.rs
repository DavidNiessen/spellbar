//! The X server's keyboard map, read through the XKB extension, and the XKB rules that pick
//! the symbol a key produces for a modifier and group state.
//!
//! Reading the server's own map, rather than compiling one from the layout names, keeps
//! changes made with `xmodmap` or `xkbcomp` and needs no keyboard description files.

use x11rb::connection::RequestConnection;
use x11rb::protocol::xkb::{self, ConnectionExt as _, GetMapReply, MapPart};
use x11rb::protocol::xproto::ModMask;
use xkeysym::Keysym;

use super::x11;
use crate::Result;
use crate::keyboard::Modifiers;

/// Core modifier bits, as they appear in the state of key events.
const SHIFT: u8 = 1 << 0;
const LOCK: u8 = 1 << 1;
const CONTROL: u8 = 1 << 2;
const MOD1: u8 = 1 << 3;
const MOD4: u8 = 1 << 6;

/// Symbols of modifiers that turn keys into shortcuts. AltGr (`ISO_Level3_Shift`) and
/// `Mode_switch` select characters and are not among them.
const SHORTCUT_MODIFIERS: [u32; 8] = [
    xkeysym::key::Alt_L,
    xkeysym::key::Alt_R,
    xkeysym::key::Meta_L,
    xkeysym::key::Meta_R,
    xkeysym::key::Super_L,
    xkeysym::key::Super_R,
    xkeysym::key::Hyper_L,
    xkeysym::key::Hyper_R,
];

/// A key type: which modifiers it looks at and the level each combination selects.
#[derive(Debug, Clone, PartialEq, Eq)]
struct KeyType {
    mask: u8,
    /// Modifier combinations (within `mask`) and their levels; all others select level 0.
    levels: Vec<(u8, u8)>,
}

/// What a key does when the group in effect is beyond the groups it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutOfRange {
    Wrap,
    Clamp,
    Redirect(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    groups: u8,
    out_of_range: OutOfRange,
    /// The key type of each group, as an index into [`Keymap::types`].
    types: [u8; 4],
    /// Symbols per group.
    width: u8,
    /// `groups * width` symbols, group by group.
    syms: Vec<u32>,
}

impl Key {
    /// The group in effect for this key in the event `state`, whose bits 13 and 14 hold the
    /// effective group: the key's rule applies to groups it lacks. The key must have at least
    /// one group.
    fn group(&self, state: u16) -> u8 {
        let group = u8::try_from((state >> 13) & 0x03).unwrap_or(0);
        if group < self.groups {
            group
        } else {
            match self.out_of_range {
                OutOfRange::Wrap => group % self.groups,
                OutOfRange::Clamp => self.groups - 1,
                OutOfRange::Redirect(target) if target < self.groups => target,
                OutOfRange::Redirect(_) => 0,
            }
        }
    }
}

/// A keyboard map: key types, the symbols of every key and which modifiers make shortcuts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Keymap {
    min_keycode: u8,
    types: Vec<KeyType>,
    keys: Vec<Key>,
    /// Modifier bits held for shortcuts: Control and the bits that Alt, Meta, Super and
    /// Hyper keys set.
    shortcut_mask: u8,
}

impl Keymap {
    /// Reads the core keyboard's map. The connection must have enabled XKB.
    pub(super) fn load(conn: &impl RequestConnection) -> Result<Self> {
        let parts = MapPart::KEY_TYPES | MapPart::KEY_SYMS | MapPart::MODIFIER_MAP;
        let reply = conn
            .xkb_get_map(
                xkb::ID::USE_CORE_KBD.into(),
                parts,
                MapPart::from(0u16),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                xkb::VMod::from(0u16),
                0,
                0,
                0,
                0,
                0,
                0,
            )
            .map_err(|err| x11("read the keyboard map", err))?
            .reply()
            .map_err(|err| x11("read the keyboard map", err))?;
        Ok(Self::from_reply(reply))
    }

    fn from_reply(reply: GetMapReply) -> Self {
        let types = reply
            .map
            .types_rtrn
            .unwrap_or_default()
            .into_iter()
            .map(|kind| KeyType {
                mask: mods(kind.mods_mask),
                levels: kind
                    .map
                    .iter()
                    .filter(|entry| entry.active)
                    .map(|entry| (mods(entry.mods_mask), entry.level))
                    .collect(),
            })
            .collect();
        let keys = reply
            .map
            .syms_rtrn
            .unwrap_or_default()
            .into_iter()
            .map(|map| Key {
                groups: map.group_info & 0x0f,
                out_of_range: match map.group_info & 0xc0 {
                    0x40 => OutOfRange::Clamp,
                    0x80 => OutOfRange::Redirect((map.group_info >> 4) & 0x03),
                    _ => OutOfRange::Wrap,
                },
                types: map.kt_index,
                width: map.width,
                syms: map.syms,
            })
            .collect();
        let mut keymap = Self {
            min_keycode: reply.first_key_sym,
            types,
            keys,
            shortcut_mask: 0,
        };
        let modmap = reply.map.modmap_rtrn.unwrap_or_default();
        keymap.shortcut_mask =
            keymap.shortcut_mask_for(modmap.iter().map(|entry| (entry.keycode, mods(entry.mods))));
        keymap
    }

    /// Control, and the modifier bits that the modifier map assigns to Alt, Meta, Super and
    /// Hyper keys.
    fn shortcut_mask_for(&self, modmap: impl Iterator<Item = (u8, u8)>) -> u8 {
        let bound = modmap
            .filter(|&(keycode, _)| {
                self.keysym_at(keycode, 0, 0)
                    .is_some_and(|sym| SHORTCUT_MODIFIERS.contains(&sym.raw()))
            })
            .fold(0, |mask, (_, mods)| mask | mods);
        // Without Alt or Super keys in the map, assume the usual assignment.
        CONTROL | if bound == 0 { MOD1 | MOD4 } else { bound }
    }

    fn key(&self, keycode: u8) -> Option<&Key> {
        self.keys
            .get(usize::from(keycode.checked_sub(self.min_keycode)?))
    }

    /// The symbol at `group` and `level` of a key, ignoring empty slots.
    fn keysym_at(&self, keycode: u8, group: u8, level: u8) -> Option<Keysym> {
        let key = self.key(keycode)?;
        if group >= key.groups || level >= key.width {
            return None;
        }
        let index = usize::from(group) * usize::from(key.width) + usize::from(level);
        key.syms
            .get(index)
            .map(|&sym| Keysym::new(sym))
            .filter(|&sym| sym != Keysym::NoSymbol)
    }

    /// The symbol a key press produces in the core event `state`: modifier bits in the low
    /// byte and the effective group in bits 13 and 14, as XKB reports them to clients that
    /// do not use the extension. `NoSymbol` for keys without one.
    pub(super) fn keysym(&self, keycode: u8, state: u16) -> Keysym {
        let Some(key) = self.key(keycode).filter(|key| key.groups > 0) else {
            return Keysym::NoSymbol;
        };
        let mods = state.to_le_bytes()[0];
        let group = key.group(state);
        let Some(kind) = self.types.get(usize::from(key.types[usize::from(group)])) else {
            return Keysym::NoSymbol;
        };
        let relevant = mods & kind.mask;
        let level = kind
            .levels
            .iter()
            .find(|&&(combination, _)| combination == relevant)
            .map_or(0, |&(_, level)| level);
        let Some(sym) = self.keysym_at(keycode, group, level) else {
            return Keysym::NoSymbol;
        };
        // Caps Lock that the key type does not handle still capitalises, as in Xlib and
        // xkbcommon.
        if mods & LOCK != 0 && kind.mask & LOCK == 0 {
            return capitalised(sym);
        }
        sym
    }

    /// The modifiers that the event `state` holds, as far as shortcuts go.
    pub(super) fn modifiers(&self, state: u16) -> Modifiers {
        let mods = state.to_le_bytes()[0];
        Modifiers {
            control: mods & CONTROL != 0,
            shift: mods & SHIFT != 0,
            other: mods & self.shortcut_mask & !CONTROL != 0,
        }
    }

    /// The symbol that shortcuts match a key by: its first-level symbol in the group of the
    /// event `state`. Where that is not a Latin letter or digit, as on Cyrillic or Greek
    /// layouts, the first group whose first-level symbol is one decides, as toolkits match
    /// shortcuts across groups.
    pub(super) fn shortcut_keysym(&self, keycode: u8, state: u16) -> Keysym {
        let Some(key) = self.key(keycode).filter(|key| key.groups > 0) else {
            return Keysym::NoSymbol;
        };
        let group = key.group(state);
        let sym = self
            .keysym_at(keycode, group, 0)
            .unwrap_or(Keysym::NoSymbol);
        let latin = |sym: &Keysym| sym.key_char().is_some_and(|c| c.is_ascii_alphanumeric());
        if sym.key_char().is_none() || latin(&sym) {
            return sym;
        }
        (0..key.groups)
            .filter_map(|group| self.keysym_at(keycode, group, 0))
            .find(latin)
            .unwrap_or(sym)
    }

    /// A key that produces `sym` without modifiers, preferring the first group.
    pub(super) fn keycode(&self, sym: Keysym) -> Option<u8> {
        (0..4u8).find_map(|group| {
            (0..self.keys.len()).find_map(|index| {
                let keycode = self.min_keycode.checked_add(u8::try_from(index).ok()?)?;
                (self.keysym_at(keycode, group, 0) == Some(sym)).then_some(keycode)
            })
        })
    }
}

/// The eight core modifier bits of a mask.
fn mods(mask: ModMask) -> u8 {
    u16::from(mask).to_le_bytes()[0]
}

/// The capital letter for a lower-case letter's symbol; other symbols unchanged.
fn capitalised(sym: Keysym) -> Keysym {
    let Some(lower) = sym.key_char() else {
        return sym;
    };
    let mut upper = lower.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(upper), None) if upper != lower => Keysym::from_char(upper),
        _ => sym,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use xkeysym::key;

    const MOD5: u8 = 1 << 7;
    const GROUP2: u16 = 1 << 13;

    pub(crate) const KEY_A: u8 = 38;
    pub(crate) const KEY_E: u8 = 26;
    pub(crate) const KEY_1: u8 = 10;
    pub(crate) const KEY_BACKSPACE: u8 = 22;
    pub(crate) const KEY_LEFT: u8 = 113;
    pub(crate) const KEY_CONTROL: u8 = 37;
    pub(crate) const KEY_ALT: u8 = 64;
    pub(crate) const KEY_ALTGR: u8 = 108;
    pub(crate) const KEY_DEAD_ACUTE: u8 = 21;
    pub(crate) const KEY_COMPOSE: u8 = 135;
    pub(crate) const KEY_V: u8 = 55;
    pub(crate) const KEY_INSERT: u8 = 118;

    fn key(types: [u8; 4], width: u8, syms: &[u32]) -> Key {
        let groups = u8::try_from(syms.len() / usize::from(width)).expect("few groups");
        Key {
            groups,
            out_of_range: OutOfRange::Wrap,
            types,
            width,
            syms: syms.to_vec(),
        }
    }

    /// A small US keyboard with a Russian second group on the A and V keys, AltGr for the euro
    /// sign on E, a dead acute, a compose key and Insert.
    pub(crate) fn us() -> Keymap {
        let one_level = KeyType {
            mask: 0,
            levels: vec![],
        };
        let two_level = KeyType {
            mask: SHIFT,
            levels: vec![(SHIFT, 1)],
        };
        let alphabetic = KeyType {
            mask: SHIFT | LOCK,
            levels: vec![(SHIFT, 1), (LOCK, 1)],
        };
        let four_level = KeyType {
            mask: SHIFT | LOCK | MOD5,
            levels: vec![
                (SHIFT, 1),
                (LOCK, 1),
                (MOD5, 2),
                (SHIFT | MOD5, 3),
                (LOCK | MOD5, 3),
            ],
        };
        let min_keycode = 8;
        let mut keys = vec![key([0; 4], 1, &[]); 256 - usize::from(min_keycode)];
        let mut set = |keycode: u8, key: Key| keys[usize::from(keycode - min_keycode)] = key;
        set(KEY_1, key([1; 4], 2, &[key::_1, key::exclam]));
        set(
            KEY_DEAD_ACUTE,
            key([1; 4], 2, &[key::dead_acute, key::dead_grave]),
        );
        set(KEY_BACKSPACE, key([0; 4], 1, &[key::BackSpace]));
        set(
            KEY_E,
            key([3; 4], 4, &[key::e, key::E, key::EuroSign, key::cent]),
        );
        set(KEY_CONTROL, key([0; 4], 1, &[key::Control_L]));
        set(
            KEY_A,
            key(
                [2; 4],
                2,
                &[key::a, key::A, key::Cyrillic_ef, key::Cyrillic_EF],
            ),
        );
        set(
            KEY_V,
            key(
                [2; 4],
                2,
                &[key::v, key::V, key::Cyrillic_em, key::Cyrillic_EM],
            ),
        );
        set(KEY_INSERT, key([0; 4], 1, &[key::Insert]));
        set(KEY_ALT, key([0; 4], 1, &[key::Alt_L]));
        set(KEY_ALTGR, key([0; 4], 1, &[key::ISO_Level3_Shift]));
        set(KEY_LEFT, key([0; 4], 1, &[key::Left]));
        set(KEY_COMPOSE, key([0; 4], 1, &[key::Multi_key]));
        let mut keymap = Keymap {
            min_keycode,
            types: vec![one_level, two_level, alphabetic, four_level],
            keys,
            shortcut_mask: 0,
        };
        let modmap = [(KEY_CONTROL, CONTROL), (KEY_ALT, MOD1), (KEY_ALTGR, MOD5)];
        keymap.shortcut_mask = keymap.shortcut_mask_for(modmap.into_iter());
        keymap
    }

    fn sym(keymap: &Keymap, keycode: u8, state: u16) -> u32 {
        keymap.keysym(keycode, state).raw()
    }

    #[test]
    fn levels_follow_the_key_type() {
        let keymap = us();
        assert_eq!(sym(&keymap, KEY_A, 0), key::a);
        assert_eq!(sym(&keymap, KEY_A, u16::from(SHIFT)), key::A);
        assert_eq!(sym(&keymap, KEY_1, u16::from(SHIFT)), key::exclam);
        assert_eq!(sym(&keymap, KEY_E, u16::from(MOD5)), key::EuroSign);
        assert_eq!(sym(&keymap, KEY_E, u16::from(SHIFT | MOD5)), key::cent);
        // Modifiers a type ignores change nothing.
        assert_eq!(sym(&keymap, KEY_1, u16::from(MOD5)), key::_1);
        assert_eq!(
            sym(&keymap, KEY_BACKSPACE, u16::from(SHIFT)),
            key::BackSpace
        );
    }

    #[test]
    fn caps_lock_capitalises_letters_only() {
        let keymap = us();
        assert_eq!(sym(&keymap, KEY_A, u16::from(LOCK)), key::A);
        assert_eq!(sym(&keymap, KEY_A, u16::from(LOCK | SHIFT)), key::a);
        // TWO_LEVEL ignores Lock; capitalising a digit changes nothing.
        assert_eq!(sym(&keymap, KEY_1, u16::from(LOCK)), key::_1);
        // A key type without Lock still gets capital letters.
        let mut keymap = us();
        keymap.types[2] = KeyType {
            mask: SHIFT,
            levels: vec![(SHIFT, 1)],
        };
        assert_eq!(sym(&keymap, KEY_A, u16::from(LOCK)), key::A);
    }

    #[test]
    fn groups_select_layouts_and_out_of_range_groups_fall_back() {
        let mut keymap = us();
        assert_eq!(sym(&keymap, KEY_A, GROUP2), key::Cyrillic_ef);
        assert_eq!(
            sym(&keymap, KEY_A, GROUP2 | u16::from(SHIFT)),
            key::Cyrillic_EF
        );
        // The E key has one group: group 2 wraps around to it.
        assert_eq!(sym(&keymap, KEY_E, GROUP2), key::e);
        let third = 2 << 13;
        assert_eq!(sym(&keymap, KEY_A, third), key::a);
        keymap.keys[usize::from(KEY_A - keymap.min_keycode)].out_of_range = OutOfRange::Clamp;
        assert_eq!(sym(&keymap, KEY_A, third), key::Cyrillic_ef);
        keymap.keys[usize::from(KEY_A - keymap.min_keycode)].out_of_range = OutOfRange::Redirect(0);
        assert_eq!(sym(&keymap, KEY_A, third), key::a);
    }

    #[test]
    fn unknown_keys_have_no_symbol() {
        let keymap = us();
        assert_eq!(keymap.keysym(3, 0), Keysym::NoSymbol);
        assert_eq!(keymap.keysym(200, 0), Keysym::NoSymbol);
    }

    #[test]
    fn keys_are_found_by_symbol() {
        let keymap = us();
        assert_eq!(keymap.keycode(Keysym::BackSpace), Some(KEY_BACKSPACE));
        assert_eq!(keymap.keycode(Keysym::Control_L), Some(KEY_CONTROL));
        assert_eq!(keymap.keycode(Keysym::a), Some(KEY_A));
        assert_eq!(keymap.keycode(Keysym::Cyrillic_ef), Some(KEY_A));
        // Only reachable with Shift: not usable without modifiers.
        assert_eq!(keymap.keycode(Keysym::A), None);
    }

    #[test]
    fn shortcut_modifiers() {
        let keymap = us();
        assert_eq!(keymap.shortcut_mask, CONTROL | MOD1);
        assert_eq!(
            keymap.shortcut_mask_for(std::iter::empty()),
            CONTROL | MOD1 | MOD4
        );
        let held = |control, shift, other| Modifiers {
            control,
            shift,
            other,
        };
        assert_eq!(
            keymap.modifiers(u16::from(CONTROL)),
            held(true, false, false)
        );
        assert_eq!(
            keymap.modifiers(u16::from(MOD1 | SHIFT)),
            held(false, true, true)
        );
        assert_eq!(
            keymap.modifiers(u16::from(CONTROL | SHIFT | MOD1)),
            held(true, true, true)
        );
        // AltGr, Caps Lock and the group make no shortcuts.
        assert_eq!(
            keymap.modifiers(u16::from(MOD5 | LOCK)),
            Modifiers::default()
        );
        assert_eq!(keymap.modifiers(GROUP2), Modifiers::default());
    }

    #[test]
    fn shortcuts_match_keys_by_their_latin_symbol() {
        let keymap = us();
        let control = u16::from(CONTROL);
        let shortcut = |keycode, state| keymap.shortcut_keysym(keycode, state).raw();
        assert_eq!(shortcut(KEY_V, control), key::v);
        // Shift and Caps Lock do not change the symbol a shortcut matches.
        assert_eq!(shortcut(KEY_V, control | u16::from(SHIFT | LOCK)), key::v);
        // On the Russian group the key types a Cyrillic letter but still means V.
        assert_eq!(
            keymap.keysym(KEY_V, control | GROUP2).raw(),
            key::Cyrillic_em
        );
        assert_eq!(shortcut(KEY_V, control | GROUP2), key::v);
        assert_eq!(shortcut(KEY_A, GROUP2), key::a);
        // Keys without text keep their symbol.
        assert_eq!(shortcut(KEY_INSERT, u16::from(SHIFT)), key::Insert);
        assert_eq!(shortcut(KEY_1, u16::from(SHIFT)), key::_1);
        assert_eq!(shortcut(200, 0), 0);
    }
}
