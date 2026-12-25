//! Asking before a call that rings someone (spec 021 B36).

use std::sync::Arc;

use crate::RoomId;
use crate::session::{Session, SignedIn};

/// What the core offers for warning the user that a call rings.
pub trait RingAskApi {
    /// Who a call started in `room` now would ring: the name of a chat between two people
    /// where nobody else is in a call yet. `None` where joining rings nobody.
    fn who_rings(&self, session: &Session<SignedIn>, room: &RoomId) -> Option<Arc<str>>;

    /// Whether the user wants to be asked before a call rings someone. The calls settings
    /// page turns it on and off.
    fn asks_before_ringing(&self) -> bool;
}
