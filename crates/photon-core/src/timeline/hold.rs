//! Keeping the open room unread once the user marked it so from one of its messages.
//!
//! The room on screen is otherwise marked read as soon as something newer shows, which would
//! take the mark away the moment it was set.

use photon_api::EventId;
use photon_api::RoomId;

use super::Showing;
use super::TimelineShared;
use super::jump::has_event;
use crate::unread::Anchor;

/// A mark the homeserver is being asked for.
#[derive(Debug)]
pub struct Marking {
    pub showing: Showing,
    /// The room was held unread already, by a mark before this one.
    was_held: bool,
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the view-model is published under the lock, so a stale snapshot never overwrites a newer one"
)]
impl TimelineShared {
    /// Hold the open room unread from now on, while the homeserver is asked to mark it so from
    /// `event`. `None` when `event` is not among the messages shown.
    pub fn begin_unread_from(&self, event: &EventId) -> Option<Marking> {
        let mut state = self.lock();
        if !has_event(&state.items, event) {
            return None;
        }
        let showing = Self::showing(&state)?;
        let was_held = std::mem::replace(&mut state.held_unread, true);
        Some(Marking { showing, was_held })
    }

    /// The homeserver took the mark, and the "New messages" line goes above `from`; or it did
    /// not, and the room is as it was.
    pub fn end_unread_from(&self, marking: &Marking, from: Option<&EventId>) {
        let mut state = self.lock();
        // Going to an older message and back keeps the room, and the mark, but not the showing.
        if state.room.as_deref() != Some(marking.showing.room.as_str()) {
            return;
        }
        match from {
            Some(event) => state.anchor = Anchor::From(event.to_string()),
            None => state.held_unread = marking.was_held,
        }
        self.publish(&mut state);
    }

    /// `room` was marked read by hand: it is not held unread any more.
    pub fn let_read(&self, room: &RoomId) {
        let mut state = self.lock();
        if state.room.as_deref() == Some(room.as_str()) {
            state.held_unread = false;
        }
    }
}
