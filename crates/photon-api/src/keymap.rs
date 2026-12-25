//! Key bindings as actions (step 13).
//!
//! The core owns the table: which [`Action`] has which [`KeyChord`] by default, what each is
//! called, and the rules for rebinding. A frontend only maps its own key events to [`Key`]
//! and asks whether a chord was pressed. The keys are photon-api's own, so the table never
//! names a GUI toolkit's key codes.

use std::sync::Arc;

use crate::Observable;

/// What the core offers for this area: the one keymap every frontend matches key presses
/// with, and the one place it is changed.
pub trait KeymapApi: Sized {
    /// The chords in force and the shortcuts card's lines, published again on every change.
    fn keymap(&self) -> &Observable<KeymapVm>;

    /// Bind `action` to `chord`, or unbind it with `None`. Refused, with no change, when
    /// another action already has the chord.
    ///
    /// # Errors
    ///
    /// [`Conflict`] names the action holding the chord.
    fn rebind(&self, action: Action, chord: Option<KeyChord>) -> Result<(), Conflict>;
}

/// Two actions given the same chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conflict {
    pub chord: KeyChord,
    pub taken_by: Action,
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?} is already bound to {:?}",
            self.chord, self.taken_by
        )
    }
}

impl std::error::Error for Conflict {}

/// Which key a chord's "Ctrl" is, and how chords are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ModifierStyle {
    /// Control, written "Ctrl+Shift+K".
    #[default]
    Pc,
    /// Command, written "⌘⇧K", with Alt shown as Option (⌥).
    Mac,
}

/// A key a chord can use. Only the keys some chord or the help card needs are here; a key
/// arrives with the first binding that uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Slash,
    Period,
    Comma,
    Equal,
    Minus,
    Escape,
    Enter,
    Space,
    Tab,
    F11,
}

impl Key {
    pub const ALL: [Self; 50] = [
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
        Self::H,
        Self::I,
        Self::J,
        Self::K,
        Self::L,
        Self::M,
        Self::N,
        Self::O,
        Self::P,
        Self::Q,
        Self::R,
        Self::S,
        Self::T,
        Self::U,
        Self::V,
        Self::W,
        Self::X,
        Self::Y,
        Self::Z,
        Self::Digit0,
        Self::Digit1,
        Self::Digit2,
        Self::Digit3,
        Self::Digit4,
        Self::Digit5,
        Self::Digit6,
        Self::Digit7,
        Self::Digit8,
        Self::Digit9,
        Self::ArrowUp,
        Self::ArrowDown,
        Self::ArrowLeft,
        Self::ArrowRight,
        Self::Slash,
        Self::Period,
        Self::Comma,
        Self::Equal,
        Self::Minus,
        Self::Escape,
        Self::Enter,
        Self::Space,
        Self::Tab,
        Self::F11,
    ];
}

/// One key with the modifiers that must be held with it, and no others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub key: Key,
    /// Ctrl, or Command on macOS.
    pub primary: bool,
    /// Alt, or Option on macOS.
    pub alt: bool,
    pub shift: bool,
}

impl KeyChord {
    /// The key on its own.
    #[must_use]
    pub const fn key(key: Key) -> Self {
        Self {
            key,
            primary: false,
            alt: false,
            shift: false,
        }
    }

    /// Ctrl and the key.
    #[must_use]
    pub const fn ctrl(key: Key) -> Self {
        Self::key(key).with_ctrl()
    }

    /// Ctrl, Shift and the key.
    #[must_use]
    pub const fn ctrl_shift(key: Key) -> Self {
        Self::key(key).with_ctrl().with_shift()
    }

    /// Alt and the key.
    #[must_use]
    pub const fn alt(key: Key) -> Self {
        Self::key(key).with_alt()
    }

    #[must_use]
    pub const fn with_ctrl(mut self) -> Self {
        self.primary = true;
        self
    }

    #[must_use]
    pub const fn with_alt(mut self) -> Self {
        self.alt = true;
        self
    }

    #[must_use]
    pub const fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }
}

/// What the help card files an action under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActionGroup {
    Navigation,
    Messages,
    Calls,
    Window,
    Account,
}

impl ActionGroup {
    pub const ALL: [Self; 5] = [
        Self::Navigation,
        Self::Messages,
        Self::Calls,
        Self::Window,
        Self::Account,
    ];
}

/// Something the user can do from anywhere in the app with a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    QuickSwitcher,
    PreviousRoom,
    NextRoom,
    PreviousUnreadRoom,
    NextUnreadRoom,
    /// The next room with a mention or an unread direct message, in any space.
    NextMention,
    /// Mark the open room read, wherever it is scrolled to.
    MarkRoomRead,
    /// To the room that was open before.
    RoomBack,
    /// To the room that going back left.
    RoomForward,
    /// The space above on the rail.
    PreviousSpace,
    /// The space below on the rail.
    NextSpace,
    ShortcutsHelp,
    OpenSettings,
    StartChat,
    CreateRoom,
    Upload,
    ToggleMicrophone,
    /// Hears nobody and mutes the microphone, or undoes it.
    ToggleDeafen,
    ToggleCamera,
    ToggleScreenShare,
    /// Shares what OBS streams (spec 012), or stops.
    ToggleObsShare,
    ToggleShareAudio,
    FollowActiveTab,
    /// Joins the open room's call, goes back to the call from another room, or leaves it.
    JoinOrLeaveCall,
    DevicePicker,
    ToggleRoomList,
    /// Shows or folds the chat while a screen is watched.
    ToggleWatchChat,
    VerifyDevice,
    Recovery,
    LockApp,
    SignOut,
    SaveDiagnostics,
    SearchMessages,
    /// Picks the newest message, or the one before it, to act on with single keys.
    PickMessage,
}

