//! Closing the open room, so nothing new in it is marked read (B91).

use crate::RoomId;
use crate::session::{Session, SignedIn};

/// What the core offers for closing the open room.
pub trait CloseRoomApi: Sized {
    /// Show no room, and return the one that was open. Its messages count as unread from now
    /// on, its draft is kept, and a call in it goes on.
    fn close_room(&self, session: &Session<SignedIn>) -> Option<RoomId>;
}
