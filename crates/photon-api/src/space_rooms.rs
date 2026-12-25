//! The rooms a space holds, for the account that runs it: adding, removing and ordering them.
//!
//! Browsing the rooms of a space to join one is [`crate::explore::ExploreApi`].

use std::sync::Arc;

use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, RoomId};

/// A room or space, in a space or to put in one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceRoom {
    pub room: RoomId,
    /// Its name, else its id.
    pub name: Arc<str>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
}

/// The rooms of the space whose settings are open.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent fact about the space or the list, not a state"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceRoomsVm {
    pub space: RoomId,
    /// In the space's order.
    pub rooms: Arc<[SpaceRoom]>,
    /// This account may change them.
    pub may_change: bool,
    pub loading: bool,
    /// They could not be read.
    pub failed: bool,
    /// A change is being saved; it takes one at a time.
    pub saving: bool,
    /// The last change was not saved.
    pub save_failed: bool,
}

/// A change to the rooms of a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceChange {
    /// Put this room last.
    Add(RoomId),
    /// Take this room out. The room itself stays as it is.
    Remove(RoomId),
    /// Move this room before the one above it.
    Up(RoomId),
    /// Move this room after the one below it.
    Down(RoomId),
}

/// What the core offers for the rooms of a space.
pub trait SpaceRoomsApi: Sized {
    /// The open list; `None` while it is closed.
    fn space_rooms(&self) -> &Observable<Option<SpaceRoomsVm>>;

    /// Open the list of `space`'s rooms, replacing an open one. The GUI runs the future, which
    /// fills it. `None` when `space` is not one this account is in.
    fn open_space_rooms(
        &self,
        session: &Session<SignedIn>,
        space: RoomId,
    ) -> Option<BoxFuture<()>>;

    /// The rooms and spaces this account is in that the open space does not hold and whose name
    /// has every word of `query` in it, in the room list's order. Direct chats are left out.
    fn rooms_to_add(&self, query: &str) -> Vec<SpaceRoom>;

    /// Make `change` to the open list. The GUI runs the future; the list then shows how it went.
    /// `None` when there is nothing to change or it may not be, or another change is going.
    fn change_space(
        &self,
        session: &Session<SignedIn>,
        change: SpaceChange,
    ) -> Option<BoxFuture<()>>;

    /// Close the list.
    fn close_space_rooms(&self);
}
