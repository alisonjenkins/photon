//! Links in messages (spec 017 T017): where each link sits in a message's text, where a press
//! on one goes, and permalinks to a message for others to open.
//!
//! The core finds the links when it formats a row ([`crate::timeline::TimelineRow::links`]),
//! so every GUI underlines the same text. Only `http`, `https`, `mailto` and `matrix` links
//! are ever found or opened; anything else stays plain text.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::media::Picture;
use crate::session::BoxFuture;
use crate::{EventId, RoomId, UserId};

/// What the address of a bot's command starts with. No message can link to such an address; the
/// core makes them where a bot names a command.
pub const COMMAND_SCHEME: &str = "command:";

/// A link in a message's text: the bytes `start..end` of the body, and the address a press
/// opens (a bare `www.` host gets `https://` in front).
#[derive(Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub start: usize,
    pub end: usize,
    pub href: Arc<str>,
    /// What to show in place of the address, such as `#General` for a link to that room.
    pub name: Option<Arc<str>>,
}

// The address can say what the message is about, so it stays out of logs.
impl fmt::Debug for LinkSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkSpan")
            .field("start", &self.start)
            .field("end", &self.end)
            .finish_non_exhaustive()
    }
}

/// Where a press on a link goes.
#[derive(Clone, PartialEq, Eq)]
pub enum LinkGo {
    /// A room this account is in, and the message in it the link names, if it names one:
    /// open the room there and bring the message into view.
    Room {
        room: RoomId,
        event: Option<EventId>,
    },
    /// The call of a room this account is in: open the room, and offer to join if the call is
    /// still going on. Never join at once, as anybody can write a link.
    Call(RoomId),
    /// A room this account is not in: look it up ([`crate::join::JoinApi::look_up_room`]) by
    /// this address, the link itself.
    Join(Arc<str>),
    /// A person: show their profile card.
    Person(UserId),
    /// A bot's command: write it in the composer, for the user to finish and send.
    Write(Arc<str>),
    /// Anything else safe, for the system browser or mail app.
    Outside(Arc<str>),
}

impl fmt::Debug for LinkGo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Room { room, event } => f
                .debug_struct("Room")
                .field("room", room)
                .field("event", event)
                .finish(),
            Self::Call(room) => f.debug_tuple(tr!("Call")).field(room).finish(),
            Self::Join(_) => f.write_str(tr!("Join")),
            Self::Person(_) => f.write_str("Person"),
            Self::Write(_) => f.write_str("Write"),
            Self::Outside(_) => f.write_str("Outside"),
        }
    }
}

/// Why no permalink was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermalinkFailed {
    /// The client could not work out the servers to route the link through.
    Unreachable,
}

impl fmt::Display for PermalinkFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable => f.write_str("the room's servers could not be read"),
        }
    }
}

impl std::error::Error for PermalinkFailed {}

/// Opening and sharing links.
pub trait LinksApi: Sized {
    /// Where a press on `href` goes; `None` for a link Photon never opens, such as a
    /// `javascript:` one.
    fn classify_link(&self, href: &str) -> Option<LinkGo>;

    /// A `matrix.to` permalink to `event` in `room`, for others to open the message in any
    /// Matrix client, routed through servers in the room. The GUI puts it on the clipboard.
    fn copy_permalink(
        &self,
        room: &RoomId,
        event: &EventId,
    ) -> BoxFuture<Result<Arc<str>, PermalinkFailed>>;

    /// A `matrix.to` permalink to `room`, by its address when it has one, for others to open or
    /// join the room in any Matrix client. The GUI puts it on the clipboard.
    fn copy_room_link(&self, room: &RoomId) -> BoxFuture<Result<Arc<str>, PermalinkFailed>>;

    /// The link of [`Self::copy_room_link`] as a QR code, for a phone to scan: one pixel for
    /// each square, inside a white border.
    fn room_link_code(&self, room: &RoomId) -> BoxFuture<Result<Picture, PermalinkFailed>>;

    /// A link to the call in `room` ([`LinkGo::Call`]). Other Matrix clients take it for a link
    /// to the room. The GUI puts it on the clipboard.
    fn copy_call_link(&self, room: &RoomId) -> BoxFuture<Result<Arc<str>, PermalinkFailed>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_addresses_stay_out_of_logs() {
        let span = LinkSpan {
            start: 3,
            end: 20,
            href: Arc::from("https://example.org/secret"),
            name: None,
        };
        let outside = LinkGo::Outside(Arc::from("https://example.org/secret"));
        let room = LinkGo::Room {
            room: RoomId::new("!a:example.org"),
            event: Some(EventId::new("$e")),
        };

        assert!(!format!("{span:?}").contains("secret"));
        assert!(format!("{span:?}").contains("start: 3"));
        let join = LinkGo::Join(Arc::from("https://matrix.to/#/#secret:b.org"));
        assert_eq!(format!("{outside:?}"), "Outside");
        assert_eq!(format!("{join:?}"), "Join");
        let person = LinkGo::Person(UserId::new("@secret:b.org"));
        assert_eq!(format!("{person:?}"), "Person");
        assert!(format!("{room:?}").contains("$e"));
    }

    #[test]
    fn a_failed_permalink_says_why() {
        assert!(PermalinkFailed::Unreachable.to_string().contains("servers"));
    }
}
