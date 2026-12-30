//! Echo cancellation, automatic gain and the low cut: WebRTC's audio processing through
//! `sonora`, its port to Rust (spec 020 T022).
//!
//! The chain asks for each stage on its own, so each here is its own `sonora` processor with
//! only that part turned on. All run on the chain's 10 ms mono frame at 48 kHz, which is
//! `sonora`'s own frame too.

use photon_platform::voice::{
    EchoCanceller, GainControl, HighPass, STAGE_FRAME, STAGE_RATE, StageError, StageKind,
};
use sonora::config::{
    AdaptiveDigital, EchoCanceller as EchoConfig, GainController2, HighPassFilter,
};
use sonora::{AudioProcessing, Config, StreamConfig};

/// The chain's stream: mono at the stage rate.
const MONO: StreamConfig = StreamConfig::new(STAGE_RATE, 1);

/// One `sonora` processor set up for a single stage.
struct Processor {
    stage: StageKind,
    apm: AudioProcessing,
    out: Box<[f32; STAGE_FRAME]>,
}

impl Processor {
    fn new(stage: StageKind, config: Config) -> Self {
        Self {
            stage,
            apm: AudioProcessing::builder()
                .config(config)
                .capture_config(MONO)
                .render_config(MONO)
                .build(),
            out: Box::new([0.0; STAGE_FRAME]),
        }
    }

    const fn check(&self, frame: &[f32]) -> Result<(), StageError> {
        if frame.len() == STAGE_FRAME {
            Ok(())
        } else {
            Err(StageError::WrongLength {
                stage: self.stage,
                got: frame.len(),
            })
        }
    }

    fn failed(&self, error: sonora::Error) -> StageError {
        StageError::Backend {
            stage: self.stage,
            source: Box::new(error),
        }
    }

    /// Run the microphone's `frame` through, in place.
    fn capture(&mut self, frame: &mut [f32]) -> Result<(), StageError> {
        self.check(frame)?;
        self.apm
            .process_capture_f32(&[&*frame], &mut [&mut self.out[..]])
            .map_err(|error| self.failed(error))?;
        frame.copy_from_slice(&self.out[..]);
        Ok(())
    }

    /// Tell the processor what was just played.
    fn render(&mut self, frame: &[f32]) -> Result<(), StageError> {
        self.check(frame)?;
        self.apm
            .process_render_f32(&[frame], &mut [&mut self.out[..]])
            .map_err(|error| self.failed(error))
    }
}

impl std::fmt::Debug for Processor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Processor")
            .field("stage", &self.stage)
            .finish_non_exhaustive()
    }
}

/// The low cut: WebRTC's high-pass filter, which takes out rumble below the voice.
#[derive(Debug)]
pub struct WebrtcHighPass(Processor);

impl Default for WebrtcHighPass {
    fn default() -> Self {
        Self(Processor::new(
            StageKind::HighPass,
            Config {
                high_pass_filter: Some(HighPassFilter::default()),
                ..Config::default()
            },
        ))
    }
}

impl HighPass for WebrtcHighPass {
    fn filter(&mut self, frame: &mut [f32]) -> Result<(), StageError> {
        self.0.capture(frame)
    }
}

/// Echo cancellation: WebRTC's AEC3. It must hear each frame Photon plays, through
/// [`EchoCanceller::played`], to take it back out of the microphone.
#[derive(Debug)]
pub struct WebrtcEchoCanceller(Processor);

impl Default for WebrtcEchoCanceller {
    fn default() -> Self {
        Self(Processor::new(
            StageKind::EchoCancel,
            Config {
                echo_canceller: Some(EchoConfig::default()),
                ..Config::default()
            },
        ))
    }
}

impl EchoCanceller for WebrtcEchoCanceller {
    fn played(&mut self, frame: &[f32]) -> Result<(), StageError> {
        self.0.render(frame)
    }

    fn cancel(&mut self, frame: &mut [f32]) -> Result<(), StageError> {
        self.0.capture(frame)
    }
}

/// Automatic gain: WebRTC's AGC2, its adaptive digital gain and limiter.
#[derive(Debug)]
pub struct WebrtcGain(Processor);

impl Default for WebrtcGain {
    fn default() -> Self {
        Self(Processor::new(
            StageKind::Gain,
            Config {
                gain_controller2: Some(GainController2 {
                    adaptive_digital: Some(AdaptiveDigital::default()),
                    ..GainController2::default()
                }),
                ..Config::default()
            },
        ))
    }
}

impl GainControl for WebrtcGain {
    fn apply(&mut self, frame: &mut [f32]) -> Result<(), StageError> {
        self.0.capture(frame)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::suboptimal_flops,
    clippy::indexing_slicing,
    reason = "test signals are made from small sample counts, written as the formulas read"
)]
mod tests {
    use super::*;
    use crate::fixtures::{decibels, energy, vowels};

