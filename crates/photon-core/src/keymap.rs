//! The app's keyboard shortcuts, in one table.
//!
//! Every app-wide chord lives in [`Keymap`], keyed by an [`Action`]. A frontend asks the
//! keymap which chord an action has instead of testing keys itself, so a chord is changed in
//! one place, the help card always shows what is really bound, and the settings screen can
//! rebind one ([`Keymap::rebind`]) without touching the frontend.
//!
//! The defaults follow what Discord, Slack and Element share: Ctrl+K finds a room, Alt+Up and
//! Alt+Down move between rooms, Alt+Shift+Up and Alt+Shift+Down jump to unread rooms, Ctrl+/
//! lists the shortcuts, and Ctrl+Shift+M mutes. Where those apps disagree or have nothing, the
//! choice avoids the chords a browser keeps for itself (Ctrl+Shift+I, J, C, N, T, W, Q), since
//! the browser build gets the same table.
//!
//! "Ctrl" is the platform's command key: Control on Linux, Windows and the BSDs, Command on
//! macOS ([`ModifierStyle`]). Alt is Option on macOS. A chord matches only with exactly its
//! modifiers held, so Ctrl+K is not also Ctrl+Shift+K.
//!
//! Keys that only mean something in one place (Enter sends, Escape closes a card, the arrows
//! in a list) stay with their panel; [`CONTEXT_KEYS`] lists them for the help card.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::Observable;
use photon_text::tr;
pub use photon_api::keymap::{
    Action, ActionGroup, Binding, Conflict, HelpRow, HelpSection, Key, KeyChord, KeymapVm,
    ModifierStyle,
};

use crate::settings::SettingsService;

/// Which key is "Ctrl" on this build's platform: Command on Apple systems, Control elsewhere.
///
/// The browser build reads Control even on a Mac for now; telling a Mac browser apart needs
/// the page's user agent ([`crate::Core::with_modifier_style`] can set it).
#[must_use]
pub const fn platform_style() -> ModifierStyle {
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        ModifierStyle::Mac
    } else {
        ModifierStyle::Pc
    }
}

/// How a key is written on the keycap.
#[must_use]
pub const fn key_name(key: Key) -> &'static str {
    match key {
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Digit0 => "0",
        Key::Digit1 => "1",
        Key::Digit2 => "2",
        Key::Digit3 => "3",
        Key::Digit4 => "4",
        Key::Digit5 => "5",
        Key::Digit6 => "6",
        Key::Digit7 => "7",
        Key::Digit8 => "8",
        Key::Digit9 => "9",
        Key::ArrowUp => "\u{2191}",
        Key::ArrowDown => "\u{2193}",
        Key::ArrowLeft => "\u{2190}",
        Key::ArrowRight => "\u{2192}",
        Key::Slash => "/",
        Key::Period => ".",
        Key::Comma => ",",
        Key::Equal => "=",
        Key::Minus => "-",
        Key::Escape => "Esc",
        Key::Enter => "Enter",
        Key::Space => "Space",
        Key::Tab => "Tab",
        Key::F11 => "F11",
    }
}

/// The chord as the user reads it: "Ctrl+Shift+M", or "⌘⇧M" on macOS.
#[must_use]
pub fn label(chord: KeyChord, style: ModifierStyle) -> String {
    let key = tr(key_name(chord.key));
    match style {
        ModifierStyle::Pc => {
            let mut parts: Vec<&str> = Vec::with_capacity(4);
            if chord.primary {
                parts.push(tr!("Ctrl"));
            }
            if chord.alt {
                parts.push(tr!("Alt"));
            }
            if chord.shift {
                parts.push(tr!("Shift"));
            }
            parts.push(key);
            parts.join("+")
        }
        // Apple's order: Option, Shift, Command.
        ModifierStyle::Mac => {
            let mut label = String::new();
            if chord.alt {
                label.push('\u{2325}');
            }
            if chord.shift {
                label.push('\u{21e7}');
            }
            if chord.primary {
                label.push('\u{2318}');
            }
            label.push_str(key);
            label
        }
    }
}

/// What the help card calls a group.
#[must_use]
pub const fn group_title(group: ActionGroup) -> &'static str {
    match group {
        ActionGroup::Navigation => "Navigation",
        ActionGroup::Messages => "Messages",
        ActionGroup::Calls => "Calls",
        ActionGroup::Window => "Window",
        ActionGroup::Account => "Account",
    }
}

