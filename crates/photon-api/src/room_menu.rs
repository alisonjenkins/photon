//! What the user does to a room from the list: favourite or low priority, and marking it read
//! or unread (spec 015 US8 and US16, parity row R5).
//!
//! [`RoomMenuApi::open_room_menu`] opens one room's menu; every other call acts on the room it
//! is open for. A request that goes through closes the menu, and one that fails says so on it.

use crate::RoomId;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};

/// Where the user keeps a room in the list. Their other clients share it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RoomTag {
    /// Among the rest, by when something was last said.
    #[default]
    None,
    /// Above the other rooms.
    Favourite,
    /// Below the other rooms.
    LowPriority,
}

/// The open room menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomMenuVm {
    pub room: RoomId,
    /// Where the room is kept now.
    pub tag: RoomTag,
    /// Something in the room is unread, or the user marked it so: offer to mark it read, and
    /// otherwise unread.
    pub unread: bool,
    /// The homeserver is being asked.
    pub busy: bool,
    /// Why the last request did not go through.
    pub failure: Option<RoomsFailure>,
}

/// What the core offers for a room in the list.
pub trait RoomMenuApi: Sized {
    /// The open menu; `None` while none is open.
    fn room_menu(&self) -> &Observable<Option<RoomMenuVm>>;

    /// Open the menu of `room`, replacing another. Does nothing for a room the user is not in:
    /// an invite is answered on its card.
    fn open_room_menu(&self, room: &RoomId);

    /// Close the menu. A request still running goes on.
    fn close_room_menu(&self);

    /// Keep the menu's room under `tag`. `None` when no menu is open or a request is running.
    fn tag_room(&self, session: &Session<SignedIn>, tag: RoomTag) -> Option<BoxFuture<()>>;

    /// Mark the menu's room read to its end, without opening it. `None` as for
    /// [`Self::tag_room`].
    fn mark_room_read(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Mark the menu's room unread, as a reminder. It reads as unread until it is next marked
    /// read or something new in it is read. `None` as for [`Self::tag_room`].
    fn mark_room_unread(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}
