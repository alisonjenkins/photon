//! Marking the open room unread from a message of the user's choice, to come back to it there
//! (spec 021 row R5).

use crate::EventId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// Marking the open room unread from one of its messages.
pub trait UnreadFromApi: Sized {
    /// Mark the open room unread from `event` on. The room then reads as unread in the list,
    /// and the "New messages" line goes above `event`, now and when the room is next opened.
    /// Having the room on screen does not mark it read again until it is opened anew.
    ///
    /// Resolves `false` when the homeserver did not take it, and nothing changes. `None` when
    /// `event` is not among the messages on screen.
    fn mark_unread_from(
        &self,
        session: &Session<SignedIn>,
        event: &EventId,
    ) -> Option<BoxFuture<bool>>;
}