/// The chord `action` has until the user changes it.
#[must_use]
pub const fn default_chord(action: Action) -> KeyChord {
    use Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Comma, Period, Slash};
    match action {
        // Discord, Slack and Element.
        Action::QuickSwitcher => KeyChord::ctrl(Key::K),
        Action::PreviousRoom => KeyChord::alt(ArrowUp),
        Action::NextRoom => KeyChord::alt(ArrowDown),
        Action::PreviousUnreadRoom => KeyChord::alt(ArrowUp).with_shift(),
        Action::NextUnreadRoom => KeyChord::alt(ArrowDown).with_shift(),
        // Discord's "next unread channel with mentions".
        Action::NextMention => KeyChord::ctrl_shift(ArrowDown).with_alt(),
        // Free in the other chat clients.
        Action::MarkRoomRead => KeyChord::ctrl_shift(Key::Y),
        // Every browser's back and forward.
        Action::RoomBack => KeyChord::alt(ArrowLeft),
        Action::RoomForward => KeyChord::alt(ArrowRight),
        // Discord's step between servers.
        Action::PreviousSpace => KeyChord::ctrl(ArrowUp).with_alt(),
        Action::NextSpace => KeyChord::ctrl(ArrowDown).with_alt(),
        Action::ShortcutsHelp => KeyChord::ctrl(Slash),
        // Slack, Discord and Element.
        Action::OpenSettings => KeyChord::ctrl(Comma),
        // Slack's "direct messages".
        Action::StartChat => KeyChord::ctrl_shift(Key::K),
        // Discord's "create or join a server".
        Action::CreateRoom => KeyChord::ctrl_shift(Key::N),
        // Discord.
        Action::Upload => KeyChord::ctrl_shift(Key::U),
        // Discord and Teams.
        Action::ToggleMicrophone => KeyChord::ctrl_shift(Key::M),
        // Discord.
        Action::ToggleDeafen => KeyChord::ctrl_shift(Key::D),
        // Teams. Ctrl+Shift+C is the browser's element picker.
        Action::ToggleCamera => KeyChord::ctrl_shift(Key::O),
        // Teams.
        Action::ToggleScreenShare => KeyChord::ctrl_shift(Key::E),
        // Screen share's key with Alt: the other share. Ctrl+Shift+T is the browser's.
        Action::ToggleObsShare => KeyChord::ctrl_shift(Key::E).with_alt(),
        Action::ToggleShareAudio => KeyChord::ctrl_shift(Key::A),
        Action::FollowActiveTab => KeyChord::ctrl_shift(Key::F),
        // Slack's huddle key, and Teams' hang up.
        Action::JoinOrLeaveCall => KeyChord::ctrl_shift(Key::H),
        Action::DevicePicker => KeyChord::ctrl_shift(Key::G),
        Action::ToggleRoomList => KeyChord::ctrl_shift(Key::B),
        // Element's "toggle the right panel".
        Action::ToggleWatchChat => KeyChord::ctrl(Period),
        // Rare and account-wide: Ctrl+Alt+Shift keeps them clear of everything else.
        Action::VerifyDevice => KeyChord::ctrl_shift(Key::V).with_alt(),
        Action::Recovery => KeyChord::ctrl_shift(Key::R).with_alt(),
        Action::LockApp => KeyChord::ctrl_shift(Key::L),
        Action::SignOut => KeyChord::ctrl_shift(Key::O).with_alt(),
        Action::SaveDiagnostics => KeyChord::ctrl_shift(Key::D).with_alt(),
        // Slack, Discord and Element.
        Action::SearchMessages => KeyChord::ctrl(Key::F),
        Action::PickMessage => KeyChord::ctrl(ArrowUp),
    }
}

