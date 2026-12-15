//! The app's keyboard shortcuts.
//!
//! The table itself (every action's default chord, what the help card calls it, the
//! rebinding rules and how a chord is written) lives in [`photon_core::keymap`]. This module
//! keeps what needs Bevy: the [`Keymap`] resource the systems ask whether a shortcut was
//! pressed ([`Keymap::just_pressed`]), and the mapping from photon-api's keys to Bevy's key
//! codes ([`key_code`]).
//!
//! "Ctrl" is the platform's command key: Control on Linux, Windows and the BSDs, Command on
//! macOS ([`ModifierStyle`], chosen in [`crate::platform::modifier_style`]). A chord matches
//! only with exactly its modifiers held, so Ctrl+K is not also Ctrl+Shift+K.

pub mod panel;
pub mod shortcuts_help;

use bevy::prelude::*;
pub use photon_core::keymap::{
    Action as Shortcut, ActionGroup as ShortcutGroup, CONTEXT_KEYS, Conflict, Key,
    KeyChord as Chord, ModifierStyle, description, group, group_title,
};

/// The keys that count as a chord's "Ctrl".
#[must_use]
pub const fn primary_keys(style: ModifierStyle) -> [KeyCode; 2] {
    match style {
        ModifierStyle::Pc => [KeyCode::ControlLeft, KeyCode::ControlRight],
        ModifierStyle::Mac => [KeyCode::SuperLeft, KeyCode::SuperRight],
    }
}

/// The other command-like keys, which must be up for a chord to match.
#[must_use]
pub const fn other_keys(style: ModifierStyle) -> [KeyCode; 2] {
    match style {
        ModifierStyle::Pc => [KeyCode::SuperLeft, KeyCode::SuperRight],
        ModifierStyle::Mac => [KeyCode::ControlLeft, KeyCode::ControlRight],
    }
}

/// The Bevy key code `key` arrives as.
#[must_use]
pub const fn key_code(key: Key) -> KeyCode {
    match key {
        Key::A => KeyCode::KeyA,
        Key::B => KeyCode::KeyB,
        Key::C => KeyCode::KeyC,
        Key::D => KeyCode::KeyD,
        Key::E => KeyCode::KeyE,
        Key::F => KeyCode::KeyF,
        Key::G => KeyCode::KeyG,
        Key::H => KeyCode::KeyH,
        Key::I => KeyCode::KeyI,
        Key::J => KeyCode::KeyJ,
        Key::K => KeyCode::KeyK,
        Key::L => KeyCode::KeyL,
        Key::M => KeyCode::KeyM,
        Key::N => KeyCode::KeyN,
        Key::O => KeyCode::KeyO,
        Key::P => KeyCode::KeyP,
        Key::Q => KeyCode::KeyQ,
        Key::R => KeyCode::KeyR,
        Key::S => KeyCode::KeyS,
        Key::T => KeyCode::KeyT,
        Key::U => KeyCode::KeyU,
        Key::V => KeyCode::KeyV,
        Key::W => KeyCode::KeyW,
        Key::X => KeyCode::KeyX,
        Key::Y => KeyCode::KeyY,
        Key::Z => KeyCode::KeyZ,
        Key::Digit0 => KeyCode::Digit0,
        Key::Digit1 => KeyCode::Digit1,
        Key::Digit2 => KeyCode::Digit2,
        Key::Digit3 => KeyCode::Digit3,
        Key::Digit4 => KeyCode::Digit4,
        Key::Digit5 => KeyCode::Digit5,
        Key::Digit6 => KeyCode::Digit6,
        Key::Digit7 => KeyCode::Digit7,
        Key::Digit8 => KeyCode::Digit8,
        Key::Digit9 => KeyCode::Digit9,
        Key::ArrowUp => KeyCode::ArrowUp,
        Key::ArrowDown => KeyCode::ArrowDown,
        Key::ArrowLeft => KeyCode::ArrowLeft,
        Key::ArrowRight => KeyCode::ArrowRight,
        Key::Slash => KeyCode::Slash,
        Key::Period => KeyCode::Period,
        Key::Comma => KeyCode::Comma,
        Key::Equal => KeyCode::Equal,
        Key::Minus => KeyCode::Minus,
        Key::Escape => KeyCode::Escape,
        Key::Enter => KeyCode::Enter,
        Key::Space => KeyCode::Space,
        Key::Tab => KeyCode::Tab,
        Key::F11 => KeyCode::F11,
    }
}

