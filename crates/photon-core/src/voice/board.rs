//! Sounds played into the call: mixed into what the microphone sends, so everyone hears them
//! whatever client they use.
//!
//! They go in after the voice chain and push to talk. Noise suppression would eat them, and
//! the key is for talking, not for them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_platform::sound::SoundClip;
use photon_platform::voice::STAGE_RATE;

/// How many sounds play over each other at most; one more ends the oldest.
const AT_ONCE: usize = 4;

/// The sounds going out now.
#[derive(Debug, Default)]
pub struct CallSounds {
    playing: Mutex<Vec<Playing>>,
    /// Whether there is anything in `playing`, so a frame with nothing to mix takes no lock.
    any: AtomicBool,
}

#[derive(Debug)]
struct Playing {
    samples: Arc<[f32]>,
    /// The next sample to send.
    at: usize,
    gain: f32,
}

impl CallSounds {
    /// Send `clip` at `gain` from the next frame, over whatever else plays. `false` when it is
    /// not at [`STAGE_RATE`], the one rate that is sent.
    ///
    /// The caller plays only while the microphone is on: a clip waits for the next frame,
    /// which would otherwise come when it is turned on again.
    pub fn play(&self, clip: &SoundClip, gain: f32) -> bool {
        if clip.sample_rate != STAGE_RATE {
            return false;
        }
        let mut playing = self.playing();
        if playing.len() >= AT_ONCE {
            playing.remove(0);
        }
        playing.push(Playing {
            samples: Arc::clone(&clip.samples),
            at: 0,
            gain,
        });
        self.any.store(true, Ordering::Release);
        drop(playing);
        true
    }

    /// Cut every sound off.
    pub fn stop(&self) {
        self.playing().clear();
        self.any.store(false, Ordering::Release);
    }

    /// Whether any sound is still going out.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.any.load(Ordering::Acquire)
    }

    /// Add what plays to one frame of `channels` interleaved channels, the same to each.
    pub(super) fn mix(&self, interleaved: &mut [f32], channels: usize) {
        if !self.is_playing() {
            return;
        }
        let mut playing = self.playing();
        for sound in &mut *playing {
            let rest = sound.samples.iter().skip(sound.at);
            let mut sent = 0_usize;
            for (frame, sample) in interleaved.chunks_mut(channels.max(1)).zip(rest) {
                for out in frame {
                    *out = sample.mul_add(sound.gain, *out);
                }
                sent = sent.saturating_add(1);
            }
            sound.at = sound.at.saturating_add(sent);
        }
        playing.retain(|sound| sound.at < sound.samples.len());
        self.any.store(!playing.is_empty(), Ordering::Release);
        drop(playing);
        for sample in interleaved {
            *sample = sample.clamp(-1.0, 1.0);
        }
    }

    fn playing(&self) -> MutexGuard<'_, Vec<Playing>> {
        self.playing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(samples: &[f32]) -> SoundClip {
        SoundClip {
            sample_rate: STAGE_RATE,
            samples: samples.into(),
        }
    }

    fn near(got: &[f32], want: &[f32]) -> bool {
        got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6)
    }

    #[test]
    fn a_sound_is_added_to_the_voice_over_as_many_frames_as_it_needs() {
        let sounds = CallSounds::default();
        assert!(sounds.play(&clip(&[0.4, 0.4, 0.4]), 0.5));
        let mut frame = [0.1, 0.1];
        sounds.mix(&mut frame, 1);
        assert!(near(&frame, &[0.3, 0.3]), "{frame:?}");
        assert!(sounds.is_playing());
        let mut frame = [0.1, 0.1];
        sounds.mix(&mut frame, 1);
        assert!(near(&frame, &[0.3, 0.1]), "{frame:?}");
        assert!(!sounds.is_playing(), "it is over");
    }

    #[test]
    fn both_sides_of_a_stereo_microphone_carry_it() {
        let sounds = CallSounds::default();
        sounds.play(&clip(&[0.2, 0.4]), 1.0);
        let mut frame = [0.0; 4];
        sounds.mix(&mut frame, 2);
        assert!(near(&frame, &[0.2, 0.2, 0.4, 0.4]), "{frame:?}");
    }

    #[test]
    fn sounds_play_over_each_other_without_going_past_full_scale() {
        let sounds = CallSounds::default();
        sounds.play(&clip(&[0.8]), 1.0);
        sounds.play(&clip(&[0.8]), 1.0);
        let mut frame = [0.0];
        sounds.mix(&mut frame, 1);
        assert!(near(&frame, &[1.0]), "{frame:?}");
    }

    #[test]
    fn one_sound_too_many_ends_the_oldest() {
        let sounds = CallSounds::default();
        sounds.play(&clip(&[0.5]), 1.0);
        for _ in 0..AT_ONCE {
            sounds.play(&clip(&[0.01]), 1.0);
        }
        let mut frame = [0.0];
        sounds.mix(&mut frame, 1);
        assert!(near(&frame, &[0.04]), "{frame:?}");
    }

    #[test]
    fn a_stopped_sound_is_gone() {
        let sounds = CallSounds::default();
        sounds.play(&clip(&[0.5; 4]), 1.0);
        sounds.stop();
        let mut frame = [0.0; 4];
        sounds.mix(&mut frame, 1);
        assert!(near(&frame, &[0.0; 4]));
    }

    #[test]
    fn a_clip_at_another_rate_is_refused() {
        let slow = SoundClip {
            sample_rate: 44_100,
            samples: [0.5].into(),
        };
        let sounds = CallSounds::default();
        assert!(!sounds.play(&slow, 1.0));
        assert!(!sounds.is_playing());
    }
}
