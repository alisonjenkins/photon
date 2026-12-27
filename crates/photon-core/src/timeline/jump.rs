//! Showing the room around an older message, and going back to its newest ones.
//!
//! The client has one open timeline: the live one, or one around an event. Asking for the other
//! kind leaves the rows as they are until its first `Reset` arrives, which
//! [`take_over`] swaps in whole, so the user never looks at an empty room on the way.

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::jump::Jump;
use photon_api::jump::JumpFailed;
use photon_api::jump::Past;
use photon_client::EventRef;
use photon_client::ItemBody;
use photon_client::TimelineItem;

use super::Receipt;
use super::Showing;
use super::State;
use super::TimelineShared;
use crate::client_port::ClientPortError;
use crate::client_port::MessagesPort;
use crate::client_port::OpenedAt;
use crate::client_port::TypingPort;

/// The timeline asked for in place of the one shown.
#[derive(Debug)]
pub(super) struct Next {
    /// The event it is around; `None` for the live one.
    pub(super) around: Option<String>,
}

/// A ticket for a timeline asked for. A later request, or showing a room, makes it stale.
#[derive(Debug, Clone)]
pub struct Asked {
    pub room: String,
    ticket: u64,
    /// The user goes back to where they left the room.
    resumed: bool,
}

/// Whether a `Reset` of the timeline around `around` is the first of the one asked for.
pub(super) fn takes_over(state: &State, around: Option<&String>) -> bool {
    state
        .next
        .as_ref()
        .is_some_and(|next| next.around.as_ref() == around)
}

/// Make the timeline asked for the one shown: what is known about the old one's edges goes,
/// and so do its requests that still run.
pub(super) fn take_over(state: &mut State) {
    let Some(Next { around }) = state.next.take() else {
        return;
    };
    state.generation = state.generation.saturating_add(1);
    state.around = around;
    state.past = Past::default();
    state.loading_older = false;
    state.older_failed = false;
    state.empty_pages = 0;
    state.at_start = false;
    state.receipt = Receipt {
        marked: state.receipt.marked.take(),
        ..Receipt::default()
    };
}

/// Whether `event`, as the homeserver knows it, is among `items`.
#[must_use]
pub fn has_event(items: &[TimelineItem], event: &EventId) -> bool {
    items.iter().any(|item| {
        matches!(&item.body, ItemBody::Event(item)
            if matches!(&item.event_ref, EventRef::Remote { event_id } if event_id == event.as_str()))
    })
}

/// How many replies back a user can go.
const MOST_REPLIES: usize = 50;

fn jump_to(state: &mut State, event: EventId, thread: Option<EventId>, resumed: bool) {
    state.asked = state.asked.saturating_add(1);
    state.jump = Some(Jump {
        event,
        thread,
        seq: state.asked,
        resumed,
    });
}

/// What [`TimelineShared::begin_jump`] decided.
#[derive(Debug)]
pub enum Jumping {
    /// The message is loaded, and the view-model points at it.
    Loaded,
    /// The room's timeline is on screen; the client must open one around the message.
    Find(Asked),
    /// The room is not on screen yet, or its timeline is not.
    OtherRoom,
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the view-model is published under the lock, so a stale snapshot never overwrites a newer one"
)]
impl TimelineShared {
    /// Start going to `event` of `room`, from wherever the user is; `resumed` when that is where
    /// they left the room.
    pub fn begin_jump(&self, room: &RoomId, event: &EventId, resumed: bool) -> Jumping {
        let mut state = self.lock();
        // A room the user is back in has just opened, so it needs no rows yet.
        if state.room.as_deref() != Some(room.as_str()) || !(state.synced || resumed) {
            return Jumping::OtherRoom;
        }
        // With another timeline on its way, the rows shown now are about to go.
        if state.next.is_none() && has_event(&state.items, event) {
            jump_to(&mut state, event.clone(), None, resumed);
            self.publish_around(&mut state);
            return Jumping::Loaded;
        }
        let asked = self.ask(&mut state, room.to_string(), Some(event.to_string()));
        Jumping::Find(Asked { resumed, ..asked })
    }

    /// The user goes from `reply` of `room` to what it answers.
    pub fn leave_reply(&self, room: &RoomId, reply: &EventId) {
        let mut state = self.lock();
        if state.room.as_deref() != Some(room.as_str()) || state.replies.last() == Some(reply) {
            return;
        }
        if state.replies.len() >= MOST_REPLIES {
            state.replies.remove(0);
        }
        state.replies.push(reply.clone());
        self.publish_around(&mut state);
    }

    /// The reply the user left last, and its room. It is no longer one to go back to.
    pub fn take_reply(&self) -> Option<(RoomId, EventId)> {
        let mut state = self.lock();
        let room = RoomId::new(state.room.as_deref()?);
        let reply = state.replies.pop()?;
        self.publish_around(&mut state);
        Some((room, reply))
    }

    /// What `reply` answers was not found, so the user is still there.
    pub fn stayed_at(&self, reply: &EventId) {
        let mut state = self.lock();
        if state.replies.pop_if(|last| last == reply).is_some() {
            self.publish_around(&mut state);
        }
    }

