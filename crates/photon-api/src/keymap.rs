//! Key bindings as actions (step 13).
//!
//! The core owns the table: which [`Action`] has which [`KeyChord`] by default, what each is
//! called, and the rules for rebinding. A frontend only maps its own key events to [`Key`]
//! and asks whether a chord was pressed. The keys are photon-api's own, so the table never
//! names a GUI toolkit's key codes.

use std::sync::Arc;

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait KeymapApi: Sized {}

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
    ShortcutsHelp,
    OpenSettings,
    StartChat,
    CreateRoom,
    Upload,
    ToggleMicrophone,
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
    SignOut,
    SaveDiagnostics,
}

impl Action {
    pub const ALL: [Self; 24] = [
        Self::QuickSwitcher,
        Self::PreviousRoom,
        Self::NextRoom,
        Self::PreviousUnreadRoom,
        Self::NextUnreadRoom,
        Self::ShortcutsHelp,
        Self::OpenSettings,
        Self::StartChat,
        Self::CreateRoom,
        Self::Upload,
        Self::ToggleMicrophone,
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
        Self::SignOut,
        Self::SaveDiagnostics,
    ];
}

/// The chords in force, for a frontend to match key presses against. An unbound action is
/// left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeymapVm {
    pub style: ModifierStyle,
    pub bindings: Arc<[(Action, KeyChord)]>,
}
