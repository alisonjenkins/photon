//! Sound effects (step 13), and the sounds a person plays into a call (spec 021 B3).

use crate::calls::{Call, Joined};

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
    /// The user played this into the call.
    Board(BoardSound),
}

impl SoundId {
    /// Every sound, in a fixed order.
    pub const ALL: [Self; 15] = [
        Self::CallJoin,
        Self::CallLeave,
        Self::CallDropped,
        Self::ShareEnded,
        Self::Mute,
        Self::Unmute,
        Self::Ringback,
        Self::Mention,
        Self::Ring,
        Self::Board(BoardSound::TaDa),
        Self::Board(BoardSound::RightAnswer),
        Self::Board(BoardSound::Buzzer),
        Self::Board(BoardSound::SadTrombone),
        Self::Board(BoardSound::AirHorn),
        Self::Board(BoardSound::Suspense),
    ];
}

/// A sound the user can play into a call, for everyone in it to hear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoardSound {
    TaDa,
    RightAnswer,
    Buzzer,
    SadTrombone,
    AirHorn,
    Suspense,
}

impl BoardSound {
    /// Every sound, in the order a GUI lists them.
    pub const ALL: [Self; 6] = [
        Self::TaDa,
        Self::RightAnswer,
        Self::Buzzer,
        Self::SadTrombone,
        Self::AirHorn,
        Self::Suspense,
    ];

    /// The sound's name, as a GUI says it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TaDa => "Ta-da",
            Self::RightAnswer => "Right answer",
            Self::Buzzer => "Buzzer",
            Self::SadTrombone => "Sad trombone",
            Self::AirHorn => "Air horn",
            Self::Suspense => "Suspense",
        }
    }
}

/// What the core offers for sounds. Its own effects arrive as events.
pub trait SoundsApi: Sized {
    /// Play `sound` into the call for everyone in it, and here. It goes out with the
    /// microphone, so nothing plays while that is muted.
    fn play_to_call(&self, call: &Call<Joined>, sound: BoardSound);
}