/// Whether `chord`'s key went down this frame with exactly its modifiers held.
#[must_use]
pub fn pressed(chord: Chord, keys: &ButtonInput<KeyCode>, style: ModifierStyle) -> bool {
    keys.just_pressed(key_code(chord.key))
        && keys.any_pressed(primary_keys(style)) == chord.primary
        && !keys.any_pressed(other_keys(style))
        && keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) == chord.alt
        && keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) == chord.shift
}

/// The chords in force: the core's keymap as a resource. Read it to test a shortcut; the
/// settings screen changes it.
#[derive(Resource, Debug, Clone, PartialEq, Eq, Deref, DerefMut)]
pub struct Keymap(photon_core::keymap::Keymap);

impl Default for Keymap {
    fn default() -> Self {
        Self::with_style(crate::platform::modifier_style())
    }
}

impl Keymap {
    /// The default chords, written and matched for `style`.
    #[must_use]
    pub fn with_style(style: ModifierStyle) -> Self {
        Self(photon_core::keymap::Keymap::with_style(style))
    }

    /// Whether `shortcut`'s chord went down this frame.
    #[must_use]
    pub fn just_pressed(&self, shortcut: Shortcut, keys: &ButtonInput<KeyCode>) -> bool {
        self.chord(shortcut)
            .is_some_and(|chord| pressed(chord, keys, self.style))
    }
}

/// Adds the [`Keymap`] and the help card's logic. Panels that read the keymap also
/// `init_resource` it, so each works on its own in a test.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeymapPlugin;

