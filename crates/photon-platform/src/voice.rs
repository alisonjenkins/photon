//! The microphone's processing stages (spec 020): each works on 10 ms of mono 48 kHz audio,
//! in place, and a back-end supplies them.
//!
//! The core runs them in a fixed order (low cut, echo cancellation, noise suppression, gain,
//! gate), skipping any that is off. A stage that fails is dropped for the rest of the call and
//! the audio goes on without it, so no error here ever stops the microphone.

use std::fmt;

use crate::{MaybeSend, MaybeSync};

/// Samples in one stage frame: 10 ms at 48 kHz, mono.
pub const STAGE_FRAME: usize = 480;

/// The sample rate every stage runs at.
pub const STAGE_RATE: u32 = 48_000;

/// Which stage, for errors and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageKind {
    HighPass,
    EchoCancel,
    /// The light noise suppressor.
    NoiseStandard,
    /// The heavy noise suppressor.
    NoiseStrong,
    Gain,
}

impl fmt::Display for StageKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::HighPass => "low cut",
            Self::EchoCancel => "echo cancellation",
            Self::NoiseStandard => "standard noise suppression",
            Self::NoiseStrong => "strong noise suppression",
            Self::Gain => "automatic gain",
        })
    }
}

/// Why a stage could not be made or could not process a frame.
#[derive(Debug, thiserror::Error)]
pub enum StageError {
    /// The frame was not [`STAGE_FRAME`] samples long.
    #[error("{stage} was given {got} samples, not {STAGE_FRAME}")]
    WrongLength { stage: StageKind, got: usize },
    /// This build has no back-end for the stage.
    #[error("{stage} is not part of this build")]
    NotBuilt { stage: StageKind },
    /// The back-end failed; `source` says how.
    #[error("{stage} failed")]
    Backend {
        stage: StageKind,
        #[source]
        source: crate::BoxError,
    },
}

impl StageError {
    /// The stage that failed.
    #[must_use]
    pub const fn stage(&self) -> StageKind {
        match self {
            Self::WrongLength { stage, .. }
            | Self::NotBuilt { stage }
            | Self::Backend { stage, .. } => *stage,
        }
    }
}

/// How sure a suppressor is that the frame holds a voice, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct VoiceProbability(pub f32);

/// Cuts rumble below the voice.
pub trait HighPass: MaybeSend {
    /// Filter `frame` in place.
    ///
    /// # Errors
    /// [`StageError`] when the frame cannot be filtered.
    fn filter(&mut self, frame: &mut [f32]) -> Result<(), StageError>;
}

/// Removes what the speakers played from what the microphone heard.
pub trait EchoCanceller: MaybeSend {
    /// `frame` is what was just played: the reference the canceller removes.
    ///
    /// # Errors
    /// [`StageError`] when the reference cannot be taken.
    fn played(&mut self, frame: &[f32]) -> Result<(), StageError>;

    /// Cancel the echo in the microphone's `frame`, in place.
    ///
    /// # Errors
    /// [`StageError`] when the frame cannot be processed.
    fn cancel(&mut self, frame: &mut [f32]) -> Result<(), StageError>;
}

/// Removes background noise.
pub trait NoiseSuppressor: MaybeSend {
    /// Suppress the noise in `frame`, in place, and say how likely it holds a voice.
    ///
    /// # Errors
    /// [`StageError`] when the frame cannot be processed.
    fn suppress(&mut self, frame: &mut [f32]) -> Result<VoiceProbability, StageError>;
}

/// Keeps a quiet microphone audible.
pub trait GainControl: MaybeSend {
    /// Apply the gain to `frame`, in place.
    ///
    /// # Errors
    /// [`StageError`] when the frame cannot be processed.
    fn apply(&mut self, frame: &mut [f32]) -> Result<(), StageError>;
}

/// How hard a suppressor works, and its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseStrength {
    Standard,
    /// `max_reduction_db`: at most this much is removed; `None` removes all it can.
    Strong {
        max_reduction_db: Option<i16>,
    },
}

/// Makes the stages. One per platform; a stage it lacks answers [`StageError::NotBuilt`].
pub trait VoiceBackends: MaybeSend + MaybeSync {
    /// # Errors
    /// [`StageError`] when the stage cannot be made.
    fn high_pass(&self) -> Result<Box<dyn HighPass>, StageError>;

    /// # Errors
    /// [`StageError`] when the stage cannot be made.
    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, StageError>;

    /// # Errors
    /// [`StageError`] when the stage cannot be made, such as a model that will not load.
    fn noise_suppressor(
        &self,
        strength: NoiseStrength,
    ) -> Result<Box<dyn NoiseSuppressor>, StageError>;

    /// # Errors
    /// [`StageError`] when the stage cannot be made.
    fn gain_control(&self) -> Result<Box<dyn GainControl>, StageError>;
}

/// A build with no processing stages: every stage answers [`StageError::NotBuilt`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NoVoiceBackends;

impl VoiceBackends for NoVoiceBackends {
    fn high_pass(&self) -> Result<Box<dyn HighPass>, StageError> {
        Err(StageError::NotBuilt {
            stage: StageKind::HighPass,
        })
    }

    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, StageError> {
        Err(StageError::NotBuilt {
            stage: StageKind::EchoCancel,
        })
    }

    fn noise_suppressor(
        &self,
        strength: NoiseStrength,
    ) -> Result<Box<dyn NoiseSuppressor>, StageError> {
        Err(StageError::NotBuilt {
            stage: match strength {
                NoiseStrength::Standard => StageKind::NoiseStandard,
                NoiseStrength::Strong { .. } => StageKind::NoiseStrong,
            },
        })
    }

    fn gain_control(&self) -> Result<Box<dyn GainControl>, StageError> {
        Err(StageError::NotBuilt {
            stage: StageKind::Gain,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_with_no_stages_names_each_one_it_lacks() {
        let none = NoVoiceBackends;
        let kinds = [
            none.high_pass().err().map(|error| error.stage()),
            none.echo_canceller().err().map(|error| error.stage()),
            none.noise_suppressor(NoiseStrength::Standard)
                .err()
                .map(|error| error.stage()),
            none.noise_suppressor(NoiseStrength::Strong {
                max_reduction_db: None,
            })
            .err()
            .map(|error| error.stage()),
            none.gain_control().err().map(|error| error.stage()),
        ];
        assert_eq!(
            kinds,
            [
                Some(StageKind::HighPass),
                Some(StageKind::EchoCancel),
                Some(StageKind::NoiseStandard),
                Some(StageKind::NoiseStrong),
                Some(StageKind::Gain),
            ]
        );
    }

    #[test]
    fn errors_name_the_stage() {
        assert_eq!(
            StageError::WrongLength {
                stage: StageKind::Gain,
                got: 3
            }
            .to_string(),
            "automatic gain was given 3 samples, not 480"
        );
        assert_eq!(
            StageError::NotBuilt {
                stage: StageKind::NoiseStrong
            }
            .to_string(),
            "strong noise suppression is not part of this build"
        );
    }
}
