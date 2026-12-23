//! Sound effects (step 13).

/// Every sound effect the core may play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundId {
    /// Someone joined the call, or this device did.
    CallJoin,
    /// Someone left the call, or this device did.
    CallLeave,
    /// The call lost its connection, or gave up getting it back.
    CallDropped,
    /// A screen share in the call ended, someone else's or the own.
    ShareEnded,
    /// The own microphone was muted in a call.
    Mute,
    /// The own microphone was unmuted in a call.
    Unmute,
    /// The person the user calls is being rung. Repeated while they are.
    Ringback,
    /// Someone mentioned the user.
    Mention,
    /// Someone calls the user. Repeated while the call rings.
    Ring,
}

impl SoundId {
    /// Every sound, in a fixed order.
    pub const ALL: [Self; 9] = [
        Self::CallJoin,
        Self::CallLeave,
        Self::CallDropped,
        Self::ShareEnded,
        Self::Mute,
        Self::Unmute,
        Self::Ringback,
        Self::Mention,
        Self::Ring,
    ];
}

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait SoundsApi: Sized {}
