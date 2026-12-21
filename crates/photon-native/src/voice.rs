//! The microphone's processing stages this machine has (spec 020).
//!
//! Decided 2026-12-21 (T014): the gain stage is the existing `auto_gain` until lane V2
//! compares it with `sonora`'s AGC2. The other stages come with lanes V2 and V3; until then
//! they answer `NotBuilt`, and the chain goes on without them.

use elementium_media::auto_gain::AutoGain;
use elementium_platform::voice::{
    EchoCanceller, GainControl, HighPass, NoVoiceBackends, NoiseStrength, NoiseSuppressor,
    StageError, VoiceBackends,
};

/// The stages for a native call's microphone.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeVoiceBackends;

/// [`AutoGain`] as the chain's gain stage.
///
/// `AutoGain` was tuned for 20 ms buffers and is given 10 ms frames here, so it rises and
/// falls about twice as fast as its constants say: still a second or so to lift a quiet
/// microphone, which is slow enough not to be heard.
#[derive(Debug, Default)]
struct NativeGain(AutoGain);

impl GainControl for NativeGain {
    fn apply(&mut self, frame: &mut [f32]) -> Result<(), StageError> {
        self.0.apply(frame);
        Ok(())
    }
}

impl VoiceBackends for NativeVoiceBackends {
    fn high_pass(&self) -> Result<Box<dyn HighPass>, StageError> {
        NoVoiceBackends.high_pass()
    }

    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, StageError> {
        NoVoiceBackends.echo_canceller()
    }

    fn noise_suppressor(
        &self,
        strength: NoiseStrength,
    ) -> Result<Box<dyn NoiseSuppressor>, StageError> {
        NoVoiceBackends.noise_suppressor(strength)
    }

    fn gain_control(&self) -> Result<Box<dyn GainControl>, StageError> {
        Ok(Box::new(NativeGain::default()))
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;

    #[test]
    fn the_gain_stage_lifts_a_quiet_microphone_and_the_rest_are_not_built_yet() {
        let mut gain = NativeVoiceBackends.gain_control().unwrap();
        let mut frame = vec![0.01_f32; 480];
        for _ in 0..200 {
            frame.fill(0.01);
            gain.apply(&mut frame).unwrap();
        }
        assert!(frame[0] > 0.02, "lifted to {}", frame[0]);
        assert!(matches!(
            NativeVoiceBackends.high_pass(),
            Err(StageError::NotBuilt { .. })
        ));
    }
}
