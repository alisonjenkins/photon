//! Going to one message: from a reply's quote, a permalink or a search hit.
//!
//! [`JumpApi::show_message`] brings any message of a joined room on screen. A message that is
//! loaded already is only pointed at; an older one opens the room's timeline around it, and the
//! timeline is then in the past ([`TimelineVm::past`]): it gets no new messages until
//! [`JumpApi::show_latest`] goes back, or [`JumpApi::load_newer`] reaches the newest message.
//!
//! [`TimelineVm::past`]: crate::timeline::TimelineVm::past

use photon_text::tr;
use std::fmt;

use crate::ids::EventId;
use crate::ids::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::NotificationKind;

/// The message to bring into view and light up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub event: EventId,
    /// The root of the thread the message is in, which opens with it. The room's timeline shows
    /// the root, the thread the message.
    pub thread: Option<EventId>,
    /// Grows with each jump, so going to the same message twice scrolls to it twice.
    pub seq: u64,
    /// The user is back where they left the room: the message goes to the top of the view, and
    /// is not lit up.
    pub resumed: bool,
}

impl Jump {
    /// The row of the room's timeline to bring into view: the message, or its thread's root.
    #[must_use]
    pub fn in_room(&self) -> &EventId {
        self.thread.as_ref().unwrap_or(&self.event)
    }
}

/// The timeline shows the room around an older message, and stops short of the newest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Past {
    /// Newer messages, or the newest ones, are being loaded.
    pub loading: bool,
    /// They could not be; asking again tries again.
    pub failed: bool,
}

/// Why a message is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpFailed {
    /// The homeserver has no such message for this account, or did not answer.
    NotFound,
    /// The user went somewhere else first. Nothing to tell them.
    Superseded,
}

impl fmt::Display for JumpFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str(tr!("That message could not be loaded.")),
            Self::Superseded => f.write_str(tr!("Something else was opened first.")),
        }
    }
}

impl std::error::Error for JumpFailed {}

/// Going to a message, and back to the newest ones.
pub trait JumpApi: Sized {
    /// Show `event` of `room`, opening the room if another is open. The room stays as it is, or
    /// opens at its newest message, when `event` cannot be loaded.
    fn show_message(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        event: &EventId,
    ) -> BoxFuture<Result<(), JumpFailed>>;

    /// As [`Self::show_message`] with the message `answered` of the open room, which the message
    /// `reply` answers and the user went to from there. [`Self::back_to_reply`] goes back.
    fn show_answered(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        reply: &EventId,
        answered: &EventId,
    ) -> BoxFuture<Result<(), JumpFailed>>;

    /// Go back to the reply the user came from last. After several replies, one step at a time.
    /// `None` when there is none: [`TimelineVm::back`] says so. Going anywhere else forgets them.
    ///
    /// [`TimelineVm::back`]: crate::timeline::TimelineVm::back
    fn back_to_reply(
        &self,
        session: &Session<SignedIn>,
    ) -> Option<BoxFuture<Result<(), JumpFailed>>>;

    /// The message that a notification of `kind` in `room` was about: the newest mention, or the
    /// newest message that notified. `None` when it was not about a message, or is not known.
    fn notified_message(&self, room: &RoomId, kind: NotificationKind) -> Option<EventId>;

    /// The user leaves `room` with `event` the first message in view, or at its newest messages.
    fn leave_at(&self, room: &RoomId, event: Option<&EventId>);

    /// Go to where the user left `room`, which is open again. `None` when they left it at its
    /// newest messages.
    fn back_to_place(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
    ) -> Option<BoxFuture<Result<(), JumpFailed>>>;

    /// Load the messages after the newest one shown. Reaching the newest of the room makes the
    /// timeline live again. `None` while the timeline is live or already loading.
    fn load_newer(&self) -> Option<BoxFuture<()>>;

    /// Go back to the room's newest messages. `None` while the timeline is live or already
    /// going back.
    fn show_latest(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_in_a_thread_is_shown_in_the_room_by_its_root() {
        let mut jump = Jump {
            event: EventId::new("$reply"),
            thread: None,
            seq: 1,
            resumed: false,
        };
        assert_eq!(jump.in_room().as_str(), "$reply");
        jump.thread = Some(EventId::new("$root"));
        assert_eq!(jump.in_room().as_str(), "$root");
    }

    #[test]
    fn each_failure_says_something_of_its_own() {
        assert!(JumpFailed::NotFound.to_string().contains("could not be loaded"));
        assert!(JumpFailed::Superseded.to_string().contains("opened first"));
    }
}
