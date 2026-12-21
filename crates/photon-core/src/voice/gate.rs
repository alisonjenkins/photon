//! The input gate: closes the microphone between phrases, so keyboard and fan noise is not
//! sent while nobody speaks.
//!
//! It opens at once, on the frame that crosses the threshold, so a word's start is never cut.
//! It stays open for [`HOLD_FRAMES`] after the last loud frame, so it does not chop the ends
//! of words, and then fades out over one frame rather than clicking shut.

use elementium_platform::voice::{STAGE_FRAME, VoiceProbability};
use photon_api::voice::Sensitivity;

/// Frames the gate stays open after the last frame that opened it: 300 ms.
pub const HOLD_FRAMES: u32 = 30;

/// Without a voice detector, the level that opens the automatic gate, in dBFS.
pub const AUTOMATIC_THRESHOLD_DB: f32 = -50.0;

/// The voice probability at or above which the automatic gate opens.
pub const VOICE_LIKELY: f32 = 0.5;

/// `STAGE_FRAME` as a float, for averaging.
const FRAME_LEN: f32 = 480.0;

const _: () = assert!(STAGE_FRAME == 480, "FRAME_LEN must match STAGE_FRAME");

/// The gate's state between frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gate {
    sensitivity: Sensitivity,
    /// Frames left before it closes; 0 when closed.
    hold: u32,
}

impl Gate {
    #[must_use]
    pub const fn new(sensitivity: Sensitivity) -> Self {
        Self {
            sensitivity,
            hold: 0,
        }
    }

    pub const fn set(&mut self, sensitivity: Sensitivity) {
        self.sensitivity = sensitivity;
    }

    /// Whether the gate let the last frame through.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.hold > 0 || matches!(self.sensitivity, Sensitivity::Off)
    }

    /// Gate one frame in place. `voice` is the noise suppressor's verdict on it, if one ran.
    pub fn apply(&mut self, frame: &mut [f32], voice: Option<VoiceProbability>) {
        let loud = match self.sensitivity {
            Sensitivity::Off => return,
            Sensitivity::Automatic => voice.map_or_else(
                || level_db(frame) >= AUTOMATIC_THRESHOLD_DB,
                |probability| probability.0 >= VOICE_LIKELY,
            ),
            Sensitivity::Threshold(threshold) => level_db(frame) >= f32::from(threshold.0),
        };
        if loud {
            self.hold = HOLD_FRAMES;
            return;
        }
        match self.hold {
            0 => frame.fill(0.0),
            1 => {
                self.hold = 0;
                fade_out(frame);
            }
            left => self.hold = left.saturating_sub(1),
        }
    }
}

/// The frame's RMS level in dBFS; silence is far below any threshold.
fn level_db(frame: &[f32]) -> f32 {
    let power: f32 = frame.iter().map(|sample| sample * sample).sum::<f32>() / FRAME_LEN;
    if power <= f32::MIN_POSITIVE {
        return f32::NEG_INFINITY;
    }
    10.0 * power.log10()
}

/// Ramp the frame from full to silence.
fn fade_out(frame: &mut [f32]) {
    let mut gain = 1.0_f32;
    let step = 1.0 / FRAME_LEN;
    for sample in frame {
        gain = (gain - step).max(0.0);
        *sample *= gain;
    }
}

#[cfg(test)]
mod tests {
    use photon_api::voice::Decibels;

    use super::*;

    fn tone(amplitude: f32) -> Vec<f32> {
        vec![amplitude; STAGE_FRAME]
    }

    #[test]
    fn off_lets_everything_through() {
        let mut gate = Gate::new(Sensitivity::Off);
        let mut quiet = tone(0.000_1);
        gate.apply(&mut quiet, Some(VoiceProbability(0.0)));
        assert_eq!(quiet, tone(0.000_1));
        assert!(gate.is_open());
    }

    #[test]
    fn a_frame_over_the_threshold_passes_whole_on_the_frame_it_crosses() {
        let mut gate = Gate::new(Sensitivity::Threshold(Decibels(-30)));
        let mut loud = tone(0.1);
        gate.apply(&mut loud, None);
        assert_eq!(loud, tone(0.1), "the word's start is kept");
        assert!(gate.is_open());
    }

    #[test]
    fn a_quiet_frame_under_the_threshold_is_silenced() {
        let mut gate = Gate::new(Sensitivity::Threshold(Decibels(-30)));
        let mut quiet = tone(0.001);
        gate.apply(&mut quiet, None);
        assert!(quiet.iter().all(|sample| *sample == 0.0));
        assert!(!gate.is_open());
    }

    #[test]
    fn the_gate_holds_then_fades_then_closes() {
        let mut gate = Gate::new(Sensitivity::Threshold(Decibels(-30)));
        gate.apply(&mut tone(0.1), None);
        for held in 1..HOLD_FRAMES {
            let mut quiet = tone(0.001);
            gate.apply(&mut quiet, None);
            assert_eq!(quiet, tone(0.001), "held frame {held} passes");
        }
        let mut fading = tone(0.001);
        gate.apply(&mut fading, None);
        assert!(fading.first().is_some_and(|first| *first > 0.0));
        assert_eq!(fading.last(), Some(&0.0));
        assert!(!gate.is_open());
        let mut closed = tone(0.001);
        gate.apply(&mut closed, None);
        assert!(closed.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn automatic_follows_the_voice_detector_when_there_is_one() {
        let mut gate = Gate::new(Sensitivity::Automatic);
        let mut loud_but_not_voice = tone(0.5);
        gate.apply(&mut loud_but_not_voice, Some(VoiceProbability(0.1)));
        assert!(!gate.is_open());
        let mut quiet_voice = tone(0.000_1);
        gate.apply(&mut quiet_voice, Some(VoiceProbability(0.9)));
        assert!(gate.is_open());
        assert_eq!(quiet_voice, tone(0.000_1));
    }

    #[test]
    fn automatic_falls_back_to_the_level_without_a_detector() {
        let mut gate = Gate::new(Sensitivity::Automatic);
        gate.apply(&mut tone(0.001), None);
        assert!(!gate.is_open(), "-60 dBFS is under -50");
        gate.apply(&mut tone(0.01), None);
        assert!(gate.is_open(), "-40 dBFS is over -50");
    }

    #[test]
    fn the_level_of_a_full_scale_square_is_zero_and_silence_is_minus_infinity() {
        assert!((level_db(&tone(1.0))).abs() < 1e-4);
        let silence = level_db(&tone(0.0));
        assert!(silence.is_infinite() && silence.is_sign_negative());
    }
}
