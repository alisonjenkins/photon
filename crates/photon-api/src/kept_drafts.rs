//! Drafts kept between launches, and the rooms that hold one.
//!
//! The core keeps the text of every room's and thread's draft, the names picked into it and the
//! message it answers in the client's own encrypted store, so they go with the session when the
//! user signs out. An attachment is not kept: only text comes back.

use std::collections::BTreeSet;

use crate::RoomId;
use crate::observable::Observable;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// The rooms with something written and not sent, in the room itself or in one of its threads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftedRooms(BTreeSet<String>);

impl DraftedRooms {
    /// Whether `room` holds a draft.
    #[must_use]
    pub fn contains(&self, room: &RoomId) -> bool {
        self.0.contains(room.as_str())
    }
}

impl FromIterator<RoomId> for DraftedRooms {
    fn from_iter<T: IntoIterator<Item = RoomId>>(rooms: T) -> Self {
        Self(rooms.into_iter().map(|room| room.to_string()).collect())
    }
}

/// What the core offers for drafts kept between launches.
pub trait KeptDraftsApi: Sized {
    /// The rooms that hold a draft.
    fn drafted_rooms(&self) -> &Observable<DraftedRooms>;

    /// Keep the drafts as they are now. `None` when they are kept already, or before
    /// [`Self::read_kept_drafts`] has ended. Cheap enough to call a moment after each change
    /// and once more before the app ends; a write that fails is made again by the next call.
    fn keep_drafts(&self, s: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Bring back the drafts kept before, once per session, as it starts. A draft the user
    /// has begun since stays as it is.
    fn read_kept_drafts(&self, s: &Session<SignedIn>) -> BoxFuture<()>;
}