    fn noise(samples: usize, seed: u32, amplitude: f32) -> Vec<f32> {
        let mut seed = seed;
        (0..samples)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                ((seed as f32 / u32::MAX as f32) - 0.5) * 2.0 * amplitude
            })
            .collect()
    }

    fn tone(samples: usize, hz: f32, amplitude: f32) -> Vec<f32> {
        (0..samples)
            .map(|n| amplitude * (std::f32::consts::TAU * hz * n as f32 / STAGE_RATE as f32).sin())
            .collect()
    }

    #[test]
    fn the_echo_of_what_was_played_is_cancelled_by_25_decibels_after_two_seconds() {
        let seconds = 4;
        let len = seconds * STAGE_RATE as usize;
        let far = noise(len, 0x9e37_79b9, 0.3);
        // The room: what was played comes back 30 ms later at half the level.
        let delay = 30 * STAGE_RATE as usize / 1000;
        let mic: Vec<f32> = (0..len)
            .map(|n| n.checked_sub(delay).map_or(0.0, |m| 0.5 * far[m]))
            .collect();
        let mut aec = WebrtcEchoCanceller::default();
        let mut out = Vec::with_capacity(len);
        for (played, heard) in far
            .as_chunks::<STAGE_FRAME>()
            .0
            .iter()
            .zip(mic.as_chunks::<STAGE_FRAME>().0)
        {
            aec.played(played).unwrap();
            let mut frame = heard.to_vec();
            aec.cancel(&mut frame).unwrap();
            out.extend_from_slice(&frame);
        }
        let after = 2 * STAGE_RATE as usize;
        let erle = decibels(energy(&mic[after..]) / energy(&out[after..]));
        assert!(erle >= 25.0, "echo cut by only {erle:.1} dB");
    }

    /// How far the echo is cut when what was played is told `step` samples at a time, the
    /// newest as late as that makes it, as a whole speaker's mix comes.
    fn cut_when_told_in_steps_of(step: usize) -> f32 {
        let len = 6 * STAGE_RATE as usize;
        let far = noise(len, 0x9e37_79b9, 0.3);
        let delay = 50 * STAGE_RATE as usize / 1000;
        let mic: Vec<f32> = (0..len)
            .map(|n| n.checked_sub(delay).map_or(0.0, |m| 0.5 * far[m]))
            .collect();
        let mut aec = WebrtcEchoCanceller::default();
        let mut out = Vec::with_capacity(len);
        let mut told = 0;
        for heard in mic.as_chunks::<STAGE_FRAME>().0 {
            let now = out.len() + STAGE_FRAME;
            let whole = (now / step * step) / STAGE_FRAME * STAGE_FRAME;
            for played in far[told..whole].as_chunks::<STAGE_FRAME>().0 {
                aec.played(played).unwrap();
            }
            told = whole;
            let mut frame = heard.to_vec();
            aec.cancel(&mut frame).unwrap();
            out.extend_from_slice(&frame);
        }
        let after = 3 * STAGE_RATE as usize;
        decibels(energy(&mic[after..]) / energy(&out[after..]))
    }

    #[test]
    fn the_echo_is_cancelled_when_what_was_played_comes_in_steps() {
        let cut = cut_when_told_in_steps_of(1024);
        assert!(cut >= 25.0, "echo cut by only {cut:.1} dB");
    }

    #[test]
    fn the_low_cut_takes_out_rumble_and_keeps_the_voice_band() {
        let len = STAGE_RATE as usize;
        let run = |signal: &[f32]| {
            let mut filter = WebrtcHighPass::default();
            let mut out = Vec::new();
            for chunk in signal.as_chunks::<STAGE_FRAME>().0 {
                let mut frame = chunk.to_vec();
                filter.filter(&mut frame).unwrap();
                out.extend_from_slice(&frame);
            }
            decibels(energy(&out[len / 2..]) / energy(&signal[len / 2..]))
        };
        let rumble = run(&tone(len, 20.0, 0.3));
        let voice = run(&tone(len, 1000.0, 0.3));
        assert!(rumble < -10.0, "rumble kept at {rumble:.1} dB");
        assert!(voice > -1.0, "voice band lost {voice:.1} dB");
    }

    #[test]
    fn automatic_gain_lifts_a_quiet_voice() {
        let frames = 600;
        let len = frames * STAGE_FRAME;
        // The voice-like sound at about -45 dBFS: a quiet microphone.
        let quiet: Vec<f32> = vowels(frames).iter().map(|s| s * 0.03).collect();
        let mut gain = WebrtcGain::default();
        let mut out = Vec::new();
        for chunk in quiet.as_chunks::<STAGE_FRAME>().0 {
            let mut frame = chunk.to_vec();
            gain.apply(&mut frame).unwrap();
            out.extend_from_slice(&frame);
        }
        let tail = len - STAGE_RATE as usize;
        let lift = decibels(energy(&out[tail..]) / energy(&quiet[tail..]));
        assert!(lift > 6.0, "lifted by only {lift:.1} dB");
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn a_frame_of_the_wrong_length_is_refused_by_each_stage() {
        let mut short = vec![0.0_f32; 10];
        assert!(matches!(
            WebrtcHighPass::default().filter(&mut short),
            Err(StageError::WrongLength {
                stage: StageKind::HighPass,
                got: 10
            })
        ));
        assert!(matches!(
            WebrtcEchoCanceller::default().played(&short),
            Err(StageError::WrongLength {
                stage: StageKind::EchoCancel,
                ..
            })
        ));
        assert!(matches!(
            WebrtcGain::default().apply(&mut short),
            Err(StageError::WrongLength {
                stage: StageKind::Gain,
                ..
            })
        ));
    }
}
