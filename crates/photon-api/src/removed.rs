//! Rooms someone else removed the user from (B99). Such a room leaves the list, so without a
//! word it would just be gone.

use std::fmt;
use std::sync::Arc;

use crate::RoomId;
use crate::observable::Observable;

/// One room the user was removed from.
#[derive(Clone, PartialEq, Eq)]
pub struct RemovedVm {
    pub room: RoomId,
    /// Who did what, such as "Ana removed you from Games".
    pub line: Arc<str>,
    /// What they gave as the reason.
    pub reason: Option<Arc<str>>,
}

// Names and reasons are what people wrote, and stay out of logs.
impl fmt::Debug for RemovedVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemovedVm")
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}

/// What the core offers for them.
pub trait RemovedApi: Sized {
    /// The rooms, the newest first. Each stays until it is dismissed, the user is back in the
    /// room, or signs out.
    fn removed(&self) -> &Observable<Vec<RemovedVm>>;

    /// The user has read about `room`.
    fn dismiss_removed(&self, room: &RoomId);
}
