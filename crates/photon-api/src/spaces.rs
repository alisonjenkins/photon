//! Making spaces, which group rooms.

use crate::RoomId;
use crate::rooms::NewRoom;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};

/// Making a space, for the account that will run it.
pub trait SpacesApi: Sized {
    /// Create `space`, whose privacy says who can join it. A space holds no messages, so it is
    /// never encrypted. [`RoomsVm::create`](crate::rooms::RoomsVm::create) shows how it goes,
    /// one room or space at a time. The rail turns to the space once the list has it, unless
    /// the user picks another entry first.
    fn create_space(
        &self,
        session: &Session<SignedIn>,
        space: NewRoom,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>>;
}
