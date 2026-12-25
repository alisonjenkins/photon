//! Locking a call, and letting people in one by one (spec 021 B27).

use std::sync::Arc;

use crate::calls::{Call, Joined};
use crate::ids::UserId;

/// The lock of the running call; see [`CallVm::lock`](crate::calls::CallVm::lock).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallLockVm {
    /// Whoever joins now waits until they are let in.
    pub locked: bool,
    /// This user waits: they hear and see nobody, and nobody hears or sees them.
    pub held_out: bool,
    /// The others who wait, sorted.
    pub waiting: Arc<[UserId]>,
    /// The homeserver did not take the last change this user made.
    pub refused: bool,
}

/// What the core offers a moderator for keeping a call to the people in it.
///
/// Photon keeps its key from whoever waits. Another client that does not know the lock still
/// hands out its own, so its user can be heard by those who wait.
pub trait CallLockApi: Sized {
    /// Whether this user moderates the room of the call this device is in.
    fn may_lock_call(&self) -> bool;

    /// Lock the call to the people in it now, or let everybody in again. The lock goes with the
    /// call.
    fn lock_call(&self, call: &Call<Joined>, locked: bool);

    /// Let `user`, who waits, into the locked call.
    fn let_into_call(&self, call: &Call<Joined>, user: &UserId);
}
