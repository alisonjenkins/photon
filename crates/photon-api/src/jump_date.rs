//! Finding where a day starts in a room, to go there with [`JumpApi`](crate::jump::JumpApi).

use photon_text::tr;
use std::fmt;

use crate::ids::EventId;
use crate::ids::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// A day to go to, where this machine is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpDay {
    Yesterday,
    /// Seven days ago.
    LastWeek,
    /// The same day a month ago.
    LastMonth,
    /// When the room began, or as far back as this account may see.
    Beginning,
    /// A day as the user typed it: year, month and day, such as `2026-12-01`.
    Typed(String),
}

/// Why a day was not found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayNotFound {
    /// What was typed is not a day.
    NotADay,
    /// The room has no message this account may see, or the homeserver did not answer.
    NoMessage,
}

impl fmt::Display for DayNotFound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotADay => tr!("Type a day as year, month and day, such as 2026-12-01."),
            Self::NoMessage => tr!("No message could be found there."),
        })
    }
}

impl std::error::Error for DayNotFound {}

/// Finding a day in a room.
pub trait JumpDateApi: Sized {
    /// The first message of `room` on `day` or after it; when there is none, the last before it.
    fn find_day(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
        day: &JumpDay,
    ) -> BoxFuture<Result<EventId, DayNotFound>>;
}