impl Action {
    pub const ALL: [Self; 34] = [
        Self::QuickSwitcher,
        Self::PreviousRoom,
        Self::NextRoom,
        Self::PreviousUnreadRoom,
        Self::NextUnreadRoom,
        Self::NextMention,
        Self::MarkRoomRead,
        Self::RoomBack,
        Self::RoomForward,
        Self::PreviousSpace,
        Self::NextSpace,
        Self::ShortcutsHelp,
        Self::OpenSettings,
        Self::StartChat,
        Self::CreateRoom,
        Self::Upload,
        Self::ToggleMicrophone,
        Self::ToggleDeafen,
        Self::ToggleCamera,
        Self::ToggleScreenShare,
        Self::ToggleObsShare,
        Self::ToggleShareAudio,
        Self::FollowActiveTab,
        Self::JoinOrLeaveCall,
        Self::DevicePicker,
        Self::ToggleRoomList,
        Self::ToggleWatchChat,
        Self::VerifyDevice,
        Self::Recovery,
        Self::LockApp,
        Self::SignOut,
        Self::SaveDiagnostics,
        Self::SearchMessages,
        Self::PickMessage,
    ];
}

/// One bound action: its chord, and the chord as the user reads it ("Ctrl+K", "⌘K").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub action: Action,
    pub chord: KeyChord,
    pub keys: String,
}

/// One line of the shortcuts card: the keys, and what they do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpRow {
    pub keys: String,
    pub description: &'static str,
}

/// One section of the shortcuts card, with its title and lines in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpSection {
    pub group: ActionGroup,
    pub title: &'static str,
    pub rows: Arc<[HelpRow]>,
}

/// The chords in force, for a frontend to match key presses against, and the shortcuts card
/// that lists them. An unbound action is left out of both.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeymapVm {
    pub style: ModifierStyle,
    pub bindings: Arc<[Binding]>,
    /// The card's sections in order: the bound chords first, then the keys that only act in
    /// one place. A section with no lines is left out.
    pub help: Arc<[HelpSection]>,
}

impl KeymapVm {
    /// The chord bound to `action`, if any.
    #[must_use]
    pub fn chord(&self, action: Action) -> Option<KeyChord> {
        self.binding(action).map(|binding| binding.chord)
    }

    /// `action`'s chord as the user reads it, or `None` while it is unbound.
    #[must_use]
    pub fn label(&self, action: Action) -> Option<&str> {
        self.binding(action).map(|binding| binding.keys.as_str())
    }

    /// `words`, which say what `action` does, with its chord after them while it has one.
    #[must_use]
    pub fn with_keys(&self, words: &str, action: Action) -> String {
        self.label(action)
            .map_or_else(|| words.to_owned(), |keys| format!("{words} ({keys})"))
    }

    /// The action bound to `chord`, if any.
    #[must_use]
    pub fn bound_to(&self, chord: KeyChord) -> Option<Action> {
        self.bindings
            .iter()
            .find(|binding| binding.chord == chord)
            .map(|binding| binding.action)
    }

    fn binding(&self, action: Action) -> Option<&Binding> {
        self.bindings
            .iter()
            .find(|binding| binding.action == action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm() -> KeymapVm {
        KeymapVm {
            style: ModifierStyle::Pc,
            bindings: [
                Binding {
                    action: Action::QuickSwitcher,
                    chord: KeyChord::ctrl(Key::K),
                    keys: "Ctrl+K".to_owned(),
                },
                Binding {
                    action: Action::OpenSettings,
                    chord: KeyChord::ctrl(Key::Comma),
                    keys: "Ctrl+,".to_owned(),
                },
            ]
            .into(),
            help: Arc::default(),
        }
    }

    #[test]
    fn a_bound_action_has_its_chord_and_label() {
        let vm = vm();
        assert_eq!(
            vm.chord(Action::OpenSettings),
            Some(KeyChord::ctrl(Key::Comma))
        );
        assert_eq!(vm.label(Action::OpenSettings), Some("Ctrl+,"));
        assert_eq!(
            vm.bound_to(KeyChord::ctrl(Key::Comma)),
            Some(Action::OpenSettings)
        );
    }

    #[test]
    fn an_unbound_action_has_neither() {
        let vm = vm();
        assert_eq!(vm.chord(Action::SignOut), None);
        assert_eq!(vm.label(Action::SignOut), None);
        assert_eq!(
            vm.with_keys("Open", Action::OpenSettings),
            "Open (Ctrl+,)"
        );
        assert_eq!(vm.with_keys("Leave", Action::SignOut), "Leave");
        assert_eq!(vm.bound_to(KeyChord::ctrl(Key::P)), None);
    }

    #[test]
    fn a_conflict_names_the_chord_and_its_holder() {
        let conflict = Conflict {
            chord: KeyChord::ctrl(Key::K),
            taken_by: Action::QuickSwitcher,
        };
        assert!(
            conflict
                .to_string()
                .ends_with("is already bound to QuickSwitcher")
        );
    }
}
