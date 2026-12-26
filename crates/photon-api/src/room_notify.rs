//! Choosing which messages of a room notify.
//!
//! The choice is a push rule on the homeserver, so every client of the account follows it.

use photon_text::tr;

use crate::RoomId;
use crate::session::{BoxFuture, Session, SignedIn};

/// Which messages notify.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotifyMode {
    All,
    /// Mentions of the user, `@room`, and the account's keywords.
    Mentions,
    Mute,
}

impl NotifyMode {
    /// Every mode, from the most notifications to none.
    pub const ALL: [Self; 3] = [Self::All, Self::Mentions, Self::Mute];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::All => tr!("All messages"),
            Self::Mentions => tr!("Mentions and keywords"),
            Self::Mute => tr!("Mute"),
        }
    }
}

/// How a room notifies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomNotify {
    /// The choice made for this room; `None` when it follows the account's default.
    pub chosen: Option<NotifyMode>,
    /// The account's default for a room like this one.
    pub usual: NotifyMode,
}

impl RoomNotify {
    /// What the room does now.
    #[must_use]
    pub fn mode(self) -> NotifyMode {
        self.chosen.unwrap_or(self.usual)
    }

    /// The words for following the default, naming what that is.
    #[must_use]
    pub fn default_label(self) -> &'static str {
        match self.usual {
            NotifyMode::All => tr!("Default (all messages)"),
            NotifyMode::Mentions => tr!("Default (mentions and keywords)"),
            NotifyMode::Mute => tr!("Default (mute)"),
        }
    }
}

/// When a room's notifications make a sound on this device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AlertSound {
    /// The usual.
    #[default]
    Mentions,
    /// Every message that notifies.
    All,
    Never,
}

impl AlertSound {
    /// Every choice, from the most sounds to none.
    pub const ALL: [Self; 3] = [Self::All, Self::Mentions, Self::Never];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::All => tr!("Every notification"),
            Self::Mentions => tr!("Mentions"),
            Self::Never => tr!("Never"),
        }
    }
}

/// How this device tells about a room's messages that notify. Other devices have their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RoomAlerts {
    /// They pop up on the desktop, where pop-ups are on at all.
    pub pop_ups: bool,
    pub sound: AlertSound,
}

impl Default for RoomAlerts {
    fn default() -> Self {
        Self {
            pop_ups: true,
            sound: AlertSound::default(),
        }
    }
}

/// Changing how rooms notify.
pub trait RoomNotifyApi: Sized {
    /// Make `room` notify as `choice`, or as the account's default for `None`. The open room
    /// panel ([`crate::room_info::RoomInfoApi`]) shows the choice at once, and takes it back
    /// if the homeserver refuses.
    ///
    /// The GUI runs the future, which resolves `true` once the homeserver took the choice.
    /// `None` when the panel is still saving one for this room.
    fn set_room_notify(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        choice: Option<NotifyMode>,
    ) -> Option<BoxFuture<bool>>;

    /// Tell about `room`'s messages as `alerts` on this device, from now on.
    fn set_room_alerts(&self, room: &RoomId, alerts: RoomAlerts);
}