impl Plugin for KeymapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Keymap>()
            .add_plugins(shortcuts_help::ShortcutsHelpPlugin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(keys: &[KeyCode]) -> ButtonInput<KeyCode> {
        let mut input = ButtonInput::default();
        for &key in keys {
            input.press(key);
        }
        input
    }

    #[test]
    fn a_chord_needs_exactly_its_modifiers() {
        let pc = ModifierStyle::Pc;
        let ctrl_k = Chord::ctrl(Key::K);
        assert!(pressed(
            ctrl_k,
            &held(&[KeyCode::ControlLeft, KeyCode::KeyK]),
            pc
        ));
        assert!(pressed(
            ctrl_k,
            &held(&[KeyCode::ControlRight, KeyCode::KeyK]),
            pc
        ));
        assert!(!pressed(ctrl_k, &held(&[KeyCode::KeyK]), pc));
        assert!(!pressed(
            ctrl_k,
            &held(&[KeyCode::ControlLeft, KeyCode::ShiftLeft, KeyCode::KeyK]),
            pc
        ));
        assert!(!pressed(
            ctrl_k,
            &held(&[KeyCode::ControlLeft, KeyCode::AltLeft, KeyCode::KeyK]),
            pc
        ));
        assert!(!pressed(
            ctrl_k,
            &held(&[KeyCode::ControlLeft, KeyCode::SuperLeft, KeyCode::KeyK]),
            pc
        ));
        let alt_up = Chord::alt(Key::ArrowUp);
        assert!(pressed(
            alt_up,
            &held(&[KeyCode::AltLeft, KeyCode::ArrowUp]),
            pc
        ));
        assert!(!pressed(
            alt_up,
            &held(&[KeyCode::AltLeft, KeyCode::ShiftLeft, KeyCode::ArrowUp]),
            pc
        ));
    }

    #[test]
    fn a_held_chord_fires_once() {
        let mut keys = held(&[KeyCode::ControlLeft, KeyCode::KeyK]);
        keys.clear();
        assert!(!pressed(Chord::ctrl(Key::K), &keys, ModifierStyle::Pc));
    }

    #[test]
    fn on_macos_ctrl_is_command() {
        let mac = ModifierStyle::Mac;
        let ctrl_k = Chord::ctrl(Key::K);
        assert!(pressed(
            ctrl_k,
            &held(&[KeyCode::SuperLeft, KeyCode::KeyK]),
            mac
        ));
        assert!(!pressed(
            ctrl_k,
            &held(&[KeyCode::ControlLeft, KeyCode::KeyK]),
            mac
        ));
        assert!(!pressed(
            ctrl_k,
            &held(&[KeyCode::SuperLeft, KeyCode::ControlLeft, KeyCode::KeyK]),
            mac
        ));
    }

    #[test]
    fn every_key_has_its_own_key_code() {
        let codes: std::collections::HashSet<KeyCode> =
            Key::ALL.into_iter().map(key_code).collect();
        assert_eq!(codes.len(), Key::ALL.len());
    }

    #[test]
    fn an_unbound_shortcut_never_fires() {
        let mut keymap = Keymap::with_style(ModifierStyle::Pc);
        let chord = photon_core::keymap::default_chord(Shortcut::SignOut);
        assert_eq!(keymap.rebind(Shortcut::SignOut, None), Ok(()));
        let mut keys = held(&[KeyCode::ControlLeft, KeyCode::AltLeft, KeyCode::ShiftLeft]);
        keys.press(key_code(chord.key));
        assert!(!keymap.just_pressed(Shortcut::SignOut, &keys));
    }

    /// Every default chord as each platform writes it. Pinned so moving the table out of the
    /// app cannot change what the help card and settings page show.
    #[test]
    fn every_default_label_is_pinned() {
        use Shortcut as S;
        let expected: [(Shortcut, &str, &str); 24] = [
            (S::QuickSwitcher, "Ctrl+K", "\u{2318}K"),
            (S::PreviousRoom, "Alt+\u{2191}", "\u{2325}\u{2191}"),
            (S::NextRoom, "Alt+\u{2193}", "\u{2325}\u{2193}"),
            (
                S::PreviousUnreadRoom,
                "Alt+Shift+\u{2191}",
                "\u{2325}\u{21e7}\u{2191}",
            ),
            (
                S::NextUnreadRoom,
                "Alt+Shift+\u{2193}",
                "\u{2325}\u{21e7}\u{2193}",
            ),
            (S::ShortcutsHelp, "Ctrl+/", "\u{2318}/"),
            (S::OpenSettings, "Ctrl+,", "\u{2318},"),
            (S::StartChat, "Ctrl+Shift+K", "\u{21e7}\u{2318}K"),
            (S::CreateRoom, "Ctrl+Shift+N", "\u{21e7}\u{2318}N"),
            (S::Upload, "Ctrl+Shift+U", "\u{21e7}\u{2318}U"),
            (S::ToggleMicrophone, "Ctrl+Shift+M", "\u{21e7}\u{2318}M"),
            (S::ToggleCamera, "Ctrl+Shift+O", "\u{21e7}\u{2318}O"),
            (S::ToggleScreenShare, "Ctrl+Shift+E", "\u{21e7}\u{2318}E"),
            (
                S::ToggleObsShare,
                "Ctrl+Alt+Shift+E",
                "\u{2325}\u{21e7}\u{2318}E",
            ),
            (S::ToggleShareAudio, "Ctrl+Shift+A", "\u{21e7}\u{2318}A"),
            (S::FollowActiveTab, "Ctrl+Shift+F", "\u{21e7}\u{2318}F"),
            (S::JoinOrLeaveCall, "Ctrl+Shift+H", "\u{21e7}\u{2318}H"),
            (S::DevicePicker, "Ctrl+Shift+G", "\u{21e7}\u{2318}G"),
            (S::ToggleRoomList, "Ctrl+Shift+B", "\u{21e7}\u{2318}B"),
            (S::ToggleWatchChat, "Ctrl+.", "\u{2318}."),
            (
                S::VerifyDevice,
                "Ctrl+Alt+Shift+V",
                "\u{2325}\u{21e7}\u{2318}V",
            ),
            (S::Recovery, "Ctrl+Alt+Shift+R", "\u{2325}\u{21e7}\u{2318}R"),
            (S::SignOut, "Ctrl+Alt+Shift+O", "\u{2325}\u{21e7}\u{2318}O"),
            (
                S::SaveDiagnostics,
                "Ctrl+Alt+Shift+D",
                "\u{2325}\u{21e7}\u{2318}D",
            ),
        ];
        let pc = Keymap::with_style(ModifierStyle::Pc);
        let mac = Keymap::with_style(ModifierStyle::Mac);
        for (shortcut, on_pc, on_mac) in expected {
            assert_eq!(pc.label(shortcut).as_deref(), Some(on_pc), "{shortcut:?}");
            assert_eq!(mac.label(shortcut).as_deref(), Some(on_mac), "{shortcut:?}");
        }
        let listed: std::collections::HashSet<Shortcut> =
            expected.iter().map(|&(shortcut, _, _)| shortcut).collect();
        assert_eq!(listed.len(), Shortcut::ALL.len());
    }

    /// The name of every key a chord can use today, reached through the key code the app
    /// matches it as, so the mapping and the names are both pinned.
    #[test]
    fn every_key_name_is_pinned() {
        use KeyCode as K;
        let key_name = |code: KeyCode| {
            Key::ALL
                .into_iter()
                .find(|&key| key_code(key) == code)
                .map_or_else(String::new, |key| {
                    photon_core::keymap::key_name(key).to_owned()
                })
        };
        let letters = [
            K::KeyA,
            K::KeyB,
            K::KeyC,
            K::KeyD,
            K::KeyE,
            K::KeyF,
            K::KeyG,
            K::KeyH,
            K::KeyI,
            K::KeyJ,
            K::KeyK,
            K::KeyL,
            K::KeyM,
            K::KeyN,
            K::KeyO,
            K::KeyP,
            K::KeyQ,
            K::KeyR,
            K::KeyS,
            K::KeyT,
            K::KeyU,
            K::KeyV,
            K::KeyW,
            K::KeyX,
            K::KeyY,
            K::KeyZ,
        ];
        for (key, name) in letters.into_iter().zip('A'..='Z') {
            assert_eq!(key_name(key), name.to_string());
        }
        let digits = [
            K::Digit0,
            K::Digit1,
            K::Digit2,
            K::Digit3,
            K::Digit4,
            K::Digit5,
            K::Digit6,
            K::Digit7,
            K::Digit8,
            K::Digit9,
        ];
        for (key, name) in digits.into_iter().zip('0'..='9') {
            assert_eq!(key_name(key), name.to_string());
        }
        for (key, name) in [
            (K::ArrowUp, "\u{2191}"),
            (K::ArrowDown, "\u{2193}"),
            (K::ArrowLeft, "\u{2190}"),
            (K::ArrowRight, "\u{2192}"),
            (K::Slash, "/"),
            (K::Period, "."),
            (K::Comma, ","),
            (K::Equal, "="),
            (K::Minus, "-"),
            (K::Escape, "Esc"),
            (K::Enter, "Enter"),
            (K::Space, "Space"),
            (K::Tab, "Tab"),
            (K::F11, "F11"),
        ] {
            assert_eq!(key_name(key), name, "{key:?}");
        }
    }
}
