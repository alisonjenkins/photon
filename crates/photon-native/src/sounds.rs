//! Plays the core's named sounds on a sound output, for any front end.
//!
//! The core decides which sound plays and how loud (`Event::PlaySound`); a front end hands
//! the id and the 0 to 100 volume to a [`SoundPlayer`], which owns the rendered clips. The
//! output behind it is injected, so a test passes a recording sink and never opens a device.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use photon_platform::sound::{SoundClip, SoundOutput};
use photon_core::sounds::{SoundId, synth};

/// The rendered clips and the output they play on.
#[derive(Clone)]
pub struct SoundPlayer {
    output: Arc<dyn SoundOutput + Send + Sync>,
    /// Where an incoming call rings, if not on `output`.
    ringing: Option<Arc<dyn SoundOutput + Send + Sync>>,
    /// Shared, so a clip replaced through one copy of the player plays from every other.
    clips: Arc<Mutex<HashMap<SoundId, SoundClip>>>,
}

impl std::fmt::Debug for SoundPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundPlayer").finish_non_exhaustive()
    }
}

impl SoundPlayer {
    /// A player over `output`; renders every clip once.
    #[must_use]
    pub fn new(output: Arc<dyn SoundOutput + Send + Sync>) -> Self {
        let clips = SoundId::ALL
            .iter()
            .copied()
            .map(|sound| (sound, synth::clip(sound)))
            .collect();
        Self {
            output,
            ringing: None,
            clips: Arc::new(Mutex::new(clips)),
        }
    }

    /// This player, ringing for incoming calls on `output` instead.
    #[must_use]
    pub fn ringing_on(mut self, output: Arc<dyn SoundOutput + Send + Sync>) -> Self {
        self.ringing = Some(output);
        self
    }

    /// Play `clip` as `sound` from now on.
    pub fn use_clip(&self, sound: SoundId, clip: SoundClip) {
        let mut clips = self.clips.lock().unwrap_or_else(PoisonError::into_inner);
        clips.insert(sound, clip);
    }

    /// Play `sound` at `volume` (0 to 100, more counts as 100). A failure is logged, not
    /// returned: a missed beep is not worth interrupting the caller.
    pub fn play(&self, sound: SoundId, volume: u8) {
        let clip = {
            let clips = self.clips.lock().unwrap_or_else(PoisonError::into_inner);
            clips.get(&sound).cloned()
        };
        let Some(clip) = clip else {
            return;
        };
        tracing::debug!(?sound, "playing sound");
        let ringing = self.ringing.as_ref().filter(|_| sound == SoundId::Ring);
        if let Err(error) = ringing.unwrap_or(&self.output).play(clip, gain(volume)) {
            tracing::warn!(%error, ?sound, "could not play a sound");
        }
    }
}

/// The gain a pushed volume of 0 to 100 plays at.
fn gain(volume: u8) -> f32 {
    f32::from(volume.min(100)) / 100.0
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use std::sync::Mutex;

    use photon_platform::sound::SoundError;

    use super::*;

    /// Keeps what it was asked to play; opens no device.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<(usize, f32)>>);

    impl SoundOutput for Recorder {
        fn play(&self, clip: SoundClip, volume: f32) -> Result<(), SoundError> {
            self.0.lock().unwrap().push((clip.samples.len(), volume));
            Ok(())
        }
    }

    struct Refusing;

    impl SoundOutput for Refusing {
        fn play(&self, _: SoundClip, _: f32) -> Result<(), SoundError> {
            Err(SoundError::Stopped)
        }
    }

    fn player() -> (SoundPlayer, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        (SoundPlayer::new(recorder.clone()), recorder)
    }

    #[test]
    fn a_sound_plays_its_clip_at_the_volume_given() {
        let (player, recorder) = player();
        player.play(SoundId::Mention, 35);
        let calls = recorder.0.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, synth::clip(SoundId::Mention).samples.len());
        assert!((calls[0].1 - 0.35).abs() < 1e-6);
    }

    #[test]
    fn a_volume_past_full_plays_at_full() {
        let (player, recorder) = player();
        player.play(SoundId::CallLeave, 250);
        assert!((recorder.0.lock().unwrap()[0].1 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn every_sound_has_a_clip() {
        let (player, recorder) = player();
        for sound in SoundId::ALL.iter().copied() {
            player.play(sound, 100);
        }
        assert_eq!(recorder.0.lock().unwrap().len(), SoundId::ALL.len());
    }

    #[test]
    fn only_an_incoming_call_plays_on_the_output_for_ringing() {
        let (player, recorder) = player();
        let bell = Arc::new(Recorder::default());
        let player = player.ringing_on(bell.clone());
        for sound in SoundId::ALL.iter().copied() {
            player.play(sound, 100);
        }
        let rung = bell.0.lock().unwrap().clone();
        assert_eq!(rung.len(), 1);
        assert_eq!(rung[0].0, synth::clip(SoundId::Ring).samples.len());
        assert_eq!(recorder.0.lock().unwrap().len(), SoundId::ALL.len() - 1);
    }

    #[test]
    fn a_refusing_output_does_not_panic() {
        SoundPlayer::new(Arc::new(Refusing)).play(SoundId::CallJoin, 50);
    }
}
