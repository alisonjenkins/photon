//! The Standard noise suppressor: `RNNoise` through `nnnoiseless` (spec 020 T021, D1).
//!
//! It is light (well under a millisecond a frame) and adds 10 ms of delay. Its frame is 10 ms
//! at 48 kHz, the chain's own frame, so audio goes straight through with no resampling.
//! `RNNoise` works on samples scaled like 16-bit audio, so each frame is scaled up on the way
//! in and back down on the way out.

use elementium_platform::voice::{
    NoiseSuppressor, STAGE_FRAME, StageError, StageKind, VoiceProbability,
};
use nnnoiseless::DenoiseState;

/// From the chain's samples (-1 to 1) to the 16-bit scale `RNNoise` expects.
const SCALE: f32 = 32_768.0;

/// One microphone's `RNNoise` state. It keeps the last frames it has seen, so a microphone
/// needs its own.
pub struct RnnoiseSuppressor {
    state: Box<DenoiseState<'static>>,
    input: Box<[f32; STAGE_FRAME]>,
    output: Box<[f32; STAGE_FRAME]>,
}

impl std::fmt::Debug for RnnoiseSuppressor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RnnoiseSuppressor").finish_non_exhaustive()
    }
}

impl Default for RnnoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

impl RnnoiseSuppressor {
    /// A suppressor with no history, using `RNNoise`'s built-in model.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            input: Box::new([0.0; STAGE_FRAME]),
            output: Box::new([0.0; STAGE_FRAME]),
        }
    }
}

impl NoiseSuppressor for RnnoiseSuppressor {
    fn suppress(&mut self, frame: &mut [f32]) -> Result<VoiceProbability, StageError> {
        if frame.len() != STAGE_FRAME {
            return Err(StageError::WrongLength {
                stage: StageKind::NoiseStandard,
                got: frame.len(),
            });
        }
        for (scaled, sample) in self.input.iter_mut().zip(frame.iter()) {
            *scaled = *sample * SCALE;
        }
        let voice = self
            .state
            .process_frame(&mut self.output[..], &self.input[..]);
        for (sample, cleaned) in frame.iter_mut().zip(self.output.iter()) {
            *sample = (*cleaned / SCALE).clamp(-1.0, 1.0);
        }
        Ok(VoiceProbability(voice))
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::suboptimal_flops,
    reason = "test signals are made from small sample counts, written as the formulas read"
)]
mod tests {
    use super::*;
    use crate::fixtures::{decibels, energy, fan, vowels};

    fn run(suppressor: &mut RnnoiseSuppressor, audio: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut out = Vec::with_capacity(audio.len());
        let mut voice = Vec::new();
        for chunk in audio.chunks_exact(STAGE_FRAME) {
            let mut frame = chunk.to_vec();
            voice.push(suppressor.suppress(&mut frame).unwrap().0);
            out.extend_from_slice(&frame);
        }
        (out, voice)
    }

    #[test]
    fn a_fans_noise_is_cut_by_at_least_ten_decibels() {
        let noise = fan(1000);
        let (cleaned, _) = run(&mut RnnoiseSuppressor::new(), &noise);
        // Past the first second, once the model has settled on the noise.
        let settled = 100 * STAGE_FRAME;
        let before = energy(noise.get(settled..).unwrap());
        let after = energy(cleaned.get(settled..).unwrap());
        let cut = decibels(before / after);
        assert!(cut >= 10.0, "cut only {cut:.1} dB");
    }

    #[test]
    fn a_voice_is_kept_alone_and_over_a_fan() {
        let speech = vowels(600);
        let settled = 100 * STAGE_FRAME;
        let spoken = energy(speech.get(settled..).unwrap());

        let (cleaned, _) = run(&mut RnnoiseSuppressor::new(), &speech);
        let kept = decibels(energy(cleaned.get(settled..).unwrap()) / spoken);
        assert!(kept > -3.0, "a voice alone lost {kept:.1} dB");

        let over_fan: Vec<f32> = speech.iter().zip(fan(600)).map(|(s, n)| s + n).collect();
        let (cleaned, _) = run(&mut RnnoiseSuppressor::new(), &over_fan);
        let kept = decibels(energy(cleaned.get(settled..).unwrap()) / spoken);
        assert!(kept > -3.0, "a voice over a fan lost {kept:.1} dB");
    }

    #[test]
    fn silence_stays_silent_and_in_range() {
        let mut suppressor = RnnoiseSuppressor::new();
        let mut frame = vec![0.0_f32; STAGE_FRAME];
        let voice = suppressor.suppress(&mut frame).unwrap();
        assert!(frame.iter().all(|s| s.abs() < 1e-3));
        assert!((0.0..=1.0).contains(&voice.0));
    }

    #[test]
    fn a_frame_of_the_wrong_length_is_refused_and_left_alone() {
        let mut suppressor = RnnoiseSuppressor::new();
        let mut short = vec![0.5_f32; 100];
        assert!(matches!(
            suppressor.suppress(&mut short),
            Err(StageError::WrongLength {
                stage: StageKind::NoiseStandard,
                got: 100
            })
        ));
        assert!(short.iter().all(|s| (*s - 0.5).abs() < f32::EPSILON));
    }
}
