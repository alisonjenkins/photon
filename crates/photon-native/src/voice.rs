//! The microphone's processing stages this machine has (spec 020).
//!
//! Low cut, echo cancellation and automatic gain are WebRTC's (`sonora`); Standard noise
//! suppression is `RNNoise`. Strong noise suppression comes with lane V3; until then it
//! answers `NotBuilt` and the chain goes on without it.
//!
//! Decided 2026-12-21 (lane V2, replacing T014's choice): the gain stage is `sonora`'s AGC2
//! rather than `elementium_media::auto_gain`. AGC2 lifts only what its voice detector calls
//! speech and ends in a limiter, so it does not pump the room's noise up between words.

use elementium_platform::voice::{
    EchoCanceller, GainControl, HighPass, NoVoiceBackends, NoiseStrength, NoiseSuppressor,
    StageError, VoiceBackends,
};
use photon_voice::{RnnoiseSuppressor, WebrtcEchoCanceller, WebrtcGain, WebrtcHighPass};

/// The stages for a native call's microphone.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeVoiceBackends;

impl VoiceBackends for NativeVoiceBackends {
    fn high_pass(&self) -> Result<Box<dyn HighPass>, StageError> {
        Ok(Box::new(WebrtcHighPass::default()))
    }

    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, StageError> {
        Ok(Box::new(WebrtcEchoCanceller::default()))
    }

    fn noise_suppressor(
        &self,
        strength: NoiseStrength,
    ) -> Result<Box<dyn NoiseSuppressor>, StageError> {
        match strength {
            NoiseStrength::Standard => Ok(Box::new(RnnoiseSuppressor::new())),
            NoiseStrength::Strong { .. } => NoVoiceBackends.noise_suppressor(strength),
        }
    }

    fn gain_control(&self) -> Result<Box<dyn GainControl>, StageError> {
        Ok(Box::new(WebrtcGain::default()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use elementium_platform::voice::STAGE_FRAME;

    use super::*;

    #[test]
    fn every_stage_but_strong_noise_suppression_is_built() {
        let mut frame = vec![0.0_f32; STAGE_FRAME];
        NativeVoiceBackends
            .high_pass()
            .unwrap()
            .filter(&mut frame)
            .unwrap();
        let mut echo = NativeVoiceBackends.echo_canceller().unwrap();
        echo.played(&frame).unwrap();
        echo.cancel(&mut frame).unwrap();
        NativeVoiceBackends
            .noise_suppressor(NoiseStrength::Standard)
            .unwrap()
            .suppress(&mut frame)
            .unwrap();
        NativeVoiceBackends
            .gain_control()
            .unwrap()
            .apply(&mut frame)
            .unwrap();
        assert!(matches!(
            NativeVoiceBackends.noise_suppressor(NoiseStrength::Strong {
                max_reduction_db: None
            }),
            Err(StageError::NotBuilt { .. })
        ));
    }
}
