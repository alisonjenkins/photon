//! Notices that the microphone sends steady noise: a fan, a road, a hiss (backlog B5).
//!
//! It listens to what the others hear, after noise suppression and the gate, so noise that
//! those take away is not told. Nobody talks without a pause for long, so the quietest moment
//! of the last seconds is the noise that is always there.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};

/// How many looks, one a second, the noise must last before the user is told.
const LOOKS: usize = 10;
/// The mean square of -45 dB: about a fan beside the microphone.
const NOISY: f32 = 3.2e-5;
/// The mean square of -50 dB. It is told until the noise is under this, so noise near the
/// limit does not come and go.
const QUIET_AGAIN: f32 = 1.0e-5;

/// The quietest frame the microphone sent since the last look. The worker writes it, the
/// call's tick takes it.
#[derive(Debug)]
pub struct NoiseMeter(AtomicU32);

impl Default for NoiseMeter {
    fn default() -> Self {
        Self(AtomicU32::new(f32::INFINITY.to_bits()))
    }
}

impl NoiseMeter {
    /// Hear one frame of what is sent.
    pub fn hear(&self, frame: &[f32]) {
        if frame.is_empty() {
            return;
        }
        #[allow(
            clippy::cast_precision_loss,
            clippy::as_conversions,
            reason = "a frame's length is far below f32's exact range"
        )]
        let mean = frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len() as f32;
        // Bits of positive numbers are in the numbers' own order, and one that is not a
        // number is above them all.
        self.0.fetch_min(mean.to_bits(), Ordering::Relaxed);
    }

    /// The mean square of the quietest frame since the last take; `None` when none came.
    #[must_use]
    pub fn take(&self) -> Option<f32> {
        let mean = f32::from_bits(self.0.swap(f32::INFINITY.to_bits(), Ordering::Relaxed));
        mean.is_finite().then_some(mean)
    }
}

/// Whether one call's microphone sends steady noise.
#[derive(Debug, Default)]
pub struct NoisyMic {
    /// The quietest moment of each of the last [`LOOKS`] seconds.
    seconds: VecDeque<f32>,
    noisy: bool,
}

impl NoisyMic {
    /// Whether the user is to be told.
    #[must_use]
    pub const fn is_noisy(&self) -> bool {
        self.noisy
    }

    /// One look, on the call's 1 s tick: `quietest` is what [`NoiseMeter::take`] gave, or
    /// `None` while the microphone is muted. Returns whether [`Self::is_noisy`] changed.
    pub fn look(&mut self, quietest: Option<f32>) -> bool {
        let before = self.noisy;
        let Some(quietest) = quietest else {
            *self = Self::default();
            return before;
        };
        if self.seconds.len() >= LOOKS {
            self.seconds.pop_front();
        }
        self.seconds.push_back(quietest);
        let floor = self.seconds.iter().copied().fold(f32::INFINITY, f32::min);
        self.noisy = if before {
            floor > QUIET_AGAIN
        } else {
            self.seconds.len() >= LOOKS && floor > NOISY
        };
        self.noisy != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20 ms of a tone that is `level` loud.
    fn frame(level: f32) -> Vec<f32> {
        [level, -level].repeat(480)
    }

    /// A second of talking at `level`, with one pause that is as loud as `noise`.
    fn second(meter: &NoiseMeter, level: f32, noise: f32) -> Option<f32> {
        for at in 0..50 {
            meter.hear(&frame(if at == 20 { noise } else { level }));
        }
        meter.take()
    }

    #[test]
    fn talking_in_a_quiet_room_is_no_noise() {
        let (meter, mut mic) = (NoiseMeter::default(), NoisyMic::default());
        for _ in 0..30 {
            mic.look(second(&meter, 0.2, 0.001));
            assert!(!mic.is_noisy());
        }
    }

    #[test]
    fn a_long_word_over_a_quiet_room_is_no_noise() {
        let (meter, mut mic) = (NoiseMeter::default(), NoisyMic::default());
        mic.look(second(&meter, 0.2, 0.001));
        for _ in 0..LOOKS - 1 {
            mic.look(second(&meter, 0.2, 0.2));
            assert!(!mic.is_noisy());
        }
    }

    #[test]
    fn noise_that_stays_is_told_until_it_is_gone() {
        let (meter, mut mic) = (NoiseMeter::default(), NoisyMic::default());
        for _ in 1..LOOKS {
            assert!(!mic.look(second(&meter, 0.2, 0.01)));
        }
        assert!(mic.look(second(&meter, 0.2, 0.01)), "it changed");
        assert!(mic.is_noisy());
        assert!(
            !mic.look(second(&meter, 0.2, 0.004)),
            "a little less is still noise"
        );
        assert!(mic.look(second(&meter, 0.2, 0.001)));
        assert!(!mic.is_noisy());
    }

    #[test]
    fn muting_starts_anew() {
        let (meter, mut mic) = (NoiseMeter::default(), NoisyMic::default());
        for _ in 0..LOOKS {
            mic.look(second(&meter, 0.2, 0.02));
        }
        assert!(mic.look(None), "it is not told while muted");
        assert!(!mic.is_noisy());
        assert!(!mic.look(second(&meter, 0.2, 0.02)));
    }

    #[test]
    fn a_second_with_no_frames_is_not_a_loud_one() {
        let meter = NoiseMeter::default();
        assert_eq!(meter.take(), None);
        meter.hear(&[]);
        assert_eq!(meter.take(), None);
        meter.hear(&frame(0.0));
        assert_eq!(meter.take(), Some(0.0));
        assert_eq!(meter.take(), None, "taken");
    }
}
