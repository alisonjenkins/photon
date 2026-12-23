//! Choosing which messages of a room notify.
//!
//! The choice is a push rule on the homeserver, so every client of the account follows it.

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
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All messages",
            Self::Mentions => "Mentions and keywords",
            Self::Mute => "Mute",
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
    pub const fn default_label(self) -> &'static str {
        match self.usual {
            NotifyMode::All => "Default (all messages)",
            NotifyMode::Mentions => "Default (mentions and keywords)",
            NotifyMode::Mute => "Default (mute)",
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
}
