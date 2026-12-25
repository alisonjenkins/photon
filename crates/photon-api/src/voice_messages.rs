//! Playing the voice messages of the open room (spec 021 M6).
//!
//! One plays at a time. It stops when another starts, when another room opens, and on
//! sign-out.

use std::sync::Arc;
use std::time::Duration;

use crate::media::MediaKey;
use crate::observable::Observable;
use crate::session::BoxFuture;

/// How loud one step of a voice message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loudness(u16);

impl Loudness {
    /// The loudest a step can be, as senders count.
    const MOST: u16 = 1024;

    /// `step` out of 1024, as it was sent. A louder one is as loud as can be.
    #[must_use]
    pub const fn new(step: u16) -> Self {
        Self(if step > Self::MOST { Self::MOST } else { step })
    }

    /// From 0, silent, to 1.
    #[must_use]
    pub fn share(self) -> f32 {
        f32::from(self.0) / f32::from(Self::MOST)
    }
}

/// How the voice message in hand is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceState {
    /// It is being fetched, and plays once it is here.
    Loading,
    Playing,
    /// It goes on from where it is when it is played again.
    Paused,
    /// It could not be fetched or played. Playing it tries again.
    Failed,
}

/// The voice message in hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoicePlaying {
    pub key: MediaKey,
    pub state: VoiceState,
    /// How much of it has been heard.
    pub at: Duration,
    /// How long it is, once it is here: what the sender said may be wrong.
    pub length: Option<Duration>,
}

/// How fast voice messages play. The pitch stays as it was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum VoiceSpeed {
    #[default]
    Spoken,
    /// Half as fast again.
    Faster,
    Double,
}

impl VoiceSpeed {
    pub const ALL: [Self; 3] = [Self::Spoken, Self::Faster, Self::Double];

    /// How many times as fast as it was spoken.
    #[must_use]
    pub const fn times(self) -> f32 {
        match self {
            Self::Spoken => 1.0,
            Self::Faster => 1.5,
            Self::Double => 2.0,
        }
    }

    /// The one after it, and after the fastest the first again.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Spoken => Self::Faster,
            Self::Faster => Self::Double,
            Self::Double => Self::Spoken,
        }
    }
}

/// "1:05": how voice messages say a time.
#[must_use]
pub fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Plays voice messages.
pub trait VoiceMessagesApi: Sized {
    /// Whether voice messages can play here. Where they cannot, a GUI shows each as a file.
    fn plays_voice_messages(&self) -> bool;

    /// The voice message in hand: loading, playing, paused or failed. `None` again once it
    /// was heard to its end.
    fn voice_playing(&self) -> Arc<Observable<Option<VoicePlaying>>>;

    /// Play the voice message `key`: from `from`, or else from where it was paused, or its
    /// start. Any other stops. The future ends once it plays or has failed, which
    /// [`Self::voice_playing`] says.
    fn play_voice(&self, key: &MediaKey, from: Option<Duration>) -> BoxFuture<()>;

    /// Pause the one that plays, or give up fetching it.
    fn pause_voice(&self);

    /// How fast they play.
    fn voice_speed(&self) -> &Observable<VoiceSpeed>;

    /// Play them at `speed` from now on, the one that plays too. It is kept.
    fn set_voice_speed(&self, speed: VoiceSpeed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_minutes_and_seconds() {
        let read: Vec<String> = [0, 9, 65, 3_725]
            .map(|seconds| clock(Duration::from_secs(seconds)))
            .into();
        assert_eq!(read, ["0:00", "0:09", "1:05", "62:05"]);
    }

    #[test]
    fn a_step_louder_than_can_be_is_as_loud_as_can_be() {
        let shares = [0, 512, 1024, u16::MAX].map(|step| Loudness::new(step).share());
        assert!(shares.iter().zip([0.0, 0.5, 1.0, 1.0]).all(|(a, b)| (a - b).abs() < 0.001));
    }
}
