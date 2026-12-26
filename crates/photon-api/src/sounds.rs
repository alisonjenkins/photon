//! Sound effects (step 13), and the sounds a person plays into a call (spec 021 B3).

use photon_text::tr;
use std::sync::Arc;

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
    /// A clip of the own screen share is saved.
    ClipSaved,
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
    /// Every built-in sound, in a fixed order.
    pub const ALL: &[Self] = &[
        Self::CallJoin,
        Self::CallLeave,
        Self::CallDropped,
        Self::ShareEnded,
        Self::ClipSaved,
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
    /// A file of the user's, once they chose one for this place.
    Own(OwnSlot),
}

impl BoardSound {
    /// Every built-in sound, in the order a GUI lists them.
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
    pub fn label(self) -> &'static str {
        match self {
            Self::TaDa => tr!("Ta-da"),
            Self::RightAnswer => tr!("Right answer"),
            Self::Buzzer => tr!("Buzzer"),
            Self::SadTrombone => tr!("Sad trombone"),
            Self::AirHorn => tr!("Air horn"),
            Self::Suspense => tr!("Suspense"),
            Self::Own(slot) => slot.label(),
        }
    }
}

/// A place on the soundboard for a file of the user's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnSlot {
    First,
    Second,
    Third,
    Fourth,
}

impl OwnSlot {
    /// Every place, in the order a GUI lists them.
    pub const ALL: [Self; 4] = [Self::First, Self::Second, Self::Third, Self::Fourth];

    /// The place's name, for where the file's own does not say enough.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::First => tr!("Your sound 1"),
            Self::Second => tr!("Your sound 2"),
            Self::Third => tr!("Your sound 3"),
            Self::Fourth => tr!("Your sound 4"),
        }
    }
}

/// A file of the user's that is ready to play into a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnSoundVm {
    pub sound: BoardSound,
    /// The file's name, short enough for a button.
    pub name: Arc<str>,
}

/// What the core offers for sounds. Its own effects arrive as events.
pub trait SoundsApi: Sized {
    /// Play `sound` into the call for everyone in it, and here. It goes out with the
    /// microphone, so nothing plays while that is muted.
    fn play_to_call(&self, call: &Call<Joined>, sound: BoardSound);
}
