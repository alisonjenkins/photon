//! Taking someone out of a call (spec 021 B9).

use crate::calls::{Call, Joined};
use crate::ids::UserId;

/// What the core offers a moderator in a call. Whoever is taken out can join again: to keep
/// someone out, remove them from the room.
pub trait TakeOutApi: Sized {
    /// Whether this user moderates the room of the call this device is in.
    fn may_take_out(&self) -> bool;

    /// Take `user` out of the call. Their client leaves if it is Photon and this user may remove
    /// them from the room; no answer comes back but their going.
    fn take_out(&self, call: &Call<Joined>, user: &UserId);
}