    /// The user went somewhere else.
    pub fn forget_replies(&self) {
        let mut state = self.lock();
        if !state.replies.is_empty() {
            state.replies.clear();
            self.publish_around(&mut state);
        }
    }

    /// Start going to `event` of the room shown last, whose timeline is not on screen.
    pub fn begin_find(&self, event: &EventId) -> Option<Asked> {
        let mut state = self.lock();
        let room = state.room.clone()?;
        Some(self.ask(&mut state, room, Some(event.to_string())))
    }

    /// Point at `event`, which the open thread that starts at `root` shows.
    pub fn jump_in_thread(&self, event: &EventId, root: EventId) {
        let mut state = self.lock();
        jump_to(&mut state, event.clone(), Some(root), false);
        self.publish_around(&mut state);
    }

    fn ask(&self, state: &mut State, room: String, around: Option<String>) -> Asked {
        state.asked = state.asked.saturating_add(1);
        state.next = Some(Next { around });
        self.publish_around(state);
        Asked {
            room,
            ticket: state.asked,
            resumed: false,
        }
    }

    /// The client opened the timeline around `event`, or not. The rows it has are applied
    /// first, under the same lock.
    ///
    /// # Errors
    /// [`JumpFailed::Superseded`] when the user went elsewhere meanwhile,
    /// [`JumpFailed::NotFound`] when the client refused.
    pub fn found(
        &self,
        asked: &Asked,
        event: &EventId,
        result: Result<OpenedAt, ClientPortError>,
        port: &(impl MessagesPort + TypingPort),
    ) -> Result<Option<EventId>, JumpFailed> {
        let mut state = self.lock();
        Self::drain(&mut state, port);
        if state.asked != asked.ticket {
            self.publish_around(&mut state);
            return Err(JumpFailed::Superseded);
        }
        let outcome = match result {
            Ok(opened) => {
                let thread = opened.thread_root.map(EventId::new);
                tracing::info!(room_id = %asked.room, in_thread = thread.is_some(), "message found");
                jump_to(&mut state, event.clone(), thread.clone(), asked.resumed);
                Ok(thread)
            }
            Err(error) => {
                state.next = None;
                if matches!(error, ClientPortError::Superseded) {
                    Err(JumpFailed::Superseded)
                } else {
                    tracing::warn!(room_id = %asked.room, %error, cause = ?std::error::Error::source(&error), "message not found");
                    Err(JumpFailed::NotFound)
                }
            }
        };
        self.publish_around(&mut state);
        outcome
    }

    /// Start loading the messages after the newest shown.
    pub fn begin_newer(&self) -> Option<Showing> {
        let mut state = self.lock();
        if state.around.is_none() || state.past.loading || state.next.is_some() || !state.synced {
            return None;
        }
        let showing = Self::showing(&state)?;
        state.past = Past {
            loading: true,
            failed: false,
        };
        self.publish_around(&mut state);
        Some(showing)
    }

    /// Finish loading newer messages, as [`TimelineShared::older_done`] does older ones. `Some`
    /// when the newest of the room is reached: the live timeline is then to be opened.
    pub fn newer_done(
        &self,
        showing: &Showing,
        result: Result<bool, ClientPortError>,
        port: &(impl MessagesPort + TypingPort),
    ) -> Option<Asked> {
        let mut state = self.lock();
        Self::drain(&mut state, port);
        if state.generation != showing.generation || state.next.is_some() {
            self.publish_around(&mut state);
            return None;
        }
        let reached_end = match result {
            Ok(reached_end) => reached_end,
            Err(error) => {
                tracing::warn!(room_id = %showing.room, %error, cause = ?std::error::Error::source(&error), "newer messages not loaded");
                state.past.failed = true;
                false
            }
        };
        if reached_end {
            return Some(self.ask(&mut state, showing.room.clone(), None));
        }
        state.past.loading = false;
        self.publish_around(&mut state);
        None
    }

    /// Start going back to the newest messages.
    pub fn begin_latest(&self) -> Option<Asked> {
        let mut state = self.lock();
        let going_back = state.next.as_ref().map(|next| next.around.is_none());
        // On the way back already, or live with nothing older asked for.
        if going_back == Some(true) || (state.around.is_none() && going_back.is_none()) {
            return None;
        }
        let room = state.room.clone()?;
        state.past = Past {
            loading: true,
            failed: false,
        };
        state.jump = None;
        Some(self.ask(&mut state, room, None))
    }

    /// The client opened the live timeline again, or not.
    pub fn latest_done(
        &self,
        asked: &Asked,
        result: Result<(), ClientPortError>,
        port: &(impl MessagesPort + TypingPort),
    ) {
        let mut state = self.lock();
        Self::drain(&mut state, port);
        if state.asked == asked.ticket
            && let Err(error) = result
        {
            state.next = None;
            state.past.loading = false;
            if !matches!(error, ClientPortError::Superseded) {
                tracing::warn!(room_id = %asked.room, %error, cause = ?std::error::Error::source(&error), "newest messages not opened");
                state.past.failed = true;
            }
        }
        self.publish_around(&mut state);
    }
}