/// What the help card calls `action`.
#[must_use]
pub const fn description(action: Action) -> &'static str {
    match action {
        Action::QuickSwitcher => "Find a room",
        Action::PreviousRoom => "Previous room",
        Action::NextRoom => "Next room",
        Action::PreviousUnreadRoom => "Previous unread room",
        Action::NextUnreadRoom => "Next unread room",
        Action::NextMention => "Next mention or direct message",
        Action::MarkRoomRead => "Mark this room read",
        Action::RoomBack => "Go back to the last room",
        Action::RoomForward => "Go forward again",
        Action::PreviousSpace => "Previous space",
        Action::NextSpace => "Next space",
        Action::ShortcutsHelp => "Keyboard shortcuts",
        Action::OpenSettings => "Settings",
        Action::StartChat => "Start a chat",
        Action::CreateRoom => "Create a room",
        Action::Upload => "Upload a file",
        Action::ToggleMicrophone => "Mute or unmute",
        Action::ToggleDeafen => "Deafen or undeafen",
        Action::ToggleCamera => "Camera on or off",
        Action::ToggleScreenShare => "Share your screen, or stop",
        Action::ToggleObsShare => "Share from OBS, or stop",
        Action::ToggleShareAudio => "Share audio on or off",
        Action::FollowActiveTab => "Follow the active tab",
        Action::JoinOrLeaveCall => "Join, return to, or leave the call",
        Action::DevicePicker => "Choose microphone and camera",
        Action::ToggleRoomList => "Show or hide the room list",
        Action::ToggleWatchChat => "Show or fold the chat in a call",
        Action::VerifyDevice => "Verify this device",
        Action::Recovery => "Recovery key",
        Action::LockApp => "Lock Photon",
        Action::SignOut => "Sign out",
        Action::SaveDiagnostics => "Save diagnostics",
        Action::SearchMessages => "Search messages",
        Action::PickMessage => "Pick a message to act on",
    }
}

/// Where the help card files `action`.
#[must_use]
pub const fn group(action: Action) -> ActionGroup {
    match action {
        Action::QuickSwitcher
        | Action::PreviousRoom
        | Action::NextRoom
        | Action::PreviousUnreadRoom
        | Action::NextUnreadRoom
        | Action::NextMention
        | Action::MarkRoomRead
        | Action::RoomBack
        | Action::RoomForward
        | Action::PreviousSpace
        | Action::NextSpace
        | Action::ShortcutsHelp
        | Action::OpenSettings
        | Action::StartChat
        | Action::CreateRoom => ActionGroup::Navigation,
        Action::PickMessage | Action::SearchMessages | Action::Upload => ActionGroup::Messages,
        Action::ToggleMicrophone
        | Action::ToggleDeafen
        | Action::ToggleCamera
        | Action::ToggleScreenShare
        | Action::ToggleObsShare
        | Action::ToggleShareAudio
        | Action::FollowActiveTab
        | Action::JoinOrLeaveCall
        | Action::DevicePicker => ActionGroup::Calls,
        Action::ToggleRoomList | Action::ToggleWatchChat => ActionGroup::Window,
        Action::VerifyDevice
        | Action::Recovery
        | Action::LockApp
        | Action::SignOut
        | Action::SaveDiagnostics => ActionGroup::Account,
    }
}

/// Keys that only act in one place, listed on the help card beside the chords.
pub const CONTEXT_KEYS: [(ActionGroup, &str, &str); 14] = [
    (
        ActionGroup::Messages,
        "Enter",
        "Send, or a new line if you chose that in Settings",
    ),
    (ActionGroup::Messages, "Ctrl+Enter", "Send"),
    (ActionGroup::Messages, "Shift+Enter", "New line"),
    (
        ActionGroup::Messages,
        "\u{2191}",
        "Edit your last message (empty composer)",
    ),
    (ActionGroup::Messages, "Esc", "Cancel a reply or edit"),
    (
        ActionGroup::Messages,
        "Ctrl+V",
        "Paste a picture (Esc removes it)",
    ),
    (ActionGroup::Messages, "@", "Mention someone"),
    (
        ActionGroup::Messages,
        "\u{2191} / \u{2193}",
        "Go to another message (one picked)",
    ),
    (
        ActionGroup::Messages,
        "R / E / T / A / S / D",
        "Reply, edit, thread, react, select, delete (one picked)",
    ),
    (
        ActionGroup::Navigation,
        "Tab / Shift+Tab",
        "Move between panels",
    ),
    (ActionGroup::Navigation, "Esc", "Close a card"),
    (ActionGroup::Window, "F11", "Full screen while watching"),
    (
        ActionGroup::Window,
        "Ctrl+= / Ctrl+- / Ctrl+0",
        "Zoom a share or picture",
    ),
    (ActionGroup::Window, "Ctrl+C", "Copy the selected text"),
];

