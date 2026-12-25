//! Which modifiers hold while keys are down.
//!
//! Some desktops work that out from a virtual keyboard's keys, others have to be told. The
//! numbers are those every XKB keymap of a desktop has.

use std::collections::BTreeSet;

const SHIFT: u32 = 1;
const CAPS_LOCK: u32 = 1 << 1;
const CTRL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
const NUM_LOCK: u32 = 1 << 4;
const SUPER: u32 = 1 << 6;
const ALT_GR: u32 = 1 << 7;

/// The key right of the space bar, whose meaning the layout decides.
const RIGHT_ALT: u16 = 100;

/// The modifiers of a keyboard, as its keys go down and up.
#[derive(Debug, Default)]
pub struct Modifiers {
    /// Right Alt is Alt Gr in this layout.
    alt_gr: bool,
    down: BTreeSet<u16>,
    locked: u32,
}

impl Modifiers {
    /// Those of a keyboard with the XKB `keymap`, as text.
    pub fn of(keymap: &str) -> Self {
        Self {
            alt_gr: right_alt_is_alt_gr(keymap),
            ..Self::default()
        }
    }

    /// Key `code` went down or up. The modifiers held and those locked, when it changed them.
    pub fn key(&mut self, code: u16, down: bool) -> Option<(u32, u32)> {
        let lock = match code {
            58 => CAPS_LOCK,
            69 => NUM_LOCK,
            _ => 0,
        };
        if lock != 0 {
            if down {
                self.locked ^= lock;
            }
            return down.then(|| (self.held(), self.locked));
        }
        if self.modifier(code) == 0 {
            return None;
        }
        if down {
            self.down.insert(code);
        } else {
            self.down.remove(&code);
        }
        Some((self.held(), self.locked))
    }

    fn held(&self) -> u32 {
        self.down
            .iter()
            .fold(0, |held, code| held | self.modifier(*code))
    }

    const fn modifier(&self, code: u16) -> u32 {
        match code {
            42 | 54 => SHIFT,
            29 | 97 => CTRL,
            56 => ALT,
            RIGHT_ALT if self.alt_gr => ALT_GR,
            RIGHT_ALT => ALT,
            125 | 126 => SUPER,
            _ => 0,
        }
    }
}

/// Whether the keymap has its right Alt key reach the third level of the others.
fn right_alt_is_alt_gr(keymap: &str) -> bool {
    keymap
        .split_once("key <RALT>")
        .and_then(|(_, key)| key.split_once("};"))
        .is_some_and(|(key, _)| key.contains("ISO_Level3_Shift"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_hold_until_the_last_of_their_keys_is_up() {
        let mut modifiers = Modifiers::default();
        assert_eq!(modifiers.key(30, true), None, "a letter");
        assert_eq!(modifiers.key(42, true), Some((SHIFT, 0)));
        assert_eq!(modifiers.key(54, true), Some((SHIFT, 0)));
        assert_eq!(modifiers.key(29, true), Some((SHIFT | CTRL, 0)));
        assert_eq!(modifiers.key(42, false), Some((SHIFT | CTRL, 0)));
        assert_eq!(modifiers.key(54, false), Some((CTRL, 0)));
        assert_eq!(modifiers.key(29, false), Some((0, 0)));
    }

    #[test]
    fn a_lock_holds_until_it_is_pressed_again() {
        let mut modifiers = Modifiers::default();
        assert_eq!(modifiers.key(58, true), Some((0, CAPS_LOCK)));
        assert_eq!(modifiers.key(58, false), None);
        assert_eq!(modifiers.key(125, true), Some((SUPER, CAPS_LOCK)));
        assert_eq!(modifiers.key(125, false), Some((0, CAPS_LOCK)));
        assert_eq!(modifiers.key(58, true), Some((0, 0)));
    }

    #[test]
    fn the_layout_says_what_the_right_alt_key_is() {
        let german = "key <LALT> {\t[ Alt_L ] };\n\tkey <RALT> {\n type= \"ONE_LEVEL\",\n\
             symbols[1]= [ ISO_Level3_Shift ]\n };\n";
        let american = "key <RALT> {\t[ Alt_R, Meta_R ] };\n key <LVL3> { [ ISO_Level3_Shift ] };";
        assert_eq!(
            Modifiers::of(german).key(RIGHT_ALT, true),
            Some((ALT_GR, 0))
        );
        assert_eq!(Modifiers::of(american).key(RIGHT_ALT, true), Some((ALT, 0)));
        assert_eq!(Modifiers::of("").key(RIGHT_ALT, true), Some((ALT, 0)));
    }
}
