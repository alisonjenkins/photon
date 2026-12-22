//! Sound effects (step 13).

/// Every sound effect the core may play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundId {
    /// Someone joined the call, or this device did.
    CallJoin,
    /// Someone left the call, or this device did.
    CallLeave,
    /// Someone mentioned the user.
    Mention,
    /// Someone calls the user. Repeated while the call rings.
    Ring,
}

impl SoundId {
    /// Every sound, in a fixed order.
    pub const ALL: [Self; 4] = [Self::CallJoin, Self::CallLeave, Self::Mention, Self::Ring];
}

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait SoundsApi: Sized {}