/// The shortcuts list's sections in order, each with its lines: the bound chords first, then
/// the keys that only act in one place. Unbound shortcuts are left out.
#[must_use]
pub fn sections(keymap: &Keymap) -> Vec<HelpSection> {
    ActionGroup::ALL
        .iter()
        .map(|&in_group| {
            let chords = Action::ALL
                .iter()
                .filter(|&&action| group(action) == in_group)
                .filter_map(|&action| {
                    keymap.label(action).map(|keys| HelpRow {
                        keys,
                        description: tr(description(action)),
                    })
                });
            let context = CONTEXT_KEYS
                .iter()
                .filter(|(group, _, _)| *group == in_group)
                .map(|&(_, keys, description)| HelpRow {
                    keys: tr(keys).to_owned(),
                    description: tr(description),
                });
            HelpSection {
                group: in_group,
                title: tr(group_title(in_group)),
                rows: chords.chain(context).collect(),
            }
        })
        .filter(|section| !section.rows.is_empty())
        .collect()
}

/// The chords in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    pub style: ModifierStyle,
    /// One entry per [`Action::ALL`], in that order; `None` is unbound.
    bindings: Vec<(Action, Option<KeyChord>)>,
}

impl Keymap {
    /// The default chords, written and matched for `style`.
    #[must_use]
    pub fn with_style(style: ModifierStyle) -> Self {
        Self {
            style,
            bindings: Action::ALL
                .iter()
                .map(|&action| (action, Some(default_chord(action))))
                .collect(),
        }
    }

    /// The chord bound to `action`, if any.
    #[must_use]
    pub fn chord(&self, action: Action) -> Option<KeyChord> {
        self.bindings
            .iter()
            .find_map(|&(bound, chord)| (bound == action).then_some(chord).flatten())
    }

    /// `action`'s chord as the user reads it, or `None` while it is unbound.
    #[must_use]
    pub fn label(&self, action: Action) -> Option<String> {
        self.chord(action).map(|chord| label(chord, self.style))
    }

    /// The action bound to `chord`, if any.
    #[must_use]
    pub fn bound_to(&self, chord: KeyChord) -> Option<Action> {
        self.bindings
            .iter()
            .find_map(|&(action, bound)| (bound == Some(chord)).then_some(action))
    }

    /// Bind `action` to `chord`, or unbind it with `None`. Refused, with no change, when
    /// another action already has the chord.
    ///
    /// # Errors
    ///
    /// [`Conflict`] names the action holding the chord.
    pub fn rebind(&mut self, action: Action, chord: Option<KeyChord>) -> Result<(), Conflict> {
        if let Some(chord) = chord
            && let Some(taken_by) = self.bound_to(chord).filter(|&other| other != action)
        {
            return Err(Conflict { chord, taken_by });
        }
        for (bound, slot) in &mut self.bindings {
            if *bound == action {
                *slot = chord;
            }
        }
        Ok(())
    }

    /// Every pair of actions sharing a chord. Empty for a usable keymap.
    #[must_use]
    pub fn conflicts(&self) -> Vec<(Action, Action)> {
        let mut found = Vec::new();
        for (index, &(first, chord)) in self.bindings.iter().enumerate() {
            let Some(chord) = chord else { continue };
            for &(second, other) in self.bindings.iter().skip(index.saturating_add(1)) {
                if other == Some(chord) {
                    found.push((first, second));
                }
            }
        }
        found
    }

    /// The bound chords, for a frontend to match presses against, and the shortcuts card.
    #[must_use]
    pub fn vm(&self) -> KeymapVm {
        KeymapVm {
            style: self.style,
            bindings: self
                .bindings
                .iter()
                .filter_map(|&(action, chord)| {
                    chord.map(|chord| Binding {
                        action,
                        chord,
                        keys: label(chord, self.style),
                    })
                })
                .collect(),
            help: sections(self).into(),
        }
    }
}

/// The core's one keymap: what every frontend matches key presses with, published on each
/// change, with the shortcuts settings page kept in step.
#[derive(Debug)]
pub struct KeymapShared {
    keymap: Mutex<Keymap>,
    vm: Observable<KeymapVm>,
    settings: Mutex<Arc<SettingsService>>,
}

impl KeymapShared {
    /// The default chords for `style`, shown on `settings`' shortcuts page.
    #[must_use]
    pub fn new(style: ModifierStyle, settings: Arc<SettingsService>) -> Self {
        let keymap = Keymap::with_style(style);
        settings.show(crate::settings::sections::shortcuts::page(&keymap));
        Self {
            vm: Observable::new(keymap.vm(), crate::request_ui_wake),
            keymap: Mutex::new(keymap),
            settings: Mutex::new(settings),
        }
    }

    /// The published keymap.
    #[must_use]
    pub const fn vm(&self) -> &Observable<KeymapVm> {
        &self.vm
    }

    /// Writes the chords for `style`, keeping what they are bound to.
    pub fn use_style(&self, style: ModifierStyle) {
        self.change(|keymap| keymap.style = style);
    }

    /// Shows the shortcuts page on `settings` from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        self.change(|_| {});
    }

    /// See [`photon_api::keymap::KeymapApi::rebind`].
    ///
    /// # Errors
    ///
    /// [`Conflict`] names the action holding the chord.
    pub fn rebind(&self, action: Action, chord: Option<KeyChord>) -> Result<(), Conflict> {
        let mut refused = Ok(());
        self.change(|keymap| refused = keymap.rebind(action, chord));
        refused
    }

    fn change(&self, edit: impl FnOnce(&mut Keymap)) {
        let mut keymap = self.keymap.lock().unwrap_or_else(PoisonError::into_inner);
        let before = keymap.clone();
        edit(&mut keymap);
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        settings.show(crate::settings::sections::shortcuts::page(&keymap));
        if *keymap != before {
            self.vm.publish(keymap.vm());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_actions_share_a_default_chord() {
        for style in [ModifierStyle::Pc, ModifierStyle::Mac] {
            assert_eq!(Keymap::with_style(style).conflicts(), vec![]);
        }
    }

    #[test]
    fn every_action_has_a_binding() {
        let keymap = Keymap::with_style(ModifierStyle::Pc);
        for action in Action::ALL {
            assert!(keymap.chord(action).is_some(), "{action:?}");
        }
    }

    #[test]
    fn labels_read_the_way_each_platform_writes_them() {
        let mute = KeyChord::ctrl_shift(Key::M);
        assert_eq!(label(mute, ModifierStyle::Pc), "Ctrl+Shift+M");
        assert_eq!(label(mute, ModifierStyle::Mac), "\u{21e7}\u{2318}M");
        let unread = KeyChord::alt(Key::ArrowDown).with_shift();
        assert_eq!(label(unread, ModifierStyle::Pc), "Alt+Shift+\u{2193}");
        assert_eq!(
            label(unread, ModifierStyle::Mac),
            "\u{2325}\u{21e7}\u{2193}"
        );
        assert_eq!(
            label(KeyChord::ctrl(Key::Slash), ModifierStyle::Pc),
            "Ctrl+/"
        );
        assert_eq!(label(KeyChord::key(Key::F11), ModifierStyle::Pc), "F11");
        assert_eq!(
            label(KeyChord::ctrl(Key::Digit0), ModifierStyle::Pc),
            "Ctrl+0"
        );
    }

    /// The name of every key, as the app wrote it before the table moved here.
    #[test]
    fn every_key_name_is_pinned() {
        let letters = &Key::ALL[..26];
        for (&key, name) in letters.iter().zip('A'..='Z') {
            assert_eq!(key_name(key), name.to_string(), "{key:?}");
        }
        let digits = &Key::ALL[26..36];
        for (&key, name) in digits.iter().zip('0'..='9') {
            assert_eq!(key_name(key), name.to_string(), "{key:?}");
        }
        let named = [
            (Key::ArrowUp, "\u{2191}"),
            (Key::ArrowDown, "\u{2193}"),
            (Key::ArrowLeft, "\u{2190}"),
            (Key::ArrowRight, "\u{2192}"),
            (Key::Slash, "/"),
            (Key::Period, "."),
            (Key::Comma, ","),
            (Key::Equal, "="),
            (Key::Minus, "-"),
            (Key::Escape, "Esc"),
            (Key::Enter, "Enter"),
            (Key::Space, "Space"),
            (Key::Tab, "Tab"),
            (Key::F11, "F11"),
        ];
        assert_eq!(&Key::ALL[36..], named.map(|(key, _)| key).as_slice());
        for (key, name) in named {
            assert_eq!(key_name(key), name, "{key:?}");
        }
    }

    #[test]
    fn the_defaults_follow_the_common_chat_app_keys() {
        let keymap = Keymap::with_style(ModifierStyle::Pc);
        let label = |action| keymap.label(action).unwrap_or_default();
        assert_eq!(label(Action::QuickSwitcher), "Ctrl+K");
        assert_eq!(label(Action::PreviousRoom), "Alt+\u{2191}");
        assert_eq!(label(Action::NextRoom), "Alt+\u{2193}");
        assert_eq!(label(Action::PreviousUnreadRoom), "Alt+Shift+\u{2191}");
        assert_eq!(label(Action::NextUnreadRoom), "Alt+Shift+\u{2193}");
        assert_eq!(label(Action::NextMention), "Ctrl+Alt+Shift+\u{2193}");
        assert_eq!(label(Action::RoomBack), "Alt+\u{2190}");
        assert_eq!(label(Action::RoomForward), "Alt+\u{2192}");
        assert_eq!(label(Action::PreviousSpace), "Ctrl+Alt+\u{2191}");
        assert_eq!(label(Action::NextSpace), "Ctrl+Alt+\u{2193}");
        assert_eq!(label(Action::ShortcutsHelp), "Ctrl+/");
        assert_eq!(label(Action::ToggleMicrophone), "Ctrl+Shift+M");
        assert_eq!(label(Action::Upload), "Ctrl+Shift+U");
    }

    #[test]
    fn the_defaults_leave_the_browsers_own_chords_alone() {
        let keymap = Keymap::with_style(ModifierStyle::Pc);
        for key in [Key::I, Key::J, Key::C, Key::T, Key::W, Key::Q] {
            assert_eq!(keymap.bound_to(KeyChord::ctrl_shift(key)), None, "{key:?}");
        }
        for key in [Key::N, Key::T, Key::W] {
            assert_eq!(keymap.bound_to(KeyChord::ctrl(key)), None, "{key:?}");
        }
    }

    #[test]
    fn rebinding_refuses_a_chord_already_taken() {
        let mut keymap = Keymap::with_style(ModifierStyle::Pc);
        let taken = KeyChord::ctrl(Key::K);
        assert_eq!(
            keymap.rebind(Action::SignOut, Some(taken)),
            Err(Conflict {
                chord: taken,
                taken_by: Action::QuickSwitcher
            })
        );
        assert_eq!(
            keymap.chord(Action::SignOut),
            Some(default_chord(Action::SignOut))
        );
        let free = KeyChord::ctrl(Key::L);
        assert_eq!(keymap.rebind(Action::SignOut, Some(free)), Ok(()));
        assert_eq!(keymap.bound_to(free), Some(Action::SignOut));
        // Binding an action to the chord it already has is fine.
        assert_eq!(keymap.rebind(Action::SignOut, Some(free)), Ok(()));
        assert_eq!(keymap.rebind(Action::SignOut, None), Ok(()));
        assert_eq!(keymap.label(Action::SignOut), None);
    }

    #[test]
    fn every_action_is_listed_once_and_grouped() {
        let seen: std::collections::HashSet<Action> = Action::ALL.into_iter().collect();
        assert_eq!(seen.len(), Action::ALL.len());
        for action in Action::ALL {
            assert!(ActionGroup::ALL.contains(&group(action)));
            assert_ne!(description(action), "");
        }
        for group in ActionGroup::ALL {
            assert_ne!(group_title(group), "");
        }
    }

    #[test]
    fn the_view_model_holds_every_bound_chord_and_leaves_out_unbound_ones() {
        let mut keymap = Keymap::with_style(ModifierStyle::Mac);
        assert_eq!(keymap.vm().bindings.len(), Action::ALL.len());
        assert_eq!(keymap.rebind(Action::SignOut, None), Ok(()));
        let vm = keymap.vm();
        assert_eq!(vm.style, ModifierStyle::Mac);
        assert_eq!(vm.bindings.len(), Action::ALL.len() - 1);
        assert!(
            vm.bindings
                .iter()
                .all(|binding| binding.action != Action::SignOut)
        );
        assert!(vm.bindings.contains(&Binding {
            action: Action::QuickSwitcher,
            chord: default_chord(Action::QuickSwitcher),
            keys: "\u{2318}K".to_owned(),
        }));
    }
    #[test]
    fn two_actions_on_one_chord_are_reported_as_a_conflict() {
        let mut keymap = Keymap::with_style(ModifierStyle::Pc);
        let chord = keymap.chord(Action::QuickSwitcher);
        keymap.bindings.push((Action::NextRoom, chord));
        assert_eq!(
            keymap.conflicts(),
            vec![(Action::QuickSwitcher, Action::NextRoom)]
        );
    }
}
